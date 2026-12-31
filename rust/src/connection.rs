// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The IS-05 Connection API (Application Programming Interface) v1.1 of the IS-07 node: each sender (WebSocket, MQTT
//! (Message Queuing Telemetry Transport)) and TALLY IN.
//!
//! Each endpoint has `staged` and `active`:
//! - A PATCH to staged is checked against the stage schema (400 when it fails), then merged.
//! - activate_immediate makes it active at once (200; the staged activation goes back to null).
//! - activate_scheduled_absolute and activate_scheduled_relative give 202, and make it active at its time.
//! - Mode null cancels a scheduled activation. While an activation is pending, other PATCHes get 423.
//! - The active parameters have the "auto" values resolved.
//! - Bulk: POST bulk/senders and bulk/receivers with `[{id, params}]`.
//!
//! Why it is a separate file: IS-05 is a job apart from the IS-04 resources and the IS-07 transports. node.rs routes
//! the /x-nmos/connection/ requests to this file.

use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;

/// The kind of an endpoint: a WebSocket sender, an MQTT sender, or the receiver (TALLY IN).
///
/// Why: each kind has its own parameters, its own "auto" values and its own effect on activation.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    WebSocket,
    Mqtt,
    Receiver,
}

/// One endpoint's staged and active parameters, and its pending activation.
///
/// Why: the table keeps one for each endpoint that a controller touched.
struct Endpoint {
    kind: Kind,
    staged: Value,
    active: Value,
    /// The scheduled activation that waits. A cancel takes it away.
    pending: Option<Scheduled>,
    /// The time of the last activation (0: none yet).
    activated_at: f64,
}

/// A scheduled activation: its time (seconds since 1970) and its mode.
struct Scheduled {
    when: f64,
    mode: String,
}

/// Wakes the activation thread. Why: a new activation can be earlier than the one it waits for.
static NEW_ACTIVATION: Condvar = Condvar::new();

/// The longest wait of the activation thread, in seconds. Why: it looks again when the clock of the computer was set.
const LONGEST_WAIT: f64 = 60.0;

/// Starts the one thread that makes the scheduled activations, on the first call.
///
/// Why: each activation had a thread of its own that slept until its time, also after a cancel. A controller that schedules
/// and cancels again and again left thousands of them.
fn start_activations() {
    static STARTED: OnceLock<()> = OnceLock::new();
    STARTED.get_or_init(|| {
        std::thread::Builder::new().name("is07-activate".into()).spawn(|| {
            let mut endpoints = table().lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            loop {
                let wait = activate_due(&mut endpoints, wbs_common::now_seconds());
                endpoints = NEW_ACTIVATION.wait_timeout(endpoints, Duration::from_secs_f64(wait)).unwrap_or_else(|poisoned| poisoned.into_inner()).0;
            }
        }).ok();
    });
}

/// Makes each scheduled activation whose time is there, and gives the seconds to the next one (at most LONGEST_WAIT).
fn activate_due(endpoints: &mut HashMap<String, Endpoint>, now: f64) -> f64 {
    let mut wait = LONGEST_WAIT;
    for (id, endpoint) in endpoints {
        let Some(scheduled) = &endpoint.pending else { continue };
        if scheduled.when > now {
            wait = wait.min(scheduled.when - now);
        } else {
            let mode = scheduled.mode.clone();
            activate(id, endpoint, &mode, now);
        }
    }
    wait.max(0.001)
}

/// Gives the table of endpoints by id. Why: the API and the scheduled activations share it.
fn table() -> &'static Mutex<HashMap<String, Endpoint>> {
    static TABLE: OnceLock<Mutex<HashMap<String, Endpoint>>> = OnceLock::new();
    TABLE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The number of activations so far. Why: the registrar rebuilds the resources when it moves.
static REVISION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Gives the number of activations so far.
pub fn revision() -> u64 {
    REVISION.load(std::sync::atomic::Ordering::SeqCst)
}

/// Gives the time of an endpoint's last activation (0: none). Why: its IS-04 version follows it, so that a registry
/// takes the new subscription.
pub fn activated_at(id: &str) -> f64 {
    table().lock().unwrap().get(id).map(|endpoint| endpoint.activated_at).unwrap_or(0.0)
}

