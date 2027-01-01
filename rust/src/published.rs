// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The published set: which tallies the node lists as NMOS (Networked Media Open Specifications) resources.
//!
//! Why: a Tap holds more than ten thousand tallies, and each listed one costs a source, a flow and a sender in every
//! listing and registry (Ward-Beck-Audio-Tap#113). Every tally stays in the store whatever is listed, so its value is
//! kept, and it returns with the same ids.
//!
//! - `WBS_IS07_PUBLISH=all` (the default): every tally is listed.
//! - `WBS_IS07_PUBLISH=asked`: only the switched-on entries are listed. An entry is a group ("SIG": every tally of
//!   that group) or one exact path ("faders/3/level"). POST /api/is07 {"publish": [...], "unpublish": [...]} changes
//!   them, and they are saved in `is07-published.json` beside `tap.json`. Before the first change, the entries are
//!   `STARTING_GROUPS`.
//!
//! Why it is a separate file: node.rs, registrar.rs, mqtt.rs and lib.rs all ask the same question of it.

use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use crate::Tally;

/// The groups that are on under `asked` until somebody changes the set: the lamps a controller most often wants.
/// `SHOWS` holds the state of each show and of each venue: the ON AIR light of a venue follows it (XTM (Ward-Beck XTM
/// console) #450).
/// The groups that hold many settings (`XTALLY`, `VMIX`, `COMS`, the faders) start off.
pub const STARTING_GROUPS: [&str; 5] = ["NDI", "SHOWS", "SIG", "TALLY", "VISION MIXER"];
/// The most entries the set holds. Why: the store holds at most this many tallies.
const ENTRIES_MAXIMUM: usize = 32_000;
/// The longest entry, in bytes. Why: the store refuses a longer path.
const ENTRY_MAXIMUM_LENGTH: usize = 240;

/// Which tallies are listed. Why: `WBS_IS07_PUBLISH` picks it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    /// Every tally.
    All,
    /// Only the switched-on groups and paths.
    Asked,
}

/// The mode and the switched-on entries. Why: one value that each listing reads one time, so that it is consistent.
#[derive(Clone, Debug)]
pub struct Published {
    pub mode: Mode,
    pub entries: HashSet<String>,
}

impl Published {
    /// Tells if a tally is listed. Why: every NMOS listing, the registrar and MQTT (Message Queuing Telemetry
    /// Transport) ask this one function.
    pub fn includes(&self, tally: &Tally) -> bool {
        // A receipt tally (XTM (Ward-Beck XTM console) issue 451) has the group of its tally; one whose tally is listed
        // by its path is listed with it.
        self.mode == Mode::All || self.entries.contains(&tally.group) || self.entries.contains(&tally.path) || wbs_tally::receipts::base_path(&tally.path).is_some_and(|base| self.entries.contains(base))
    }

    /// Gives `{mode, entries}`, the entries in order. Why: GET /api/is07 and the POST reply show it.
    pub fn to_json(&self) -> Value {
        let mut entries: Vec<&String> = self.entries.iter().collect();
        entries.sort();
        json!({"mode": if self.mode == Mode::All { "all" } else { "asked" }, "entries": entries})
    }

    /// Gives the set after a change (`unpublish` first, then `publish`), or why the change is refused.
    ///
    /// Why: a refused change must change nothing.
    pub fn changed(&self, publish: &[String], unpublish: &[String]) -> Result<Published, String> {
        let mut next = self.clone();
        for entry in unpublish {
            next.entries.remove(entry);
        }
        for entry in publish {
            if entry.is_empty() || entry.len() > ENTRY_MAXIMUM_LENGTH {
                return Err(format!("an entry is a group or a path of 1 to {ENTRY_MAXIMUM_LENGTH} bytes"));
            }
            next.entries.insert(entry.clone());
        }
        if next.entries.len() > ENTRIES_MAXIMUM {
            return Err(format!("at most {ENTRIES_MAXIMUM} entries"));
        }
        Ok(next)
    }
}

/// Gives the mode that a `WBS_IS07_PUBLISH` setting names: `asked`, else every tally.
pub fn mode_of(setting: Option<&str>) -> Mode {
    match setting.map(str::trim) {
        Some(word) if word.eq_ignore_ascii_case("asked") => Mode::Asked,
        _ => Mode::All,
    }
}

