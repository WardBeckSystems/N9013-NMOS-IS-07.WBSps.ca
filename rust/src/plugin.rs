// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The plugin of IS-07: /api/is07. GET gives what the face draws (?since=rev: only the tallies changed after rev, at
//! most 500 in one answer).
//! POST takes the lamps and keys from the face (`{lamps}`), a TALLY IN pick (`{rx}`) or a change of the published set
//! (`{publish, unpublish}`).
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
        path == "/api/is07" && !["\"rx\"", "\"publish\"", "\"unpublish\""].iter().any(|key| body.contains(key))
    }
    /// Answers GET /api/is07[?since=rev][&limit=count] (at most 500 tallies in one answer). Why: the face polls it.
    fn get(&self, path: &str, query: &str) -> Option<RouteResult> {
        (path == "/api/is07").then(|| {
            let since = query_integer(query, "since", 0)?.max(0) as u64;
            let limit = query_integer(query, "limit", crate::PAGE_MAXIMUM as i64)?.max(1) as usize;
            Ok(json_reply(&crate::status(since, limit)))
        })
    }
    /// Answers POST /api/is07 (`{lamps}`, `{rx}` and `{publish, unpublish}`). Why: the face reports its lamps, picks
    /// the TALLY IN source and switches what the node publishes.
    fn post(&self, path: &str, body: &str) -> Option<RouteResult> {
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

            out["rev"] = json!(crate::state().lock().unwrap().rev);
            // The time when this Tap started. A page that sees it change sends all its lamps again.
            out["boot"] = json!(crate::boot());
            Ok(json_reply(&out))
        })
    }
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
