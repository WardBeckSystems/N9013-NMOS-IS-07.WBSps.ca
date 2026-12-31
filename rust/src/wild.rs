// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! WILD: each IS-07 sender heard on the network (WebSocket and MQTT (Message Queuing Telemetry Transport)), with its
//! state.
//!
//! The senders come from the NMOS (Networked Media Open Specifications) nodes on Bonjour (_nmos-node._tcp) and from
//! the registries' Query API (Application Programming Interface) (_nmos-query._tcp). The state of each sender comes
//! from its Events API (ext_is_07_rest_api_url). Lazy: the thread looks only while the face shows (each 3 seconds).
//!
//! Why it is a separate file: WILD lists the senders of other nodes; receiver.rs is the one receiver (TALLY IN).
//! receiver.rs re-exports wild() and run_wild(); lib.rs calls them as `receiver::wild()` and `receiver::run_wild()`.

use crate::receiver::{agent, each_listed, get_json};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::ops::ControlFlow;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The senders found in the last cycle. Why: GET /api/is07 shows them in the face's WILD list.
static WILD: Mutex<Vec<Value>> = Mutex::new(Vec::new());

/// Gives the senders found. Why: GET /api/is07 shows them.
pub fn wild() -> Value {
    json!(*WILD.lock().unwrap())
}

/// Gives the Bonjour finds: (full name → base URL (Uniform Resource Locator)) of the nodes, and of the Query APIs.
///
/// Why: the browse threads write them, and run_wild() reads them.
fn heard() -> &'static Mutex<(HashMap<String, String>, HashMap<String, String>)> {
    static HEARD: OnceLock<Mutex<(HashMap<String, String>, HashMap<String, String>)>> = OnceLock::new();
    HEARD.get_or_init(|| Mutex::new((HashMap::new(), HashMap::new())))
}

/// Browses one Bonjour service type, and adds or removes its base URLs. Why: run_wild() starts one for each type.
fn browse(service_type: &'static str, query: bool) {
    // Local only (Tap #9): no Bonjour browse.
    if !wbs_common::profile::receive() {
        return;
    }
    let Some(daemon) = crate::node::mdns() else { return };
    let Ok(events) = daemon.browse(service_type) else { return };
    while let Ok(event) = events.recv() {
        match event {
            mdns_sd::ServiceEvent::ServiceResolved(service) => {
                let Some(ip) = service.get_addresses_v4().into_iter().find(|address| !address.is_loopback()).or_else(|| service.get_addresses_v4().into_iter().next()) else { continue };
                let url = format!("http://{ip}:{}", service.get_port());
                let mut bases = heard().lock().unwrap();
                if query { &mut bases.1 } else { &mut bases.0 }.insert(service.get_fullname().to_string(), url);
            }
            mdns_sd::ServiceEvent::ServiceRemoved(_, full_name) => {
                let mut bases = heard().lock().unwrap();
                bases.0.remove(&full_name);
                bases.1.remove(&full_name);
            }
            _ => {}
        }
    }
}

/// Most senders WILD keeps (and lists from one base). Why: the face shows a list, not the whole network.
const WILD_MAXIMUM: usize = 200;
/// How long the listing of one base is kept before it is read again. Why: Tap #37, a node with thousands of
/// senders was downloaded every 3 seconds; the listing changes rarely, the /state reads stay on the 3 second pace.
const RELIST: Duration = Duration::from_secs(30);

/// One IS-07 sender out there, as small as WILD needs it. Why: Tap #37, keeping whole cloned NMOS resources
/// (sender + flow + device) per sender swung the memory by gigabytes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WildSender {
    pub id: String,
    pub label: String,
    pub description: String,
    /// The last part of the transport URN (Uniform Resource Name): "websocket", "mqtt".
    pub transport: String,
    pub event_type: Value,
    /// The device's IS-05 Connection API (sr-ctrl) href.
    pub control: Option<String>,
}