/// Gives the activation with all fields null. Why: staged goes back to it after an activation or a cancel.
fn null_activation() -> Value {
    json!({"mode": null, "requested_time": null, "activation_time": null})
}

/// The `ext_…` parameters of each endpoint. Why: check() refuses another one, so that a controller cannot add names
/// without end; constraints() lists them.
const EXTENSIONS: [&str; 2] = ["ext_is_07_source_id", "ext_is_07_rest_api_url"];
/// The most characters of a parameter.
const LONGEST_PARAMETER: usize = 1024;

/// Gives the parameters that an endpoint can have (besides `EXTENSIONS`), and their JSON (JavaScript Object Notation) types.
///
/// Why: check() refuses an unknown parameter or a wrong type; constraints() lists them.
fn parameters(kind: Kind) -> &'static [(&'static str, &'static [&'static str])] {
    match kind {
        Kind::WebSocket | Kind::Receiver => &[("connection_uri", &["string", "null"]), ("connection_authorization", &["string", "boolean"])],
        Kind::Mqtt => &[
            ("destination_host", &["string", "null"]),
            ("destination_port", &["integer", "string"]),
            ("broker_protocol", &["string"]),
            ("broker_authorization", &["string", "boolean"]),
            ("broker_topic", &["string", "null"]),
            ("connection_status_broker_topic", &["string", "null"]),
        ],
    }
}

/// Gives a new endpoint's staged parameters: senders at "auto" (their own server, or the broker heard), TALLY IN not
/// configured.
///
/// Why: an endpoint is made the first time that a controller or the node asks for it.
fn initial(kind: Kind, source_id: &str) -> Value {
    let add_extensions = |transport: &mut Value| {
        if !source_id.is_empty() {
            transport["ext_is_07_source_id"] = json!(source_id);
            transport["ext_is_07_rest_api_url"] = json!(crate::node::rest_url(source_id));
        }
    };
    match kind {
        Kind::WebSocket => {
            let mut transport = json!({"connection_uri": "auto", "connection_authorization": "auto"});
            add_extensions(&mut transport);
            json!({"receiver_id": null, "master_enable": true, "activation": null_activation(), "transport_params": [transport]})
        }
        Kind::Mqtt => {
            let mut transport = json!({"destination_host": "auto", "destination_port": "auto", "broker_protocol": "auto", "broker_authorization": "auto",
                                "broker_topic": crate::mqtt::topic_of(source_id), "connection_status_broker_topic": crate::mqtt::status_topic()});
            add_extensions(&mut transport);
            json!({"receiver_id": null, "master_enable": true, "activation": null_activation(), "transport_params": [transport]})
        }
        Kind::Receiver => json!({
            "sender_id": null, "master_enable": false, "activation": null_activation(),
            "transport_file": {"data": null, "type": null},
            "transport_params": [{"connection_uri": null, "connection_authorization": "auto", "ext_is_07_source_id": null, "ext_is_07_rest_api_url": null}],
        }),
    }
}

/// Gives the parameters with each "auto" value resolved, as they are on active. Why: IS-05 requires it.
fn resolve(kind: Kind, parameters: &Value) -> Value {
    let mut resolved = parameters.clone();
    if let Some(transport) = resolved["transport_params"].get_mut(0).and_then(|leg| leg.as_object_mut()) {
        for (name, value) in transport.iter_mut() {
            if value != "auto" {
                continue;
            }
            *value = match (kind, name.as_str()) {
                (_, "connection_authorization") | (_, "broker_authorization") => json!(false),
                (Kind::WebSocket, "connection_uri") => json!(crate::node::websocket_uri()),
                (Kind::Mqtt, "destination_host") => json!(crate::mqtt::broker().map(|broker| broker.0)),
                (Kind::Mqtt, "destination_port") => json!(crate::mqtt::broker().map(|broker| broker.1).unwrap_or(1883)),
                (Kind::Mqtt, "broker_protocol") => json!("mqtt"),
                _ => Value::Null,
            };
        }
    }
    resolved
}

