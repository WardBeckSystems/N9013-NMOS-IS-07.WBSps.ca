// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The IS-07 MQTT (Message Queuing Telemetry Transport) transport (urn:x-nmos:transport:mqtt): a small MQTT 3.1.1
//! client (QoS (Quality of Service) 0).
//!
//! The client connects to the broker that WBS_IS07_MQTT=host[:port] names, or to the one heard on Bonjour
//! (_nmos-mqtt._tcp). It publishes each state RETAINED on x-nmos/events/1.0/{source_id}/{event_type}, so that a
//! receiver that joins late has it at once. On connect, it publishes connection_status {active: true}. When the Tap
//! drops off, the broker publishes the Last Will {active: false}. While the client is connected, each published tally
//! (published.rs) has an MQTT sender beside its WebSocket sender. A tally that is not published has no retained state:
//! the client clears it with an empty retained message.
//!
//! Why it is a separate file: it is the MQTT transport alone. lib.rs starts run(); node.rs lists the MQTT senders.

use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::published::Published;
use crate::Tally;

/// True while the client is connected. Why: node.rs lists the MQTT senders only then.
static CONNECTED: AtomicBool = AtomicBool::new(false);
/// The number of messages published. Why: GET /api/is07 shows it.
static PUBLISHED: AtomicU64 = AtomicU64::new(0);
/// The time when the client last connected or dropped. Why: it is the version of the MQTT senders.
static SINCE: Mutex<f64> = Mutex::new(0.0);
/// The broker heard on Bonjour. Why: broker() uses it when WBS_IS07_MQTT is not set.
static HEARD: Mutex<Option<(String, u16)>> = Mutex::new(None);
/// The last error of a session. Why: GET /api/is07 shows it; the log gets each new error one time.
static ERROR: Mutex<Option<String>> = Mutex::new(None);

/// Tells if the client is connected. Why: the node and the devices list need it.
pub fn connected() -> bool {
    CONNECTED.load(Ordering::Relaxed)
}

/// Gives the time when the client last connected or dropped. Why: node.rs gives the MQTT senders this version.
pub fn since() -> f64 {
    *SINCE.lock().unwrap()
}

/// Gives the broker: WBS_IS07_MQTT, else the one heard on Bonjour. Why: run() connects to it; node.rs shows it.
pub fn broker() -> Option<(String, u16)> {
    if let Ok(setting) = std::env::var("WBS_IS07_MQTT") {
        let setting = setting.trim().trim_start_matches("mqtt://");
        if !setting.is_empty() {
            let (host, port) = setting.rsplit_once(':').map(|(host, port)| (host.to_string(), port.parse().unwrap_or(1883))).unwrap_or((setting.to_string(), 1883));
            return Some((host, port));
        }
    }
    HEARD.lock().unwrap().clone()
}

/// Gives the topic of a tally: x-nmos/events/1.0/{source_id}/{event_type}. Why: IS-07 over MQTT uses this topic.
pub fn topic(tally: &Tally) -> String {
    format!("x-nmos/events/1.0/{}/{}", tally.ids().0, tally.event_type())
}

/// Gives the topic of a source by its id (boolean when the source is not known). Why: IS-05 shows each sender's topic.
pub fn topic_of(source_id: &str) -> String {
    crate::find_source(source_id).map(|tally| topic(&tally)).unwrap_or_else(|| format!("x-nmos/events/1.0/{source_id}/boolean"))
}

/// Gives the node's connection_status topic. Why: the client publishes its state and its Last Will on it.
pub fn status_topic() -> String {
    format!("x-nmos/events/1.0/{}/connection_status", crate::node::node_id())
}

/// Gives the client's state: broker, connected, published, error. Why: GET /api/is07 shows it.
pub fn status() -> Value {
    json!({"broker": broker().map(|(host, port)| format!("{host}:{port}")), "connected": connected(), "published": PUBLISHED.load(Ordering::Relaxed),
           "error": ERROR.lock().unwrap().clone()})
}

/// Writes an MQTT UTF-8 (Unicode Transformation Format, 8-bit) string (2-byte length, then the bytes). Why: each packet
/// uses it.
fn utf8(out: &mut Vec<u8>, text: &str) {
    out.extend_from_slice(&(text.len() as u16).to_be_bytes());
    out.extend_from_slice(text.as_bytes());
}

/// Gives a control packet: its type byte, the remaining length (variable length), and the rest.
///
/// Why: CONNECT and PUBLISH use it.
fn packet(first: u8, rest: &[u8]) -> Vec<u8> {
    let mut out = vec![first];
    let mut remaining = rest.len();
    loop {
        let mut length_byte = (remaining % 128) as u8;
        remaining /= 128;
        if remaining > 0 {
            length_byte |= 0x80;
        }
        out.push(length_byte);
        if remaining == 0 {
            break;
        }
    }
    out.extend_from_slice(rest);
    out
}

