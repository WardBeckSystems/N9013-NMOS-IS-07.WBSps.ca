// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The IS-07 module's own NMOS (Networked Media Open Specifications) node on :9013 (WBS_IS07_PORT), on each interface:
//! its resources and its routes.
//!
//! The node has the IS-04 Node API (Application Programming Interface) v1.3, the IS-05 Connection API v1.1, and the
//! IS-07 Events API v1.0 with its WebSocket. Each tally is one source + one flow (urn:x-nmos:format:data,
//! application/json, its event_type) + one WebSocket sender (and one MQTT (Message Queuing Telemetry Transport) sender
//! while a broker is connected). TALLY IN is the node's one IS-07 receiver.
//!
//! Only the published tallies (published.rs) are listed and have senders. The WebSocket and the Events API (Application
//! Programming Interface) answer for any tally's source id, so that a receiver connected before keeps working.
//!
//! Why it is a separate file: this file makes the node's resources and answers its requests. Other files:
//! - http.rs: the HTTP (Hypertext Transfer Protocol) 1.1 listener (serve()), which calls get(), patch() and post().
//! - registrar.rs: the registration with a registry, or the advertisement peer to peer.
//!
//! This file re-exports serve(), mdns(), on_air() and status(), so that the other files use them as node::….

use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::net::Ipv4Addr;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use crate::published::Published;
use crate::{version, Tally};

pub use crate::http::serve;
pub use crate::registrar::{mdns, on_air, status};

/// The Bonjour type of an NMOS node. Why: the registrar advertises the node peer to peer with it.
pub const NODE_TYPE: &str = "_nmos-node._tcp.local.";
/// The path of the IS-07 WebSocket. Why: the senders' connection_uri and the devices list give it.
pub const WEBSOCKET_PATH: &str = "/x-nmos/events/v1.0/ws";

/// Gives the node's port: WBS_IS07_PORT, else 9013. Why: the listener, the resources and the devices list use it.
pub fn port() -> u16 {
    std::env::var("WBS_IS07_PORT").ok().and_then(|setting| setting.trim().parse().ok()).unwrap_or(9013)
}

/// Gives this host's IPv4 address. Why: the resources give it as the node's address.
pub fn host() -> Ipv4Addr {
    wbs_net::host_ip_version_4()
}

/// Gives the node's base URL (Uniform Resource Locator). Why: the hrefs of the node and its controls start with it.
pub fn base() -> String {
    format!("http://{}:{}", host(), port())
}

/// Gives the WebSocket URI (Uniform Resource Identifier) of the senders. Why: connection.rs resolves "auto" to it.
pub fn websocket_uri() -> String {
    format!("ws://{}:{}{WEBSOCKET_PATH}", host(), port())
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
    static STARTED: OnceLock<f64> = OnceLock::new();
    *STARTED.get_or_init(wbs_common::now_seconds)
}

/// Gives the senders that IS-05 switched off (master_enable false). They send no WebSocket or MQTT state.
///
/// Why: connection.rs writes the set on activation; sender_on() reads it.
pub fn disabled() -> &'static Mutex<HashSet<String>> {
    static DISABLED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    DISABLED.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Tells if a sender is on. Why: the sender's subscription.active shows it.
fn enabled(sender: &str) -> bool {
    !disabled().lock().unwrap().contains(sender)
}

/// What one of a tally's four ids names.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Slot {
    Source,
    Flow,
    WebSocketSender,
    MqttSender,
}

/// Every id of every tally, with its path. Why: a request for one id must not copy the whole store.
#[derive(Default)]
struct Index {
    paths: HashSet<String>,
    ids: HashMap<String, (String, Slot)>,
}