/// Runs `action` on an endpoint, and makes the endpoint first when it is not there. Why: staged() and active() use it.
fn with<Answer>(id: &str, kind: Kind, source_id: &str, action: impl FnOnce(&mut Endpoint) -> Answer) -> Answer {
    let mut endpoints = table().lock().unwrap();
    let endpoint = endpoints.entry(id.to_string()).or_insert_with(|| {
        let staged = initial(kind, source_id);
        let active = resolve(kind, &staged);
        Endpoint { kind, staged, active, pending: None, activated_at: 0.0 }
    });
    action(endpoint)
}

/// Gives an endpoint's staged parameters. Why: GET …/staged.
pub fn staged(id: &str, kind: Kind, source_id: &str) -> Value {
    with(id, kind, source_id, |endpoint| endpoint.staged.clone())
}

/// Gives what is active, only when the endpoint was touched before.
///
/// Why: the senders' list asks for thousands of senders. It must not make an endpoint for each.
pub fn peek_active(id: &str) -> Option<Value> {
    table().lock().unwrap().get(id).map(|endpoint| endpoint.active.clone())
}

/// Gives an endpoint's active parameters. Why: GET …/active.
pub fn active(id: &str, kind: Kind, source_id: &str) -> Value {
    with(id, kind, source_id, |endpoint| endpoint.active.clone())
}

/// Gives the constraints: one object for each leg, with an empty constraint for each parameter.
///
/// Why: GET …/constraints. No parameter has a limit.
pub fn constraints(kind: Kind) -> Value {
    let mut leg = Map::new();
    for (name, _) in parameters(kind) {
        leg.insert((*name).into(), json!({}));
    }
    for name in EXTENSIONS {
        leg.insert(name.into(), json!({}));
    }
    json!([leg])
}

/// Tells if a value has one of the JSON types. Why: check() uses it for each parameter.
fn type_ok(value: &Value, types: &[&str]) -> bool {
    types.iter().any(|type_name| match *type_name {
        "string" => value.is_string(),
        "null" => value.is_null(),
        "boolean" => value.is_boolean(),
        "integer" => value.is_i64() || value.is_u64(),
        _ => false,
    })
}

/// Tells if a value is a lower-case UUID (Universally Unique Identifier) or null. Why: sender_id and receiver_id must
/// be.
fn is_uuid(value: &Value) -> bool {
    value.is_null()
        || value.as_str().is_some_and(|text| {
            let bytes = text.as_bytes();
            text.len() == 36
                && [8, 13, 18, 23].iter().all(|&position| bytes[position] == b'-')
                && text.chars().enumerate().all(|(position, character)| [8, 13, 18, 23].contains(&position) || character.is_ascii_digit() || ('a'..='f').contains(&character))
        })
}

/// Tells if text is a TAI (International Atomic Time) time "<seconds>:<nanoseconds>". Why: requested_time must be.
fn is_tai(text: &str) -> bool {
    text.split_once(':').is_some_and(|(seconds, nanoseconds)| {
        !seconds.is_empty()
            && !nanoseconds.is_empty()
            && seconds.chars().all(|character| character.is_ascii_digit())
            && nanoseconds.chars().all(|character| character.is_ascii_digit())
            && nanoseconds.len() <= 9
    })
}

