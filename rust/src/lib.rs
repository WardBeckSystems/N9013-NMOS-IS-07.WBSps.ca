// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! NMOS (Networked Media Open Specifications) IS-07: each lamp and key of the console as an AMWA (Advanced Media
//! Workflow Association) IS-07 tally event.
//!
//! Why: the user asked for it (user, 2026-12-09): every channel-on light and every selection switch becomes an IS-07
//! tally event; the microphone is on, yes; there is signal, yes.
//!
//! A TALLY is one boolean (or number, or string) state with a path ("faders/3/level"). The tallies are the Tap's own:
//! its parameter registry (parameters.rs) and what only it knows for sure (the signal tallies: the signal on each MXL (Media eXchange
//! Layer) flow). An outside client (LOGIC, a script) can still set one with POST /api/is07 {lamps}; the XTM (Ward-Beck
//! XTM console) page no longer does (XTM #42). Each published tally is one IS-07 event source, with its flow and its sender,
//! on this module's own NMOS node (published.rs: all of them, or only the groups and paths switched on):
//!
//! - :9013 (WBS_IS07_PORT, on each interface):
//!   - /x-nmos/node/v1.3/: the IS-04 node: node, device, sources and flows (urn:x-nmos:format:data, application/json,
//!     event_type), senders (urn:x-nmos:transport:websocket, and :mqtt when there is a broker), receivers.
//!   - /x-nmos/connection/v1.1/: IS-05: staged and active (PATCH) of the senders and of the TALLY IN receiver,
//!     constraints.
//!   - /x-nmos/events/v1.0/: the IS-07 Events API (Application Programming Interface): sources/{id}/type and sources/{id}/state.
//!   - /x-nmos/events/v1.0/ws: the IS-07 WebSocket: subscription, state, health, reboot and shutdown.
//! - MQTT (Message Queuing Telemetry Transport) (a broker on _nmos-mqtt._tcp, or WBS_IS07_MQTT=host:port): the retained state on
//!   x-nmos/events/1.0/{source}/{type}, and connection_status with a Last Will.
//!
//! The node registers with an NMOS registry when it hears one (_nmos-register._tcp). Else it advertises peer to peer
//! (_nmos-node._tcp). In the other direction, TALLY IN (an IS-04 receiver, set by IS-05 PATCH or by a pick on the face)
//! subscribes to the IS-07 source of another node over WebSocket. WILD lists each IS-07 sender heard on the network,
//! with its state.
//!
//! The node also publishes the Tap's parameter registry (`wbs_plugin::params`, `/api/params`), with no page open. Each
//! parameter is a tally (from "tap") at its clean path ("faders/3/level"), with its type: a number as a number with
//! its range and unit, an enum as string/enum with its values, a word as a string (parameters.rs).
//!
//! - GET  /api/is07[?since=rev][&limit=count]: `{node, rev, head, more, count, published, publish, tallies, events, wild, rx, tests}`
//!   (`tests`: the paths of the on/off tallies under a held TEST now, XTM issue 449)
//!   (?since: only the tallies changed after rev; at most 500 in one answer: while `more`, ask again with ?since=rev).
//! - POST /api/is07: `{lamps: {path: {label, group, value}}} | {rx: {connection_uri, source_id} | null}`, and
//!   `{publish: [group or path], unpublish: [group or path]}`, and `{test: {path, on, holder?}}`: a held TEST of
//!   one on/off tally. The WebSocket, MQTT and the Events API say `true` while it is held; this GET, LOGIC and SNMP
//!   keep the real value. The page repeats the hold each second; without a repeat it ends after 3 seconds (10 seconds
//!   with no `holder`).
//!
//! Files:
//! - lib.rs (this file): the API replies, the devices list and the start. The store of tallies and one tally's IS-07
//!   messages, ids and times are the library wbs-tally (utils/tally), re-exported here.
//! - node.rs: the NMOS node's resources and its routes (IS-04, IS-05, IS-07 Events API).
//! - published.rs: the tallies that the node lists (`WBS_IS07_PUBLISH`).
//! - http.rs: the node's HTTP/1.1 listener (and the WebSocket upgrade).
//! - registrar.rs: the registration with a registry, or the advertisement peer to peer.
//! - connection.rs: the IS-05 Connection API of the node.
//! - websocket.rs: the WebSocket frames.
//! - mqtt.rs: the MQTT client.
//! - receiver.rs: TALLY IN, the node's IS-07 receiver.
//! - wild.rs: WILD, the IS-07 senders of other nodes.
//! - signal.rs: the signal tallies.
//! - parameters.rs: the parameter registry as tallies.
//! - plugin.rs: the plugin that connects the crate to the Tap host.