/// Adds a device of a listing to `map`, unless it is ours: id → Connection API href. Why: senders_at() keeps only
/// senders of these devices; it covers our own senders seen through a registry's Query API too.
fn add_device(map: &mut HashMap<String, Option<String>>, device: &Value, own_node: &str) {
    let Some(id) = device["id"].as_str() else { return };
    if device["node_id"].as_str() == Some(own_node) {
        return;
    }
    let control = device["controls"].as_array().and_then(|controls| {
        controls
            .iter()
            .find(|control| control["type"].as_str().is_some_and(|control_type| control_type.starts_with("urn:x-nmos:control:sr-ctrl")))
            .and_then(|control| control["href"].as_str().map(String::from))
    });
    map.insert(id.to_string(), control);
}

/// Gives an IS-07 sender of a listing whose device is in `devices`, with its flow's id (its event type comes later).
fn pick_sender(sender: &Value, devices: &HashMap<String, Option<String>>) -> Option<(WildSender, String)> {
    let transport = sender["transport"].as_str().filter(|transport| transport.starts_with("urn:x-nmos:transport:websocket") || transport.starts_with("urn:x-nmos:transport:mqtt"))?;
    let control = sender["device_id"].as_str().and_then(|device_id| devices.get(device_id))?;
    let id = sender["id"].as_str().filter(|id| !id.is_empty())?;
    let picked = WildSender {
        id: id.to_string(),
        label: sender["label"].as_str().unwrap_or("").to_string(),
        description: sender["description"].as_str().unwrap_or("").to_string(),
        transport: transport.rsplit(':').next().unwrap_or("").to_string(),
        event_type: Value::Null,
        control: control.clone(),
    };
    Some((picked, sender["flow_id"].as_str().unwrap_or("").to_string()))
}

/// Gives the IS-07 senders of one Node API or Query API, other nodes' only, at most WILD_MAXIMUM.
///
/// Why: run_wild() lists them. Devices first (a base with only our devices stops there), then senders up to
/// WILD_MAXIMUM, then the flows of those. Each listing is read item by item, however big it is.
fn senders_at(http_agent: &ureq::Agent, base: &str, query: bool, own_node: &str) -> Vec<WildSender> {
    let root = if query { format!("{base}/x-nmos/query/v1.3") } else { format!("{base}/x-nmos/node/v1.3") };
    let mut devices = HashMap::new();
    each_listed(http_agent, &format!("{root}/devices"), |device| {
        add_device(&mut devices, &device, own_node);
        ControlFlow::Continue(())
    });
    if devices.is_empty() {
        return vec![];
    }
    let mut picked: Vec<(WildSender, String)> = Vec::new();
    each_listed(http_agent, &format!("{root}/senders"), |sender| {
        picked.extend(pick_sender(&sender, &devices));
        if picked.len() < WILD_MAXIMUM { ControlFlow::Continue(()) } else { ControlFlow::Break(()) }
    });
    if picked.is_empty() {
        return vec![];
    }
    // flow id → its event type, for the flows of the picked senders only.
    let mut event_types: HashMap<&str, Value> = picked.iter().map(|(_, flow_id)| (flow_id.as_str(), Value::Null)).collect();
    let mut missing = event_types.len();
    each_listed(http_agent, &format!("{root}/flows"), |flow| {
        if let Some(event_type) = flow["id"].as_str().and_then(|id| event_types.get_mut(id)) {
            *event_type = flow["event_type"].clone();
            missing = missing.saturating_sub(1);
        }
        if missing > 0 { ControlFlow::Continue(()) } else { ControlFlow::Break(()) }
    });
    let event_types: Vec<Value> = picked.iter().map(|(_, flow_id)| event_types.get(flow_id.as_str()).cloned().unwrap_or(Value::Null)).collect();
    picked.into_iter().zip(event_types).map(|((sender, _), event_type)| WildSender { event_type, ..sender }).collect()
}

/// True when a Node API base is this node: our port on one of our addresses, or its /self gives our node id.
///
/// Why: Tap #37, WILD downloaded its own huge node each 3 seconds. `own` caches the /self answer per base.
fn is_own(http_agent: &ureq::Agent, base: &str, own_node: &str, own: &mut HashMap<String, bool>) -> bool {
    if let Some(&cached) = own.get(base) {
        return cached;
    }
    let host_and_port = base.trim_start_matches("http://").trim_start_matches("https://").split('/').next().unwrap_or("");
    if let Some((host, port)) = host_and_port.rsplit_once(':') {
        let mine = host.parse::<std::net::Ipv4Addr>().is_ok_and(|ip| ip.is_loopback() || ip.is_unspecified() || ip == crate::node::host());
        if mine && port.parse::<u16>().ok() == Some(crate::node::port()) {
            own.insert(base.to_string(), true);
            return true;
        }
    }
    // Not cached when /self does not answer: asked again next time.
    match get_json(http_agent, &format!("{base}/x-nmos/node/v1.3/self")) {
        Some(node) => {
            let is_this_node = node["id"].as_str() == Some(own_node);
            own.insert(base.to_string(), is_this_node);
            is_this_node
        }
        None => false,
    }
}