/// Checks a PATCH body against the stage schema. Err gives the reason of the 400.
///
/// Why: IS-05 refuses a bad PATCH as a whole, before it changes anything.
pub fn check(kind: Kind, body: &Value) -> Result<(), String> {
    let fields = body.as_object().ok_or("a JSON object, please")?;
    let peer = if kind == Kind::Receiver { "sender_id" } else { "receiver_id" };
    for (key, value) in fields {
        match key.as_str() {
            peer_key if peer_key == peer => {
                if !is_uuid(value) {
                    return Err(format!("{key}: a UUID or null"));
                }
            }
            "master_enable" => {
                if !value.is_boolean() {
                    return Err("master_enable: true or false".into());
                }
            }
            "transport_file" if kind == Kind::Receiver => {
                let file = value.as_object().ok_or("transport_file: an object")?;
                for (file_key, file_value) in file {
                    if !["data", "type"].contains(&file_key.as_str()) || !(file_value.is_string() || file_value.is_null()) {
                        return Err(format!("transport_file.{file_key}: not allowed"));
                    }
                }
            }
            "activation" => {
                let activation = value.as_object().ok_or("activation: an object")?;
                for (activation_key, activation_value) in activation {
                    match activation_key.as_str() {
                        "mode" => {
                            if !(activation_value.is_null() || ["activate_immediate", "activate_scheduled_absolute", "activate_scheduled_relative"].contains(&activation_value.as_str().unwrap_or(""))) {
                                return Err("activation.mode: not a mode".into());
                            }
                        }
                        "requested_time" => {
                            if !(activation_value.is_null() || activation_value.as_str().is_some_and(is_tai)) {
                                return Err("activation.requested_time: <seconds>:<nanoseconds> or null".into());
                            }
                        }
                        _ => return Err(format!("activation.{activation_key}: not allowed")),
                    }
                }
                if !activation.contains_key("mode") {
                    return Err("activation.mode is required".into());
                }
                let mode = activation["mode"].as_str().unwrap_or("");
                if mode.starts_with("activate_scheduled") && !activation.get("requested_time").is_some_and(|time| time.is_string()) {
                    return Err("a scheduled activation needs requested_time".into());
                }
            }
            "transport_params" => {
                let legs = value.as_array().ok_or("transport_params: an array")?;
                if legs.len() != 1 {
                    return Err("transport_params: one leg".into());
                }
                let leg = legs[0].as_object().ok_or("transport_params[0]: an object")?;
                for (parameter_name, parameter_value) in leg {
                    let known = parameters(kind).iter().find(|(name, _)| name == parameter_name).map(|(_, types)| *types);
                    let Some(types) = known.or(EXTENSIONS.contains(&parameter_name.as_str()).then_some(&["string", "null"])) else {
                        return Err(format!("transport_params[0].{parameter_name}: not a parameter of this endpoint"));
                    };
                    if parameter_value.as_str().is_some_and(|text| text.len() > LONGEST_PARAMETER) {
                        return Err(format!("transport_params[0].{parameter_name}: at most {LONGEST_PARAMETER} characters"));
                    }
                    if !type_ok(parameter_value, types) {
                        return Err(format!("transport_params[0].{parameter_name}: wrong type"));
                    }
                    if parameter_name == "connection_uri" && parameter_value.as_str().is_some_and(|uri| uri != "auto" && !(uri.starts_with("ws://") || uri.starts_with("wss://"))) {
                        return Err("connection_uri: ws:// or wss://".into());
                    }
                }
            }
            _ => return Err(format!("{key}: not allowed")),
        }
    }
    Ok(())
}

/// Applies an activation: TALLY IN connects again, or a sender goes on or off.
///
/// Why: the active parameters must change what the node does.
fn applied(id: &str, kind: Kind, active: &Value) {
    match kind {
        Kind::Receiver => crate::receiver::follow(active),
        _ => {
            let mut disabled = crate::node::disabled().lock().unwrap();
            if active["master_enable"].as_bool().unwrap_or(true) { disabled.remove(id); } else { disabled.insert(id.to_string()); }
        }
    }
}

/// Makes staged active now, and gives the response body. Why: immediate and scheduled activations use it.
fn activate(id: &str, endpoint: &mut Endpoint, mode: &str, when: f64) -> Value {
    let activation = json!({"mode": mode, "requested_time": endpoint.staged["activation"]["requested_time"], "activation_time": crate::tai(when)});
    let mut active = resolve(endpoint.kind, &endpoint.staged);
    active["activation"] = activation.clone();
    endpoint.active = active;
    endpoint.pending = None;
    endpoint.activated_at = wbs_common::now_seconds();
    let response = { let mut response = endpoint.staged.clone(); response["activation"] = activation; response };
    endpoint.staged["activation"] = null_activation();
    applied(id, endpoint.kind, &endpoint.active);
    REVISION.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    response
}

