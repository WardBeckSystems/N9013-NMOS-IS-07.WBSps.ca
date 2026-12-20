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

use crate::receiver::{agent, get_json};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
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

/// The devices of a listing that are not ours: id → (node id, Connection API href). Why: senders_at() keeps only
/// senders of these devices; it covers our own senders seen through a registry's Query API too.
fn device_map(devices: &Value, own_node: &str) -> HashMap<String, Option<String>> {
    let mut map = HashMap::new();
    for device in devices.as_array().into_iter().flatten() {
        let (Some(id), node) = (device["id"].as_str(), device["node_id"].as_str()) else { continue };
        if node == Some(own_node) {
            continue;
        }
        let control = device["controls"].as_array().and_then(|controls| {
            controls
                .iter()
                .find(|control| control["type"].as_str().is_some_and(|control_type| control_type.starts_with("urn:x-nmos:control:sr-ctrl")))
                .and_then(|control| control["href"].as_str().map(String::from))
        });
        map.insert(id.to_string(), control);
    }
    map
}

/// The flows of a listing: id → event type. Why: each WILD sender shows its flow's event type.
fn flow_map(flows: &Value) -> HashMap<String, Value> {
    flows.as_array().into_iter().flatten().filter_map(|flow| Some((flow["id"].as_str()?.to_string(), flow["event_type"].clone()))).filter(|(_, event_type)| !event_type.is_null()).collect()
}

/// The IS-07 senders of a listing whose device is in `devices`, at most WILD_MAXIMUM. Why: senders_at() and the test.
fn pick_senders(senders: &Value, devices: &HashMap<String, Option<String>>, flows: &HashMap<String, Value>) -> Vec<WildSender> {
    let mut out = Vec::new();
    for sender in senders.as_array().into_iter().flatten() {
        if out.len() >= WILD_MAXIMUM {
            break;
        }
        let Some(transport) = sender["transport"].as_str().filter(|transport| transport.starts_with("urn:x-nmos:transport:websocket") || transport.starts_with("urn:x-nmos:transport:mqtt")) else { continue };
        let Some(control) = sender["device_id"].as_str().and_then(|device_id| devices.get(device_id)) else { continue };
        let Some(id) = sender["id"].as_str().filter(|id| !id.is_empty()) else { continue };
        out.push(WildSender {
            id: id.to_string(),
            label: sender["label"].as_str().unwrap_or("").to_string(),
            description: sender["description"].as_str().unwrap_or("").to_string(),
            transport: transport.rsplit(':').next().unwrap_or("").to_string(),
            event_type: sender["flow_id"].as_str().and_then(|flow_id| flows.get(flow_id)).cloned().unwrap_or(Value::Null),
            control: control.clone(),
        });
    }
    out
}

/// Joins the three listings of a base, leaving out the devices of node `own_node`. Why: the pure form of
/// senders_at(), for the test.
#[cfg(test)]
fn join(devices: &Value, flows: &Value, senders: &Value, own_node: &str) -> Vec<WildSender> {
    pick_senders(senders, &device_map(devices, own_node), &flow_map(flows))
}

/// Gives the IS-07 senders of one Node API or Query API, other nodes' only, at most WILD_MAXIMUM.
///
/// Why: run_wild() lists them. Devices first (a base with only our devices stops there), then flows, then senders;
/// each listing is dropped as soon as its map is built.
fn senders_at(http_agent: &ureq::Agent, base: &str, query: bool, own_node: &str) -> Vec<WildSender> {
    let root = if query { format!("{base}/x-nmos/query/v1.3") } else { format!("{base}/x-nmos/node/v1.3") };
    let devices = match get_json(http_agent, &format!("{root}/devices")) {
        Some(listing) => device_map(&listing, own_node),
        None => return vec![],
    };
    if devices.is_empty() {
        return vec![];
    }
    let flows = get_json(http_agent, &format!("{root}/flows")).map(|listing| flow_map(&listing)).unwrap_or_default();
    let Some(senders) = get_json(http_agent, &format!("{root}/senders")) else { return vec![] };
    pick_senders(&senders, &devices, &flows)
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
        if wbs_common::now_f64() - crate::state().lock().unwrap().watched_at > 10.0 {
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
                let listing = senders_at(&http_agent, base, query, &own_node);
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

    #[test]
    fn the_join_skips_our_node_stops_at_200_and_keeps_small_structs() {
        let own_node = "our-node";
        let devices = json!([
            {"id": "our-dev", "node_id": own_node, "controls": [{"type": "urn:x-nmos:control:sr-ctrl/v1.1", "href": "http://10.0.0.1:9013/x-nmos/connection/v1.1/"}]},
            {"id": "their-dev", "node_id": "their-node", "controls": [{"type": "urn:x-nmos:control:sr-ctrl/v1.1", "href": "http://10.0.0.2/x-nmos/connection/v1.1/"}]},
        ]);
        let flows = json!([{"id": "f1", "event_type": "boolean"}, {"id": "f2", "format": "urn:x-nmos:format:video"}]);
        // 10,000 of our own senders first, then theirs.
        let mut senders: Vec<Value> = (0..10_000).map(|number| json!({"id": format!("ours-{number}"), "device_id": "our-dev", "flow_id": "f1", "transport": "urn:x-nmos:transport:websocket", "label": "x"})).collect();
        senders.push(json!({"id": "rtp", "device_id": "their-dev", "flow_id": "f2", "transport": "urn:x-nmos:transport:rtp"}));
        senders.push(json!({"id": "unknown-dev", "device_id": "nobody", "flow_id": "f1", "transport": "urn:x-nmos:transport:mqtt"}));
        senders.extend((0..300).map(|number| json!({"id": format!("theirs-{number}"), "device_id": "their-dev", "flow_id": "f1", "transport": "urn:x-nmos:transport:mqtt", "label": format!("T{number}"), "description": "d"})));
        let got = join(&devices, &flows, &Value::Array(senders), own_node);
        assert_eq!(got.len(), WILD_MAXIMUM);
        assert!(got.iter().all(|sender| sender.id.starts_with("theirs-")));
        assert_eq!(got[0], WildSender {
            id: "theirs-0".into(), label: "T0".into(), description: "d".into(), transport: "mqtt".into(),
            event_type: json!("boolean"), control: Some("http://10.0.0.2/x-nmos/connection/v1.1/".into()),
        });
        // Only our devices: nothing is kept.
        let only_ours = json!([{"id": "our-dev", "node_id": own_node}]);
        assert!(device_map(&only_ours, own_node).is_empty());
    }
}
