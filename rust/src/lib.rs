// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! NMOS IS-07: each lamp and key of the console as an AMWA IS-07 tally event.
//!
//! Why: the user asked for it (user, 2026-12-09: "all channel on lights on light and truth selection switches to
//! become IS-07 tally events. The mic is on yes. there is signal... yes").
//!
//! A TALLY is one boolean (or number, or string) state with a path ("faders/3/level"). The tallies are the Tap's own:
//! its parameter registry (params.rs) and what only it knows for sure (SIG: the signal on each MXL flow). An outside
//! client (LOGIC, a script) can still set one with POST /api/is07 {lamps}; the XTM page no longer does (XTM #42). Each tally is one IS-07 event source, with its flow and its sender, on this module's own NMOS node:
//!
//! - :9013 (WBS_IS07_PORT, on each interface):
//!   - /x-nmos/node/v1.3/: the IS-04 node: node, device, sources and flows (urn:x-nmos:format:data, application/json,
//!     event_type), senders (urn:x-nmos:transport:websocket, and :mqtt when there is a broker), receivers.
//!   - /x-nmos/connection/v1.1/: IS-05: staged and active (PATCH) of the senders and of the TALLY IN receiver,
//!     constraints.
//!   - /x-nmos/events/v1.0/: the IS-07 Events API: sources/{id}/type and sources/{id}/state.
//!   - /x-nmos/events/v1.0/ws: the IS-07 WebSocket: subscription, state, health, reboot and shutdown.
//! - MQTT (a broker on _nmos-mqtt._tcp, or WBS_IS07_MQTT=host:port): the retained state on
//!   x-nmos/events/1.0/{source}/{type}, and connection_status with a Last Will.
//!
//! The node registers with an NMOS registry when it hears one (_nmos-register._tcp). Else it advertises peer to peer
//! (_nmos-node._tcp). In the other direction, TALLY IN (an IS-04 receiver, set by IS-05 PATCH or by a pick on the face)
//! subscribes to the IS-07 source of another node over WebSocket. WILD lists each IS-07 sender heard on the network,
//! with its state.
//!
//! The node also publishes the Tap's parameter registry (wbs_plugin::params, /api/params), with no page open. Each
//! parameter is a tally (from "tap") at its clean path ("faders/3/level"), with its type: a number as a number with
//! its range and unit, an enum as string/enum with its values, a word as a string (params.rs).
//!
//! - GET  /api/is07[?since=rev][&limit=n]: {node, rev, head, more, tallies, events, wild, rx} (?since: only the tallies
//!   changed after rev; at most 500 in one answer: while `more`, ask again with ?since=rev).
//! - POST /api/is07: {lamps: {path: {label, group, value}}} | {rx: {connection_uri, source_id} | null}.
//!
//! Files:
//! - lib.rs (this file): the store of tallies, the API replies, the devices list and the start.
//! - tally.rs: one tally and its IS-07 messages, ids and times.
//! - node.rs: the NMOS node's resources and its routes (IS-04, IS-05, IS-07 Events API).
//! - http.rs: the node's HTTP/1.1 listener (and the WebSocket upgrade).
//! - registrar.rs: the registration with a registry, or the advertisement peer to peer.
//! - conn.rs: the IS-05 Connection API of the node.
//! - wsock.rs: the WebSocket frames.
//! - mqtt.rs: the MQTT client.
//! - rx.rs: TALLY IN, the node's IS-07 receiver.
//! - wild.rs: WILD, the IS-07 senders of other nodes.
//! - sig.rs: the SIG tallies.
//! - params.rs: the parameter registry as tallies.
//! - plugin.rs: the plugin that connects the crate to the Tap host.

mod conn;
mod http;
mod mqtt;
mod node;
mod params;
mod plugin;
mod registrar;
mod rx;
mod sig;
mod tally;
mod wild;
mod wsock;

pub use plugin::plug;
pub use tally::*;

use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, VecDeque};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// One change of a tally. Why: GET /api/is07 shows the last changes in the face's EVENTS list.
#[derive(Clone, Debug)]
pub struct Event {
    pub at: f64,
    pub path: String,
    pub label: String,
    pub value: Value,
}

