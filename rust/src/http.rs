// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The node's HTTP/1.1 listener on :9013: one small server for the IS-04, IS-05 and IS-07 APIs and the WebSocket.
//!
//! A WebSocket upgrade goes to wsock.rs on the raw socket, so that wsock.rs can read with a time limit and write in
//! between.
//!
//! Why it is a separate file: the listener is the HTTP transport alone. node.rs answers the requests (get(), patch(),
//! post()) and re-exports serve(); lib.rs calls node::serve().

use serde_json::json;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::OnceLock;
use std::time::Duration;
use wbs_common::guard;
use wbs_common::request::{self, HeadError};

use crate::node::{get, patch, port, post, WS_PATH};
use crate::registrar::{browse_registries, registrar, REGISTRY_TYPES};

/// Serves the node and starts its registrar, one time. Gives the port, or None when the port is taken.
///
/// Why: lib.rs start() calls it (as node::serve) when the node serves.
pub fn serve() -> Option<u16> {
    static S: OnceLock<Option<u16>> = OnceLock::new();
    *S.get_or_init(|| {
        let p = port();
        // every interface only where the profile's firewall opens :9013 (linux/tap-ports.tsv, Tap #83)
        let ip = wbs_common::profile::bind_ip("nmos-is07", Some("WBS_IS07_LIVE"));
        match TcpListener::bind((ip, p)) {
            Ok(l) => {
                std::thread::Builder::new().name("is07-node".into()).spawn(move || {
                    for c in l.incoming().flatten() {
                        std::thread::Builder::new().name("is07-conn".into()).spawn(move || connection(c)).ok();
                    }
                }).ok();
                wbs_log::info("IS-07", &format!("NMOS node on {ip}:{p} (IS-04 v1.3, IS-05 v1.1, IS-07 v1.0 WebSocket {WS_PATH})"));
                std::thread::Builder::new().name("is07-registrar".into()).spawn(registrar).ok();
                for ty in REGISTRY_TYPES {
                    std::thread::Builder::new().name("is07-registries".into()).spawn(move || browse_registries(ty)).ok();
                }
                Some(p)
            }
            Err(e) => {
                wbs_log::warn("IS-07", &format!("node off: :{p}: {e}"));
                None
            }
        }
    })
}

