// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The plugin of IS-07: /api/is07. GET gives what the face draws (?since=rev: only the tallies changed after rev, at
//! most 500 in one answer).
//! POST takes the lamps and keys from the face (`{lamps}`), a TALLY IN pick (`{rx}`) or a change of the published set
//! (`{publish, unpublish}`). /api/is07/receipts serves the receipts of the tallies (receipt_route.rs).
//!
//! Why it is a separate file: the Tap host knows a module only through its Plugin. lib.rs re-exports plug(), and the
//! host calls it.

use serde_json::{json, Value};
use wbs_plugin::reply::{loads_object, query_integer};
use wbs_plugin::{json_reply, Plugin, RouteResult};

/// The IS-07 plugin. Why: the Tap host calls its routes, its devices and its start.
struct Is07;

impl Plugin for Is07 {
    wbs_plugin::endpoints!();
    /// Gives the plugin's name. Why: the host lists the plugin by it.
    fn name(&self) -> &'static str {
        "is07"
    }
    /// Gives the node, TALLY IN and the MQTT (Message Queuing Telemetry Transport) client. Why: GET /api/plugins lists them.
    fn devices(&self) -> Vec<wbs_plugin::Device> {
        crate::devices()
    }
    /// Starts the module's threads. Why: the host starts each plugin one time.
    fn start(&self) {
        crate::start();
    }
    /// Keeps the pages' lamp reports out of the host's log. Why: a lamp report is not a change. A TALLY IN pick ("rx")
    /// and a change of the published set go into the log.
    fn quiet_post(&self, path: &str, body: &str) -> bool {
        // The receivers declare themselves and answer every few seconds: only REMOVE and the wait go into the log.
        if path == crate::receipt_route::PATH {
            return !["\"remove\"", "\"wait_seconds\""].iter().any(|key| body.contains(key));
        }
        // a held TEST is repeated each second (its body has a `holder`): only its first press and its release are logged
        path == "/api/is07" && !["\"rx\"", "\"publish\"", "\"unpublish\""].iter().any(|key| body.contains(key)) && (!body.contains("\"test\"") || body.contains("\"holder\""))
    }
    /// Answers GET /api/is07[?since=rev][&limit=count] (at most 500 tallies in one answer). Why: the face polls it.
    fn get(&self, path: &str, query: &str) -> Option<RouteResult> {
        if path == crate::receipt_route::PATH {
            return Some(Ok(json_reply(&crate::receipt_route::get(query))));
        }
        (path == "/api/is07").then(|| {
            let since = query_integer(query, "since", 0)?.max(0) as u64;
            let limit = query_integer(query, "limit", crate::PAGE_MAXIMUM as i64)?.max(1) as usize;
            Ok(json_reply(&crate::status(since, limit)))
        })
    }
    /// Answers POST /api/is07 (`{lamps}`, `{rx}`, `{publish, unpublish}` and `{test: {path, on, holder?}}`). Why: the face reports its lamps, picks
    /// the TALLY IN source and switches what the node publishes.
    fn post(&self, path: &str, body: &str) -> Option<RouteResult> {
        if path == crate::receipt_route::PATH {
            return Some(loads_object(body).and_then(|request| crate::receipt_route::post(&request)).map(|answer| json_reply(&answer)));
        }
        (path == "/api/is07").then(|| {
            let request = loads_object(body)?;
            let mut out = json!({});
            if let Some(lamps) = request.get("lamps").and_then(|lamps| lamps.as_object()) {
                out["changed"] = json!(crate::lamps(lamps));
            }
            if let Some(pick) = request.get("rx") {
                out["rx"] = crate::receiver::pick(pick).unwrap_or_else(|error| json!({"error": error}));
            }
            if request.contains_key("publish") || request.contains_key("unpublish") {
                let changed = entries(request.get("publish")).and_then(|publish| crate::published::change(&publish, &entries(request.get("unpublish"))?));
                out["publish"] = changed.unwrap_or_else(|error| json!({"error": error}));
            }
            if let Some(test) = request.get("test") {
                out["test"] = held_test(test).unwrap_or_else(|error| json!({"error": error}));
            }
            out["rev"] = json!(crate::state().lock().unwrap().rev);
            // The time when this Tap started. A page that sees it change sends all its lamps again.
            out["boot"] = json!(crate::boot());
            Ok(json_reply(&out))
        })
    }
}