mod connection;
mod follower;
mod http;
mod mqtt;
mod node;
mod parameters;
mod plugin;
mod published;
mod receipt_route;
mod registrar;
mod receiver;
mod signal;
mod wild;
mod websocket;

pub use plugin::plug;
/// The store of tallies and one tally's IS-07 format. Why: node.rs, websocket.rs, mqtt.rs and receiver.rs use them as crate::set,
/// crate::Tally …, and the store is one library that SNMP (Simple Network Management Protocol) reads too (wbs-tally, Ward-Beck-Audio-Tap #19).
pub use wbs_tally::*;

use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

/// GET /api/is07: what the face draws (the tallies changed after `since`, the events, node, MQTT, WILD, TALLY IN).
///
/// The tallies come in pages of at most `limit` (at most PAGE_MAXIMUM), oldest change first. When more are left, `more` is
/// true and `rev` is the revision of the last tally in this page: ask again with ?since=rev for the next page. When
/// all came, `rev` is the store's revision. `head` is always the store's revision. Thus a client that asks
/// ?since=rev each time (the face, LOGIC) gets them all, page by page.
///
/// Why: the face polls it. Each call also marks the face as watched (lazy signal and WILD).
pub fn status(since: u64, limit: usize) -> Value {
    let published = published::current();
    let now = wbs_common::now_seconds();
    let mut store = state().lock().unwrap();
    store.watched_at = now;
    let (mut tallies, rev, more) = page(&store.tallies, since, limit, store.rev);
    for tally in &mut tallies {
        let listed = tally["path"].as_str().and_then(|path| store.tallies.get(path)).is_some_and(|stored| published.includes(stored));
        tally["published"] = json!(listed);
    }
    let published_count = store.tallies.values().filter(|tally| published.includes(tally)).count();
    let events: Vec<Value> = store.events.iter().map(|event| json!({"at": event.at, "path": event.path, "label": event.label, "value": event.value})).collect();
    let (head, count, subs) = (store.rev, store.tallies.len(), websocket::CONNECTED.load(std::sync::atomic::Ordering::Relaxed));
    let tests = store.tests.held();
    drop(store);
    json!({
        "node": node::status(), "mqtt": mqtt::status(), "rev": rev, "head": head, "more": more, "count": count,
        "published": published_count, "publish": published.to_json(), "subscribers": subs, "since": since, "tallies": tallies, "events": events, "wild": receiver::wild(), "rx": receiver::status(), "tests": tests,
    })
}

/// Gives IS-07's devices (GET /api/plugins): its NMOS node (:9013, IS-04 + IS-05 + IS-07 WebSocket, each published
/// tally a source of it), the TALLY IN receiver and the MQTT client.
///
/// Why: the devices list shows what this plugin runs. The tallies are the node's sources: the list counts them and
/// does not list them (thousands). The call is fast: counters and flags under their locks (no address lookup, no
/// browse).
pub fn devices() -> Vec<wbs_plugin::Device> {
    let published = published::current();
    let (tallies, rev) = { let store = state().lock().unwrap(); (store.tallies.values().filter(|tally| published.includes(tally)).count(), store.rev) };
    let (on_air, registry) = node::on_air();
    let tally_in = receiver::status();
    devices_of(tallies, rev, on_air, registry, &tally_in, mqtt::broker().map(|(host, port)| format!("{host}:{port}")), mqtt::connected())
}

