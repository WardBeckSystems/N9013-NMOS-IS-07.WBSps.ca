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

/// Gives the IS-07 senders of one Node API or Query API: (sender, its flow, its device).
///
/// Why: run_wild() needs the flow (event type) and the device (Connection API) of each sender.
fn senders_at(a: &ureq::Agent, base: &str, query: bool) -> Vec<(Value, Option<Value>, Option<Value>)> {
    let root = if query { format!("{base}/x-nmos/query/v1.3") } else { format!("{base}/x-nmos/node/v1.3") };
    let Some(Value::Array(senders)) = get_json(a, &format!("{root}/senders")) else { return vec![] };
    let senders: Vec<Value> = senders.into_iter().filter(|s| s["transport"].as_str().is_some_and(|t| t.starts_with("urn:x-nmos:transport:websocket") || t.starts_with("urn:x-nmos:transport:mqtt"))).collect();
    if senders.is_empty() {
        return vec![];
    }
    let flows: Vec<Value> = get_json(a, &format!("{root}/flows")).and_then(|v| v.as_array().cloned()).unwrap_or_default();
    let devices: Vec<Value> = get_json(a, &format!("{root}/devices")).and_then(|v| v.as_array().cloned()).unwrap_or_default();
    senders
        .into_iter()
        .map(|s| {
            let f = flows.iter().find(|f| f["id"] == s["flow_id"]).cloned();
            let d = devices.iter().find(|d| d["id"] == s["device_id"]).cloned();
            (s, f, d)
        })
        .collect()
}

/// The WILD thread: each 3 s while the face shows, it lists each IS-07 sender on the network, with its state.
///
/// Why: lib.rs start() starts it, also when the node is quiet. It skips this node's own senders and keeps max. 200.
pub fn run_wild() {
    for (ty, q) in [("_nmos-node._tcp.local.", false), ("_nmos-query._tcp.local.", true)] {
        std::thread::Builder::new().name("is07-browse".into()).spawn(move || browse(ty, q)).ok();
    }
    let a = agent();
    // sender id → its transport params. They do not change often: read them again after 60 s.
    let mut params: HashMap<String, (Value, Instant)> = HashMap::new();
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
        let mut found: Map<String, Value> = Map::new();
        let list = queries.iter().map(|q| (q, true)).chain(nodes.iter().map(|n| (n, false)));
        for (base, q) in list {
            for (s, f, d) in senders_at(&a, base, q) {
                let id = s["id"].as_str().unwrap_or("").to_string();
                if id.is_empty() || found.contains_key(&id) || d.as_ref().is_some_and(|d| d["node_id"] == me.as_str()) || found.len() >= 200 {
                    continue;
                }
                let ctrl = d.as_ref().and_then(|d| d["controls"].as_array().and_then(|c| c.iter().find(|c| c["type"].as_str().is_some_and(|t| t.starts_with("urn:x-nmos:control:sr-ctrl"))).and_then(|c| c["href"].as_str().map(String::from))));
                let fresh = params.get(&id).is_some_and(|(_, t)| t.elapsed() < Duration::from_secs(60));
                if !fresh {
                    if let Some(href) = &ctrl {
                        let url = format!("{}/single/senders/{id}/active", href.trim_end_matches('/'));
                        if let Some(act) = get_json(&a, &url) {
                            params.insert(id.clone(), (act["transport_params"][0].clone(), Instant::now()));
                        }
                    }
                }
                let tp = params.get(&id).map(|(t, _)| t.clone()).unwrap_or(Value::Null);
                let rest = tp["ext_is_07_rest_api_url"].as_str().map(|r| r.trim_end_matches('/').to_string());
                let st = rest.as_ref().and_then(|r| get_json(&a, &format!("{r}/state")));
                found.insert(id.clone(), json!({
                    "sender_id": id, "label": s["label"], "description": s["description"],
                    "transport": s["transport"].as_str().unwrap_or("").rsplit(':').next(),
                    "event_type": f.as_ref().map(|f| f["event_type"].clone()).unwrap_or(Value::Null),
                    "connection_uri": tp["connection_uri"], "broker": tp["destination_host"], "topic": tp["broker_topic"],
                    "source_id": tp["ext_is_07_source_id"], "rest": rest,
                    "value": st.as_ref().map(|s| crate::value_of(&s["payload"])).unwrap_or(Value::Null),
                    "from": base,
                }));
            }
        }
        *WILD.lock().unwrap() = found.into_iter().map(|(_, v)| v).collect();
    }
}