/// A change that goes out: (source id, the state message).
///
/// Why: each WebSocket connection and the MQTT client get it through their channel. The message is made one time.
pub type Out = (String, Arc<String>);

/// The store of all tallies, the last changes, the subscribers and the lookups.
///
/// Why: the face's POST, SIG, params, the node and the subscribers share it through one mutex.
#[derive(Default)]
pub struct State {
    pub rev: u64,
    pub tallies: BTreeMap<String, Tally>,
    pub events: VecDeque<Event>,
    /// The WebSocket connections and the MQTT client. Each one gets each change.
    pub outs: Vec<Sender<Out>>,
    /// The time when the IS-04 resources last changed (a new tally came).
    pub resources_at: f64,
    /// The time of the face's last GET. Lazy: SIG and WILD run only while somebody looks or listens.
    pub watched_at: f64,
    /// source id → path. Why: a lookup by id that hashes each tally costs thousands of senders × thousands of tallies.
    pub by_source: std::collections::HashMap<String, String>,
    /// path → (event type, /type) for the registry's parameters.
    pub types: std::collections::HashMap<String, Arc<(String, Value)>>,
}

/// The number of changes that the store keeps. Why: the EVENTS list shows only the last changes.
const EVENTS_MAX: usize = 64;
/// The maximum number of tallies in one Tap.
///
/// Why: a page with a fault must not make the store grow without end. The registry's parameters (approx. 3,600) and
/// the face's lamps (approx. 6,000) both fit.
const TALLIES_MAX: usize = 16000;

/// Gives the one store. Why: each file of the crate reads or changes the tallies through it.
pub fn state() -> &'static Mutex<State> {
    static S: OnceLock<Mutex<State>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(State { resources_at: wbs_common::now_f64(), ..Default::default() }))
}

/// Gives the time when this Tap started (UTC seconds).
///
/// Why: POST replies give it. A page that sees it change sends all its lamps again.
pub fn boot() -> f64 {
    static B: OnceLock<f64> = OnceLock::new();
    *B.get_or_init(wbs_common::now_f64)
}

/// Tells if somebody hears the tallies: a WebSocket subscriber, the MQTT broker, or the face shown in the last 10 s.
///
/// Why: SIG and params work only while somebody hears them (lazy).
pub fn listened() -> bool {
    let s = state().lock().unwrap();
    !s.outs.is_empty() || wbs_common::now_f64() - s.watched_at < 10.0
}

/// Sets one tally (new or changed), and sends it at once to each subscriber. Gives true when it changed.
///
/// Why: the face's lamps, SIG and the parameters all come in through this function. It refuses an empty path, a path
/// over 240 bytes, null, objects and lists.
pub fn set(path: &str, label: &str, group: &str, value: Value, from: &'static str) -> bool {
    if path.is_empty() || path.len() > 240 || value.is_null() || value.is_object() || value.is_array() {
        return false;
    }
    let now = wbs_common::now_f64();
    let mut s = state().lock().unwrap();
    let same = s.tallies.get(path).is_some_and(|t| t.value == value && t.label == label);
    if same {
        return false;
    }
    if !s.tallies.contains_key(path) {
        if s.tallies.len() >= TALLIES_MAX {
            return false;
        }
        s.resources_at = now;
        let src = ids_of(path).0;
        s.by_source.insert(src, path.into());
    }
    s.rev += 1;
    let rev = s.rev;
    let born = s.tallies.get(path).map(|t| t.born).unwrap_or(now);
    let changed_value = s.tallies.get(path).map(|t| t.value != value).unwrap_or(true);
    let typed = s.types.get(path).cloned();
    let t = Tally { path: path.into(), label: label.into(), group: group.into(), value: value.clone(), at: if changed_value { now } else { s.tallies[path].at }, born, from, rev, typed };
    if changed_value {
        // Make the message only when somebody listens. The ids and the JSON of each change took most of the time of a
        // large POST.
        if !s.outs.is_empty() {
            let msg: Out = (t.ids().0, Arc::new(t.state().to_string()));
            s.outs.retain(|o| o.send(msg.clone()).is_ok());
        }
        s.events.push_front(Event { at: now, path: path.into(), label: label.into(), value });
        s.events.truncate(EVENTS_MAX);
    }
    s.tallies.insert(path.into(), t);
    true
}

