// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The node's HTTP (Hypertext Transfer Protocol) 1.1 listener on :9013: one small server for the IS-04, IS-05 and IS-07
//! APIs (Application Programming Interfaces) and the WebSocket.
//!
//! A WebSocket upgrade goes to websocket.rs on the raw socket, so that websocket.rs can read with a time limit and write in
//! between.
//!
//! Why it is a separate file: the listener is the HTTP transport alone. node.rs answers the requests (get(), patch(),
//! post()) and re-exports serve(); lib.rs calls node::serve().

use serde_json::json;
use std::io::{Read};
use std::net::{IpAddr, TcpListener, TcpStream};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use wbs_common::limit::{ConnectionLimit, MAXIMUM_CONNECTIONS};
use wbs_common::response::Response;
use wbs_common::guard;
use wbs_common::request::{self, HeadError};

use crate::node::{get, patch, port, post, WEBSOCKET_PATH};
use crate::registrar::{browse_registries, registrar, REGISTRY_TYPES};

/// Serves the node and starts its registrar, one time. Gives the port, or None when the port is taken.
///
/// Why: lib.rs start() calls it (as node::serve) when the node serves.
pub fn serve() -> Option<u16> {
    static SERVED_PORT: OnceLock<Option<u16>> = OnceLock::new();
    *SERVED_PORT.get_or_init(|| {
        let node_port = port();
        // every interface only where the profile's firewall opens :9013 (linux/tap-ports.tsv, Tap #83)
        let ip = wbs_common::profile::bind_ip("nmos-is07", Some("WBS_IS07_LIVE"));
        match TcpListener::bind((ip, node_port)) {
            Ok(listener) => {
                std::thread::Builder::new().name("is07-node".into()).spawn(move || {
                    // each WebSocket subscriber holds a place while it is connected
                    ConnectionLimit::new("IS-07", MAXIMUM_CONNECTIONS).serve(listener, "is07-conn", connection);
                }).ok();
                wbs_log::information("IS-07", &format!("NMOS node on {ip}:{node_port} (IS-04 v1.3, IS-05 v1.1, IS-07 v1.0 WebSocket {WEBSOCKET_PATH})"));
                std::thread::Builder::new().name("is07-registrar".into()).spawn(registrar).ok();
                for service_type in REGISTRY_TYPES {
                    std::thread::Builder::new().name("is07-registries".into()).spawn(move || browse_registries(service_type)).ok();
                }
                Some(node_port)
            }
            Err(error) => {
                wbs_log::warn("IS-07", &format!("node off: :{node_port}: {error}"));
                None
            }
        }
    })
}

/// The longest time for the head of the first request. Why: a caller that sends a part of it and waits holds one of the
/// places of the node.
const HEAD_TIME: Duration = Duration::from_secs(5);

/// Serves one HTTP connection, request by request, until it closes. A WebSocket upgrade becomes an IS-07 WebSocket.
///
/// Why: serve() starts one thread with it for each connection.
fn connection(stream: TcpStream) {
    let peer = stream.peer_addr().ok().map(|address| address.ip());
    connection_from(stream, peer);
}

