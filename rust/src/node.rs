// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The IS-07 module's own NMOS node on :9013 (WBS_IS07_PORT), on each interface: its resources and its routes.
//!
//! The node has the IS-04 Node API v1.3, the IS-05 Connection API v1.1, and the IS-07 Events API v1.0 with its
//! WebSocket. Each tally is one source + one flow (urn:x-nmos:format:data, application/json, its event_type) + one
//! WebSocket sender (and one MQTT sender while a broker is connected). TALLY IN is the node's one IS-07 receiver.
//!
//! Why it is a separate file: this file makes the node's resources and answers its requests. Other files:
//! - http.rs: the HTTP/1.1 listener (serve()), which calls get(), patch() and post().
//! - registrar.rs: the registration with a registry, or the advertisement peer to peer.
//!
//! This file re-exports serve(), mdns(), on_air() and status(), so that the other files use them as node::….

use serde_json::{json, Value};
use std::collections::HashSet;
use std::net::Ipv4Addr;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use crate::{version, Tally};

pub use crate::http::serve;
pub use crate::registrar::{mdns, on_air, status};

/// The Bonjour type of an NMOS node. Why: the registrar advertises the node peer to peer with it.
pub const NODE_TYPE: &str = "_nmos-node._tcp.local.";
/// The path of the IS-07 WebSocket. Why: the senders' connection_uri and the devices list give it.
pub const WS_PATH: &str = "/x-nmos/events/v1.0/ws";

/// Gives the node's port: WBS_IS07_PORT, else 9013. Why: the listener, the resources and the devices list use it.
pub fn port() -> u16 {
    std::env::var("WBS_IS07_PORT").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(9013)
}

/// Gives this host's IPv4 address. Why: the resources give it as the node's address.
pub fn host() -> Ipv4Addr {
    wbs_net::host_v4()
}

/// Gives the node's base URL. Why: the hrefs of the node and its controls start with it.
pub fn base() -> String {
    format!("http://{}:{}", host(), port())
}

/// Gives the WebSocket URI of the senders. Why: conn.rs resolves "auto" to it.
pub fn ws_uri() -> String {
    format!("ws://{}:{}{WS_PATH}", host(), port())
}

/// Gives the node's stable id. Why: the registrar, MQTT and WILD (to skip its own senders) use it.
pub fn node_id() -> String {
    crate::uuid(&format!("wbs-is07-node:{}", crate::host_name()))
}

/// Gives the device's stable id. Why: each source, flow, sender and receiver names its device.
fn device_id() -> String {
    crate::uuid(&format!("wbs-is07-device:{}", crate::host_name()))
}

/// Gives the stable id of TALLY IN. Why: IS-05 and the face's pick find the receiver by it.
pub fn receiver_id() -> String {
    crate::uuid(&format!("wbs-is07-receiver:{}", crate::host_name()))
}

/// Gives the time when the node first answered. Why: it is the version of the node.
fn started() -> f64 {
    static T: OnceLock<f64> = OnceLock::new();
    *T.get_or_init(wbs_common::now_f64)
}

/// Gives the senders that IS-05 switched off (master_enable false). They send no WebSocket or MQTT state.
///
/// Why: conn.rs writes the set on activation; sender_on() reads it.
pub fn disabled() -> &'static Mutex<HashSet<String>> {
    static D: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    D.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Tells if a sender is on. Why: the sender's subscription.active shows it.
fn enabled(sender: &str) -> bool {
    !disabled().lock().unwrap().contains(sender)
}

/// Tells if this source's state goes out on WebSocket (mqtt false) or on MQTT (its sender is on).
///
/// Why: wsock.rs and mqtt.rs send a state only when its sender is on.
pub fn sender_on(source_id: &str, mqtt: bool) -> bool {
    let Some(t) = crate::find_source(source_id) else { return true };
    let (_, _, ws, mq) = t.ids();
    enabled(if mqtt { &mq } else { &ws })
}

