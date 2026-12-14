// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! WILD: each IS-07 sender heard on the network (WebSocket and MQTT), with its state.
//!
//! The senders come from the NMOS nodes on Bonjour (_nmos-node._tcp) and from the registries' Query API
//! (_nmos-query._tcp). The state of each sender comes from its Events API (ext_is_07_rest_api_url). Lazy: the thread
//! looks only while the face shows (each 3 s).
//!
//! Why it is a separate file: WILD lists the senders of other nodes; rx.rs is the one receiver (TALLY IN). rx.rs
//! re-exports wild() and run_wild(); lib.rs calls them as rx::wild() and rx::run_wild().

use crate::rx::{agent, get_json};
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

/// Gives the Bonjour finds: (fullname → base URL) of the nodes, and of the Query APIs.
///
/// Why: the browse threads write them, and run_wild() reads them.
fn heard() -> &'static Mutex<(HashMap<String, String>, HashMap<String, String>)> {
    static H: OnceLock<Mutex<(HashMap<String, String>, HashMap<String, String>)>> = OnceLock::new();
    H.get_or_init(|| Mutex::new((HashMap::new(), HashMap::new())))
}

/// Browses one Bonjour service type, and adds or removes its base URLs. Why: run_wild() starts one for each type.
fn browse(ty: &'static str, query: bool) {
    // Local only (Tap #9): no Bonjour browse.
    if !wbs_common::profile::receive() {
        return;
    }
    let Some(d) = crate::node::mdns() else { return };
    let Ok(rx) = d.browse(ty) else { return };
    while let Ok(ev) = rx.recv() {
        match ev {
            mdns_sd::ServiceEvent::ServiceResolved(info) => {
                let Some(ip) = info.get_addresses_v4().into_iter().find(|a| !a.is_loopback()).or_else(|| info.get_addresses_v4().into_iter().next()) else { continue };
                let url = format!("http://{ip}:{}", info.get_port());
                let mut h = heard().lock().unwrap();
                if query { &mut h.1 } else { &mut h.0 }.insert(info.get_fullname().to_string(), url);
            }
            mdns_sd::ServiceEvent::ServiceRemoved(_, full) => {
                let mut h = heard().lock().unwrap();
                h.0.remove(&full);
                h.1.remove(&full);
            }
            _ => {}
        }
    }
}

/// Most senders WILD keeps (and lists from one base). Why: the face shows a list, not the whole network.
const MAX_WILD: usize = 200;
/// How long the listing of one base is kept before it is read again. Why: Tap #37, a node with thousands of
/// senders was downloaded every 3 s; the listing changes rarely, the /state reads stay on the 3 s pace.
const RELIST: Duration = Duration::from_secs(30);

/// One IS-07 sender out there, as small as WILD needs it. Why: Tap #37, keeping whole cloned NMOS resources
/// (sender + flow + device) per sender swung the memory by gigabytes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WildSender {
    pub id: String,
    pub label: String,
    pub description: String,
    /// The last part of the transport URN: "websocket", "mqtt".
    pub transport: String,
    pub event_type: Value,
    /// The device's IS-05 Connection API (sr-ctrl) href.
    pub ctrl: Option<String>,
}

/// The devices of a listing that are not ours: id → (node id, Connection API href). Why: senders_at() keeps only
/// senders of these devices; it covers our own senders seen through a registry's Query API too.
fn device_map(devices: &Value, me: &str) -> HashMap<String, Option<String>> {
    let mut m = HashMap::new();
    for d in devices.as_array().into_iter().flatten() {
        let (Some(id), node) = (d["id"].as_str(), d["node_id"].as_str()) else { continue };
        if node == Some(me) {
            continue;
        }
        let ctrl = d["controls"].as_array().and_then(|c| c.iter().find(|c| c["type"].as_str().is_some_and(|t| t.starts_with("urn:x-nmos:control:sr-ctrl"))).and_then(|c| c["href"].as_str().map(String::from)));
        m.insert(id.to_string(), ctrl);
    }
    m
}

/// The flows of a listing: id → event type. Why: each WILD sender shows its flow's event type.
fn flow_map(flows: &Value) -> HashMap<String, Value> {
    flows.as_array().into_iter().flatten().filter_map(|f| Some((f["id"].as_str()?.to_string(), f["event_type"].clone()))).filter(|(_, e)| !e.is_null()).collect()
}

