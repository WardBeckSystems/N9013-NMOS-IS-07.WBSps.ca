// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! TALLY IN: the node's one IS-07 receiver. It takes the IS-07 source of another node.
//!
//! IS-05 connects it (PATCH staged, activate_immediate), or a pick on the face does. It subscribes over the sender's
//! WebSocket, sends health each 5 seconds, and shows the state as it comes.
//!
//! Why it is a separate file: it is the receiving side of IS-07. connection.rs calls follow() after each activation; lib.rs
//! and plugin.rs call status() and pick(). WILD (the list of other senders) is in wild.rs; this file re-exports it.

use serde_json::{json, Value};
use std::io::ErrorKind;
use std::net::{TcpStream, ToSocketAddrs};
use std::ops::ControlFlow;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tungstenite::{Error, Message};

pub use crate::wild::{run_wild, wild};

/// The state of TALLY IN: what is active, the connection, and the last value received.
///
/// Why: status() shows it, and the receive thread writes it.
#[derive(Default, Clone)]
struct TallyIn {
    /// What is active (the IS-05 receiver's active, connection.rs).
    active: Value,
    connected: bool,
    label: String,
    value: Value,
    event_type: String,
    at: f64,
    error: Option<String>,
    since: f64,
    received: u64,
}

/// Gives the one TALLY IN state. Why: follow(), status() and the receive thread share it.
fn tally_in() -> &'static Mutex<TallyIn> {
    static TALLY_IN: OnceLock<Mutex<TallyIn>> = OnceLock::new();
    TALLY_IN.get_or_init(|| Mutex::new(TallyIn::default()))
}

/// The number of the current connection. Why: a new connection makes the old thread stop.
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Gives the time of the last activation. Why: node.rs gives the receiver this version.
pub fn since() -> f64 {
    tally_in().lock().unwrap().since
}

/// Gives TALLY IN's state for GET /api/is07 and the devices list. Why: the face shows what TALLY IN takes.
pub fn status() -> Value {
    let state = tally_in().lock().unwrap();
    let transport = &state.active["transport_params"][0];
    json!({"sender_id": state.active["sender_id"], "active": state.active["master_enable"].as_bool().unwrap_or(false), "connection_uri": transport["connection_uri"],
           "source_id": transport["ext_is_07_source_id"], "connected": state.connected, "label": state.label, "value": state.value,
           "event_type": state.event_type, "at": state.at, "error": state.error, "received": state.received})
}

/// Follows a change of TALLY IN's active (an IS-05 activation): connects to the new sender, or lets go.
///
/// Why: connection.rs calls it after each activation of the receiver.
pub fn follow(active: &Value) {
    let mut state = tally_in().lock().unwrap();
    state.active = active.clone();
    state.since = wbs_common::now_seconds();
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    state.connected = false;
    state.error = None;
    state.value = Value::Null;
    state.received = 0;
    let transport = active["transport_params"][0].clone();
    if active["master_enable"].as_bool().unwrap_or(false) && transport["connection_uri"].is_string() {
        std::thread::Builder::new().name("is07-tally-in".into()).spawn(move || receive(generation, transport)).ok();
    }
}

/// Applies the face's pick {sender_id, connection_uri, source_id, rest} (null: off) as an immediate IS-05 activation.
///
/// Why: a pick on the face and a PATCH from a controller go through the same IS-05 path.
pub fn pick(choice: &Value) -> Result<Value, String> {
    let id = crate::node::receiver_id();
    let body = if choice.is_null() {
        json!({"sender_id": null, "master_enable": false, "activation": {"mode": "activate_immediate"}})
    } else {
        json!({"sender_id": choice["sender_id"], "master_enable": true, "activation": {"mode": "activate_immediate"},
               "transport_params": [{"connection_uri": choice["connection_uri"], "ext_is_07_source_id": choice["source_id"], "ext_is_07_rest_api_url": choice["rest"]}]})
    };
    let (code, reply) = crate::connection::patch(&id, crate::connection::Kind::Receiver, "", &body);
    if code < 300 { Ok(reply) } else { Err(reply["error"].as_str().unwrap_or("refused").to_string()) }
}