/// Gives the tally that an id names, and what the id names.
///
/// Why: the one-id routes of IS-04, IS-05 and the Events API. The index takes in the new paths when the store grew
/// (tallies are never removed).
fn find(id: &str) -> Option<(Tally, Slot)> {
    static INDEX: OnceLock<Mutex<Index>> = OnceLock::new();
    let mut index = INDEX.get_or_init(Default::default).lock().unwrap();
    let store = crate::state().lock().unwrap();
    if store.tallies.len() != index.paths.len() {
        for path in store.tallies.keys() {
            if !index.paths.insert(path.clone()) {
                continue;
            }
            let (source_id, flow_id, websocket_sender, mqtt_sender) = crate::ids_of(path);
            for (new_id, slot) in [(source_id, Slot::Source), (flow_id, Slot::Flow), (websocket_sender, Slot::WebSocketSender), (mqtt_sender, Slot::MqttSender)] {
                index.ids.insert(new_id, (path.clone(), slot));
            }
        }
    }
    let (path, slot) = index.ids.get(id)?;
    Some((store.tallies.get(path)?.clone(), *slot))
}

/// Gives the published tallies. Why: every listing and the registrar show these and no other.
pub(crate) fn listed(published: &Published) -> Vec<Tally> {
    let mut all = crate::all();
    all.retain(|tally| published.includes(tally));
    all
}

/// Tells if this source's state goes out on WebSocket (mqtt false) or on MQTT (its sender is on).
///
/// Why: websocket.rs and mqtt.rs send a state only when its sender is on.
pub fn sender_on(source_id: &str, mqtt: bool) -> bool {
    let Some(tally) = crate::find_source(source_id) else { return true };
    let (_, _, websocket_sender, mqtt_sender) = tally.ids();
    enabled(if mqtt { &mqtt_sender } else { &websocket_sender })
}

/// Gives the name and the MAC (Media Access Control) address of the interface that has the host's address (Linux `ip`), read one time.
///
/// Why: the node's interfaces and the senders' interface_bindings name it.
fn interface() -> Option<(String, Option<String>)> {
    static INTERFACE: OnceLock<Option<(String, Option<String>)>> = OnceLock::new();
    INTERFACE.get_or_init(|| {
        let out = wbs_common::run_command(&["ip", "-o", "-4", "addr", "show"], Duration::from_secs(3))?;
        let want = host().to_string();
        let name = out.lines().find_map(|line| {
            let words: Vec<&str> = line.split_whitespace().collect();
            let inet_position = words.iter().position(|word| *word == "inet")?;
            (words.get(inet_position + 1)?.split('/').next()? == want).then(|| words.get(1).map(|interface_name| interface_name.trim_end_matches(':').to_string()))?
        })?;
        let mac = std::fs::read_to_string(format!("/sys/class/net/{name}/address")).ok().map(|address| address.trim().replace(':', "-").to_lowercase());
        Some((name, mac))
    })
    .clone()
}

/// Gives the interface bindings (the interface's name, else "eth0"). Why: IS-04 requires them.
fn bindings() -> Vec<String> {
    interface().map(|(name, _)| vec![name]).unwrap_or_else(|| vec!["eth0".into()])
}

/// Gives the IS-04 node resource. Why: /self and the registrar give it.
pub(crate) fn node() -> Value {
    json!({
        "id": node_id(), "version": version(started()), "label": format!("Ward-Beck Tap IS-07 {}", crate::host_name()),
        "description": "Ward-Beck console tallies: every lamp and key as an IS-07 event", "tags": {},
        "href": format!("{}/", base()), "hostname": crate::host_name(),
        "api": {"versions": ["v1.3"], "endpoints": [{"host": host().to_string(), "port": port(), "protocol": "http", "authorization": false}]},
        "caps": {}, "services": [], "clocks": [{"name": "clk0", "ref_type": "internal"}],
        "interfaces": [{"chassis_id": null, "port_id": interface().and_then(|(_, mac)| mac).unwrap_or_else(|| "00-00-00-00-00-00".into()), "name": bindings()[0]}],
    })
}

/// Gives the sender ids of a tally (WebSocket, and MQTT when connected). Why: the device and IS-05 list them.
fn senders_of(tally: &Tally, mqtt: bool) -> Vec<String> {
    let (_, _, websocket_sender, mqtt_sender) = tally.ids();
    if mqtt { vec![websocket_sender, mqtt_sender] } else { vec![websocket_sender] }
}

