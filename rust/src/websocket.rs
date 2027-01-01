// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The IS-07 WebSocket (urn:x-nmos:transport:websocket), the sending side. IS-07 is the NMOS (Networked Media Open
//! Specifications) Event and Tally specification.
//!
//! A receiver connects to the senders' connection_uri and sends {"command": "subscription", "sources": [ids]}. It gets
//! the state of each source at once, then each change. The receiver sends `{"command": "health", "timestamp": time}` each
//! 5 s, and gets a health message back. When no health comes for 12 s, the connection closes. A source that IS-05
//! switched off (master_enable false) sends nothing.
//!
//! An unknown web page gets 403 at the upgrade, by the rule of a write on the node ports (wbs_common::guard::node_may_write):
//! CORS (Cross-Origin Resource Sharing) does not cover a WebSocket, so a browser lets every page open one and read it. A
//! receiver that is a program sends no Origin, or the node's own address, and is not refused.
//!
//! Receipts (follower.rs): a numbered ping follows each batch of states, and its pong confirms the batch. The
//! handshake answer has the header `X-WBS-Receipts: 1`, and the command `receipt` says what a receiver has shown.
//!
//! Why it is a separate file: it is the WebSocket transport alone. node.rs accepts the connections and calls serve().

use serde_json::{json, Value};
use std::collections::HashSet;
use std::io::ErrorKind;
use std::net::TcpStream;
use std::time::{Duration, Instant};
use tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tungstenite::http::StatusCode;
use tungstenite::{Error, Message};
use wbs_common::guard;

/// The time without a health command after which the connection closes. Why: IS-07 closes a silent receiver.
const HEALTH_GONE: Duration = Duration::from_secs(12);

/// The number of WebSocket receivers connected now. Why: GET /api/is07 and the devices list show it.
pub static CONNECTED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Answers one command, and gives the messages to send back (none: an empty list). The sources asked for go into `subs`.
///
/// Why: serve() calls it for each text message. A test calls it without a socket.
pub fn command(text: &str, subs: &mut HashSet<String>) -> Vec<String> {
    let Ok(request) = serde_json::from_str::<Value>(text) else { return vec![] };
    match request["command"].as_str() {
        Some("subscription") => {
            *subs = request["sources"].as_array().map(|sources| sources.iter().filter_map(|source| source.as_str().map(String::from)).collect()).unwrap_or_default();
            // Send the state of each source at once, so that the receiver is in step from the start.
            subs.iter().filter_map(|source| crate::find_source(source)).filter(|tally| crate::node::sender_on(&tally.ids().0, false)).map(|tally| crate::outgoing(&tally).state().to_string()).collect()
        }
        Some("health") => {
            let timestamp = request["timestamp"].clone();
            vec![json!({"message_type": "health", "timing": {"origin_timestamp": timestamp, "creation_timestamp": crate::tai(wbs_common::now_seconds())}}).to_string()]
        }
        _ => vec![],
    }
}