/// Changes the state only when connection `generation` is still the current one. Why: an old thread must not write.
fn note(generation: u64, change: impl FnOnce(&mut TallyIn)) {
    if GENERATION.load(Ordering::SeqCst) == generation {
        change(&mut tally_in().lock().unwrap());
    }
}

/// Makes the HTTP (Hypertext Transfer Protocol) agent (2 second time limit). Why: the receive thread and WILD read Events APIs with it.
pub(crate) fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout(Duration::from_secs(2)).build()
}

/// The receive thread of connection `generation`: subscribe, send health each 5 seconds, take each state. When the
/// connection drops, it connects again after 5 seconds.
///
/// Why: follow() starts it for each new active sender.
fn receive(generation: u64, transport: Value) {
    let uri = transport["connection_uri"].as_str().unwrap_or("").to_string();
    let source_id = transport["ext_is_07_source_id"].as_str().unwrap_or("").to_string();
    // Read the state from the Events API (Application Programming Interface) first, so that TALLY IN is in step from
    // the start.
    if let Some(rest) = transport["ext_is_07_rest_api_url"].as_str() {
        let rest = rest.trim_end_matches('/');
        if let Ok(first_state) = get_json(&agent(), &format!("{rest}/state")).ok_or(()) {
            note(generation, |state| {
                state.value = crate::value_of(&first_state["payload"]);
                state.event_type = first_state["event_type"].as_str().unwrap_or("").into();
                state.at = wbs_common::now_seconds();
            });
        }
    }
    while GENERATION.load(Ordering::SeqCst) == generation && !wbs_common::is_shutting_down() {
        if uri.is_empty() || source_id.is_empty() {
            note(generation, |state| state.error = Some("no connection_uri / ext_is_07_source_id".into()));
            return;
        }
        match open(&uri) {
            Ok((mut socket, takes_receipts)) => {
                note(generation, |state| { state.connected = true; state.error = None; });
                let mut ok = socket.send(Message::text(subscription(&source_id, takes_receipts))).is_ok();
                let mut health = Instant::now() - Duration::from_secs(5);
                while ok && GENERATION.load(Ordering::SeqCst) == generation && !wbs_common::is_shutting_down() {
                    if health.elapsed() >= Duration::from_secs(5) {
                        health = Instant::now();
                        let health_command = json!({"command": "health", "timestamp": crate::tai(wbs_common::now_seconds())}).to_string();
                        ok = socket.send(Message::text(health_command)).is_ok();
                    }
                    match socket.read() {
                        Ok(Message::Text(text)) => {
                            let Ok(message) = serde_json::from_str::<Value>(text.as_str()) else { continue };
                            match message["message_type"].as_str() {
                                Some("state") if message["identity"]["source_id"] == source_id.as_str() => {
                                    note(generation, |state| {
                                        state.value = crate::value_of(&message["payload"]);
                                        state.event_type = message["event_type"].as_str().unwrap_or("").into();
                                        state.at = wbs_common::now_seconds();
                                        state.received += 1;
                                    });
                                    // The state is shown now: say so to a sender that takes receipts.
                                    if let Some(receipt) = receipt_command(takes_receipts, &message) {
                                        ok = socket.send(Message::text(receipt)).is_ok();
                                    }
                                }
                                Some("shutdown") | Some("reboot") => note(generation, |state| state.error = Some(format!("the sender said {}", message["message_type"].as_str().unwrap_or("")))),
                                _ => {}
                            }
                        }
                        Ok(Message::Close(_)) => ok = false,
                        Ok(_) => {}
                        Err(Error::Io(error)) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                        Err(_) => ok = false,
                    }
                }
                let _ = socket.close(None);
                note(generation, |state| state.connected = false);
            }
            Err(error) => note(generation, |state| { state.connected = false; state.error = Some(error); }),
        }
        // 5 seconds, or until another sender is picked: this thread then ends at once
        for _ in 0..50 {
            if GENERATION.load(Ordering::SeqCst) != generation || wbs_common::is_shutting_down() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// Gives the subscription command for source `source_id`. To a sender that takes receipts (`X-WBS-Receipts: 1` in
/// its handshake answer, follower.rs) it names this receiver; to any other sender it is the plain IS-07 command.
///
/// Why: equipment of others must get nothing that the standard does not have (XTM (Ward-Beck XTM console) issue 451).
fn subscription(source_id: &str, takes_receipts: bool) -> String {
    let mut command = json!({"command": "subscription", "sources": [source_id]});
    if takes_receipts {
        command["receiver"] = json!({"name": crate::host_name(), "label": format!("TALLY IN · {}", crate::host_name())});
    }
    command.to_string()
}

/// Gives the `receipt` command for a state message that TALLY IN has shown, or None for a sender that does not take
/// receipts. Why: nothing extra goes to a sender without the header.
fn receipt_command(takes_receipts: bool, message: &Value) -> Option<String> {
    takes_receipts.then(|| json!({"command": "receipt", "source_id": message["identity"]["source_id"], "origin_timestamp": message["timing"]["origin_timestamp"], "value": crate::value_of(&message["payload"])}).to_string())
}

/// The most bytes of one message of a sender: a state is some hundred bytes.
const LONGEST_MESSAGE: usize = 1024 * 1024;

/// Opens the WebSocket of a sender: 3 seconds to connect and 5 to answer, then reads that wait 0.2 seconds.
///
/// Why: a host that does not answer kept the receive thread for minutes, also after another sender was picked.
/// Errors: the address is not ws:// (this build has no TLS (Transport Layer Security)), or the host does not answer.
fn open(uri: &str) -> Result<(tungstenite::WebSocket<TcpStream>, bool), String> {
    let host_and_port = uri.strip_prefix("ws://").ok_or("connection_uri: ws:// (wss:// is not supported)")?.split(['/', '?']).next().unwrap_or_default();
    let with_port = if host_and_port.rsplit(']').next().is_some_and(|rest| rest.contains(':')) { host_and_port.to_string() } else { format!("{host_and_port}:80") };
    let address = with_port.to_socket_addrs().map_err(|error| error.to_string())?.next().ok_or("connection_uri: no address")?;
    let stream = TcpStream::connect_timeout(&address, Duration::from_secs(3)).map_err(|error| format!("connect: {error}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let limits = tungstenite::protocol::WebSocketConfig::default().max_message_size(Some(LONGEST_MESSAGE)).max_frame_size(Some(LONGEST_MESSAGE));
    let (mut socket, answer) = tungstenite::client::client_with_config(uri, stream, Some(limits)).map_err(|error| format!("WebSocket: {error}"))?;
    let _ = socket.get_mut().set_read_timeout(Some(Duration::from_millis(200)));
    let takes_receipts = answer.headers().get(crate::follower::HEADER).is_some_and(|value| value.as_bytes() == crate::follower::HEADER_VALUE.as_bytes());
    Ok((socket, takes_receipts))
}

/// The most bytes get_json() reads of one answer. Why: Tap #37, a node listing thousands of senders.
const GET_LIMIT: u64 = 2 * 1024 * 1024;

/// Gets one URL (Uniform Resource Locator) as JSON (JavaScript Object Notation), or None (also when the answer is
/// over GET_LIMIT). Why: the receive thread and WILD read Events and NMOS (Networked Media Open Specifications) APIs
/// with it.
pub(crate) fn get_json(http_agent: &ureq::Agent, url: &str) -> Option<Value> {
    use std::io::Read;
    let mut bytes = Vec::new();
    http_agent.get(url).call().ok()?.into_reader().take(GET_LIMIT + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > GET_LIMIT {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

/// The most bytes each_listed() reads of one NMOS listing: a node with 64,000 senders lists about 26 MB.
const LISTING_LIMIT: u64 = 32 * 1024 * 1024;

/// Reads one JSON (JavaScript Object Notation) array from a URL, and gives each of its items to `take` as it comes,
/// until `take` says Break. False: no answer, not an array, or over LISTING_LIMIT (the items before that were given).
///
/// Why: a listing of a big node is many megabytes (Ward-Beck-Audio-Tap#113). Only one item is in memory at a time, so
/// the caller keeps only the small structure it needs.
pub(crate) fn each_listed(http_agent: &ureq::Agent, url: &str, take: impl FnMut(Value) -> ControlFlow<()>) -> bool {
    use std::io::Read;
    let Ok(response) = http_agent.get(url).call() else { return false };
    each_item(std::io::BufReader::new(response.into_reader().take(LISTING_LIMIT)), take).is_some()
}

/// each_listed() on any reader. None: it is not a whole array.
fn each_item(reader: impl std::io::BufRead, mut take: impl FnMut(Value) -> ControlFlow<()>) -> Option<()> {
    let mut bytes = reader.bytes().map_while(Result::ok);
    if bytes.find(|byte| !byte.is_ascii_whitespace())? != b'[' {
        return None;
    }
    let mut item = Vec::new();
    let (mut depth, mut in_text, mut escaped) = (0usize, false, false);
    for byte in bytes {
        if in_text {
            match byte {
                _ if escaped => escaped = false,
                b'\\' => escaped = true,
                b'"' => in_text = false,
                _ => {}
            }
        } else {
            match byte {
                b'"' => in_text = true,
                b'{' | b'[' => depth += 1,
                b'}' | b']' if depth > 0 => depth -= 1,
                b',' | b']' if depth == 0 => {
                    if !item.iter().all(u8::is_ascii_whitespace) && take(serde_json::from_slice(&item).ok()?).is_break() {
                        return Some(());
                    }
                    if byte == b']' {
                        return Some(());
                    }
                    item.clear();
                    continue;
                }
                _ => {}
            }
        }
        item.push(byte);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_extra_goes_to_a_sender_without_the_header() {
        let state = json!({"identity": {"source_id": "src-1"}, "timing": {"origin_timestamp": "38:500000000"}, "payload": {"value": 350, "scale": 100}, "message_type": "state"});
        assert_eq!(serde_json::from_str::<Value>(&subscription("src-1", false)).unwrap(), json!({"command": "subscription", "sources": ["src-1"]}));
        assert_eq!(receipt_command(false, &state), None);
        let named: Value = serde_json::from_str(&subscription("src-1", true)).unwrap();
        assert!(named["receiver"]["name"].is_string() && named["receiver"]["label"].as_str().unwrap().starts_with("TALLY IN"));
        let receipt: Value = serde_json::from_str(&receipt_command(true, &state).unwrap()).unwrap();
        assert_eq!(receipt, json!({"command": "receipt", "source_id": "src-1", "origin_timestamp": "38:500000000", "value": 3.5}));
    }

    #[test]
    fn a_pick_is_an_is05_activation_and_null_lets_go() {
        let sender_id = "11111111-2222-5333-8444-555555555555";
        pick(&json!({"sender_id": sender_id, "connection_uri": "ws://127.0.0.1:1/x", "source_id": "abc", "rest": null})).unwrap();
        assert_eq!(status()["sender_id"], sender_id);

        assert_eq!(status()["source_id"], "abc");
        assert!(pick(&json!({"sender_id": "nope", "connection_uri": "ws://x/"})).is_err());
        pick(&Value::Null).unwrap();
        assert_eq!(status()["active"], false);
    }

    #[test]
    fn a_sender_that_does_not_answer_is_given_up() {
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let asked = Instant::now();
        assert!(open(&format!("ws://{}/x", silent.local_addr().unwrap())).unwrap_err().starts_with("WebSocket"));
        assert!(asked.elapsed() < Duration::from_secs(8), "{:?}", asked.elapsed());
        assert!(open("wss://127.0.0.1/x").is_err() && open("ws://127.0.0.1:nothing/").is_err());
    }

    #[test]
    fn an_array_is_read_item_by_item() {
        let read = |text: &str| {
            let mut items = Vec::new();
            let whole = each_item(text.as_bytes(), |item| {
                items.push(item);
                ControlFlow::Continue(())
            });
            (whole.is_some(), items)
        };
        assert_eq!(read(" [] "), (true, vec![]));
        assert_eq!(read(r#"[{"label": "a ] , \" }"}, [1, 2] ,3]"#), (true, vec![json!({"label": "a ] , \" }"}), json!([1, 2]), json!(3)]));
        assert_eq!(read(r#"[{"a": 1}, {"a""#), (false, vec![json!({"a": 1})]));
        assert!(!read(r#"{"a": 1}"#).0);
        let mut taken = 0;
        assert!(each_item("[1,2,3".as_bytes(), |_| {
            taken += 1;
            ControlFlow::Break(())
        })
        .is_some());
        assert_eq!(taken, 1);
    }
}