/// The IS-07 senders of a listing whose device is in `devs`, max. MAX_WILD. Why: senders_at() and the test.
fn pick_senders(senders: &Value, devs: &HashMap<String, Option<String>>, flows: &HashMap<String, Value>) -> Vec<WildSender> {
    let mut out = Vec::new();
    for s in senders.as_array().into_iter().flatten() {
        if out.len() >= MAX_WILD {
            break;
        }
        let Some(t) = s["transport"].as_str().filter(|t| t.starts_with("urn:x-nmos:transport:websocket") || t.starts_with("urn:x-nmos:transport:mqtt")) else { continue };
        let Some(ctrl) = s["device_id"].as_str().and_then(|d| devs.get(d)) else { continue };
        let Some(id) = s["id"].as_str().filter(|i| !i.is_empty()) else { continue };
        out.push(WildSender {
            id: id.to_string(),
            label: s["label"].as_str().unwrap_or("").to_string(),
            description: s["description"].as_str().unwrap_or("").to_string(),
            transport: t.rsplit(':').next().unwrap_or("").to_string(),
            event_type: s["flow_id"].as_str().and_then(|f| flows.get(f)).cloned().unwrap_or(Value::Null),
            ctrl: ctrl.clone(),
        });
    }
    out
}

/// Joins the three listings of a base, leaving out the devices of node `me`. Why: the pure form of senders_at(),
/// for the test.
#[cfg(test)]
fn join(devices: &Value, flows: &Value, senders: &Value, me: &str) -> Vec<WildSender> {
    pick_senders(senders, &device_map(devices, me), &flow_map(flows))
}

/// Gives the IS-07 senders of one Node API or Query API, other nodes' only, max. MAX_WILD.
///
/// Why: run_wild() lists them. Devices first (a base with only our devices stops there), then flows, then senders;
/// each listing is dropped as soon as its map is built.
fn senders_at(a: &ureq::Agent, base: &str, query: bool, me: &str) -> Vec<WildSender> {
    let root = if query { format!("{base}/x-nmos/query/v1.3") } else { format!("{base}/x-nmos/node/v1.3") };
    let devs = match get_json(a, &format!("{root}/devices")) {
        Some(v) => device_map(&v, me),
        None => return vec![],
    };
    if devs.is_empty() {
        return vec![];
    }
    let flows = get_json(a, &format!("{root}/flows")).map(|v| flow_map(&v)).unwrap_or_default();
    let Some(senders) = get_json(a, &format!("{root}/senders")) else { return vec![] };
    pick_senders(&senders, &devs, &flows)
}

/// True when a Node API base is this node: our port on one of our addresses, or its /self gives our node id.
///
/// Why: Tap #37, WILD downloaded its own huge node each 3 s. `own` caches the /self answer per base.
fn is_own(a: &ureq::Agent, base: &str, me: &str, own: &mut HashMap<String, bool>) -> bool {
    if let Some(&o) = own.get(base) {
        return o;
    }
    let hostport = base.trim_start_matches("http://").trim_start_matches("https://").split('/').next().unwrap_or("");
    if let Some((h, p)) = hostport.rsplit_once(':') {
        let mine = h.parse::<std::net::Ipv4Addr>().is_ok_and(|ip| ip.is_loopback() || ip.is_unspecified() || ip == crate::node::host());
        if mine && p.parse::<u16>().ok() == Some(crate::node::port()) {
            own.insert(base.to_string(), true);
            return true;
        }
    }
    // Not cached when /self does not answer: asked again next time.
    match get_json(a, &format!("{base}/x-nmos/node/v1.3/self")) {
        Some(n) => {
            let o = n["id"].as_str() == Some(me);
            own.insert(base.to_string(), o);
            o
        }
        None => false,
    }
}

