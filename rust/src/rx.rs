// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! TALLY IN: the node's one IS-07 receiver. It takes the IS-07 source of another node.
//!
//! IS-05 connects it (PATCH staged, activate_immediate), or a pick on the face does. It subscribes over the sender's
//! WebSocket, sends health each 5 s, and shows the state as it comes.
//!
//! Why it is a separate file: it is the receiving side of IS-07. conn.rs calls follow() after each activation; lib.rs
//! and plugin.rs call status() and pick(). WILD (the list of other senders) is in wild.rs; this file re-exports it.

use serde_json::{json, Value};
use std::io::ErrorKind;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tungstenite::{Error, Message};

pub use crate::wild::{run_wild, wild};

/// The state of TALLY IN: what is active, the connection, and the last value received.
///
/// Why: status() shows it, and the receive thread writes it.
#[derive(Default, Clone)]
struct Rx {
    /// What is active (the IS-05 receiver's active, conn.rs).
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
fn rx() -> &'static Mutex<Rx> {
    static R: OnceLock<Mutex<Rx>> = OnceLock::new();
    R.get_or_init(|| Mutex::new(Rx::default()))
}

/// The number of the current connection. Why: a new connection makes the old thread stop.
static GEN: AtomicU64 = AtomicU64::new(0);

/// Gives the time of the last activation. Why: node.rs gives the receiver this version.
pub fn since() -> f64 {
    rx().lock().unwrap().since
}

/// Gives TALLY IN's state for GET /api/is07 and the devices list. Why: the face shows what TALLY IN takes.
pub fn status() -> Value {
    let r = rx().lock().unwrap();
    let tp = &r.active["transport_params"][0];
    json!({"sender_id": r.active["sender_id"], "active": r.active["master_enable"].as_bool().unwrap_or(false), "connection_uri": tp["connection_uri"],
           "source_id": tp["ext_is_07_source_id"], "connected": r.connected, "label": r.label, "value": r.value,
           "event_type": r.event_type, "at": r.at, "error": r.error, "received": r.received})
}

/// Follows a change of TALLY IN's active (an IS-05 activation): connects to the new sender, or lets go.
///
/// Why: conn.rs calls it after each activation of the receiver.
pub fn follow(active: &Value) {
    let mut r = rx().lock().unwrap();
    r.active = active.clone();
    r.since = wbs_common::now_f64();
    let g = GEN.fetch_add(1, Ordering::SeqCst) + 1;
    r.connected = false;
    r.error = None;
    r.value = Value::Null;
    r.received = 0;
    let tp = active["transport_params"][0].clone();
    if active["master_enable"].as_bool().unwrap_or(false) && tp["connection_uri"].is_string() {
        std::thread::Builder::new().name("is07-tally-in".into()).spawn(move || receive(g, tp)).ok();
    }
}

/// Applies the face's pick {sender_id, connection_uri, source_id, rest} (null: off) as an immediate IS-05 activation.
///
/// Why: a pick on the face and a PATCH from a controller go through the same IS-05 path.
pub fn pick(d: &Value) -> Result<Value, String> {
    let id = crate::node::receiver_id();
    let body = if d.is_null() {
        json!({"sender_id": null, "master_enable": false, "activation": {"mode": "activate_immediate"}})
    } else {
        json!({"sender_id": d["sender_id"], "master_enable": true, "activation": {"mode": "activate_immediate"},
               "transport_params": [{"connection_uri": d["connection_uri"], "ext_is_07_source_id": d["source_id"], "ext_is_07_rest_api_url": d["rest"]}]})
    };
    let (code, v) = crate::conn::patch(&id, crate::conn::Kind::Rx, "", &body);
    if code < 300 { Ok(v) } else { Err(v["error"].as_str().unwrap_or("refused").to_string()) }
}

/// Changes the state only when connection `g` is still the current one. Why: an old thread must not write.
fn note(g: u64, f: impl FnOnce(&mut Rx)) {
    if GEN.load(Ordering::SeqCst) == g {
        f(&mut rx().lock().unwrap());
    }
}

/// Makes the HTTP agent (2 s time limit). Why: the receive thread and WILD read Events APIs with it.
pub(crate) fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout(Duration::from_secs(2)).build()
}

