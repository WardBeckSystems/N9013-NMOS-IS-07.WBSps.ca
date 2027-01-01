// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The receipts of the tallies, as IS-07 serves them (XTM (Ward-Beck XTM console) issue 451): the route
//! /api/is07/receipts, the thread that lets a wait end, the saved wait, and the faults for the status line.
//!
//! Why a separate file: the book of the receipts is in the tally store (`wbs_tally::receipts`); this file is its
//! door to the pages and to the other plugins.
//!
//! - GET /api/is07/receipts[?path=<tally>]: `{wait_seconds, faults, tallies}` (see `wbs_tally::receipts::Book::report`).
//! - POST `{"owner", "receivers": [{"name", "label", "can", "paths"}]}`: the receivers of one owner, the whole list.
//! - POST `{"receipt": {"path", "receiver", "value", "origin_timestamp", "proof"}}`: one receipt. Also
//!   `{"receipts": [...]}` for several.
//! - POST `{"remove": "<receiver>"}`: takes a receiver out. POST `{"wait_seconds": 2}`: sets the wait (1 to 30).
//! - The thread `is07-receipts` settles four times a second: a wait that ends shows without a new change. Every 2
//!   seconds it reports the receivers with a tally that is not received to the status line
//!   (`wbs_plugin::health::report("receipts", …)`): one dead lamp is one fault.
//! - The wait is kept in `is07-receivers.json` beside `tap.json`.

use serde_json::{json, Map, Value};
use std::time::{Duration, Instant};
use wbs_plugin::health::{Condition, Fault, Level};
use wbs_tally::receipts::{self, Receipt, Receiver};

/// The route of the receipts.
pub const PATH: &str = "/api/is07/receipts";
/// The source name of the faults in the status line.
const SOURCE: &str = "receipts";
/// The time between two settles. Why: a wait of 1 second then ends at most 0.25 seconds late.
const SETTLE_EVERY: Duration = Duration::from_millis(250);
/// The time between two reports to the status line, and how long one report holds.
const REPORT_EVERY: Duration = Duration::from_secs(2);
const REPORT_HOLDS: Duration = Duration::from_secs(10);

/// Gives the value of `key` in a query string ("path=tally/lamp/3/colour"), with %2F and + read. None: not there.
fn query_text(query: &str, key: &str) -> Option<String> {
    query.split('&').filter_map(|pair| pair.split_once('=')).find(|(name, _)| *name == key).map(|(_, value)| value.replace("%2F", "/").replace("%2f", "/").replace('+', " "))
}

/// Answers GET /api/is07/receipts. Why: the faces and the control protocols read the state of each receipt.
pub fn get(query: &str) -> Value {
    receipts::receipts(query_text(query, "path").as_deref())
}

/// Applies one POST body (see the module document). Gives what was done, or why the body is refused.
pub fn post(request: &Map<String, Value>) -> Result<Value, String> {
    let mut out = json!({});
    if let Some(owner) = request.get("owner") {
        let owner = owner.as_str().filter(|owner| !owner.is_empty()).ok_or("owner is a name")?;
        let list = request.get("receivers").and_then(Value::as_array).ok_or("receivers is a list")?;
        let receivers: Vec<Receiver> = list.iter().filter_map(Receiver::from_json).collect();
        out["taken"] = json!(receipts::set_receivers(owner, &receivers));
    }
    let single = request.get("receipt").into_iter();
    let several = request.get("receipts").and_then(Value::as_array).into_iter().flatten();
    let answers: Vec<bool> = single.chain(several).map(|receipt| Receipt::from_json(receipt).is_some_and(|receipt| receipts::confirm(&receipt))).collect();
    if !answers.is_empty() {
        out["counted"] = json!(answers.iter().filter(|counted| **counted).count());
        out["refused"] = json!(answers.iter().filter(|counted| !**counted).count());
    }
    if let Some(receiver) = request.get("remove") {
        out["removed"] = json!(receipts::remove(receiver.as_str().ok_or("remove is the name of a receiver")?));
    }
    if let Some(seconds) = request.get("wait_seconds") {
        let wait = receipts::set_wait_seconds(seconds.as_f64().ok_or("wait_seconds is a number (1 … 30)")?);
        save_wait(&saved_path(), wait);
        out["wait_seconds"] = json!(wait);
    }
    Ok(out)
}

/// Gives the path of the saved wait, beside `tap.json`.
fn saved_path() -> std::path::PathBuf {
    wbs_common::profile::configuration_path().with_file_name("is07-receivers.json")
}

/// Writes the wait: a new file first, then in the place of the old one. Why: a crash must not leave half a file.
fn save_wait(path: &std::path::Path, wait_seconds: f64) {
    let new_file = path.with_extension("json.new");
    let written = std::fs::write(&new_file, json!({"wait_seconds": wait_seconds}).to_string()).and_then(|()| std::fs::rename(&new_file, path));
    if let Err(error) = written {
        wbs_log::warn("IS-07", &format!("the wait of the receipts is not saved in {}: {error}", path.display()));
    }
}

/// Gives the saved wait. None: no file, or a file that does not read.
fn load_wait(path: &std::path::Path) -> Option<f64> {
    serde_json::from_str::<Value>(&std::fs::read_to_string(path).ok()?).ok()?["wait_seconds"].as_f64()
}

