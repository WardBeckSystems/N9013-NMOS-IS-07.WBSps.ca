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
//! - lib.rs (this file): the API replies, the devices list and the start. The store of tallies and one tally's IS-07
//!   messages, ids and times are the library wbs-tally (utils/tally), re-exported here.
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
mod wild;
mod wsock;

pub use plugin::plug;
/// The store of tallies and one tally's IS-07 format. Why: node.rs, wsock.rs, mqtt.rs and rx.rs use them as crate::set,
/// crate::Tally …, and the store is one library that SNMP reads too (wbs-tally, Ward-Beck-Audio-Tap #19).
pub use wbs_tally::*;

use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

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
}