/// Gives the IS-04 device resource with each sender and its controls. Why: /devices and the registrar give it.
pub(crate) fn device(all: &[Tally], mqtt: bool) -> Value {
    json!({
        "id": device_id(), "version": version(crate::resources_at().max(started()).max(crate::mqtt::since()).max(crate::published::since())), "label": "Tallies",
        "description": "Every lamp and key of the Ward-Beck console (IS-07)", "tags": {}, "type": "urn:x-nmos:device:generic",
        "node_id": node_id(), "senders": all.iter().flat_map(|tally| senders_of(tally, mqtt)).collect::<Vec<_>>(), "receivers": [receiver_id()],
        "controls": [
            {"type": "urn:x-nmos:control:sr-ctrl/v1.1", "href": format!("{}/x-nmos/connection/v1.1/", base()), "authorization": false},
            {"type": "urn:x-nmos:control:events/v1.0", "href": format!("{}/x-nmos/events/v1.0/", base()), "authorization": false},
        ],
    })
}

/// Gives a resource's description: the group and where the tally comes from. Why: a controller shows it.
fn description(tally: &Tally) -> String {
    format!("{} · {}", if tally.group.is_empty() { "TAP" } else { &tally.group }, if tally.from == "tap" { "the TAP" } else { "the XTM" })
}

/// Gives the IS-04 source resource of a tally. Why: /sources and the registrar give it.
pub(crate) fn source(tally: &Tally) -> Value {
    json!({
        "id": tally.ids().0, "version": version(tally.born), "label": tally.label, "description": description(tally), "tags": {"urn:x-wbs:path": [tally.path]},
        "caps": {}, "device_id": device_id(), "parents": [], "clock_name": null,
        "format": "urn:x-nmos:format:data", "event_type": tally.event_type(),
    })
}

/// Gives the IS-04 flow resource of a tally. Why: /flows and the registrar give it.
pub(crate) fn flow(tally: &Tally) -> Value {
    let (source_id, flow_id, ..) = tally.ids();
    json!({
        "id": flow_id, "version": version(tally.born), "label": tally.label, "description": description(tally), "tags": {},
        "source_id": source_id, "device_id": device_id(), "parents": [],
        "format": "urn:x-nmos:format:data", "media_type": "application/json", "event_type": tally.event_type(),
    })
}

/// Gives the IS-04 sender resource of a tally (WebSocket or MQTT). Why: /senders and the registrar give it.
pub(crate) fn sender(tally: &Tally, mqtt: bool) -> Value {
    let (_, flow_id, websocket_sender, mqtt_sender) = tally.ids();
    let id = if mqtt { mqtt_sender } else { websocket_sender };
    json!({
        "id": id, "version": version(tally.born.max(if mqtt { crate::mqtt::since() } else { 0.0 }).max(crate::connection::activated_at(&id))), "label": tally.label, "description": description(tally),
        "tags": {}, "flow_id": flow_id, "device_id": device_id(), "manifest_href": null,
        "transport": if mqtt { "urn:x-nmos:transport:mqtt" } else { "urn:x-nmos:transport:websocket" },
        "interface_bindings": bindings(),
        "subscription": {"receiver_id": crate::connection::peek_active(&id).map(|active| active["receiver_id"].clone()).unwrap_or(Value::Null), "active": enabled(&id)},
    })
}

/// Gives the IS-04 receiver resource of TALLY IN. Why: /receivers and the registrar give it.
pub(crate) fn receiver() -> Value {
    let tally_in = crate::receiver::status();
    json!({
        "id": receiver_id(), "version": version(crate::receiver::since().max(started())), "label": "TALLY IN",
        "description": "Another IS-07 source, shown on the face", "tags": {}, "device_id": device_id(),
        "format": "urn:x-nmos:format:data", "transport": "urn:x-nmos:transport:websocket",
        "interface_bindings": bindings(),
        "caps": {"media_types": ["application/json"], "event_types": ["boolean", "number", "string"]},
        "subscription": {"sender_id": tally_in["sender_id"].clone(), "active": tally_in["active"].as_bool().unwrap_or(false)},
    })
}