/// Gives the CONNECT packet (3.1.1, clean session, a retained Last Will, QoS 0). Why: session() sends it first.
pub fn connect_packet(client: &str, will_topic: &str, will: &str, keepalive: u16) -> Vec<u8> {
    let mut body = Vec::new();
    utf8(&mut body, "MQTT");
    body.push(4); // 3.1.1.
    body.push(0x02 | 0x04 | 0x20); // Clean session, will, will retain (QoS 0).
    body.extend_from_slice(&keepalive.to_be_bytes());
    utf8(&mut body, client);
    utf8(&mut body, will_topic);
    utf8(&mut body, will);
    packet(0x10, &body)
}

/// Gives a PUBLISH packet (QoS 0). Why: session() publishes each state with it.
pub fn publish_packet(topic: &str, payload: &str, retain: bool) -> Vec<u8> {
    let mut body = Vec::new();
    utf8(&mut body, topic);
    body.extend_from_slice(payload.as_bytes());
    packet(0x30 | if retain { 1 } else { 0 }, &body)
}

/// Gives the connection_status message. Why: the client publishes {active: true}; the Last Will is {active: false}.
fn status_message(active: bool) -> String {
    json!({"message_type": "connection_status", "active": active}).to_string()
}

/// Browses _nmos-mqtt._tcp, and keeps the last broker heard. Why: an NMOS (Networked Media Open Specifications) broker announces itself on Bonjour.
fn browse() {
    // Local only (Tap #9): no Bonjour browse.
    if !wbs_common::profile::receive() {
        return;
    }
    let Some(daemon) = crate::node::mdns() else { return };
    let Ok(events) = daemon.browse("_nmos-mqtt._tcp.local.") else { return };
    while let Ok(event) = events.recv() {
        if let mdns_sd::ServiceEvent::ServiceResolved(service) = event {
            if let Some(ip) = service.get_addresses_v4().into_iter().find(|address| !address.is_loopback()) {
                let heard = (ip.to_string(), service.get_port());
                wbs_log::information("IS-07", &format!("MQTT broker heard: {}:{}", heard.0, heard.1));
                *HEARD.lock().unwrap() = Some(heard);
            }
        }
    }
}

/// Sets the connected flag, and the time when it changed. Why: the MQTT senders' version follows each change.
fn set_connected(on: bool) {
    if CONNECTED.swap(on, Ordering::Relaxed) != on {
        *SINCE.lock().unwrap() = wbs_common::now_seconds();
    }
}

/// Gives the retained messages (topic, payload) that bring the broker in step with the published set: the state of a
/// tally newly published, an empty payload (which clears the retained state) of one not published. `told` holds what
/// the broker was told of each path.
///
/// Why: session() calls it on connect, when tallies come and when the published set changes. A tally that was never
/// published here is cleared too, for the broker may keep its state from an earlier run.
fn retained_changes(told: &mut HashMap<String, bool>, tallies: &[Tally], published: &Published) -> Vec<(String, String)> {
    let mut messages = Vec::new();
    for tally in tallies {
        let wanted = published.includes(tally);
        if told.insert(tally.path.clone(), wanted) == Some(wanted) {
            continue;
        }
        if !wanted {
            messages.push((topic(tally), String::new()));
        } else if crate::node::sender_on(&tally.ids().0, true) {
            messages.push((topic(tally), crate::outgoing(tally).state().to_string()));
        }
    }
    messages
}