/// Gives the saved entries, else the starting groups (no file yet, or a file that does not read).
fn load(path: &Path) -> HashSet<String> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|saved| Some(saved["entries"].as_array()?.iter().filter_map(|entry| entry.as_str().map(String::from)).collect()))
        .unwrap_or_else(|| STARTING_GROUPS.iter().map(|group| group.to_string()).collect())
}

/// Writes the entries: a new file first, then in the place of the old one. Why: a crash must not leave half a file.
fn save(path: &Path, published: &Published) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let new_file = path.with_extension("json.new");
    std::fs::write(&new_file, json!({"entries": published.to_json()["entries"]}).to_string())?;
    std::fs::rename(new_file, path)
}

/// The set now, and how often and when it changed.
struct Current {
    published: Arc<Published>,
    revision: u64,
    since: f64,
}

/// Gives the path of the saved entries, beside `tap.json`.
fn saved_path() -> std::path::PathBuf {
    wbs_common::profile::configuration_path().with_file_name("is07-published.json")
}

/// Gives the one current set, read one time from the environment and the saved file.
fn state() -> &'static Mutex<Current> {
    static CURRENT: OnceLock<Mutex<Current>> = OnceLock::new();
    CURRENT.get_or_init(|| {
        let mode = mode_of(std::env::var("WBS_IS07_PUBLISH").ok().as_deref());
        let published = Arc::new(Published { mode, entries: load(&saved_path()) });
        Mutex::new(Current { published, revision: 0, since: 0.0 })
    })
}

/// Gives the set now. Why: each listing takes it one time.
pub fn current() -> Arc<Published> {
    state().lock().unwrap().published.clone()
}

/// Gives the number of changes of the set. Why: the registrar and MQTT act when it moves.
pub fn revision() -> u64 {
    state().lock().unwrap().revision
}

/// Gives the time of the last change. Why: the device's version follows it.
pub fn since() -> f64 {
    state().lock().unwrap().since
}

/// Changes the set and saves it. Gives the new `{mode, entries}`.
///
/// Why: POST /api/is07 {publish, unpublish} calls it.
pub fn change(publish: &[String], unpublish: &[String]) -> Result<Value, String> {
    let mut current = state().lock().unwrap();
    let next = current.published.changed(publish, unpublish)?;
    if next.entries != current.published.entries {
        save(&saved_path(), &next).map_err(|error| format!("cannot save the published set: {error}"))?;
        current.published = Arc::new(next);
        current.revision += 1;
        current.since = wbs_common::now_seconds();
    }
    Ok(current.published.to_json())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_receipt_is_listed_like_its_tally() {
        let tally = |path: &str, group: &str| crate::from_json(&json!({"path": path, "group": group})).unwrap();
        let asked = Published { mode: Mode::Asked, entries: ["TALLY".to_string(), "faders/3/level".to_string()].into() };
        assert!(asked.includes(&tally("tally/lamp/3/colour/received", "TALLY")), "by the group of its tally");
        assert!(asked.includes(&tally("faders/3/level/received/lamp-1", "FADERS")), "by the path of its tally");
        assert!(asked.includes(&tally("faders/3/level/received", "FADERS")));
        assert!(!asked.includes(&tally("faders/4/level/received", "FADERS")));
    }

    #[test]
    fn the_default_is_all_and_asked_is_a_word() {
        assert_eq!(mode_of(None), Mode::All);
        assert_eq!(mode_of(Some("all")), Mode::All);
        assert_eq!(mode_of(Some(" Asked ")), Mode::Asked);
        assert_eq!(mode_of(Some("nonsense")), Mode::All);
    }

    #[test]
    fn the_entries_survive_a_restart_and_a_refused_change_changes_nothing() {
        let path = wbs_common::profile::configuration_path().with_file_name("is07-published-restart.json");
        let _ = std::fs::remove_file(&path);
        let first = Published { mode: Mode::Asked, entries: load(&path) };
        assert_eq!(first.entries, STARTING_GROUPS.iter().map(|group| group.to_string()).collect());
        let next = first.changed(&["faders/3/level".into()], &["SIG".into()]).unwrap();
        save(&path, &next).unwrap();
        assert_eq!(load(&path), next.entries);
        assert!(next.entries.contains("faders/3/level") && !next.entries.contains("SIG"));
        assert!(first.changed(&["".into()], &[]).is_err());
        // Nothing on is kept as nothing on, not as the starting groups.
        let empty = next.changed(&[], &next.entries.iter().cloned().collect::<Vec<_>>()).unwrap();
        save(&path, &empty).unwrap();
        assert!(load(&path).is_empty());
    }
}