/// Gives the name and the MAC of the interface that has the host's address (Linux `ip`), read one time.
///
/// Why: the node's interfaces and the senders' interface_bindings name it.
fn iface() -> Option<(String, Option<String>)> {
    static I: OnceLock<Option<(String, Option<String>)>> = OnceLock::new();
    I.get_or_init(|| {
        let out = wbs_common::run_cmd(&["ip", "-o", "-4", "addr", "show"], Duration::from_secs(3))?;
        let want = host().to_string();
        let name = out.lines().find_map(|l| {
            let w: Vec<&str> = l.split_whitespace().collect();
            let i = w.iter().position(|x| *x == "inet")?;
            (w.get(i + 1)?.split('/').next()? == want).then(|| w.get(1).map(|n| n.trim_end_matches(':').to_string()))?
        })?;
        let mac = std::fs::read_to_string(format!("/sys/class/net/{name}/address")).ok().map(|m| m.trim().replace(':', "-").to_lowercase());
        Some((name, mac))
    })
    .clone()
}

/// Gives the interface bindings (the interface's name, else "eth0"). Why: IS-04 requires them.
fn bindings() -> Vec<String> {
    iface().map(|(n, _)| vec![n]).unwrap_or_else(|| vec!["eth0".into()])
}

/// Gives the IS-04 node resource. Why: /self and the registrar give it.
pub(crate) fn node() -> Value {
    json!({
        "id": node_id(), "version": version(started()), "label": format!("Ward-Beck Tap IS-07 {}", crate::host_name()),
        "description": "Ward-Beck console tallies: every lamp and key as an IS-07 event", "tags": {},
        "href": format!("{}/", base()), "hostname": crate::host_name(),
        "api": {"versions": ["v1.3"], "endpoints": [{"host": host().to_string(), "port": port(), "protocol": "http", "authorization": false}]},
        "caps": {}, "services": [], "clocks": [{"name": "clk0", "ref_type": "internal"}],
        "interfaces": [{"chassis_id": null, "port_id": iface().and_then(|(_, m)| m).unwrap_or_else(|| "00-00-00-00-00-00".into()), "name": bindings()[0]}],
    })
}

/// Gives the sender ids of a tally (WebSocket, and MQTT when connected). Why: the device and IS-05 list them.
fn senders_of(t: &Tally, mqtt: bool) -> Vec<String> {
    let (_, _, ws, mq) = t.ids();
    if mqtt { vec![ws, mq] } else { vec![ws] }
}

/// Gives the IS-04 device resource with each sender and its controls. Why: /devices and the registrar give it.
pub(crate) fn device(all: &[Tally], mqtt: bool) -> Value {
    json!({
        "id": device_id(), "version": version(crate::resources_at().max(started()).max(crate::mqtt::since())), "label": "Tallies",
        "description": "Every lamp and key of the Ward-Beck console (IS-07)", "tags": {}, "type": "urn:x-nmos:device:generic",
        "node_id": node_id(), "senders": all.iter().flat_map(|t| senders_of(t, mqtt)).collect::<Vec<_>>(), "receivers": [receiver_id()],
        "controls": [
            {"type": "urn:x-nmos:control:sr-ctrl/v1.1", "href": format!("{}/x-nmos/connection/v1.1/", base()), "authorization": false},
            {"type": "urn:x-nmos:control:events/v1.0", "href": format!("{}/x-nmos/events/v1.0/", base()), "authorization": false},
        ],
    })
}

/// Gives a resource's description: the group and where the tally comes from. Why: a controller shows it.
fn desc(t: &Tally) -> String {
    format!("{} · {}", if t.group.is_empty() { "TAP" } else { &t.group }, if t.from == "tap" { "the TAP" } else { "the XTM" })
}

/// Gives the IS-04 source resource of a tally. Why: /sources and the registrar give it.
pub(crate) fn source(t: &Tally) -> Value {
    json!({
        "id": t.ids().0, "version": version(t.born), "label": t.label, "description": desc(t), "tags": {"urn:x-wbs:path": [t.path]},
        "caps": {}, "device_id": device_id(), "parents": [], "clock_name": null,
        "format": "urn:x-nmos:format:data", "event_type": t.event_type(),
    })
}

/// Gives the IS-04 flow resource of a tally. Why: /flows and the registrar give it.
pub(crate) fn flow(t: &Tally) -> Value {
    let (src, fl, ..) = t.ids();
    json!({
        "id": fl, "version": version(t.born), "label": t.label, "description": desc(t), "tags": {},
        "source_id": src, "device_id": device_id(), "parents": [],
        "format": "urn:x-nmos:format:data", "media_type": "application/json", "event_type": t.event_type(),
    })
}