/// Gives the Events REST API's URL of a source (ext_is_07_rest_api_url). Why: connection.rs resolves "auto" to it.
pub fn rest_url(source_id: &str) -> String {
    format!("{}/x-nmos/events/v1.0/sources/{source_id}/", base())
}

/// Gives the IS-05 endpoint of a sender or receiver id: (kind, its source).
///
/// Why: the IS-05 routes and the bulk POST find the endpoint by id.
fn endpoint_of(id: &str, published: &Published) -> Option<(crate::connection::Kind, String)> {
    use crate::connection::Kind;
    if id == receiver_id() {
        return Some((Kind::Receiver, String::new()));
    }
    let (tally, slot) = find(id)?;
    if !published.includes(&tally) {
        return None;
    }
    match slot {
        Slot::WebSocketSender => Some((Kind::WebSocket, tally.ids().0)),
        Slot::MqttSender if crate::mqtt::connected() => Some((Kind::Mqtt, tally.ids().0)),
        _ => None,
    }
}

/// An HTTP (Hypertext Transfer Protocol) answer: (status, content type, body). Why: get(), patch() and post() give it to http.rs.
pub type Answer = (u16, &'static str, String);

/// Gives a 200 JSON (JavaScript Object Notation) answer. Why: most routes answer with it.
fn ok(body: Value) -> Option<Answer> {
    Some((200, "application/json", body.to_string()))
}

/// Gives a 200 list of sub-paths, each with "/". Why: the NMOS APIs list their sub-paths.
fn list(sub_paths: &[&str]) -> Option<Answer> {
    ok(json!(sub_paths.iter().map(|sub_path| format!("{sub_path}/")).collect::<Vec<_>>()))
}

/// Answers a GET of the node's APIs (None: 404). Why: http.rs calls it for GET and HEAD.
pub fn get(path: &str) -> Option<Answer> {
    get_published(path, &crate::published::current())
}

/// `get`, with the published set given. Why: a test gives its own set.
fn get_published(path: &str, published: &Published) -> Option<Answer> {
    let clean_path = path.split('?').next().unwrap_or("").trim_end_matches('/');
    let mqtt_connected = crate::mqtt::connected();
    // Only the routes that list copy the store.
    let all = || listed(published);
    let by = |kind: &str, id: &str| -> Option<(Tally, bool)> {
        let (tally, slot) = find(id).filter(|(tally, _)| published.includes(tally))?;
        match (kind, slot) {
            ("sources", Slot::Source) | ("flows", Slot::Flow) | ("senders", Slot::WebSocketSender) => Some((tally, false)),
            ("senders", Slot::MqttSender) if mqtt_connected => Some((tally, true)),
            _ => None,
        }
    };
    match clean_path {
        "" => list(&["x-nmos"]),
        "/x-nmos" => list(&["node", "connection", "events"]),
        "/x-nmos/node" => list(&["v1.3"]),
        "/x-nmos/node/v1.3" => list(&["self", "sources", "flows", "devices", "senders", "receivers"]),
        "/x-nmos/node/v1.3/self" => ok(node()),
        "/x-nmos/node/v1.3/devices" => ok(json!([device(&all(), mqtt_connected)])),
        "/x-nmos/node/v1.3/sources" => ok(json!(all().iter().map(source).collect::<Vec<_>>())),
        "/x-nmos/node/v1.3/flows" => ok(json!(all().iter().map(flow).collect::<Vec<_>>())),
        "/x-nmos/node/v1.3/senders" => ok(json!(all().iter().flat_map(|tally| {
            let mut senders = vec![sender(tally, false)];
            if mqtt_connected { senders.push(sender(tally, true)); }
            senders
        }).collect::<Vec<_>>())),
        "/x-nmos/node/v1.3/receivers" => ok(json!([receiver()])),
        "/x-nmos/connection" => list(&["v1.1"]),
        "/x-nmos/connection/v1.1" => list(&["single", "bulk"]),
        "/x-nmos/connection/v1.1/bulk" => list(&["senders", "receivers"]),
        "/x-nmos/connection/v1.1/bulk/senders" | "/x-nmos/connection/v1.1/bulk/receivers" => answer(405, json!({"code": 405, "error": "POST only", "debug": null})),
        "/x-nmos/connection/v1.1/single" => list(&["senders", "receivers"]),
        "/x-nmos/connection/v1.1/single/senders" => ok(json!(all().iter().flat_map(|tally| senders_of(tally, mqtt_connected)).map(|sender_id| format!("{sender_id}/")).collect::<Vec<_>>())),
        "/x-nmos/connection/v1.1/single/receivers" => ok(json!([format!("{}/", receiver_id())])),
        "/x-nmos/events" => list(&["v1.0"]),
        "/x-nmos/events/v1.0" => list(&["sources"]),
        "/x-nmos/events/v1.0/sources" => ok(json!(all().iter().map(|tally| format!("{}/", tally.ids().0)).collect::<Vec<_>>())),
        _ => {
            if let Some(rest) = clean_path.strip_prefix("/x-nmos/node/v1.3/") {
                let (kind, id) = rest.split_once('/')?;
                return match kind {
                    "devices" if id == device_id() => ok(device(&all(), mqtt_connected)),
                    "receivers" if id == receiver_id() => ok(receiver()),
                    "sources" => by(kind, id).map(|(tally, _)| source(&tally)).and_then(ok),
                    "flows" => by(kind, id).map(|(tally, _)| flow(&tally)).and_then(ok),
                    "senders" => by(kind, id).map(|(tally, mqtt)| sender(&tally, mqtt)).and_then(ok),
                    _ => None,
                };
            }
            if let Some(rest) = clean_path.strip_prefix("/x-nmos/events/v1.0/sources/") {
                let (id, what) = rest.split_once('/').unwrap_or((rest, ""));
                // Any tally, published or not: a receiver connected before reads it still.
                let tally = find(id).filter(|(_, slot)| *slot == Slot::Source)?.0;
                return match what {
                    "" => list(&["state", "type"]),
                    "type" => ok(tally.type_json()),
                    // under TEST the Events API says what the WebSocket and MQTT say (XTM (Ward-Beck XTM console) issue 449)
                    "state" => ok(crate::outgoing(&tally).rest_state()),
                    _ => None,
                };
            }
            let (kind_path, rest) = if let Some(receiver_rest) = clean_path.strip_prefix("/x-nmos/connection/v1.1/single/receivers/") {
                ("receivers", receiver_rest)
            } else {
                ("senders", clean_path.strip_prefix("/x-nmos/connection/v1.1/single/senders/")?)
            };
            let (id, what) = rest.split_once('/').unwrap_or((rest, ""));
            let (kind, source_id) = endpoint_of(id, published)?;
            if (kind_path == "receivers") != (kind == crate::connection::Kind::Receiver) {
                return None;
            }
            let transport_type = match kind { crate::connection::Kind::Mqtt => "urn:x-nmos:transport:mqtt", _ => "urn:x-nmos:transport:websocket" };
            match what {
                "" if kind == crate::connection::Kind::Receiver => list(&["constraints", "staged", "active", "transporttype"]),
                "" => list(&["constraints", "staged", "active", "transportfile", "transporttype"]),
                "transporttype" => ok(json!(transport_type)),
                // IS-07 senders have no transport file.
                "transportfile" if kind != crate::connection::Kind::Receiver => Some((404, "application/json", json!({"code": 404, "error": "IS-07 senders have no transport file", "debug": null}).to_string())),
                "constraints" => ok(crate::connection::constraints(kind)),
                "staged" => ok(crate::connection::staged(id, kind, &source_id)),
                "active" => ok(crate::connection::active(id, kind, &source_id)),
                _ => None,
            }
        }
    }
}

/// Gives a JSON answer with a status. Why: patch(), post() and the 405 of bulk use it.
fn answer(code: u16, body: Value) -> Option<Answer> {
    Some((code, "application/json", body.to_string()))
}

/// Answers PATCH …/staged (IS-05, connection.rs). Why: http.rs calls it; a controller connects through it.
pub fn patch(path: &str, body: &str) -> Option<Answer> {
    let clean_path = path.split('?').next().unwrap_or("").trim_end_matches('/');
    let rest = clean_path.strip_prefix("/x-nmos/connection/v1.1/single/receivers/").or_else(|| clean_path.strip_prefix("/x-nmos/connection/v1.1/single/senders/"))?;
    let id = rest.strip_suffix("/staged")?;
    let (kind, source_id) = endpoint_of(id, &crate::published::current())?;
    if clean_path.contains("/receivers/") != (kind == crate::connection::Kind::Receiver) {
        return None;
    }
    let request: Value = match serde_json::from_str(body) {
        Ok(request) => request,
        Err(_) => return answer(400, json!({"code": 400, "error": "not JSON", "debug": null})),
    };
    let (code, reply) = crate::connection::patch(id, kind, &source_id, &request);
    answer(code, reply)
}

/// Answers POST bulk/senders or bulk/receivers (IS-05). Why: http.rs calls it.
pub fn post(path: &str, body: &str) -> Option<Answer> {
    let clean_path = path.split('?').next().unwrap_or("").trim_end_matches('/');
    let receivers = match clean_path {
        "/x-nmos/connection/v1.1/bulk/senders" => false,
        "/x-nmos/connection/v1.1/bulk/receivers" => true,
        _ => return None,
    };
    let request: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let published = crate::published::current();
    let look = |id: &str| endpoint_of(id, &published).filter(|(kind, _)| (*kind == crate::connection::Kind::Receiver) == receivers);
    match crate::connection::bulk(&request, &look) {
        Ok(reply) => answer(200, reply),
        Err(error) => answer(400, json!({"code": 400, "error": error, "debug": null})),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids_of;

    #[test]
    fn a_tally_is_a_data_source_flow_and_websocket_sender() {
        crate::set("test/node/ON", "NODE ON", "TEST", json!(true), "xtm");
        let (source_id, flow_id, sender_id, _) = ids_of("test/node/ON");
        let (_, _, source_text) = get(&format!("/x-nmos/node/v1.3/sources/{source_id}")).unwrap();
        let source: Value = serde_json::from_str(&source_text).unwrap();
        assert_eq!(source["format"], "urn:x-nmos:format:data");
        assert_eq!(source["event_type"], "boolean");
        let (_, _, flow_text) = get(&format!("/x-nmos/node/v1.3/flows/{flow_id}/")).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&flow_text).unwrap()["media_type"], "application/json");
        let (_, _, sender_text) = get(&format!("/x-nmos/node/v1.3/senders/{sender_id}")).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&sender_text).unwrap()["transport"], "urn:x-nmos:transport:websocket");
        let (_, _, active_text) = get(&format!("/x-nmos/connection/v1.1/single/senders/{sender_id}/active")).unwrap();
        let active: Value = serde_json::from_str(&active_text).unwrap();
        assert!(active["transport_params"][0]["connection_uri"].as_str().unwrap().ends_with(WEBSOCKET_PATH));
        assert_eq!(active["transport_params"][0]["ext_is_07_source_id"], source_id.as_str());
        let (_, _, state_text) = get(&format!("/x-nmos/events/v1.0/sources/{source_id}/state")).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&state_text).unwrap()["payload"]["value"], true);
        let (_, _, type_text) = get(&format!("/x-nmos/events/v1.0/sources/{source_id}/type")).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&type_text).unwrap()["type"], "boolean");
        assert_eq!(get(&format!("/x-nmos/connection/v1.1/single/senders/{sender_id}/transportfile")).unwrap().0, 404);
    }


    #[test]
    fn master_enable_off_and_on() {
        crate::set("test/node/EN", "EN", "TEST", json!(false), "xtm");
        let (_, _, sender_id, _) = ids_of("test/node/EN");
        patch(&format!("/x-nmos/connection/v1.1/single/senders/{sender_id}/staged"), r#"{"master_enable": false, "activation": {"mode": "activate_immediate"}}"#).unwrap();
        let source_id = ids_of("test/node/EN").0;
        assert!(!sender_on(&source_id, false));
        patch(&format!("/x-nmos/connection/v1.1/single/senders/{sender_id}/staged"), r#"{"master_enable": true, "activation": {"mode": "activate_immediate"}}"#).unwrap();
        assert!(sender_on(&source_id, false));
    }

    /// Gives the JSON (JavaScript Object Notation) of a GET with a published set.
    fn read(path: &str, published: &Published) -> Value {
        serde_json::from_str(&get_published(path, published).unwrap_or_else(|| panic!("404: {path}")).2).unwrap()
    }

    #[test]
    fn only_the_published_tallies_are_listed_and_the_ids_stay() {
        use crate::published::Mode;
        let paths: Vec<String> = (0..5).map(|number| format!("test/asked/{number}")).collect();
        for path in &paths {
            crate::set(path, path, "ASKED TEST", json!(false), "xtm");
        }
        crate::set("test/asked-off/lamp", "OFF", "ASKED TEST OFF", json!(false), "xtm");
        let count = |published: &Published| {
            let lengths = ["/x-nmos/node/v1.3/sources", "/x-nmos/node/v1.3/flows", "/x-nmos/node/v1.3/senders", "/x-nmos/connection/v1.1/single/senders", "/x-nmos/events/v1.0/sources"]
                .map(|path| read(path, published).as_array().unwrap().len());
            assert_eq!(read("/x-nmos/node/v1.3/devices", published)[0]["senders"].as_array().unwrap().len(), lengths[2]);
            assert!(lengths.iter().all(|length| *length == lengths[0]), "{lengths:?}");
            lengths[0]
        };
        let asked = Published { mode: Mode::Asked, entries: ["ASKED TEST".to_string()].into() };
        assert_eq!(count(&asked), paths.len());
        let all = Published { mode: Mode::All, entries: HashSet::new() };
        // Under `all`, other tests add tallies between two requests: only one list is counted.
        assert!(read("/x-nmos/node/v1.3/senders", &all).as_array().unwrap().len() > paths.len());

        let (source_id, flow_id, sender_id, _) = ids_of("test/asked-off/lamp");
        for path in [format!("/x-nmos/node/v1.3/sources/{source_id}"), format!("/x-nmos/node/v1.3/flows/{flow_id}"),
                     format!("/x-nmos/node/v1.3/senders/{sender_id}"), format!("/x-nmos/connection/v1.1/single/senders/{sender_id}/active")] {
            assert!(get_published(&path, &asked).is_none(), "{path}");
            assert!(get_published(&path, &all).is_some(), "{path}");
        }
        assert!(endpoint_of(&sender_id, &asked).is_none());
        // The state and the type answer for any tally.
        assert_eq!(read(&format!("/x-nmos/events/v1.0/sources/{source_id}/state"), &asked)["payload"]["value"], false);
        assert_eq!(read(&format!("/x-nmos/events/v1.0/sources/{source_id}/type"), &asked)["type"], "boolean");

        let one_more = asked.changed(&["test/asked-off/lamp".into()], &[]).unwrap();
        assert_eq!(count(&one_more), paths.len() + 1);
        assert_eq!(read(&format!("/x-nmos/node/v1.3/senders/{sender_id}"), &one_more)["id"], sender_id.as_str());
        let again = one_more.changed(&[], &["test/asked-off/lamp".into()]).unwrap();
        assert_eq!(count(&again), paths.len());
        assert_eq!(read(&format!("/x-nmos/node/v1.3/senders/{sender_id}"), &one_more)["id"], sender_id.as_str());
    }

    #[test]
    fn an_activation_raises_the_sender_version() {
        crate::set("test/node/VERSION", "VERSION", "TEST", json!(false), "xtm");
        let sender_id = ids_of("test/node/VERSION").2;
        let version_now = || serde_json::from_str::<Value>(&get(&format!("/x-nmos/node/v1.3/senders/{sender_id}")).unwrap().2).unwrap()["version"].as_str().unwrap().to_string();
        let before = version_now();
        std::thread::sleep(Duration::from_millis(5));
        patch(&format!("/x-nmos/connection/v1.1/single/senders/{sender_id}/staged"), r#"{"activation": {"mode": "activate_immediate"}}"#).unwrap();
        assert_ne!(version_now(), before);
    }
}