/// Holds or releases the TEST of one on/off tally: `{"path": "telephone/1/on_air", "on": true, "holder": "window-7c1f"}`.
/// Gives `{path, on, already_on}`.
///
/// Why: one press proves the lamp or relay at the far end. The far end gets `true` while the key is held; the store,
/// LOGIC and SNMP (Simple Network Management Protocol) keep the real value (XTM (Ward-Beck XTM console) issue WardBeckSystems/XTM.WBSps.ca#449).
fn held_test(test: &Value) -> Result<Value, String> {
    let path = test["path"].as_str().ok_or("test: give the path of an on/off tally")?;
    let on = test["on"].as_bool().ok_or("test: on is true or false")?;
    let holder = test["holder"].as_str().unwrap_or(crate::holds::NOBODY);
    if holder.len() > 64 {
        return Err("test: holder has at most 64 characters".into());
    }
    let already_on = crate::hold_test(path, holder, on)?;
    Ok(json!({"path": path, "on": on, "already_on": already_on}))
}

/// Gives the entries of `publish` or `unpublish`: a list of words (absent: none). Why: anything else is refused whole.
fn entries(list: Option<&Value>) -> Result<Vec<String>, String> {
    let Some(list) = list else { return Ok(Vec::new()) };
    list.as_array()
        .and_then(|entries| entries.iter().map(|entry| entry.as_str().map(String::from)).collect())
        .ok_or_else(|| "publish and unpublish are lists of groups or paths".to_string())
}