/// PATCH …/staged: gives (status, body).
///
/// Why: a controller and the face's TALLY IN pick connect and disconnect through it.
pub fn patch(id: &str, kind: Kind, source_id: &str, body: &Value) -> (u16, Value) {
    if let Err(error) = check(kind, body) {
        return (400, json!({"code": 400, "error": error, "debug": null}));
    }
    let mode = body["activation"]["mode"].clone();
    let cancel = body.get("activation").is_some() && mode.is_null();
    let mut endpoints = table().lock().unwrap();
    let endpoint = endpoints.entry(id.to_string()).or_insert_with(|| {
        let staged = initial(kind, source_id);
        Endpoint { kind, active: resolve(kind, &staged), staged, pending: None, activated_at: 0.0 }
    });
    if endpoint.pending.is_some() && !cancel {
        return (423, json!({"code": 423, "error": "an activation is pending: cancel it first (activation.mode null)", "debug": null}));
    }
    for (key, value) in body.as_object().unwrap() {
        match key.as_str() {
            "transport_params" => {
                for (parameter_name, parameter_value) in value[0].as_object().unwrap() {
                    endpoint.staged["transport_params"][0][parameter_name] = parameter_value.clone();
                }
            }
            "transport_file" => {
                for (file_key, file_value) in value.as_object().unwrap() {
                    endpoint.staged["transport_file"][file_key] = file_value.clone();
                }
            }
            "activation" => {}
            _ => endpoint.staged[key] = value.clone(),
        }
    }
    let now = wbs_common::now_seconds();
    match mode.as_str() {
        Some("activate_immediate") => {
            endpoint.staged["activation"]["requested_time"] = Value::Null;
            (200, activate(id, endpoint, "activate_immediate", now))
        }
        Some(scheduled_mode @ ("activate_scheduled_absolute" | "activate_scheduled_relative")) => {
            let requested = body["activation"]["requested_time"].as_str().unwrap_or("0:0");
            let (seconds, nanoseconds) = requested.split_once(':').unwrap_or(("0", "0"));
            let requested_time = seconds.parse::<f64>().unwrap_or(0.0) + nanoseconds.parse::<f64>().unwrap_or(0.0) / 1e9;
            // Absolute times are TAI.
            let when = if scheduled_mode.ends_with("absolute") { requested_time - 37.0 } else { now + requested_time };
            endpoint.pending = Some(Scheduled { when, mode: scheduled_mode.to_string() });
            endpoint.staged["activation"] = json!({"mode": scheduled_mode, "requested_time": requested, "activation_time": crate::tai(when.max(now))});
            start_activations();
            NEW_ACTIVATION.notify_one();
            (202, endpoint.staged.clone())
        }
        _ => {
            if cancel {
                endpoint.pending = None;
                endpoint.staged["activation"] = null_activation();
            }
            (200, endpoint.staged.clone())
        }
    }
}