/// Gives the faults for the status line from the `faults` of a report: one for each receiver.
pub fn faults_of(report: &Value) -> Vec<Fault> {
    let Some(faults) = report["faults"].as_array() else { return Vec::new() };
    faults
        .iter()
        .filter_map(|fault| {
            let receiver = fault["receiver"].as_str()?;
            let count = fault["count"].as_u64().unwrap_or(1);
            let what = if count == 1 { format!("NOT RECEIVED: {}", fault["path"].as_str().unwrap_or("")) } else { format!("NOT RECEIVED: {count} TALLIES") };
            Some(Fault { key: format!("{SOURCE}/{receiver}"), level: Level::Warning, condition: Condition::Offline, function: "TALLY".into(), place: fault["label"].as_str().unwrap_or(receiver).to_string(), what, view: "tally".into() })
        })
        .collect()
}

/// The thread `is07-receipts`: reads the saved wait, then settles and reports for as long as the Tap runs.
/// Why: `start` starts it one time, in the process that holds the store.
pub fn run() {
    if let Some(wait) = load_wait(&saved_path()) {
        receipts::set_wait_seconds(wait);
    }
    let mut reported = Instant::now();
    while !wbs_common::is_shutting_down() {
        std::thread::sleep(SETTLE_EVERY);
        receipts::settle(wbs_common::now_seconds());
        if reported.elapsed() >= REPORT_EVERY {
            reported = Instant::now();
            wbs_plugin::health::report(SOURCE, REPORT_HOLDS, &faults_of(&receipts::receipts(None)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Posts `body` and gives the answer.
    fn posted(body: Value) -> Result<Value, String> {
        post(body.as_object().unwrap())
    }

    #[test]
    fn each_post_body_does_its_part() {
        let path = "is07-receipts-test/lamp/colour";
        crate::set(path, "LAMP", "TEST", json!("off"), "tap");
        let declared = posted(json!({"owner": "is07-receipts-test", "receivers": [{"name": "is07-test-lamp-1", "label": "DOOR", "can": "shown", "paths": [path]}, {"name": "is07-test-lamp-2", "label": "DESK", "can": "shown", "paths": [path]}, {"label": "no name"}]})).unwrap();
        assert_eq!(declared["taken"], 2);
        crate::set(path, "LAMP", "TEST", json!("red"), "tap");
        let answer = posted(json!({"receipt": {"path": path, "receiver": "is07-test-lamp-1", "value": "red", "proof": "shown"}, "receipts": [{"path": path, "receiver": "is07-test-lamp-2", "value": "off"}, {"path": path}]})).unwrap();
        assert_eq!((&answer["counted"], &answer["refused"]), (&json!(1), &json!(2)));
        let report = get(&format!("path={}", path.replace('/', "%2F")));
        assert_eq!(report["tallies"].as_array().unwrap().len(), 1);
        assert_eq!((&report["tallies"][0]["receivers"][0]["state"], &report["tallies"][0]["receivers"][1]["value"]), (&json!("received"), &json!("off")));
        // The receipt is a tally of the store, in the group of its tally: IS-07 serves it like any other.
        assert_eq!(crate::value(&receipts::receiver_path(path, "is07-test-lamp-1")), Some(json!(true)));
        assert_eq!(posted(json!({"remove": "is07-test-lamp-2"})).unwrap()["removed"], true);
        assert_eq!(posted(json!({"remove": "is07-test-lamp-2"})).unwrap()["removed"], false);
        assert_eq!(get(&format!("path={path}"))["tallies"][0]["state"], "received");
        assert_eq!(posted(json!({"owner": "is07-receipts-test", "receivers": []})).unwrap()["taken"], 0);
        assert!(get(&format!("path={path}"))["tallies"].as_array().unwrap().is_empty());
        for bad in [json!({"owner": ""}), json!({"owner": "x", "receivers": "all"}), json!({"remove": 3}), json!({"wait_seconds": "long"})] {
            assert!(posted(bad.clone()).is_err(), "{bad} is refused");
        }
    }

    #[test]
    fn the_wait_is_saved_and_read_back() {
        let folder = std::env::temp_dir().join(format!("wbs-is07-receipts-test-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("is07-receivers.json");
        assert_eq!(load_wait(&path), None);
        save_wait(&path, 2.5);
        assert_eq!(load_wait(&path), Some(2.5));
        std::fs::write(&path, "not a file of ours").unwrap();
        assert_eq!(load_wait(&path), None);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn one_dead_lamp_is_one_fault_for_the_status_line() {
        let report = json!({"faults": [{"receiver": "lamp-2", "label": "DOOR", "count": 1, "path": "tally/lamp/3/colour", "since": 1.0}, {"receiver": "screen-ab12", "label": "STUDIO 1", "count": 4, "path": "tally/lamp/1/colour", "since": 2.0}]});
        let faults = faults_of(&report);
        assert_eq!(faults.len(), 2);
        assert_eq!((faults[0].key.as_str(), faults[0].place.as_str(), faults[0].what.as_str(), faults[0].level, faults[0].condition), ("receipts/lamp-2", "DOOR", "NOT RECEIVED: tally/lamp/3/colour", Level::Warning, Condition::Offline));
        assert_eq!(faults[1].what, "NOT RECEIVED: 4 TALLIES");
        assert!(faults_of(&json!({})).is_empty());
    }
}