/// Serves one WebSocket connection until it closes or goes silent.
///
/// Why: node.rs starts one thread with it for each receiver that connects.
pub fn serve(stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let peer = stream.peer_addr().map(|address| address.to_string()).unwrap_or_default();
    let refused = std::cell::Cell::new(false);
    // The error type of this closure is the one that tungstenite's handshake takes.
    #[allow(clippy::result_large_err)]
    let page_check = |request: &Request, response: Response| -> Result<Response, ErrorResponse> {
        // A header that is not UTF-8 is still a header: it must not count as missing.
        let header = |name: &str| request.headers().get(name).map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned());
        let origin = header("origin");
        if guard::node_may_write(origin.as_deref(), header("host").as_deref(), guard::policy()) {
            // This sender takes receipts (follower.rs): our own receivers then say what they have shown.
            let mut response = response;
            response.headers_mut().insert(crate::follower::HEADER, tungstenite::http::HeaderValue::from_static(crate::follower::HEADER_VALUE));
            return Ok(response);
        }
        refused.set(true);
        guard::log_refusal(&format!("origin {}", origin.unwrap_or_default()), "WebSocket", &format!("{} on the IS-07 port", request.uri().path()), &peer);
        let mut refusal = ErrorResponse::new(Some("this web page may not subscribe (WBS_ALLOW_ORIGINS)".to_string()));
        *refusal.status_mut() = StatusCode::FORBIDDEN;
        Err(refusal)
    };
    let mut socket = match tungstenite::accept_hdr(stream, page_check) {
        Ok(socket) => socket,
        Err(error) => {
            // log_refusal has the line for a refused page, one time for each origin.
            if !refused.get() {
                wbs_log::warn("IS-07", &format!("WebSocket handshake from {peer}: {error}"));
            }
            return;
        }
    };
    let _ = socket.get_ref().set_read_timeout(Some(Duration::from_millis(100)));
    let changes = crate::listen();
    CONNECTED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut subs: HashSet<String> = HashSet::new();
    let mut health = Instant::now();
    // The receiver in the book of the receipts (XTM (Ward-Beck XTM console) issue 451), and how the connection ended.
    let mut follower = crate::follower::Follower::new(&peer);
    wbs_log::information("IS-07", &format!("WebSocket receiver {peer} connected, in the receipts as {}", follower.name()));
    let mut ended_properly = false;
    'connection: loop {
        match socket.read() {
            Ok(Message::Text(text)) => {
                if text.contains("\"health\"") {
                    health = Instant::now();
                }
                let answers = command(text.as_str(), &mut subs);
                follower.command(text.as_str(), &subs);
                for out in answers {
                    follower.sent(&out);
                    if socket.send(Message::text(out)).is_err() {
                        break 'connection;
                    }
                }
            }
            Ok(Message::Pong(payload)) => {
                follower.pong(&payload);
            }
            Ok(Message::Close(_)) => {
                ended_properly = true;
                break;
            }
            Ok(_) => {}
            Err(Error::Io(error)) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => break,
        }
        while let Ok((source_id, message)) = changes.try_recv() {
            if subs.contains(&source_id) && crate::node::sender_on(&source_id, false) {
                follower.sent(message.as_str());
                if socket.send(Message::text(message.as_str())).is_err() {
                    break 'connection;
                }
            }
        }
        // A numbered ping follows each batch of states: its pong is the receipt of the batch.
        if let Some(ping) = follower.ping() {
            if socket.send(Message::Ping(ping.into())).is_err() {
                break 'connection;
            }
        }
        if health.elapsed() > HEALTH_GONE || wbs_common::is_shutting_down() {
            // A shutdown message went through `changes` first (lib.rs shutdown).
            let _ = socket.close(None);
            let _ = socket.flush();
            // The Tap that shuts down leaves properly; a receiver that went silent is lost.
            ended_properly = wbs_common::is_shutting_down();
            break;
        }
    }
    follower.end(ended_properly);
    CONNECTED.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    wbs_log::information("IS-07", &format!("WebSocket receiver {peer} gone"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subscription_sends_the_state_and_health_is_answered() {
        crate::set("test/ws/SIG", "SIG", "TEST", json!(true), "tap");
        let source_id = crate::ids_of("test/ws/SIG").0;
        let mut subs = HashSet::new();
        let out = command(&json!({"command": "subscription", "sources": [source_id]}).to_string(), &mut subs);
        assert!(subs.contains(&source_id));
        let message: Value = serde_json::from_str(&out[0]).unwrap();
        assert_eq!(message["message_type"], "state");
        assert_eq!(message["payload"]["value"], true);
        let health = command(r#"{"command": "health", "timestamp": "1:2"}"#, &mut subs);
        let health: Value = serde_json::from_str(&health[0]).unwrap();
        assert_eq!(health["message_type"], "health");
        assert_eq!(health["timing"]["origin_timestamp"], "1:2");

    }
}