/// Gives the three devices from their counters and flags. Why: devices() and the test use it.
fn devices_of(tallies: usize, rev: u64, on_air: bool, registry: Option<String>, tally_in: &Value, broker: Option<String>, mqtt_on: bool) -> Vec<wbs_plugin::Device> {
    use wbs_plugin::Device;
    let subs = websocket::CONNECTED.load(std::sync::atomic::Ordering::Relaxed);
    vec![
        Device {
            id: "node".into(),
            label: "IS-07 NODE".into(),
            kind: "nmos-node".into(),
            on: on_air,
            writes: Vec::new(),
            reads: Vec::new(),
            endpoints: vec!["/api/is07#node".into()],
            extra: json!({"port": node::port(), "apis": ["IS-04 v1.3", "IS-05 v1.1", "IS-07 v1.0"], "ws": node::WEBSOCKET_PATH,
                          "sources": tallies, "rev": rev, "subscribers": subs, "registry": registry, "live": live()}),
        },
        Device {
            id: "tally-in".into(),
            label: "TALLY IN".into(),
            kind: "nmos-receiver".into(),
            on: tally_in["active"].as_bool().unwrap_or(false),
            writes: Vec::new(),
            reads: tally_in["source_id"].as_str().map(|source_id| vec![source_id.to_string()]).unwrap_or_default(),
            endpoints: vec!["/api/is07#rx".into()],
            extra: json!({"connection_uri": tally_in["connection_uri"], "connected": tally_in["connected"], "value": tally_in["value"], "label": tally_in["label"]}),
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

/// Starts the module's threads: parameters, the node (and its registrar), MQTT, signal and WILD.
///
/// Why: plugin.rs calls it when the Tap starts the plugin. A quiet install starts only parameters and WILD.
pub fn start() {
    boot();
    // The held tests end by themselves, also with no node and no page (XTM issue 449).
    std::thread::Builder::new().name("is07-tests".into()).spawn(|| loop {
        settle_tests();
        std::thread::sleep(std::time::Duration::from_millis(100));
    }).ok();
    // The parameter registry's tallies stay on also in a dry run (GET /api/is07 shows them).
    std::thread::Builder::new().name("is07-params".into()).spawn(parameters::run).ok();
    // The receipts of the tallies settle with or without a node: the lamps and the screens answer through the API.
    std::thread::Builder::new().name("is07-receipts".into()).spawn(receipt_route::run).ok();
    if !live() {
        // Listening stays on: the Tap still hears the wild tallies of other nodes (not in a dry run, as before).
        if wbs_common::profile::gates().receive && !wbs_common::dry_run() {
            std::thread::Builder::new().name("is07-wild".into()).spawn(receiver::run_wild).ok();
        }
        wbs_log::information("IS-07", &format!("{}: no node (WBS_IS07_LIVE=1 serves it)", wbs_common::profile::quiet_reason().unwrap_or_else(|| "quiet".into())));
        return;
    }
    node::serve();
    std::thread::Builder::new().name("is07-mqtt".into()).spawn(mqtt::run).ok();
    std::thread::Builder::new().name("is07-sig".into()).spawn(signal::run).ok();
    // Local only (Tap #9), with announce forced on: the node serves, but it does not listen for the wild tallies.
    if wbs_common::profile::receive() {
        std::thread::Builder::new().name("is07-wild".into()).spawn(receiver::run_wild).ok();
    }
}

/// Sends IS-07 "shutdown" for each tally to each subscriber, then waits 100 milliseconds.
///
/// Why: when the Tap stops, the subscribers know it, so that nobody gives a false alarm.
pub fn shutdown() {
    let store = state().lock().unwrap();
    for tally in store.tallies.values() {
        let (source_id, flow, ..) = tally.ids();
        let message = json!({"identity": {"source_id": source_id, "flow_id": flow}, "timing": {"creation_timestamp": tai(wbs_common::now_seconds())}, "message_type": "shutdown"});
        let out: Out = (source_id, Arc::new(message.to_string()));
        for subscriber in &store.output_senders {
            let _ = subscriber.send(out.clone());
        }
    }
    drop(store);
    std::thread::sleep(Duration::from_millis(100));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices_node_tally_in_and_mqtt() {
        let tally_in = json!({"active": true, "source_id": "src-1", "connection_uri": "ws://x/ws", "connected": true});
        let devices = devices_of(12, 40, true, None, &tally_in, None, false);
        assert_eq!(devices.iter().map(|device| device.id.as_str()).collect::<Vec<_>>(), ["node", "tally-in", "mqtt"]);
        assert!(devices[0].on && devices[1].on && !devices[2].on);
        assert_eq!((devices[0].extra["sources"].as_u64(), devices[0].extra["port"].as_u64()), (Some(12), Some(node::port() as u64)));
        assert_eq!(devices[1].reads, ["src-1"]);
        assert_eq!(devices[0].endpoints, ["/api/is07#node"]);

    }
}