/// The receive thread of connection `g`: subscribe, send health each 5 s, take each state. When the connection
/// drops, it connects again after 5 s.
///
/// Why: follow() starts it for each new active sender.
fn receive(g: u64, tp: Value) {
    let uri = tp["connection_uri"].as_str().unwrap_or("").to_string();
    let src = tp["ext_is_07_source_id"].as_str().unwrap_or("").to_string();
    // Read the state from the Events API first, so that TALLY IN is in step from the start.
    if let Some(rest) = tp["ext_is_07_rest_api_url"].as_str() {
        let rest = rest.trim_end_matches('/');
        if let Ok(s) = get_json(&agent(), &format!("{rest}/state")).ok_or(()) {
            note(g, |r| {
                r.value = crate::value_of(&s["payload"]);
                r.event_type = s["event_type"].as_str().unwrap_or("").into();
                r.at = wbs_common::now_f64();
            });
        }
    }
    while GEN.load(Ordering::SeqCst) == g && !wbs_common::is_shutting_down() {
        if uri.is_empty() || src.is_empty() {
            note(g, |r| r.error = Some("no connection_uri / ext_is_07_source_id".into()));
            return;
        }
        match tungstenite::connect(uri.as_str()) {
            Ok((mut ws, _)) => {
                if let tungstenite::stream::MaybeTlsStream::Plain(s) = ws.get_mut() {
                    let _ = s.set_read_timeout(Some(Duration::from_millis(200)));
                }
                note(g, |r| { r.connected = true; r.error = None; });
                let sub = json!({"command": "subscription", "sources": [src]}).to_string();
                let mut ok = ws.send(Message::text(sub)).is_ok();
                let mut health = Instant::now() - Duration::from_secs(5);
                while ok && GEN.load(Ordering::SeqCst) == g && !wbs_common::is_shutting_down() {
                    if health.elapsed() >= Duration::from_secs(5) {
                        health = Instant::now();
                        let h = json!({"command": "health", "timestamp": crate::tai(wbs_common::now_f64())}).to_string();
                        ok = ws.send(Message::text(h)).is_ok();
                    }
                    match ws.read() {
                        Ok(Message::Text(t)) => {
                            let Ok(m) = serde_json::from_str::<Value>(t.as_str()) else { continue };
                            match m["message_type"].as_str() {
                                Some("state") if m["identity"]["source_id"] == src.as_str() => note(g, |r| {
                                    r.value = crate::value_of(&m["payload"]);
                                    r.event_type = m["event_type"].as_str().unwrap_or("").into();
                                    r.at = wbs_common::now_f64();
                                    r.received += 1;
                                }),
                                Some("shutdown") | Some("reboot") => note(g, |r| r.error = Some(format!("the sender said {}", m["message_type"].as_str().unwrap_or("")))),
                                _ => {}
                            }
                        }
                        Ok(Message::Close(_)) => ok = false,
                        Ok(_) => {}
                        Err(Error::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                        Err(_) => ok = false,
                    }
                }
                let _ = ws.close(None);
                note(g, |r| r.connected = false);
            }
            Err(e) => note(g, |r| { r.connected = false; r.error = Some(e.to_string()); }),
        }
        std::thread::sleep(Duration::from_secs(5));
    }
}

/// The most bytes get_json() reads of one answer. Why: Tap #37, a node listing thousands of senders.
const GET_LIMIT: u64 = 2 * 1024 * 1024;

/// Gets one URL as JSON, or None (also when the answer is over GET_LIMIT). Why: the receive thread and WILD read
/// Events and NMOS APIs with it.
pub(crate) fn get_json(a: &ureq::Agent, url: &str) -> Option<Value> {
    use std::io::Read;
    let mut buf = Vec::new();
    a.get(url).call().ok()?.into_reader().take(GET_LIMIT + 1).read_to_end(&mut buf).ok()?;
    if buf.len() as u64 > GET_LIMIT {
        return None;
    }
    serde_json::from_slice(&buf).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pick_is_an_is05_activation_and_null_lets_go() {
        let s = "11111111-2222-5333-8444-555555555555";
        pick(&json!({"sender_id": s, "connection_uri": "ws://127.0.0.1:1/x", "source_id": "abc", "rest": null})).unwrap();
        assert_eq!(status()["sender_id"], s);
        assert_eq!(status()["source_id"], "abc");
        assert!(pick(&json!({"sender_id": "nope", "connection_uri": "ws://x/"})).is_err());
        pick(&Value::Null).unwrap();
        assert_eq!(status()["active"], false);
    }
}