/// Gives `path` its own event type and /type (before its first set). Why: params.rs types the registry's parameters.
pub fn typed(path: &str, event_type: String, type_json: Value) {
    state().lock().unwrap().types.insert(path.into(), Arc::new((event_type, type_json)));
}

/// Sets the lamps from the face: {path: {label, group, value}}. Gives the number of tallies that changed.
///
/// Why: POST /api/is07 {lamps} calls it.
pub fn lamps(d: &Map<String, Value>) -> usize {
    d.iter()
        .filter(|(path, v)| {
            let label = v["label"].as_str().unwrap_or(path);
            let group = v["group"].as_str().unwrap_or("");
            set(path, label, group, v["value"].clone(), "xtm")
        })
        .count()
}

/// Adds a subscriber, and gives its channel of each change from now on. Why: each WebSocket and the MQTT client use it.
pub fn listen() -> std::sync::mpsc::Receiver<Out> {
    let (tx, rx) = std::sync::mpsc::channel();
    state().lock().unwrap().outs.push(tx);
    rx
}

/// The most tallies in one answer of GET /api/is07. Why: the whole list (15,000 tallies) was 2-5 MB, sent again at
/// each change and parsed on the page's main thread (XTM #42, agreed S3). Each tally is approx. 300 bytes, so a page
/// stays under 256 kB, the flow's limit.
pub const PAGE_MAX: usize = 500;

/// GET /api/is07: what the face draws (the tallies changed after `since`, the events, node, MQTT, WILD, TALLY IN).
///
/// The tallies come in pages of at most `limit` (max. PAGE_MAX), oldest change first. When more are left, `more` is
/// true and `rev` is the revision of the last tally in this page: ask again with ?since=rev for the next page. When
/// all came, `rev` is the store's revision. `head` is always the store's revision. Thus a client that asks
/// ?since=rev each time (the face, LOGIC) gets them all, page by page.
///
/// Why: the face polls it. Each call also marks the face as watched (lazy SIG and WILD).
pub fn status(since: u64, limit: usize) -> Value {
    let now = wbs_common::now_f64();
    let mut s = state().lock().unwrap();
    s.watched_at = now;
    let (tallies, rev, more) = page(&s.tallies, since, limit, s.rev);
    let events: Vec<Value> = s.events.iter().map(|e| json!({"at": e.at, "path": e.path, "label": e.label, "value": e.value})).collect();
    let (head, count, subs) = (s.rev, s.tallies.len(), wsock::CONNECTED.load(std::sync::atomic::Ordering::Relaxed));
    drop(s);
    json!({
        "node": node::status(), "mqtt": mqtt::status(), "rev": rev, "head": head, "more": more, "count": count,
        "subscribers": subs, "since": since, "tallies": tallies, "events": events, "wild": rx::wild(), "rx": rx::status(),
    })
}

/// Gives one page of the tallies changed after `since`: (their JSON, the cursor for the next ask, more are left).
///
/// Why: status() answers with it. The cursor is the last tally's revision when the page is cut, else the store's
/// `head`. A tally that changes while a client pages gets a new, higher revision, so it comes in a later page.
fn page(tallies: &BTreeMap<String, Tally>, since: u64, limit: usize, head: u64) -> (Vec<Value>, u64, bool) {
    let limit = limit.clamp(1, PAGE_MAX);
    let mut newer: Vec<&Tally> = tallies.values().filter(|t| t.rev > since).collect();
    newer.sort_unstable_by_key(|t| t.rev);
    let more = newer.len() > limit;
    newer.truncate(limit);
    let rev = if more { newer.last().map(|t| t.rev).unwrap_or(head) } else { head };
    let list = newer
        .iter()
        .map(|t| {
            let (src, _, snd, _) = t.ids();
            json!({"path": t.path, "label": t.label, "group": t.group, "value": t.value, "type": t.event_type(),
                   "from": t.from, "at": t.at, "rev": t.rev, "source_id": src, "sender_id": snd})
        })
        .collect();
    (list, rev, more)
}