/// Serves one HTTP connection, request by request, until it closes. A WebSocket upgrade becomes an IS-07 WebSocket.
///
/// Why: serve() starts one thread with it for each connection.
fn connection(mut c: TcpStream) {
    let _ = c.set_read_timeout(Some(Duration::from_secs(30)));
    // Peek at the head. Leave a WebSocket's handshake for tungstenite to read.
    let mut buf = vec![0u8; 16384];
    let head = loop {
        let n = match c.peek(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => n,
        };
        if let Some(i) = buf[..n].windows(4).position(|w| w == b"\r\n\r\n") {
            break String::from_utf8_lossy(&buf[..i]).to_string();
        }
        if n == buf.len() {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let lower = head.to_ascii_lowercase();
    if lower.contains("upgrade: websocket") {
        crate::wsock::serve(c);
        return;
    }
    let mut r = std::io::BufReader::new(match c.try_clone() { Ok(x) => x, Err(_) => return });
    loop {
        // Read the head: at most 64 KiB, with wbs_common's reader (Tap #76).
        let head = match request::read_head(&mut r) {
            Ok(h) => h,
            Err(HeadError::TooLarge) => return request::refuse_too_large(&mut c),
            Err(HeadError::Closed) => return,
        };
        let (method, url) = (head.method.clone(), head.target.clone());
        let hdr = |name: &str| head.header(name).map(String::from);
        let len: usize = head.content_length().min(1 << 20);
        let close = !head.keep_alive();
        let mut body = vec![0u8; len];
        if len > 0 && r.read_exact(&mut body).is_err() {
            return;
        }
        let body = String::from_utf8_lossy(&body).to_string();
        let err = |code: u16, msg: &str| (code, "application/json", json!({"code": code, "error": msg, "debug": null}).to_string());
        let (status, ctype, text) = match method.as_str() {
            "OPTIONS" => (200, "text/plain", String::new()),
            "GET" | "HEAD" => get(&url).unwrap_or_else(|| err(404, "not found")),
            // Reads are open to every page, as the specification requires; writes are not (wbs_common::guard, "The node
            // ports", gives the reasons).
            "PATCH" | "POST" if !guard::node_may_write(hdr("origin").as_deref(), hdr("host").as_deref(), guard::policy()) => {
                let peer = c.peer_addr().map(|a| a.ip().to_string()).unwrap_or_default();
                guard::log_refusal(&format!("origin {}", hdr("origin").unwrap_or_default()), &method, &format!("{url} on the IS-07 port"), &peer);
                err(403, "this web page may not write (WBS_ALLOW_ORIGINS)")
            }
            "PATCH" => patch(&url, &body).unwrap_or_else(|| err(if get(&url).is_some() { 405 } else { 404 }, "not found")),
            "POST" => post(&url, &body).unwrap_or_else(|| err(if get(&url).is_some() { 405 } else { 404 }, "method not allowed")),
            "PUT" | "DELETE" => err(if get(&url).is_some() { 405 } else { 404 }, "method not allowed"),
            _ => err(400, "bad request"),
        };
        let reason = match status { 200 => "OK", 202 => "Accepted", 400 => "Bad Request", 403 => "Forbidden", 404 => "Not Found", 405 => "Method Not Allowed", 423 => "Locked", _ => "" };
        let out = format!(
            "HTTP/1.1 {status} {reason}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, PUT, POST, PATCH, HEAD, OPTIONS, DELETE\r\nAccess-Control-Allow-Headers: Content-Type\r\n{}\r\n",
            text.len(),
            if close { "Connection: close\r\n" } else { "" }
        );
        if c.write_all(out.as_bytes()).is_err() || (method != "HEAD" && c.write_all(text.as_bytes()).is_err()) {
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
    use crate::ids_of;
    use serde_json::Value;

    /// A foreign page reads the node with `*` (the specification), and its PATCH and POST change nothing; a program and
    /// a Ward-Beck page write.
    #[test]
    fn a_foreign_page_reads_and_does_not_write() {
        crate::set("test/cors/ON", "CORS ON", "TEST", json!(false), "xtm");
        let snd = ids_of("test/cors/ON").2;
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                std::thread::spawn(move || connection(c));
            }
        });
        let ask = |method: &str, path: &str, origin: Option<&str>, body: &str| -> String {
            let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
            let o = origin.map(|o| format!("Origin: {o}\r\n")).unwrap_or_default();
            write!(s, "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{o}Connection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
            let mut t = String::new();
            s.read_to_string(&mut t).unwrap();
            t
        };
        let staged = format!("/x-nmos/connection/v1.1/single/senders/{snd}/staged");
        let off = r#"{"master_enable": false, "activation": {"mode": "activate_immediate"}}"#;
        let evil = Some("https://evil.example");
        for a in [ask("GET", &staged, evil, ""), ask("OPTIONS", &staged, evil, "")] {
            assert!(a.starts_with("HTTP/1.1 200") && a.contains("Access-Control-Allow-Origin: *"), "{a}");
        }
        for a in [ask("PATCH", &staged, evil, off), ask("PATCH", &staged, Some("null"), off), ask("POST", "/x-nmos/connection/v1.1/bulk/senders", evil, "[]")] {
            assert!(a.starts_with("HTTP/1.1 403") && a.contains("Access-Control-Allow-Origin: *"), "{a}");
        }
        for o in [None, Some("https://xtm.wbsps.ca")] {
            let a = ask("PATCH", &staged, o, off);
            assert!(a.starts_with("HTTP/1.1 200"), "{o:?}: {a}");
        }
    }

    /// A 1 MiB header line gets 431 or a close, on the first request and on a kept-alive one; the node still answers
    /// (Tap #76).
    #[test]
    fn a_huge_head_is_refused() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                std::thread::spawn(move || connection(c));
            }
        });
        let mut big = b"GET /x-nmos/ HTTP/1.1\r\nX-Big: ".to_vec();
        big.extend(std::iter::repeat_n(b'a', 1 << 20));
        let mut second = b"GET /x-nmos/ HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n".to_vec();
        second.extend_from_slice(&big);
        for (n, req) in [(0, big), (1, second)] {
            let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let _ = s.write_all(&req);
            let mut out = Vec::new();
            let _ = s.read_to_end(&mut out);
            let a = String::from_utf8_lossy(&out);
            // The kept-alive case first gets the 200 of its first request. The 431 may be lost to the reset of a close
            // with bytes unread: then the answer ends there, and the reset may cut even the 200's body short.
            let rest = if n == 1 {
                let (h, b) = a.split_once("\r\n\r\n").unwrap_or_else(|| panic!("{a}"));
                assert!(h.starts_with("HTTP/1.1 200"), "{a}");
                let len: usize = h.lines().find_map(|l| l.strip_prefix("Content-Length: ")).unwrap().trim().parse().unwrap();
                b.get(len..).unwrap_or("")
            } else {
                a.as_ref()
            };
            assert!(rest.is_empty() || rest.starts_with("HTTP/1.1 431"), "{a}");
            assert!(out.len() < 1 << 16, "the answer is small: {}", out.len());
        }
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(s, "GET /x-nmos/ HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n").unwrap();
        let mut t = String::new();
        s.read_to_string(&mut t).unwrap();
        assert!(t.starts_with("HTTP/1.1 200"), "{t}");
    }

    /// Over a real socket: the Events API by HTTP, then a WebSocket subscription that gets the state and a change.
    #[test]
    fn http_and_websocket_on_the_wire() {
        use tungstenite::Message;
        crate::set("test/wire/ON", "WIRE ON", "TEST", json!(false), "xtm");
        let src = ids_of("test/wire/ON").0;
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                std::thread::spawn(move || connection(c));
            }
        });
        let a = ureq::AgentBuilder::new().timeout(Duration::from_secs(2)).build();
        let t = a.get(&format!("http://127.0.0.1:{port}/x-nmos/events/v1.0/sources/{src}/type")).call().unwrap().into_string().unwrap();
        assert_eq!(serde_json::from_str::<Value>(&t).unwrap()["type"], "boolean");
        // Keep-alive: a second request on the same agent.
        let s = a.get(&format!("http://127.0.0.1:{port}/x-nmos/events/v1.0/sources/")).call().unwrap().into_string().unwrap();
        assert!(s.contains(&src));
        let (mut ws, _) = tungstenite::connect(format!("ws://127.0.0.1:{port}{WS_PATH}")).unwrap();
        ws.send(Message::text(json!({"command": "subscription", "sources": [src]}).to_string())).unwrap();
        let first: Value = serde_json::from_str(ws.read().unwrap().to_text().unwrap()).unwrap();
        assert_eq!(first["payload"]["value"], false);
        std::thread::sleep(Duration::from_millis(150));
        crate::set("test/wire/ON", "WIRE ON", "TEST", json!(true), "xtm");
        let next: Value = serde_json::from_str(ws.read().unwrap().to_text().unwrap()).unwrap();
        assert_eq!(next["message_type"], "state");
        assert_eq!(next["identity"]["source_id"], src.as_str());
        assert_eq!(next["payload"]["value"], true);
        ws.send(Message::text(r#"{"command": "health", "timestamp": "5:0"}"#)).unwrap();
        let h: Value = serde_json::from_str(ws.read().unwrap().to_text().unwrap()).unwrap();
        assert_eq!(h["message_type"], "health");
    }
}