/// Gives the IS-04 sender resource of a tally (WebSocket or MQTT). Why: /senders and the registrar give it.
pub(crate) fn sender(t: &Tally, mqtt: bool) -> Value {
    let (_, fl, ws, mq) = t.ids();
    let id = if mqtt { mq } else { ws };
    json!({
        "id": id, "version": version(t.born.max(if mqtt { crate::mqtt::since() } else { 0.0 })), "label": t.label, "description": desc(t),
        "tags": {}, "flow_id": fl, "device_id": device_id(), "manifest_href": null,
        "transport": if mqtt { "urn:x-nmos:transport:mqtt" } else { "urn:x-nmos:transport:websocket" },
        "interface_bindings": bindings(),
        "subscription": {"receiver_id": crate::conn::peek_active(&id).map(|a| a["receiver_id"].clone()).unwrap_or(Value::Null), "active": enabled(&id)},
    })
}

/// Gives the IS-04 receiver resource of TALLY IN. Why: /receivers and the registrar give it.
pub(crate) fn receiver() -> Value {
    let rx = crate::rx::status();
    json!({
        "id": receiver_id(), "version": version(crate::rx::since().max(started())), "label": "TALLY IN",
        "description": "Another IS-07 source, shown on the face", "tags": {}, "device_id": device_id(),
        "format": "urn:x-nmos:format:data", "transport": "urn:x-nmos:transport:websocket",
        "interface_bindings": bindings(),
        "caps": {"media_types": ["application/json"], "event_types": ["boolean", "number", "string"]},
        "subscription": {"sender_id": rx["sender_id"].clone(), "active": rx["active"].as_bool().unwrap_or(false)},
    })
}

/// Gives the Events REST API's URL of a source (ext_is_07_rest_api_url). Why: conn.rs resolves "auto" to it.
pub fn rest_url(src: &str) -> String {
    format!("{}/x-nmos/events/v1.0/sources/{src}/", base())
}

/// Gives the IS-05 endpoint of a sender or receiver id: (kind, its source).
///
/// Why: the IS-05 routes and the bulk POST find the endpoint by id.
pub fn endpoint_of(id: &str) -> Option<(crate::conn::Kind, String)> {
    use crate::conn::Kind;
    if id == receiver_id() {
        return Some((Kind::Rx, String::new()));
    }
    let mq = crate::mqtt::connected();
    crate::all().iter().find_map(|t| {
        let (s, _, w, m) = t.ids();
        if w == id { Some((Kind::Ws, s)) } else if mq && m == id { Some((Kind::Mqtt, s)) } else { None }
    })
}