/// The WILD thread: each 3 seconds while the face shows, it lists each IS-07 sender on the network, with its state.
///
/// Why: lib.rs start() starts it, also when the node is quiet. It skips this node (and its senders seen through a
/// registry), lists each base again only after RELIST, and keeps at most WILD_MAXIMUM.
pub fn run_wild() {
    for (service_type, query) in [("_nmos-node._tcp.local.", false), ("_nmos-query._tcp.local.", true)] {
        std::thread::Builder::new().name("is07-browse".into()).spawn(move || browse(service_type, query)).ok();
    }
    let http_agent = agent();
    // A big node's listing takes longer than one small answer.
    let listing_agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(10)).build();
    // sender id → its transport parameters. They do not change often: read them again after 60 seconds.
    let mut transports: HashMap<String, (Value, Instant)> = HashMap::new();
    // base → its last listing, and when.
    let mut listed: HashMap<String, (Vec<WildSender>, Instant)> = HashMap::new();
    // Node API base → is it this node.
    let mut own: HashMap<String, bool> = HashMap::new();
    let own_node = crate::node::node_id();
    loop {
        std::thread::sleep(Duration::from_secs(3));
        if wbs_common::is_shutting_down() {
            return;
        }
        if wbs_common::now_seconds() - crate::state().lock().unwrap().watched_at > 10.0 {
            continue;
        }
        let (nodes, queries) = {
            let bases = heard().lock().unwrap();
            (bases.0.values().cloned().collect::<Vec<_>>(), bases.1.values().cloned().collect::<Vec<_>>())
        };
        // Forget the bases no longer heard.
        listed.retain(|base, _| nodes.contains(base) || queries.contains(base));
        own.retain(|base, _| nodes.contains(base));
        let mut found: Map<String, Value> = Map::new();
        let bases = queries.iter().map(|query_base| (query_base, true)).chain(nodes.iter().map(|node_base| (node_base, false)));
        for (base, query) in bases {
            if found.len() >= WILD_MAXIMUM {
                break;
            }
            if !query && is_own(&http_agent, base, &own_node, &mut own) {
                continue;
            }
            if listed.get(base).is_none_or(|(_, listed_at)| listed_at.elapsed() >= RELIST) {
                let listing = senders_at(&listing_agent, base, query, &own_node);
                listed.insert(base.clone(), (listing, Instant::now()));
            }
            let Some((senders, _)) = listed.get(base) else { continue };
            for sender in senders {
                if found.len() >= WILD_MAXIMUM {
                    break;
                }
                let id = &sender.id;
                if found.contains_key(id) {
                    continue;
                }
                let fresh = transports.get(id).is_some_and(|(_, read_at)| read_at.elapsed() < Duration::from_secs(60));
                if !fresh {
                    if let Some(href) = &sender.control {
                        let url = format!("{}/single/senders/{id}/active", href.trim_end_matches('/'));
                        if let Some(active) = get_json(&http_agent, &url) {
                            transports.insert(id.clone(), (active["transport_params"][0].clone(), Instant::now()));
                        }
                    }
                }
                let transport = transports.get(id).map(|(transport, _)| transport.clone()).unwrap_or(Value::Null);
                let rest = transport["ext_is_07_rest_api_url"].as_str().map(|rest_url| rest_url.trim_end_matches('/').to_string());
                let state = rest.as_ref().and_then(|rest_url| get_json(&http_agent, &format!("{rest_url}/state")));
                found.insert(id.clone(), json!({
                    "sender_id": id, "label": sender.label, "description": sender.description,
                    "transport": sender.transport,
                    "event_type": sender.event_type,
                    "connection_uri": transport["connection_uri"], "broker": transport["destination_host"], "topic": transport["broker_topic"],
                    "source_id": transport["ext_is_07_source_id"], "rest": rest,
                    "value": state.as_ref().map(|state| crate::value_of(&state["payload"])).unwrap_or(Value::Null),
                    "from": base,
                }));
            }
        }
        // The transport parameters of senders no longer listed go too.
        transports.retain(|id, _| found.contains_key(id));
        *WILD.lock().unwrap() = found.into_iter().map(|(_, sender)| sender).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A node on the loopback address that answers its three listings. Gives its base URL.
    fn fake_node(devices: Value, flows: Value, senders: Value) -> String {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", server.server_addr().to_ip().unwrap().port());
        let bodies = [("devices", devices.to_string()), ("flows", flows.to_string()), ("senders", senders.to_string())];
        std::thread::spawn(move || {
            for request in server.incoming_requests() {
                let body = bodies.iter().find(|(name, _)| request.url().ends_with(name)).map(|(_, body)| body.clone()).unwrap_or_default();
                let _ = request.respond(tiny_http::Response::from_string(body));
            }
        });
        base
    }

    #[test]
    fn a_node_with_14000_senders_is_listed_and_only_200_kept() {
        let devices = json!([{"id": "their-dev", "node_id": "their-node", "controls": [{"type": "urn:x-nmos:control:sr-ctrl/v1.1", "href": "http://192.0.2.2/x-nmos/connection/v1.1/"}]}]);
        let flows: Vec<Value> = (0..14_000).map(|number| json!({"id": format!("flow-{number}"), "event_type": "boolean"})).collect();
        let senders: Vec<Value> = (0..14_000)
            .map(|number| json!({"id": format!("sender-{number}"), "device_id": "their-dev", "flow_id": format!("flow-{number}"), "transport": "urn:x-nmos:transport:websocket",
                                 "label": format!("LAMP {number}"), "description": "d".repeat(200)}))
            .collect();
        assert!(json!(senders).to_string().len() > 2 * 1024 * 1024);
        let base = fake_node(devices, json!(flows), json!(senders));
        let got = senders_at(&ureq::AgentBuilder::new().timeout(Duration::from_secs(30)).build(), &base, false, "our-node");
        assert_eq!(got.len(), WILD_MAXIMUM);
        assert!(got.iter().all(|sender| sender.event_type == json!("boolean")));
    }

    #[test]
    fn our_node_and_other_transports_are_skipped() {
        let own_node = "our-node";
        let devices = json!([
            {"id": "our-dev", "node_id": own_node},
            {"id": "their-dev", "node_id": "their-node", "controls": [{"type": "urn:x-nmos:control:sr-ctrl/v1.1", "href": "http://192.0.2.2/x-nmos/connection/v1.1/"}]},
        ]);
        let flows = json!([{"id": "f1", "event_type": "boolean"}, {"id": "f2", "format": "urn:x-nmos:format:video"}]);
        let senders = json!([
            {"id": "ours", "device_id": "our-dev", "flow_id": "f1", "transport": "urn:x-nmos:transport:websocket"},
            {"id": "rtp", "device_id": "their-dev", "flow_id": "f2", "transport": "urn:x-nmos:transport:rtp"},
            {"id": "unknown-device", "device_id": "nobody", "flow_id": "f1", "transport": "urn:x-nmos:transport:mqtt"},
            {"id": "theirs", "device_id": "their-dev", "flow_id": "f1", "transport": "urn:x-nmos:transport:mqtt", "label": "T", "description": "d"},
        ]);
        let base = fake_node(devices, flows, senders);
        let got = senders_at(&agent(), &base, false, own_node);
        assert_eq!(got, [WildSender {
            id: "theirs".into(), label: "T".into(), description: "d".into(), transport: "mqtt".into(),
            event_type: json!("boolean"), control: Some("http://192.0.2.2/x-nmos/connection/v1.1/".into()),
        }]);
        // Only our devices: nothing is kept.
        let base = fake_node(json!([{"id": "our-dev", "node_id": own_node}]), json!([]), json!([]));
        assert!(senders_at(&agent(), &base, false, own_node).is_empty());
    }
}