/// Gives IS-07's devices (GET /api/plugins): its NMOS node (:9013, IS-04 + IS-05 + IS-07 WebSocket, each tally a
/// source of it), the TALLY IN receiver and the MQTT client.
///
/// Why: the devices list shows what this plugin runs. The tallies are the node's sources: the list counts them and
/// does not list them (thousands). The call is fast: counters and flags under their locks (no address lookup, no
/// browse).
pub fn devices() -> Vec<wbs_plugin::Device> {
    let (tallies, rev) = { let s = state().lock().unwrap(); (s.tallies.len(), s.rev) };
    let (on_air, registry) = node::on_air();
    let r = rx::status();
    devices_of(tallies, rev, on_air, registry, &r, mqtt::broker().map(|(h, p)| format!("{h}:{p}")), mqtt::connected())
}

/// Gives the three devices from their counters and flags. Why: devices() and the test use it.
fn devices_of(tallies: usize, rev: u64, on_air: bool, registry: Option<String>, r: &Value, broker: Option<String>, mqtt_on: bool) -> Vec<wbs_plugin::Device> {
    use wbs_plugin::Device;
    let subs = wsock::CONNECTED.load(std::sync::atomic::Ordering::Relaxed);
    vec![
        Device {
            id: "node".into(),
            label: "IS-07 NODE".into(),
            kind: "nmos-node".into(),
            on: on_air,
            writes: Vec::new(),
            reads: Vec::new(),
            endpoints: vec!["/api/is07#node".into()],
            extra: json!({"port": node::port(), "apis": ["IS-04 v1.3", "IS-05 v1.1", "IS-07 v1.0"], "ws": node::WS_PATH,
                          "sources": tallies, "rev": rev, "subscribers": subs, "registry": registry, "live": live()}),
        },
        Device {
            id: "tally-in".into(),
            label: "TALLY IN".into(),
            kind: "nmos-receiver".into(),
            on: r["active"].as_bool().unwrap_or(false),
            writes: Vec::new(),
            reads: r["source_id"].as_str().map(|s| vec![s.to_string()]).unwrap_or_default(),
            endpoints: vec!["/api/is07#rx".into()],
            extra: json!({"connection_uri": r["connection_uri"], "connected": r["connected"], "value": r["value"], "label": r["label"]}),
        },
        Device {
            id: "mqtt".into(),
            label: "IS-07 MQTT".into(),
            kind: "mqtt-client".into(),
            on: mqtt_on,
            writes: Vec::new(),
            reads: Vec::new(),
            endpoints: Vec::new(),
            extra: json!({"broker": broker}),
        },
    ]
}

/// Gives a copy of each tally. Why: the node lists its sources, flows and senders from them.
pub fn all() -> Vec<Tally> {
    state().lock().unwrap().tallies.values().cloned().collect()
}

/// Gives the tally of a source id. Why: the Events API and IS-05 find a tally by its source id.
pub fn find_source(id: &str) -> Option<Tally> {
    let s = state().lock().unwrap();
    s.by_source.get(id).and_then(|p| s.tallies.get(p)).cloned()
}

/// Gives the time when the IS-04 resources last changed. Why: the node gives its resources' version from it.
pub fn resources_at() -> f64 {
    state().lock().unwrap().resources_at
}

/// Tells if the node serves: not when the install profile announces nothing (listen, local) or in a dry run.
/// WBS_IS07_LIVE=1 serves in all cases.
///
/// Why: a quiet install must not show on the network. A live switch to quiet leaves the registry and stops the
/// advertisement (node.rs registrar).
pub fn live() -> bool {
    wbs_common::profile::announce_with(Some("WBS_IS07_LIVE"))
}