/// POST bulk/senders or bulk/receivers: `[{id, params}]` → `[{id, code, error?}]`.
///
/// Why: IS-05 lets a controller change many endpoints in one request.
pub fn bulk(items: &Value, lookup: &dyn Fn(&str) -> Option<(Kind, String)>) -> Result<Value, String> {
    let list = items.as_array().ok_or("an array of {id, params}")?;
    Ok(json!(list.iter().map(|item| {
        let id = item["id"].as_str().unwrap_or("");
        match lookup(id) {
            None => json!({"id": id, "code": 404, "error": "not found", "debug": null}),
            Some((kind, source_id)) => {
                let (code, body) = patch(id, kind, &source_id, &item["params"]);
                if code < 300 { json!({"id": id, "code": code}) } else { json!({"id": id, "code": code, "error": body["error"], "debug": null}) }
            }
        }
    }).collect::<Vec<_>>()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "11111111-2222-5333-8444-555555555555";

    #[test]
    fn immediate_activation_resolves_auto_and_resets_staged() {
        let (code, response) = patch("t-ws-1", Kind::WebSocket, SOURCE, &json!({"master_enable": true, "transport_params": [{"connection_authorization": "auto"}], "activation": {"mode": "activate_immediate"}}));
        assert_eq!(code, 200);
        assert_eq!(response["activation"]["mode"], "activate_immediate");
        assert_eq!(staged("t-ws-1", Kind::WebSocket, SOURCE)["activation"]["mode"], Value::Null);
        let active = active("t-ws-1", Kind::WebSocket, SOURCE);
        assert_eq!(active["transport_params"][0]["connection_authorization"], false);
        assert!(active["transport_params"][0]["connection_uri"].as_str().unwrap().starts_with("ws://"));
    }

    #[test]
    fn bad_patches_are_400_and_scheduled_is_202_then_423() {
        assert_eq!(patch("t-ws-2", Kind::WebSocket, SOURCE, &json!({"bogus": 1})).0, 400);
        assert_eq!(patch("t-ws-2", Kind::WebSocket, SOURCE, &json!({"transport_params": [{"connection_uri": 5}]})).0, 400);
        assert_eq!(patch("t-ws-2", Kind::WebSocket, SOURCE, &json!({"receiver_id": "nope"})).0, 400);
        for wrong in [json!({"ext_other": "a"}), json!({"ext_is_07_source_id": {"a": 1}}), json!({"ext_is_07_source_id": "a".repeat(LONGEST_PARAMETER + 1)})] {
            assert_eq!(patch("t-ws-2", Kind::WebSocket, SOURCE, &json!({"transport_params": [wrong]})).0, 400);
        }
        assert_eq!(patch("t-ws-2", Kind::WebSocket, SOURCE, &json!({"transport_params": [{"ext_is_07_source_id": "a"}]})).0, 200);
        assert_eq!(patch("t-ws-2", Kind::WebSocket, SOURCE, &json!({"receiver_id": SOURCE})).0, 200);
        assert_eq!(staged("t-ws-2", Kind::WebSocket, SOURCE)["receiver_id"], SOURCE);
        let (code, _) = patch("t-rx-2", Kind::Receiver, "", &json!({"activation": {"mode": "activate_scheduled_relative", "requested_time": "100:0"}}));
        assert_eq!(code, 202);
        assert_eq!(patch("t-rx-2", Kind::Receiver, "", &json!({"master_enable": true})).0, 423);
        assert_eq!(patch("t-rx-2", Kind::Receiver, "", &json!({"activation": {"mode": null}})).0, 200);
        assert_eq!(patch("t-rx-2", Kind::Receiver, "", &json!({"master_enable": true})).0, 200);
        assert!(staged("t-rx-2", Kind::Receiver, "")["transport_file"].is_object());
    }

    /// Gives the number of the threads of this process that wait for an activation.
    #[cfg(target_os = "linux")]
    fn activation_threads() -> usize {
        std::fs::read_dir("/proc/self/task").unwrap().flatten().filter(|task| std::fs::read_to_string(task.path().join("comm")).is_ok_and(|name| name.trim() == "is07-activate")).count()
    }

    #[test]
    fn many_scheduled_activations_use_one_thread_and_come_at_their_time() {
        let schedule = |id: &str, time: &str| patch(id, Kind::Receiver, "", &json!({"master_enable": true, "activation": {"mode": "activate_scheduled_relative", "requested_time": time}})).0;
        for _ in 0..50 {
            assert_eq!(schedule("t-rx-3", "3000:0"), 202);
            assert_eq!(patch("t-rx-3", Kind::Receiver, "", &json!({"activation": {"mode": null}})).0, 200);
        }
        assert_eq!(schedule("t-rx-3", "3000:0"), 202);
        // an earlier one does not wait for the later one
        assert_eq!(schedule("t-rx-4", "0:200000000"), 202);
        std::thread::sleep(Duration::from_millis(100));
        #[cfg(target_os = "linux")]
        assert_eq!(activation_threads(), 1);
        assert_eq!(activated_at("t-rx-4"), 0.0, "not before its time");
        let started = std::time::Instant::now();
        while activated_at("t-rx-4") == 0.0 && started.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(activated_at("t-rx-4") > 0.0);
        assert_eq!(activated_at("t-rx-3"), 0.0);
        assert_eq!(patch("t-rx-3", Kind::Receiver, "", &json!({"master_enable": true})).0, 423, "it still waits");
    }
}