/// An HTTP answer: (status, content type, body). Why: get(), patch() and post() give it to http.rs.
pub type Answer = (u16, &'static str, String);

/// Gives a 200 JSON answer. Why: most routes answer with it.
fn ok(v: Value) -> Option<Answer> {
    Some((200, "application/json", v.to_string()))
}

/// Gives a 200 list of sub-paths, each with "/". Why: the NMOS APIs list their sub-paths.
fn list(v: &[&str]) -> Option<Answer> {
    ok(json!(v.iter().map(|s| format!("{s}/")).collect::<Vec<_>>()))
}

/// Answers a GET of the node's APIs (None: 404). Why: http.rs calls it for GET and HEAD.
pub fn get(path: &str) -> Option<Answer> {
    let p = path.split('?').next().unwrap_or("").trim_end_matches('/');
    let all = crate::all();
    let mq = crate::mqtt::connected();
    let by = |kind: &str, id: &str| -> Option<(Tally, bool)> {
        all.iter().find_map(|t| {
            let (s, f, w, m) = t.ids();
            match kind {
                "sources" if s == id => Some((t.clone(), false)),
                "flows" if f == id => Some((t.clone(), false)),
                "senders" if w == id => Some((t.clone(), false)),
                "senders" if mq && m == id => Some((t.clone(), true)),
                _ => None,
            }
        })
    };
    match p {
        "" => list(&["x-nmos"]),
        "/x-nmos" => list(&["node", "connection", "events"]),
        "/x-nmos/node" => list(&["v1.3"]),
        "/x-nmos/node/v1.3" => list(&["self", "sources", "flows", "devices", "senders", "receivers"]),
        "/x-nmos/node/v1.3/self" => ok(node()),
        "/x-nmos/node/v1.3/devices" => ok(json!([device(&all, mq)])),
        "/x-nmos/node/v1.3/sources" => ok(json!(all.iter().map(source).collect::<Vec<_>>())),
        "/x-nmos/node/v1.3/flows" => ok(json!(all.iter().map(flow).collect::<Vec<_>>())),
        "/x-nmos/node/v1.3/senders" => ok(json!(all.iter().flat_map(|t| {
            let mut v = vec![sender(t, false)];
            if mq { v.push(sender(t, true)); }
            v
        }).collect::<Vec<_>>())),
        "/x-nmos/node/v1.3/receivers" => ok(json!([receiver()])),
        "/x-nmos/connection" => list(&["v1.1"]),
        "/x-nmos/connection/v1.1" => list(&["single", "bulk"]),
        "/x-nmos/connection/v1.1/bulk" => list(&["senders", "receivers"]),
        "/x-nmos/connection/v1.1/bulk/senders" | "/x-nmos/connection/v1.1/bulk/receivers" => answer(405, json!({"code": 405, "error": "POST only", "debug": null})),
        "/x-nmos/connection/v1.1/single" => list(&["senders", "receivers"]),
        "/x-nmos/connection/v1.1/single/senders" => ok(json!(all.iter().flat_map(|t| senders_of(t, mq)).map(|s| format!("{s}/")).collect::<Vec<_>>())),
        "/x-nmos/connection/v1.1/single/receivers" => ok(json!([format!("{}/", receiver_id())])),
        "/x-nmos/events" => list(&["v1.0"]),
        "/x-nmos/events/v1.0" => list(&["sources"]),
        "/x-nmos/events/v1.0/sources" => ok(json!(all.iter().map(|t| format!("{}/", t.ids().0)).collect::<Vec<_>>())),
        _ => {
            if let Some(rest) = p.strip_prefix("/x-nmos/node/v1.3/") {
                let (kind, id) = rest.split_once('/')?;
                return match kind {
                    "devices" if id == device_id() => ok(device(&all, mq)),
                    "receivers" if id == receiver_id() => ok(receiver()),
                    "sources" => by(kind, id).map(|(t, _)| source(&t)).and_then(ok),
                    "flows" => by(kind, id).map(|(t, _)| flow(&t)).and_then(ok),
                    "senders" => by(kind, id).map(|(t, m)| sender(&t, m)).and_then(ok),
                    _ => None,
                };
            }
            if let Some(rest) = p.strip_prefix("/x-nmos/events/v1.0/sources/") {
                let (id, what) = rest.split_once('/').unwrap_or((rest, ""));
                let t = by("sources", id)?.0;
                return match what {
                    "" => list(&["state", "type"]),
                    "type" => ok(t.type_json()),
                    "state" => ok(t.rest_state()),
                    _ => None,
                };
            }
            let (kind_path, rest) = if let Some(r) = p.strip_prefix("/x-nmos/connection/v1.1/single/receivers/") {
                ("receivers", r)
            } else {
                ("senders", p.strip_prefix("/x-nmos/connection/v1.1/single/senders/")?)
            };
            let (id, what) = rest.split_once('/').unwrap_or((rest, ""));
            let (kind, src) = endpoint_of(id)?;
            if (kind_path == "receivers") != (kind == crate::conn::Kind::Rx) {
                return None;
            }
            let tt = match kind { crate::conn::Kind::Mqtt => "urn:x-nmos:transport:mqtt", _ => "urn:x-nmos:transport:websocket" };
            match what {
                "" if kind == crate::conn::Kind::Rx => list(&["constraints", "staged", "active", "transporttype"]),
                "" => list(&["constraints", "staged", "active", "transportfile", "transporttype"]),
                "transporttype" => ok(json!(tt)),
                // IS-07 senders have no transport file.
                "transportfile" if kind != crate::conn::Kind::Rx => Some((404, "application/json", json!({"code": 404, "error": "IS-07 senders have no transport file", "debug": null}).to_string())),
                "constraints" => ok(crate::conn::constraints(kind)),
                "staged" => ok(crate::conn::staged(id, kind, &src)),
                "active" => ok(crate::conn::active(id, kind, &src)),
                _ => None,
            }
        }
    }
}

/// Gives a JSON answer with a status. Why: patch(), post() and the 405 of bulk use it.
fn answer(code: u16, v: Value) -> Option<Answer> {
    Some((code, "application/json", v.to_string()))
}

/// Answers PATCH …/staged (IS-05, conn.rs). Why: http.rs calls it; a controller connects through it.
pub fn patch(path: &str, body: &str) -> Option<Answer> {
    let p = path.split('?').next().unwrap_or("").trim_end_matches('/');
    let rest = p.strip_prefix("/x-nmos/connection/v1.1/single/receivers/").or_else(|| p.strip_prefix("/x-nmos/connection/v1.1/single/senders/"))?;
    let id = rest.strip_suffix("/staged")?;
    let (kind, src) = endpoint_of(id)?;
    if p.contains("/receivers/") != (kind == crate::conn::Kind::Rx) {
        return None;
    }
    let d: Value = match serde_json::from_str(body) {
        Ok(v) => v,
        Err(_) => return answer(400, json!({"code": 400, "error": "not JSON", "debug": null})),
    };
    let (code, v) = crate::conn::patch(id, kind, &src, &d);
    answer(code, v)
}

/// Answers POST bulk/senders or bulk/receivers (IS-05). Why: http.rs calls it.
pub fn post(path: &str, body: &str) -> Option<Answer> {
    let p = path.split('?').next().unwrap_or("").trim_end_matches('/');
    let rx = match p {
        "/x-nmos/connection/v1.1/bulk/senders" => false,
        "/x-nmos/connection/v1.1/bulk/receivers" => true,
        _ => return None,
    };
    let d: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let look = |id: &str| endpoint_of(id).filter(|(k, _)| (*k == crate::conn::Kind::Rx) == rx);
    match crate::conn::bulk(&d, &look) {
        Ok(v) => answer(200, v),
        Err(e) => answer(400, json!({"code": 400, "error": e, "debug": null})),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids_of;

    #[test]
    fn a_tally_is_a_data_source_flow_and_websocket_sender() {
        crate::set("test/node/ON", "NODE ON", "TEST", json!(true), "xtm");
        let (src, fl, snd, _) = ids_of("test/node/ON");
        let (_, _, s) = get(&format!("/x-nmos/node/v1.3/sources/{src}")).unwrap();
        let s: Value = serde_json::from_str(&s).unwrap();
        assert_eq!(s["format"], "urn:x-nmos:format:data");
        assert_eq!(s["event_type"], "boolean");
        let (_, _, f) = get(&format!("/x-nmos/node/v1.3/flows/{fl}/")).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&f).unwrap()["media_type"], "application/json");
        let (_, _, x) = get(&format!("/x-nmos/node/v1.3/senders/{snd}")).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&x).unwrap()["transport"], "urn:x-nmos:transport:websocket");
        let (_, _, a) = get(&format!("/x-nmos/connection/v1.1/single/senders/{snd}/active")).unwrap();
        let a: Value = serde_json::from_str(&a).unwrap();
        assert!(a["transport_params"][0]["connection_uri"].as_str().unwrap().ends_with(WS_PATH));
        assert_eq!(a["transport_params"][0]["ext_is_07_source_id"], src.as_str());
        let (_, _, st) = get(&format!("/x-nmos/events/v1.0/sources/{src}/state")).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&st).unwrap()["payload"]["value"], true);
        let (_, _, ty) = get(&format!("/x-nmos/events/v1.0/sources/{src}/type")).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&ty).unwrap()["type"], "boolean");
        assert_eq!(get(&format!("/x-nmos/connection/v1.1/single/senders/{snd}/transportfile")).unwrap().0, 404);
    }


    #[test]
    fn master_enable_off_and_on() {
        crate::set("test/node/EN", "EN", "TEST", json!(false), "xtm");
        let (_, _, snd, _) = ids_of("test/node/EN");
        patch(&format!("/x-nmos/connection/v1.1/single/senders/{snd}/staged"), r#"{"master_enable": false, "activation": {"mode": "activate_immediate"}}"#).unwrap();
        let src = ids_of("test/node/EN").0;
        assert!(!sender_on(&src, false));
        patch(&format!("/x-nmos/connection/v1.1/single/senders/{snd}/staged"), r#"{"master_enable": true, "activation": {"mode": "activate_immediate"}}"#).unwrap();
        assert!(sender_on(&src, false));
    }
}
