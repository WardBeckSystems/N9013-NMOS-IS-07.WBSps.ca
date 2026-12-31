// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! One WebSocket receiver as a receiver of the tally receipts (XTM (Ward-Beck XTM console) issue 451).
//!
//! The IS-07 standard has no receipt for a state. So:
//! - A numbered WebSocket ping follows each batch of states. Its pong confirms the batch as `taken`: the connection
//!   took it. That works for the equipment of others too. It proves the connection, not the lamp.
//! - The answer of the handshake has the header `X-WBS-Receipts: 1`. A receiver that sees it may add
//!   `"receiver": {"name", "label"}` to its subscription and send
//!   `{"command": "receipt", "source_id", "origin_timestamp", "value"}` after it has shown a state: that is `shown`.
//!   TALLY IN does (receiver.rs).
//! - The receiver is named by its address: `websocket-192-168-1-20`, then `websocket-192-168-1-20-2`.
//! - A close message, the shutdown of the Tap or an empty subscription leaves the book. Silence is `lost`: the
//!   receiver stays, not received, until it comes back or is removed.
//!
//! Why a separate file: websocket.rs is the transport; this is what the receipts need of it, and it is tested with
//! no socket.

use serde_json::Value;
use std::collections::{HashSet, VecDeque};
use std::sync::Mutex;
use wbs_tally::receipts::{self, Proof, Receipt, Receiver};

/// The header of the handshake answer that says "this sender takes receipts", and its value.
pub const HEADER: &str = "X-WBS-Receipts";
pub const HEADER_VALUE: &str = "1";

/// The most batches that wait for their pong. Why: a receiver that never answers a ping must not fill the memory.
const BATCHES_MAXIMUM: usize = 64;
/// The most states of one batch that are kept for the pong.
const BATCH_MAXIMUM: usize = 4096;

/// The names of the connected receivers. Why: two connections from one address get two names.
static NAMES: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// Takes a free name for the address `peer` ("192.168.1.20:51234"): `websocket-192-168-1-20`, then `-2`, `-3`.
fn take_name(peer: &str) -> String {
    let address = peer.rsplit_once(':').map_or(peer, |(address, _)| address);
    let base: String = format!("websocket-{address}").chars().map(|character| if character.is_ascii_alphanumeric() || character == '-' { character } else { '-' }).collect();
    let mut names = NAMES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let taken = names.get_or_insert_with(HashSet::new);
    let name = (1..).map(|number| if number == 1 { base.clone() } else { format!("{base}-{number}") }).find(|candidate| !taken.contains(candidate)).unwrap_or(base);
    taken.insert(name.clone());
    name
}

/// One WebSocket connection, as the book of the receipts sees it.
pub struct Follower {
    name: String,
    label: String,
    can: Proof,
    /// The states sent since the last ping.
    batch: Vec<Receipt>,
    /// The batches that wait for their pong: (the number of the ping, the states).
    awaiting: VecDeque<(u64, Vec<Receipt>)>,
    pings: u64,
}

impl Follower {
    /// Makes the follower of the connection from `peer`. Why: `serve` makes one for each connection.
    pub fn new(peer: &str) -> Follower {
        let name = take_name(peer);
        Follower { label: peer.to_string(), name, can: Proof::Taken, batch: Vec::new(), awaiting: VecDeque::new(), pings: 0 }
    }

    /// Gives the name of the receiver in the book.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Takes a command of the receiver. A subscription declares what it follows now (with `receiver`: its label, and
    /// it can say `shown`); a `receipt` is confirmed as `shown`. Gives true for a receipt that counted.
    ///
    /// Why: `serve` gives each text message here, after `command` set `sources`.
    pub fn command(&mut self, text: &str, sources: &HashSet<String>) -> bool {
        let Ok(request) = serde_json::from_str::<Value>(text) else { return false };
        match request["command"].as_str() {
            Some("subscription") => {
                if let Some(label) = request["receiver"]["label"].as_str().or(request["receiver"]["name"].as_str()) {
                    (self.label, self.can) = (label.chars().take(64).collect(), Proof::Shown);
                }
                self.follow(sources);
                false
            }
            Some("receipt") => self.shown(&request),
            _ => false,
        }
    }