/// `connection`, with the caller's address given. Why: a test gives an address of another machine.
fn connection_from(mut stream: TcpStream, peer: Option<IpAddr>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    // A caller that never reads must not hold its place for ever (its WebSocket too).
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let start = Instant::now();
    // Peek at the head. Leave a WebSocket's handshake for tungstenite to read.
    let mut peeked = vec![0u8; 16384];
    let head = loop {
        let byte_count = match stream.peek(&mut peeked) {
            Ok(0) | Err(_) => return,
            Ok(byte_count) => byte_count,
        };
        if let Some(head_end) = peeked[..byte_count].windows(4).position(|window| window == b"\r\n\r\n") {
            break String::from_utf8_lossy(&peeked[..head_end]).to_string();
        }
        // A part of a head stays in the socket, so each peek gives it again at once: the time ends the wait.
        if byte_count == peeked.len() || start.elapsed() > HEAD_TIME {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let lower = head.to_ascii_lowercase();
    if lower.contains("upgrade: websocket") {
        crate::websocket::serve(stream);
        return;
    }
    let mut reader = std::io::BufReader::new(match stream.try_clone() { Ok(clone) => clone, Err(_) => return });
    loop {
        // Read the head: at most 64 kibibytes, with wbs_common's reader (Tap #76).
        let head = match request::read_head(&mut reader) {
            Ok(head) => head,
            Err(HeadError::TooLarge) => return request::refuse_too_large(&mut stream),
            Err(HeadError::Closed) => return,
        };
        let (method, url) = (head.method.clone(), head.target.clone());
        let header = |name: &str| head.header(name).map(String::from);
        let length: usize = head.content_length().min(1 << 20);
        let close = !head.keep_alive();
        let mut body = vec![0u8; length];
        if length > 0 && reader.read_exact(&mut body).is_err() {
            return;
        }
        let body = String::from_utf8_lossy(&body).to_string();
        let error = |code: u16, message: &str| (code, "application/json", json!({"code": code, "error": message, "debug": null}).to_string());
        let (status, content_type, text) = match method.as_str() {
            "OPTIONS" => (200, "text/plain", String::new()),
            "GET" | "HEAD" => get(&url).unwrap_or_else(|| error(404, "not found")),
            // Reads are open to every page, as the specification requires; writes are not (wbs_common::guard, "The node
            // ports", gives the reasons). While `WBS_CONTROL_PEERS` is set, a write needs an allowed address or a token.
            "PATCH" | "POST" if !guard::control_write_allowed(peer, header("authorization").as_deref()) => error(403, guard::CONTROL_PEER_REFUSAL),
            "PATCH" | "POST" if !guard::node_may_write(header("origin").as_deref(), header("host").as_deref(), guard::policy()) => {
                let peer = stream.peer_addr().map(|address| address.ip().to_string()).unwrap_or_default();
                guard::log_refusal(&format!("origin {}", header("origin").unwrap_or_default()), &method, &format!("{url} on the IS-07 port"), &peer);
                error(403, "this web page may not write (WBS_ALLOW_ORIGINS)")
            }
            "PATCH" => patch(&url, &body).unwrap_or_else(|| error(if get(&url).is_some() { 405 } else { 404 }, "not found")),
            "POST" => post(&url, &body).unwrap_or_else(|| error(if get(&url).is_some() { 405 } else { 404 }, "method not allowed")),
            "PUT" | "DELETE" => error(if get(&url).is_some() { 405 } else { 404 }, "method not allowed"),
            _ => error(400, "bad request"),
        };
        let sent = Response::new(status)
            .header("Content-Type", content_type)
            .header("Content-Length", text.len())
            .header("Access-Control-Allow-Origin", "*")
            .header("Access-Control-Allow-Methods", "GET, PUT, POST, PATCH, HEAD, OPTIONS, DELETE")
            .header("Access-Control-Allow-Headers", "Content-Type, Authorization")
            .lines(if close { "Connection: close\r\n" } else { "" })
            .send(&mut stream, if method == "HEAD" { b"" } else { text.as_bytes() });
        if !sent {
            return;
        }
        if close {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A caller that sends one byte and waits loses its place, and a caller that never reads has a time limit.
    #[test]
    fn a_silent_caller_loses_its_place() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut caller = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (served, _) = listener.accept().unwrap();
        let socket = served.try_clone().unwrap();
        let place = std::thread::spawn(move || connection(served));
        caller.write_all(b"G").unwrap();
        let started = Instant::now();
        while !place.is_finished() && started.elapsed() < HEAD_TIME * 3 {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(place.is_finished(), "the place is still held after {:?}", started.elapsed());
        assert!(socket.write_timeout().unwrap().is_some());
    }
    use std::io::Write;
    use crate::ids_of;
    use serde_json::Value;

    /// A foreign page reads the node with `*` (the specification), and its PATCH and POST change nothing; a program and
    /// a Ward-Beck page write.
    #[test]
    fn a_foreign_page_reads_and_does_not_write() {
        crate::set("test/cors/ON", "CORS ON", "TEST", json!(false), "xtm");
        let sender_id = ids_of("test/cors/ON").2;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                std::thread::spawn(move || connection(stream));
            }
        });
        let ask = |method: &str, path: &str, origin: Option<&str>, body: &str| -> String {
            let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
            let origin_line = origin.map(|origin| format!("Origin: {origin}\r\n")).unwrap_or_default();
            write!(stream, "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{origin_line}Connection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).unwrap();
            answer
        };
        let staged = format!("/x-nmos/connection/v1.1/single/senders/{sender_id}/staged");
        let off = r#"{"master_enable": false, "activation": {"mode": "activate_immediate"}}"#;
        let evil = Some("https://evil.example");
        for answer in [ask("GET", &staged, evil, ""), ask("OPTIONS", &staged, evil, "")] {
            assert!(answer.starts_with("HTTP/1.1 200") && answer.contains("Access-Control-Allow-Origin: *"), "{answer}");
        }
        for answer in [ask("PATCH", &staged, evil, off), ask("PATCH", &staged, Some("null"), off), ask("POST", "/x-nmos/connection/v1.1/bulk/senders", evil, "[]")] {
            assert!(answer.starts_with("HTTP/1.1 403") && answer.contains("Access-Control-Allow-Origin: *"), "{answer}");
        }
        for origin in [None, Some("https://xtm.wbsps.ca")] {
            let answer = ask("PATCH", &staged, origin, off);
            assert!(answer.starts_with("HTTP/1.1 200"), "{origin:?}: {answer}");
        }
    }

    /// The WebSocket upgrade: a foreign page, a sandboxed frame and a rebound name get 403; a program, a Ward-Beck page
    /// and a client that sends the node's own address subscribe.
    #[test]
    fn a_foreign_page_gets_no_websocket() {
        use tungstenite::client::IntoClientRequest;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                std::thread::spawn(move || connection(stream));
            }
        });
        let open = |origin: Option<&str>, host: Option<&str>| {
            let mut request = format!("ws://127.0.0.1:{port}{WEBSOCKET_PATH}").into_client_request().unwrap();
            if let Some(origin) = origin {
                request.headers_mut().insert("Origin", origin.parse().unwrap());
            }
            if let Some(host) = host {
                request.headers_mut().insert("Host", host.parse().unwrap());
            }
            tungstenite::client(request, TcpStream::connect(("127.0.0.1", port)).unwrap()).map(|_| ()).map_err(|error| error.to_string())
        };
        let own = format!("http://127.0.0.1:{port}");
        for origin in [None, Some("https://xtm.wbsps.ca"), Some(own.as_str())] {
            assert_eq!(open(origin, None), Ok(()), "{origin:?}");
        }
        for (origin, host) in [("https://evil.example", None), ("null", None), ("http://evil.example:9013", Some("evil.example:9013"))] {
            let error = open(Some(origin), host).expect_err(origin);
            assert!(error.contains("403"), "{origin}: {error}");
        }
    }

    /// With WBS_CONTROL_PEERS set, a PATCH or a bulk POST from an address that is not listed (and with no token) gets
    /// 403; a GET still answers, and a listed address writes.
    #[test]
    fn an_unlisted_address_reads_and_does_not_write() {
        crate::set("test/peers/ON", "PEERS ON", "TEST", json!(false), "xtm");
        let sender_id = ids_of("test/peers/ON").2;
        wbs_common::guard::set_control_peers(Some("192.0.2.10"));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let ask = |peer: &str, method: &str, path: &str, body: &str| -> String {
            let peer: IpAddr = peer.parse().unwrap();
            let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
            let (served, _) = listener.accept().unwrap();
            std::thread::spawn(move || connection_from(served, Some(peer)));
            write!(stream, "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).unwrap();
            answer
        };
        let staged = format!("/x-nmos/connection/v1.1/single/senders/{sender_id}/staged");
        let off = r#"{"master_enable": false, "activation": {"mode": "activate_immediate"}}"#;
        for answer in [ask("192.0.2.99", "PATCH", &staged, off), ask("192.0.2.99", "POST", "/x-nmos/connection/v1.1/bulk/senders", "[]")] {
            assert!(answer.starts_with("HTTP/1.1 403") && answer.contains("WBS_CONTROL_PEERS"), "{answer}");
        }
        assert!(ask("192.0.2.99", "GET", &staged, "").starts_with("HTTP/1.1 200"));
        for allowed in ["192.0.2.10", "127.0.0.1"] {
            let answer = ask(allowed, "PATCH", &staged, off);
            assert!(answer.starts_with("HTTP/1.1 200"), "{allowed}: {answer}");
        }
        wbs_common::guard::set_control_peers(None);
    }

    /// A 1 mebibyte header line gets 431 or a close, on the first request and on a kept-alive one; the node still answers
    /// (Tap #76).
    #[test]
    fn a_huge_head_is_refused() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                std::thread::spawn(move || connection(stream));
            }
        });
        let mut big = b"GET /x-nmos/ HTTP/1.1\r\nX-Big: ".to_vec();
        big.extend(std::iter::repeat_n(b'a', 1 << 20));
        let mut second = b"GET /x-nmos/ HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n".to_vec();
        second.extend_from_slice(&big);
        for (case, request_bytes) in [(0, big), (1, second)] {
            let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let _ = stream.write_all(&request_bytes);
            let mut out = Vec::new();
            let _ = stream.read_to_end(&mut out);
            let answer = String::from_utf8_lossy(&out);
            // The kept-alive case first gets the 200 of its first request. The 431 may be lost to the reset of a close
            // with bytes unread: then the answer ends there, and the reset may cut even the 200's body short.
            let rest = if case == 1 {
                let (answer_head, answer_body) = answer.split_once("\r\n\r\n").unwrap_or_else(|| panic!("{answer}"));
                assert!(answer_head.starts_with("HTTP/1.1 200"), "{answer}");
                let length: usize = answer_head.lines().find_map(|line| line.strip_prefix("Content-Length: ")).unwrap().trim().parse().unwrap();
                answer_body.get(length..).unwrap_or("")
            } else {
                answer.as_ref()
            };
            assert!(rest.is_empty() || rest.starts_with("HTTP/1.1 431"), "{answer}");
            assert!(out.len() < 1 << 16, "the answer is small: {}", out.len());
        }
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(stream, "GET /x-nmos/ HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n").unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    }

    /// Over a real socket: the Events API (Application Programming Interface) by HTTP, then a WebSocket subscription that gets the state and a change.
    #[test]
    fn http_and_websocket_on_the_wire() {
        use tungstenite::Message;
        crate::set("test/wire/ON", "WIRE ON", "TEST", json!(false), "xtm");
        let source_id = ids_of("test/wire/ON").0;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                std::thread::spawn(move || connection(stream));
            }
        });
        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(2)).build();
        let type_text = agent.get(&format!("http://127.0.0.1:{port}/x-nmos/events/v1.0/sources/{source_id}/type")).call().unwrap().into_string().unwrap();
        assert_eq!(serde_json::from_str::<Value>(&type_text).unwrap()["type"], "boolean");
        // Keep-alive: a second request on the same agent.
        let sources_text = agent.get(&format!("http://127.0.0.1:{port}/x-nmos/events/v1.0/sources/")).call().unwrap().into_string().unwrap();
        assert!(sources_text.contains(&source_id));
        let (mut socket, _) = tungstenite::connect(format!("ws://127.0.0.1:{port}{WEBSOCKET_PATH}")).unwrap();
        socket.send(Message::text(json!({"command": "subscription", "sources": [source_id]}).to_string())).unwrap();
        // A ping follows each batch of states (follower.rs). The client answers it by itself at its next read.
        let mut pings = 0;
        let mut next_text = |socket: &mut tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<TcpStream>>| loop {
            match socket.read().unwrap() {
                Message::Text(text) => break text.to_string(),
                Message::Ping(_) => pings += 1,
                _ => {}
            }
        };
        let first: Value = serde_json::from_str(&next_text(&mut socket)).unwrap();
        assert_eq!(first["payload"]["value"], false);
        std::thread::sleep(Duration::from_millis(150));
        crate::set("test/wire/ON", "WIRE ON", "TEST", json!(true), "xtm");
        let next: Value = serde_json::from_str(&next_text(&mut socket)).unwrap();
        assert_eq!(next["message_type"], "state");
        assert_eq!(next["identity"]["source_id"], source_id.as_str());
        assert_eq!(next["payload"]["value"], true);
        socket.send(Message::text(r#"{"command": "health", "timestamp": "5:0"}"#)).unwrap();
        let health: Value = serde_json::from_str(&next_text(&mut socket)).unwrap();
        assert_eq!(health["message_type"], "health");
        // The pongs went back with these reads: the change is received, as `taken`, by this connection.
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let receiver_of = || crate::receipts::receipts(Some("test/wire/ON"))["tallies"][0]["receivers"][0].clone();
        while receiver_of()["state"] != "received" && std::time::Instant::now() < deadline {
            let _ = socket.send(Message::text(r#"{"command": "health", "timestamp": "6:0"}"#));
            let _ = next_text(&mut socket);
            std::thread::sleep(Duration::from_millis(50));
        }
        let receiver = receiver_of();
        assert_eq!((&receiver["state"], &receiver["proof"], &receiver["value"]), (&json!("received"), &json!("taken"), &json!(true)), "{receiver}");
        assert!(receiver["name"].as_str().unwrap().starts_with("websocket-127-0-0-1"));
        assert!(pings >= 2, "a ping after the first state and one after the change: {pings}");
        // A close message leaves the book.
        socket.close(None).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !crate::receipts::receipts(Some("test/wire/ON"))["tallies"].as_array().unwrap().is_empty() && std::time::Instant::now() < deadline {
            let _ = socket.read();
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(crate::receipts::receipts(Some("test/wire/ON"))["tallies"].as_array().unwrap().is_empty(), "the receiver left");

    }
}