/// Starts the module's threads: params, the node (and its registrar), MQTT, SIG and WILD.
///
/// Why: plugin.rs calls it when the Tap starts the plugin. A quiet install starts only params and WILD.
pub fn start() {
    boot();
    // The parameter registry's tallies stay on also in a dry run (GET /api/is07 shows them).
    std::thread::Builder::new().name("is07-params".into()).spawn(params::run).ok();
    if !live() {
        // Listening stays on: the Tap still hears the wild tallies of other nodes (not in a dry run, as before).
        if wbs_common::profile::gates().receive && !wbs_common::dry_run() {
            std::thread::Builder::new().name("is07-wild".into()).spawn(rx::run_wild).ok();
        }
        wbs_log::info("IS-07", &format!("{}: no node (WBS_IS07_LIVE=1 serves it)", wbs_common::profile::quiet_reason().unwrap_or_else(|| "quiet".into())));
        return;
    }
    node::serve();
    std::thread::Builder::new().name("is07-mqtt".into()).spawn(mqtt::run).ok();
    std::thread::Builder::new().name("is07-sig".into()).spawn(sig::run).ok();
    // Local only (Tap #9), with announce forced on: the node serves, but it does not listen for the wild tallies.
    if wbs_common::profile::receive() {
        std::thread::Builder::new().name("is07-wild".into()).spawn(rx::run_wild).ok();
    }
}

/// Sends IS-07 "shutdown" for each tally to each subscriber, then waits 100 ms.
///
/// Why: when the Tap stops, the subscribers know it, so that nobody gives a false alarm.
pub fn shutdown() {
    let s = state().lock().unwrap();
    for t in s.tallies.values() {
        let (src, flow, ..) = t.ids();
        let m = json!({"identity": {"source_id": src, "flow_id": flow}, "timing": {"creation_timestamp": tai(wbs_common::now_f64())}, "message_type": "shutdown"});
        let out: Out = (src, Arc::new(m.to_string()));
        for o in &s.outs {
            let _ = o.send(out.clone());
        }
    }
    drop(s);
    std::thread::sleep(Duration::from_millis(100));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices_node_tally_in_and_mqtt() {
        let r = json!({"active": true, "source_id": "src-1", "connection_uri": "ws://x/ws", "connected": true});
        let d = devices_of(12, 40, true, None, &r, None, false);
        assert_eq!(d.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), ["node", "tally-in", "mqtt"]);
        assert!(d[0].on && d[1].on && !d[2].on);
        assert_eq!((d[0].extra["sources"].as_u64(), d[0].extra["port"].as_u64()), (Some(12), Some(node::port() as u64)));
        assert_eq!(d[1].reads, ["src-1"]);
        assert_eq!(d[0].endpoints, ["/api/is07#node"]);
    }

    #[test]
    fn a_change_is_one_event_and_a_repeat_none() {
        assert!(set("t/ON", "T ON", "T", json!(true), "xtm"));
        assert!(!set("t/ON", "T ON", "T", json!(true), "xtm"));
        assert!(set("t/ON", "T ON", "T", json!(false), "xtm"));
        let s = state().lock().unwrap();
        assert_eq!(s.events.iter().filter(|e| e.path == "t/ON").count(), 2);
    }

    #[test]
    fn objects_are_not_tallies() {
        assert!(!set("o", "O", "", json!({"a": 1}), "xtm"));
        assert!(!set("", "O", "", json!(true), "xtm"));
    }

    #[test]
    fn a_since_0_answer_is_one_page_under_256_kb() {
        // 15,000 tallies held (the count in the 2026-12-10 HAR), with long paths and labels like the page's.
        let mut m = BTreeMap::new();
        for i in 0..15_000u64 {
            let path = format!("fadersRoute/M470F fader {i}/ON SELECT LONG NAME");
            let t = Tally { path: path.clone(), label: format!("FADERS {i} ON SELECT"), group: "FADERS".into(), value: json!(i % 2 == 0),
                            at: 1.0, born: 1.0, from: "tap", rev: i + 1, typed: None };
            m.insert(path, t);
        }
        let (list, rev, more) = page(&m, 0, usize::MAX, 15_000);
        let bytes = serde_json::to_string(&list).unwrap().len();
        assert!(bytes < 256 * 1024, "{bytes} bytes");
        assert_eq!((list.len(), rev, more), (PAGE_MAX, 500, true));
        // The client follows the cursor until all came: each tally one time.
        let (mut since, mut seen) = (0, 0);
        loop {
            let (l, r, more) = page(&m, since, PAGE_MAX, 15_000);
            seen += l.len();
            since = r;
            if !more { break; }
        }
        assert_eq!((seen, since), (15_000, 15_000));
    }
}