    /// Declares the tallies of `sources` (source ids) as what this receiver follows. No source: it leaves the book.
    fn follow(&mut self, sources: &HashSet<String>) {
        let paths: Vec<String> = sources.iter().filter_map(|source| crate::find_source(source)).map(|tally| tally.path).collect();
        let receivers = if paths.is_empty() { Vec::new() } else { vec![Receiver { name: self.name.clone(), label: self.label.clone(), can: self.can, paths }] };
        receipts::set_receivers(&self.name, &receivers);
    }

    /// Confirms a `receipt` command as `shown`. False: the source is not known, or the receipt does not count.
    fn shown(&self, request: &Value) -> bool {
        let Some(tally) = request["source_id"].as_str().and_then(crate::find_source) else { return false };
        let value = if request["value"].is_object() { crate::value_of(&request["value"]) } else { request["value"].clone() };
        receipts::confirm(&Receipt { path: tally.path, receiver: self.name.clone(), value, origin_timestamp: request["timing"]["origin_timestamp"].as_str().or(request["origin_timestamp"].as_str()).map(String::from), proof: Proof::Shown })
    }

    /// Notes a state message that was sent to the receiver. A message whose tally changed again since is left out:
    /// its newer state comes in a later batch.
    ///
    /// Why: the pong of the next ping confirms these states.
    pub fn sent(&mut self, message: &str) {
        if self.batch.len() >= BATCH_MAXIMUM {
            return;
        }
        let Ok(state) = serde_json::from_str::<Value>(message) else { return };
        let Some(tally) = state["identity"]["source_id"].as_str().and_then(crate::find_source) else { return };
        let origin_timestamp = crate::tai(tally.at);
        if state["message_type"] == "state" && state["timing"]["origin_timestamp"] == origin_timestamp.as_str() {
            self.batch.push(Receipt { path: tally.path, receiver: self.name.clone(), value: tally.value, origin_timestamp: Some(origin_timestamp), proof: Proof::Taken });
        }
    }

    /// Gives the payload of the ping that follows the batch, or None when no state was sent since the last ping.
    pub fn ping(&mut self) -> Option<Vec<u8>> {
        if self.batch.is_empty() {
            return None;
        }
        self.pings += 1;
        self.awaiting.push_back((self.pings, std::mem::take(&mut self.batch)));
        if self.awaiting.len() > BATCHES_MAXIMUM {
            self.awaiting.pop_front();
        }
        Some(self.pings.to_string().into_bytes())
    }

    /// Takes a pong: each batch up to its number is confirmed as `taken`. Gives the number of receipts that counted.
    /// A pong that is not one of ours confirms nothing.
    pub fn pong(&mut self, payload: &[u8]) -> usize {
        let Some(number) = std::str::from_utf8(payload).ok().and_then(|text| text.parse::<u64>().ok()).filter(|number| *number <= self.pings) else { return 0 };
        let mut counted = 0;
        while self.awaiting.front().is_some_and(|(batch_number, _)| *batch_number <= number) {
            let Some((_, batch)) = self.awaiting.pop_front() else { break };
            counted += batch.iter().filter(|receipt| receipts::confirm(receipt)).count();
        }
        counted
    }

    /// Ends the connection in the book: `properly` (a close message, a shutdown) leaves it, silence is lost.
    pub fn end(&mut self, properly: bool) {
        if properly {
            receipts::set_receivers(&self.name, &[]);
        } else {
            receipts::lost(&self.name);
        }
    }
}