/// Connects to a broker, publishes each state, then each change until the connection drops.
///
/// Why: run() calls it for each connection. It sends PINGREQ to keep the connection open.
fn session(host: &str, port: u16) -> Result<(), String> {
    let mut stream = TcpStream::connect_timeout(
        &std::net::ToSocketAddrs::to_socket_addrs(&(host, port)).map_err(|error| error.to_string())?.next().ok_or("no address")?,
        Duration::from_secs(3),
    )
    .map_err(|error| error.to_string())?;
    stream.set_read_timeout(Some(Duration::from_secs(3))).ok();
    let client = format!("wbs-is07-{}", crate::host_name());
    stream.write_all(&connect_packet(&client, &status_topic(), &status_message(false), 60)).map_err(|error| error.to_string())?;
    let mut acknowledgement = [0u8; 4];
    stream.read_exact(&mut acknowledgement).map_err(|error| format!("CONNACK: {error}"))?;
    if acknowledgement[0] != 0x20 || acknowledgement[3] != 0 {
        return Err(format!("refused (code {})", acknowledgement[3]));
    }
    stream.set_read_timeout(Some(Duration::from_millis(50))).ok();
    let changes = crate::listen();
    stream.write_all(&publish_packet(&status_topic(), &status_message(true), true)).map_err(|error| error.to_string())?;
    let mut told = HashMap::new();
    // (the published set's revision, the number of tallies) that the broker was last brought in step with.
    let mut in_step = None;
    set_connected(true);
    *ERROR.lock().unwrap() = None;
    wbs_log::information("IS-07", &format!("MQTT broker {host}:{port} connected"));
    let mut ping = Instant::now();
    let mut sink = [0u8; 512];
    loop {
        if wbs_common::is_shutting_down() {
            let _ = stream.write_all(&publish_packet(&status_topic(), &status_message(false), true));
            let _ = stream.write_all(&[0xe0, 0]); // DISCONNECT.
            return Ok(());
        }
        let now = (crate::published::revision(), crate::state().lock().unwrap().tallies.len());
        if in_step != Some(now) {
            in_step = Some(now);
            for (topic, payload) in retained_changes(&mut told, &crate::all(), &crate::published::current()) {
                stream.write_all(&publish_packet(&topic, &payload, true)).map_err(|error| error.to_string())?;
                PUBLISHED.fetch_add(1, Ordering::Relaxed);
            }
        }
        match changes.recv_timeout(Duration::from_millis(500)) {
            Ok((source_id, message)) => {
                if crate::node::sender_on(&source_id, true) {
                    if let Some(tally) = crate::find_source(&source_id).filter(|tally| crate::published::current().includes(tally)) {
                        stream.write_all(&publish_packet(&topic(&tally), &message, true)).map_err(|error| error.to_string())?;
                        PUBLISHED.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(_) => return Err("closed".into()),
        }
        if ping.elapsed() > Duration::from_secs(30) {
            ping = Instant::now();
            stream.write_all(&[0xc0, 0]).map_err(|error| error.to_string())?; // PINGREQ.
        }
        // Read PINGRESP and each other packet from the broker, and drop them.
        match stream.read(&mut sink) {
            Ok(0) => return Err("the broker closed".into()),
            Ok(_) => {}
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => {}
            Err(error) => return Err(error.to_string()),
        }
    }
}

/// The MQTT thread: it connects to a broker when there is one, and again 5 seconds after the connection drops.
///
/// Why: lib.rs start() starts it when the node serves.
pub fn run() {
    static BROWSER_STARTED: OnceLock<()> = OnceLock::new();
    BROWSER_STARTED.get_or_init(|| {
        std::thread::Builder::new().name("is07-mqtt-browse".into()).spawn(browse).ok();
    });
    loop {
        if wbs_common::is_shutting_down() {
            return;
        }
        if let Some((host, port)) = broker() {
            if let Err(error) = session(&host, port) {
                if ERROR.lock().unwrap().as_deref() != Some(error.as_str()) {
                    wbs_log::warn("IS-07", &format!("MQTT {host}:{port}: {error}"));
                }
                *ERROR.lock().unwrap() = Some(error);
            }
            set_connected(false);
        }
        std::thread::sleep(Duration::from_secs(5));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remaining_length_is_variable() {
        let publish = publish_packet("t", &"x".repeat(200), true);
        assert_eq!(publish[0], 0x31);
        // 2 + 1 + 200 = 203 = 0xcb 0x01.
        assert_eq!(&publish[1..3], &[0xcb, 0x01]);
        let connect = connect_packet("c", "w", "{}", 60);
        assert_eq!(connect[0], 0x10);
        assert_eq!(&connect[2..8], b"\x00\x04MQTT");
        assert_eq!(connect[9], 0x26);
    }

    #[test]
    fn an_unpublished_tally_is_cleared_and_a_published_one_sent() {
        use crate::published::Mode;
        crate::set("test/mqtt/ON", "ON", "MQTT TEST", json!(true), "xtm");
        crate::set("test/mqtt/OFF", "OFF", "MQTT TEST", json!(true), "xtm");
        let tallies: Vec<Tally> = crate::all().into_iter().filter(|tally| tally.group == "MQTT TEST").collect();
        let one = Published { mode: Mode::Asked, entries: ["test/mqtt/ON".to_string()].into() };
        let mut told = HashMap::new();
        let first = retained_changes(&mut told, &tallies, &one);
        assert_eq!(first.len(), 2);
        assert_eq!(first.iter().filter(|(_, payload)| payload.is_empty()).count(), 1);
        assert!(retained_changes(&mut told, &tallies, &one).is_empty());
        let swapped = one.changed(&["test/mqtt/OFF".into()], &["test/mqtt/ON".into()]).unwrap();
        let second = retained_changes(&mut told, &tallies, &swapped);
        assert_eq!(second.len(), 2);
        let on = tallies.iter().find(|tally| tally.path == "test/mqtt/ON").unwrap();
        assert!(second.contains(&(topic(on), String::new())));
    }
}