/// Registers the IS-07 plugin with the host. Why: the host calls it when it starts, to add the route.
pub fn plug() {
    wbs_plugin::register(&Is07);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Set in the process that a test starts for itself.
    const CHILD: &str = "WBS_IS07_PLUGIN_TEST_CHILD";

    /// Sends one POST /api/is07 and gives the answer.
    fn post(body: Value) -> Value {
        match Is07.post("/api/is07", &body.to_string()) {
            Some(Ok(wbs_plugin::Reply::Json(200, text))) => serde_json::from_slice(&text).unwrap(),
            _ => panic!("no answer to {body}"),
        }
    }

    /// Gives how many tallies the node lists, and the paths that GET /api/is07 marks as listed.
    fn listed() -> (u64, Vec<String>) {
        let Some(Ok(wbs_plugin::Reply::Json(200, text))) = Is07.get("/api/is07", "since=0") else { panic!("no answer") };
        let answer: Value = serde_json::from_slice(&text).unwrap();
        let mut paths: Vec<String> = answer["tallies"].as_array().unwrap().iter().filter(|tally| tally["published"] == true).map(|tally| tally["path"].as_str().unwrap().into()).collect();
        paths.sort();
        (answer["published"].as_u64().unwrap(), paths)
    }

    /// POST {test}: a subscriber gets true while the key is held, GET keeps the real value and lists the test, and the
    /// value of the moment of release goes out when the test ends (XTM issue 449).
    #[test]
    fn a_held_test_goes_out_and_the_real_value_stays() {
        crate::set("test/held/on_air", "ON AIR", "TEST", json!(false), "tap");
        crate::set("test/held/level", "LEVEL", "TEST", json!(2), "tap");
        let source_id = crate::ids_of("test/held/on_air").0;
        let heard = crate::listen();
        let values = |heard: &std::sync::mpsc::Receiver<crate::Out>| -> Vec<Value> {
            heard.try_iter().filter(|(source, _)| *source == source_id).map(|(_, message)| serde_json::from_str::<Value>(&message).unwrap()["payload"]["value"].clone()).collect()
        };
        let post = |body: Value| -> Value {
            let Some(Ok(wbs_plugin::Reply::Json(200, text))) = Is07.post("/api/is07", &body.to_string()) else { panic!("no answer") };
            serde_json::from_slice(&text).unwrap()
        };
        let answer = post(json!({"test": {"path": "test/held/on_air", "on": true, "holder": "window-1"}}));
        assert_eq!(answer["test"], json!({"path": "test/held/on_air", "on": true, "already_on": false}));
        assert_eq!(values(&heard), vec![json!(true)]);
        let mut subs = std::collections::HashSet::new();
        let state = crate::websocket::command(&json!({"command": "subscription", "sources": [source_id]}).to_string(), &mut subs);
        assert_eq!(serde_json::from_str::<Value>(&state[0]).unwrap()["payload"]["value"], true, "a subscriber that comes during the test sees the test");
        let Some(Ok(wbs_plugin::Reply::Json(200, text))) = Is07.get("/api/is07", "since=0") else { panic!("no answer") };
        let shown: Value = serde_json::from_slice(&text).unwrap();
        assert!(shown["tests"].as_array().unwrap().contains(&json!("test/held/on_air")));
        let real = shown["tallies"].as_array().unwrap().iter().find(|tally| tally["path"] == "test/held/on_air").unwrap();
        assert_eq!(real["value"], false, "GET, LOGIC and SNMP read the real value");
        post(json!({"test": {"path": "test/held/on_air", "on": false, "holder": "window-1"}}));
        std::thread::sleep(crate::holds::SHOWN_AT_LEAST + std::time::Duration::from_millis(30));
        assert!(crate::settle_tests().contains(&"test/held/on_air".to_string()));
        assert_eq!(values(&heard), vec![json!(false)]);
        // not an on/off tally, no such tally, a bad body: an error in the answer, nothing held
        for bad in [json!({"path": "test/held/level", "on": true}), json!({"path": "test/held/none", "on": true}), json!({"path": "test/held/on_air"})] {
            assert!(post(json!({"test": bad}))["test"]["error"].is_string());
        }
        assert!(Is07.quiet_post("/api/is07", r#"{"test": {"path": "a", "on": true, "holder": "window-1"}}"#), "the repeats stay out of the log");
        assert!(!Is07.quiet_post("/api/is07", r#"{"test": {"path": "a", "on": true}}"#), "LOGIC's test is in the log");
    }

    /// In a process of its own: the mode is read one time from the environment, and the set is one for the process.
    #[test]
    fn a_post_switches_groups_and_paths_and_a_bad_one_changes_nothing() {
        if std::env::var_os(CHILD).is_none() {
            let folder = std::env::temp_dir().join(format!("wbs-is07-plugin-test-{}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "plugin::tests::a_post_switches_groups_and_paths_and_a_bad_one_changes_nothing", "--nocapture"])
                .env(CHILD, "1")
                .env("WBS_IS07_PUBLISH", "asked")
                .env("WBS_CONFIG", folder.join("tap.json"))
                .output()
                .unwrap();
            let saved = std::fs::read_to_string(folder.join("is07-published.json"));
            std::fs::remove_dir_all(&folder).unwrap();
            let text = String::from_utf8_lossy(&output.stdout).into_owned() + &String::from_utf8_lossy(&output.stderr);
            assert!(output.status.success() && text.contains("1 passed"), "{text}");
            // the next start of the Tap reads this file
            let saved: Value = serde_json::from_str(&saved.expect("the set is saved beside tap.json")).unwrap();
            assert_eq!(saved["entries"], json!(["NDI", "SHOWS", "TALLY", "VISION MIXER", "faders/3/level"]));
            return;
        }
        for (path, group) in [("coms/1/talk", "COMS"), ("coms/2/talk", "COMS"), ("faders/3/level", "FADERS"), ("loose", ""), ("sig/1", "SIG")] {
            crate::set(path, path, group, json!(true), "test");
        }
        assert_eq!(listed(), (1, vec!["sig/1".into()]), "the starting groups");

        let answer = post(json!({"publish": ["COMS", "faders/3/level", "loose"], "unpublish": ["SIG"]}));
        assert_eq!(answer["publish"], json!({"mode": "asked", "entries": ["COMS", "NDI", "SHOWS", "TALLY", "VISION MIXER", "faders/3/level", "loose"]}));
        let four: Vec<String> = ["coms/1/talk", "coms/2/talk", "faders/3/level", "loose"].map(String::from).into();
        assert_eq!(listed(), (4, four.clone()), "a tally with no group is listed by its path");

        for bad in [json!({"publish": "SIG"}), json!({"publish": ["SIG", 3]}), json!({"publish": [""]}), json!({"publish": ["SIG"], "unpublish": "COMS"}), json!({"publish": [""], "unpublish": ["COMS"]})] {
            assert!(post(bad.clone())["publish"]["error"].is_string(), "{bad} is refused");
            assert_eq!(listed(), (4, four.clone()), "{bad} changed the set");
        }
        // a post of something else has no answer about the set
        assert!(post(json!({"lamps": {}})).get("publish").is_none());

        post(json!({"unpublish": ["COMS", "loose"]}));
        assert_eq!(listed(), (1, vec!["faders/3/level".into()]));
    }

    #[test]
    fn a_change_of_the_set_goes_into_the_log() {
        assert!(Is07.quiet_post("/api/is07", r#"{"lamps":{}}"#));
        assert!(!Is07.quiet_post("/api/is07", r#"{"publish":["SIG"]}"#));
        assert!(!Is07.quiet_post("/api/is07", r#"{"unpublish":["SIG"]}"#));
        assert!(!Is07.quiet_post("/api/is07", r#"{"rx":null}"#));
    }
}