/// The WILD thread: each 3 s while the face shows, it lists each IS-07 sender on the network, with its state.
///
/// Why: lib.rs start() starts it, also when the node is quiet. It skips this node (and its senders seen through a
/// registry), lists each base again only after RELIST, and keeps max. MAX_WILD.
pub fn run_wild() {
    for (ty, q) in [("_nmos-node._tcp.local.", false), ("_nmos-query._tcp.local.", true)] {
        std::thread::Builder::new().name("is07-browse".into()).spawn(move || browse(ty, q)).ok();
    }
    let a = agent();
    // sender id → its transport params. They do not change often: read them again after 60 s.
    let mut params: HashMap<String, (Value, Instant)> = HashMap::new();
    // base → its last listing, and when.
    let mut listed: HashMap<String, (Vec<WildSender>, Instant)> = HashMap::new();
    // Node API base → is it this node.
    let mut own: HashMap<String, bool> = HashMap::new();
    let me = crate::node::node_id();
    loop {
        std::thread::sleep(Duration::from_secs(3));
        if wbs_common::is_shutting_down() {
            return;
        }
        if wbs_common::now_f64() - crate::state().lock().unwrap().watched_at > 10.0 {
            continue;
        }
        let (nodes, queries) = {
            let h = heard().lock().unwrap();
            (h.0.values().cloned().collect::<Vec<_>>(), h.1.values().cloned().collect::<Vec<_>>())
        };
        // Forget the bases no longer heard.
        listed.retain(|b, _| nodes.contains(b) || queries.contains(b));
        own.retain(|b, _| nodes.contains(b));
        let mut found: Map<String, Value> = Map::new();
        let list = queries.iter().map(|q| (q, true)).chain(nodes.iter().map(|n| (n, false)));
        for (base, q) in list {
            if found.len() >= MAX_WILD {
                break;
            }
            if !q && is_own(&a, base, &me, &mut own) {
                continue;
            }
            if listed.get(base).is_none_or(|(_, t)| t.elapsed() >= RELIST) {
                let l = senders_at(&a, base, q, &me);
                listed.insert(base.clone(), (l, Instant::now()));
            }
            let Some((senders, _)) = listed.get(base) else { continue };
            for s in senders {
                if found.len() >= MAX_WILD {
                    break;
                }
                let id = &s.id;
                if found.contains_key(id) {
                    continue;
                }
                let fresh = params.get(id).is_some_and(|(_, t)| t.elapsed() < Duration::from_secs(60));
                if !fresh {
                    if let Some(href) = &s.ctrl {
                        let url = format!("{}/single/senders/{id}/active", href.trim_end_matches('/'));
                        if let Some(act) = get_json(&a, &url) {
                            params.insert(id.clone(), (act["transport_params"][0].clone(), Instant::now()));
                        }
                    }
                }
                let tp = params.get(id).map(|(t, _)| t.clone()).unwrap_or(Value::Null);
                let rest = tp["ext_is_07_rest_api_url"].as_str().map(|r| r.trim_end_matches('/').to_string());
                let st = rest.as_ref().and_then(|r| get_json(&a, &format!("{r}/state")));
                found.insert(id.clone(), json!({
                    "sender_id": id, "label": s.label, "description": s.description,
                    "transport": s.transport,
                    "event_type": s.event_type,
                    "connection_uri": tp["connection_uri"], "broker": tp["destination_host"], "topic": tp["broker_topic"],
                    "source_id": tp["ext_is_07_source_id"], "rest": rest,
                    "value": st.as_ref().map(|s| crate::value_of(&s["payload"])).unwrap_or(Value::Null),
                    "from": base,
                }));
            }
        }
        // Params of senders no longer listed go too.
        params.retain(|id, _| found.contains_key(id));
        *WILD.lock().unwrap() = found.into_iter().map(|(_, v)| v).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_join_skips_our_node_stops_at_200_and_keeps_small_structs() {
        let me = "our-node";
        let devices = json!([
            {"id": "our-dev", "node_id": me, "controls": [{"type": "urn:x-nmos:control:sr-ctrl/v1.1", "href": "http://10.0.0.1:9013/x-nmos/connection/v1.1/"}]},
            {"id": "their-dev", "node_id": "their-node", "controls": [{"type": "urn:x-nmos:control:sr-ctrl/v1.1", "href": "http://10.0.0.2/x-nmos/connection/v1.1/"}]},
        ]);
        let flows = json!([{"id": "f1", "event_type": "boolean"}, {"id": "f2", "format": "urn:x-nmos:format:video"}]);
        // 10,000 of our own senders first, then theirs.
        let mut senders: Vec<Value> = (0..10_000).map(|i| json!({"id": format!("ours-{i}"), "device_id": "our-dev", "flow_id": "f1", "transport": "urn:x-nmos:transport:websocket", "label": "x"})).collect();
        senders.push(json!({"id": "rtp", "device_id": "their-dev", "flow_id": "f2", "transport": "urn:x-nmos:transport:rtp"}));
        senders.push(json!({"id": "unknown-dev", "device_id": "nobody", "flow_id": "f1", "transport": "urn:x-nmos:transport:mqtt"}));
        senders.extend((0..300).map(|i| json!({"id": format!("theirs-{i}"), "device_id": "their-dev", "flow_id": "f1", "transport": "urn:x-nmos:transport:mqtt", "label": format!("T{i}"), "description": "d"})));
        let got = join(&devices, &flows, &Value::Array(senders), me);
        assert_eq!(got.len(), MAX_WILD);
        assert!(got.iter().all(|s| s.id.starts_with("theirs-")));
        assert_eq!(got[0], WildSender {
            id: "theirs-0".into(), label: "T0".into(), description: "d".into(), transport: "mqtt".into(),
            event_type: json!("boolean"), ctrl: Some("http://10.0.0.2/x-nmos/connection/v1.1/".into()),
        });
        // Only our devices: nothing is kept.
        let only_ours = json!([{"id": "our-dev", "node_id": me}]);
        assert!(device_map(&only_ours, me).is_empty());
    }
}