impl Drop for Follower {
    /// Gives the name back when the receiver is not in the book. A lost receiver keeps its name: a new connection
    /// from its address is then another receiver, and the lost one stays a fault until REMOVE.
    fn drop(&mut self) {
        if receipts::receivers_of(&self.name).is_empty() {
            if let Some(names) = NAMES.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).as_mut() {
                names.remove(&self.name);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Sets a tally and gives its source id and its state message.
    fn tally(path: &str, value: Value) -> (String, String) {
        crate::set(path, path, "TEST", value, "tap");
        let stored = crate::find_source(&crate::ids_of(path).0).unwrap();
        (stored.ids().0, stored.state().to_string())
    }

    /// Gives the state of the first receiver of `path` in the book.
    fn state_of(path: &str) -> Value {
        receipts::receipts(Some(path))["tallies"][0]["receivers"][0]["state"].clone()
    }

    #[test]
    fn two_connections_of_one_address_have_two_names() {
        let (first, second) = (Follower::new("192.168.1.20:5000"), Follower::new("192.168.1.20:5001"));
        assert_eq!((first.name(), second.name()), ("websocket-192-168-1-20", "websocket-192-168-1-20-2"));
        drop(first);
        assert_eq!(Follower::new("192.168.1.20:5002").name(), "websocket-192-168-1-20", "a name that left is free again");
        assert_eq!(Follower::new("[fe80::1]:5000").name(), "websocket--fe80--1-");
    }

    #[test]
    fn a_pong_confirms_the_batch_as_taken_and_only_the_last_value() {
        let path = "follower-test/answers";
        let (source, first_state) = tally(path, json!(1));
        let mut follower = Follower::new("10.0.0.1:1");
        let sources = HashSet::from([source.clone()]);
        assert!(!follower.command(&json!({"command": "subscription", "sources": [source]}).to_string(), &sources));
        assert_ne!(state_of(path), "received");
        assert_eq!(follower.ping(), None, "no state was sent: no ping");
        follower.sent(&first_state);
        let ping = follower.ping().unwrap();
        assert_eq!(ping, b"1");
        assert_eq!(follower.pong(b"not ours"), 0);
        assert_eq!(follower.pong(b"7"), 0, "a number that was never sent");
        assert_eq!(follower.pong(&ping), 1);
        assert_eq!(state_of(path), "received");
        assert_eq!(receipts::receipts(Some(path))["tallies"][0]["receivers"][0]["proof"], "taken", "a pong is never `shown`");
        // An old state message that is sent after the tally changed again is not noted: its pong proves nothing.
        std::thread::sleep(std::time::Duration::from_millis(5));
        let (_, second_state) = tally(path, json!(2));
        follower.sent(&first_state);
        assert_eq!(follower.ping(), None);
        follower.sent(&second_state);
        let ping = follower.ping().unwrap();
        assert_eq!((ping.as_slice(), follower.pong(&ping)), (b"2".as_slice(), 1));
        // Silence: lost, and it stays. Then the name is kept.
        follower.end(false);
        assert_eq!(state_of(path), "not_received");
        let name = follower.name().to_string();
        drop(follower);
        assert_ne!(Follower::new("10.0.0.1:2").name(), name);
        assert!(receipts::remove(&name));
    }

    #[test]
    fn our_own_receiver_says_shown_and_a_close_leaves_the_book() {
        let path = "follower-test/shown";
        let (source, _) = tally(path, json!("red"));
        let mut follower = Follower::new("10.0.0.2:1");
        let sources = HashSet::from([source.clone()]);
        follower.command(&json!({"command": "subscription", "sources": [source], "receiver": {"name": "tap-b", "label": "TALLY IN OF TAP B"}}).to_string(), &sources);
        let listed = &receipts::receipts(Some(path))["tallies"][0]["receivers"][0];
        assert_eq!((&listed["label"], &listed["can"]), (&json!("TALLY IN OF TAP B"), &json!("shown")));
        assert!(!follower.command(&json!({"command": "receipt", "source_id": source, "value": "off"}).to_string(), &sources), "not the last value");
        assert!(!follower.command(&json!({"command": "receipt", "source_id": "no such source", "value": "red"}).to_string(), &sources));
        assert!(follower.command(&json!({"command": "receipt", "source_id": source, "value": "red"}).to_string(), &sources));
        assert_eq!(receipts::receipts(Some(path))["tallies"][0]["receivers"][0]["proof"], "shown");
        assert!(!follower.command("not JSON", &sources) && !follower.command(r#"{"command": "health"}"#, &sources));
        follower.end(true);
        assert!(receipts::receipts(Some(path))["tallies"].as_array().unwrap().is_empty(), "a close message leaves the book");
    }
}
