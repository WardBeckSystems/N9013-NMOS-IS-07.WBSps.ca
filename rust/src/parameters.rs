// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The Tap's parameter registry (`wbs_plugin::params`) as IS-07 tallies, with no page open.
//!
//! Why: a controller must see each parameter of the Tap, also when no XTM (Ward-Beck XTM console) page is open. It is a separate file because
//! it reads the registry. lib.rs starts run().
//!
//! Each parameter is one tally from the start (user, 2026-12-20: "IS-07 publishes a tally for every parameter from the
//! start"):
//! - Its path is the parameter's path ("faders/3/level"), its label the parameter's label ("FADERS 3 · LEVEL"), and
//!   its group the module ("FADERS").
//! - Its type follows IS-07: boolean; number (its /type has minimum, maximum and step in hundredths, and its unit); an enum as
//!   string/enum/<name> with its values; text as string.
//! - A parameter with no value yet (its device has not answered) has an empty value of its type: false, 0 (the minimum
//!   when 0 is out of range), "" (an enum's first option when "" is not one of its values). The device's first value
//!   replaces it.
//! - Actions (keys with no value) are not tallies.
//!
//! Each change in the registry is a change here within 100 milliseconds. While somebody hears the tallies, the registry reads
//! its modules at its quick rate.
//!
//! A parameter marked `own_tally` has two writers: its module sets the tally at once (the on-air tallies of the
//! FADERS, XTM issue 401), and the registry reads the same value a little later. So the registry value of such a
//! parameter is written only when it differs from the tally and the tally did not change for `QUIET_SECONDS`. The
//! module is then never set back by an older read, and a store that lost the tally (a restart of this process) gets it
//! again from the registry.

use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;
use wbs_plugin::params::{Entry, Kind, Parameter};

/// The time that the tally of an `own_tally` parameter must be quiet before the registry value is written, seconds.
const QUIET_SECONDS: f64 = 1.0;

/// What to do with the registry value of an `own_tally` parameter.
#[derive(Debug, PartialEq)]
enum Verdict {
    /// The tally says the same: nothing to write.
    Same,
    /// The tally is not there, or it differs and was quiet: write the registry value.
    Write,
    /// The tally changed a moment ago: its module may know more than the registry. Look again later.
    Wait,
}

/// Decides for one `own_tally` parameter: `tally` is the value and the time of the last change of its tally (None:
/// no tally), `value` what the registry read, `now` the time, seconds.
fn verdict(tally: Option<(&Value, f64)>, value: &Value, now: f64) -> Verdict {
    match tally {
        None => Verdict::Write,
        Some((shown, _)) if shown == value => Verdict::Same,
        Some((_, changed_at)) if now - changed_at >= QUIET_SECONDS => Verdict::Write,
        Some(_) => Verdict::Wait,
    }
}

/// Writes the registry values that wait in `waiting`, each when its verdict says so.
///
/// Why: run() calls it on each pass, so a value that had to wait is written about a second after the tally went quiet.
fn settle(waiting: &mut HashMap<String, Entry>, known: &mut std::collections::HashSet<String>, now: f64) {
    waiting.retain(|path, entry| {
        if entry.value.is_null() {
            return false;
        }
        let shown = crate::state().lock().unwrap().tallies.get(path).map(|tally| (tally.value.clone(), tally.at));
        match verdict(shown.as_ref().map(|(value, changed_at)| (value, *changed_at)), &entry.value, now) {
            Verdict::Wait => true,
            Verdict::Same => false,
            Verdict::Write => {
                publish(entry, known);
                false
            }
        }
    });
}

/// Gives the (event type, /type) of a parameter, or None for an action.
///
/// Why: a controller must know the range, the unit and the values of each parameter.
pub fn type_of(parameter: &Parameter) -> Option<(String, Value)> {
    let hundredths = |value: f64| json!({"value": (value * 100.0).round() as i64, "scale": 100});
    Some(match &parameter.kind {
        Kind::Bool => ("boolean".into(), json!({"type": "boolean"})),
        Kind::Number { min, max, unit, step } => {
            let mut type_json = json!({"type": "number", "min": hundredths(*min), "max": hundredths(*max), "step": hundredths(step.max(0.01))});
            if !unit.is_empty() {
                type_json["unit"] = json!(unit);
            }
            ("number".into(), type_json)
        }
        Kind::Enum(options) => {
            let name: String = parameter.path.split('/').filter(|part| part.parse::<u32>().is_err()).collect::<Vec<_>>().join("-");
            let values: Vec<Value> = options.iter().map(|option| json!({"value": option, "label": if option.is_empty() { "(none)" } else { option.as_str() }, "description": ""})).collect();
            (format!("string/enum/{name}"), json!({"type": "string", "values": values}))
        }
        Kind::Text => ("string".into(), json!({"type": "string"})),
        Kind::Action => return None,
    })
}

/// Gives the empty value of a parameter's type, for its tally before the first value, or None for an action.
///
/// Why: a controller sees every parameter at once, with a value that its IS-07 type allows, also before the device
/// answers.
pub fn empty_value(kind: &Kind) -> Option<Value> {
    Some(match kind {
        Kind::Bool => json!(false),
        Kind::Number { min, max, .. } => json!(0.0_f64.clamp(min.min(*max), max.max(*min))),
        Kind::Enum(options) if !options.iter().any(String::is_empty) => json!(options.first().cloned().unwrap_or_default()),
        Kind::Enum(_) | Kind::Text => json!(""),
        Kind::Action => return None,
    })
}

/// Sets the tally of one parameter: its value, else the empty value of its type. Gives its type to the tally store
/// the first time.
///
/// Why: run() calls it for each parameter declared and for each change.
fn publish(entry: &Entry, known: &mut std::collections::HashSet<String>) {
    let Some((event_type, type_json)) = type_of(&entry.param) else { return };
    let first_time = known.insert(entry.param.path.clone());
    if first_time {
        crate::typed(&entry.param.path, event_type, type_json);
        // Its module set the tally already: the empty value of the start must not write over it.
        if entry.param.own_tally && entry.value.is_null() && crate::state().lock().unwrap().tallies.contains_key(&entry.param.path) {
            return;
        }
    }
    let value = if !entry.value.is_null() {
        entry.value.clone()
    } else if first_time {
        // A parameter whose device has not answered yet; a value that goes back to null keeps the last one.
        let Some(empty) = empty_value(&entry.param.kind) else { return };
        empty
    } else {
        return;
    };
    crate::set(&entry.param.path, &entry.param.label, &entry.param.module.to_uppercase(), value, "tap");
}

/// The parameters thread: each 100 milliseconds, it sets a tally for each parameter declared since the last pass and
/// for each parameter that changed.
///
/// Why: lib.rs start() starts it, also in a dry run (GET /api/is07 shows the parameters).
pub fn run() {
    let mut rev = 0;
    let mut known = std::collections::HashSet::new();
    let mut declared_count = 0;
    let mut waiting: HashMap<String, Entry> = HashMap::new();
    while !wbs_common::is_shutting_down() {
        if crate::listened() {
            wbs_plugin::params::want();
        }
        // The registry only grows: a new count means new parameters, each a tally from now on.
        let count = wbs_plugin::params::count();
        if count != declared_count {
            // the same tree as every control protocol: the modules' parameters, never a protocol's own
            for entry in wbs_plugin::params::served() {
                if !known.contains(&entry.param.path) {
                    publish(&entry, &mut known);
                }
            }
            declared_count = count;
        }
        let (now, changed) = wbs_plugin::params::since_served(rev);
        for change in changed {
            // The first value of a parameter is its tally at once; later a parameter with a tally of its own waits.
            if change.param.own_tally && known.contains(&change.param.path) {
                waiting.insert(change.param.path.clone(), change);
            } else {
                publish(&change, &mut known);
            }
        }
        settle(&mut waiting, &mut known, wbs_common::now_seconds());
        rev = now;
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_carry_range_and_unit_and_enums_their_values() {
        let number = Parameter::number("faders", "faders/3/level", "FADERS 3 · LEVEL", -80.0, 0.0, "dB", 0.1);
        let (event_type, type_json) = type_of(&number).unwrap();
        assert_eq!(event_type, "number");
        assert_eq!(type_json["min"], json!({"value": -8000, "scale": 100}));
        assert_eq!(type_json["unit"], "dB");
        let options = Parameter::options("coms", "coms/ifb/2/order/1", "IFB 2 · ORDER 1", &["", "TB1"]);
        let (event_type, type_json) = type_of(&options).unwrap();
        assert_eq!(event_type, "string/enum/coms-ifb-order");
        assert_eq!(type_json["values"][1]["value"], "TB1");
        assert!(type_of(&Parameter::action("x", "x/go", "GO")).is_none());
    }

    #[test]
    fn a_number_parameter_is_a_number_tally() {
        let parameter = Parameter::number("t", "t7/3/level", "T 3 · LEVEL", -80.0, 0.0, "dB", 0.1);
        let (event_type, type_json) = type_of(&parameter).unwrap();
        crate::typed(&parameter.path, event_type, type_json);
        assert!(crate::set(&parameter.path, &parameter.label, "T", json!(-12.5), "tap"));
        let tally = crate::state().lock().unwrap().tallies["t7/3/level"].clone();
        assert_eq!(tally.event_type(), "number");
        assert_eq!(tally.state()["payload"], json!({"value": -1250, "scale": 100}));
        assert_eq!(tally.type_json()["unit"], "dB");
    }

    #[test]
    fn the_registry_value_of_a_parameter_with_its_own_tally_waits_until_the_tally_is_quiet() {
        let (on, off) = (json!(true), json!(false));
        assert_eq!(verdict(None, &on, 100.0), Verdict::Write, "a store without the tally gets it from the registry");
        assert_eq!(verdict(Some((&on, 99.9)), &on, 100.0), Verdict::Same);
        assert_eq!(verdict(Some((&on, 99.9)), &off, 100.0), Verdict::Wait, "the module changed it a moment ago: an older read must not set it back");
        assert_eq!(verdict(Some((&on, 99.0)), &off, 100.0), Verdict::Write);

        let parameter = Parameter::boolean("t", "t9/1/on_air", "T 1 · ON AIR").own_tally();
        let mut known = std::collections::HashSet::new();
        // The module sets its tally before the registry has read anything: the empty value does not write over it.
        assert!(crate::set(&parameter.path, &parameter.label, "T", json!(true), "tap"));
        publish(&Entry { param: parameter.clone(), value: Value::Null, rev: 0 }, &mut known);
        let shown = || crate::state().lock().unwrap().tallies.get("t9/1/on_air").map(|tally| tally.value.clone());
        assert_eq!(shown(), Some(json!(true)));
        // A quick on, off, on of the module; the registry read "off" between them. That read waits, and is dropped
        // when the next read says what the tally says.
        crate::set(&parameter.path, &parameter.label, "T", json!(false), "tap");
        crate::set(&parameter.path, &parameter.label, "T", json!(true), "tap");
        let now = wbs_common::now_seconds();
        let mut waiting = HashMap::from([(parameter.path.clone(), Entry { param: parameter.clone(), value: json!(false), rev: 1 })]);
        settle(&mut waiting, &mut known, now);
        assert_eq!((waiting.len(), shown()), (1, Some(json!(true))), "the older read is not written");
        waiting.insert(parameter.path.clone(), Entry { param: parameter.clone(), value: json!(true), rev: 2 });
        settle(&mut waiting, &mut known, now);
        assert!(waiting.is_empty());
        // The tally is quiet and the registry still says another value: the registry wins (it repairs the tally).
        waiting.insert(parameter.path.clone(), Entry { param: parameter.clone(), value: json!(false), rev: 3 });
        settle(&mut waiting, &mut known, now + QUIET_SECONDS + 0.5);
        assert_eq!((waiting.len(), shown()), (0, Some(json!(false))));
        // An emptied store (this process started again) fills again from the registry.
        crate::state().lock().unwrap().tallies.remove("t9/1/on_air");
        waiting.insert(parameter.path.clone(), Entry { param: parameter, value: json!(true), rev: 4 });
        settle(&mut waiting, &mut known, now);
        assert_eq!(shown(), Some(json!(true)));
    }

    #[test]
    fn a_parameter_with_no_value_yet_has_the_empty_value_of_its_type() {
        assert_eq!(empty_value(&Kind::Bool), Some(json!(false)));
        assert_eq!(empty_value(&Parameter::number("t", "t/level", "T · LEVEL", -80.0, 0.0, "dB", 0.1).kind), Some(json!(0.0)));
        assert_eq!(empty_value(&Parameter::number("t", "t/frequency", "T · FREQUENCY", 20.0, 20000.0, "Hz", 1.0).kind), Some(json!(20.0)));
        assert_eq!(empty_value(&Parameter::options("t", "t/source", "T · SOURCE", &["", "TB1"]).kind), Some(json!("")));
        assert_eq!(empty_value(&Parameter::options("t", "t/mode", "T · MODE", &["AUTO", "MANUAL"]).kind), Some(json!("AUTO")));
        assert_eq!(empty_value(&Kind::Text), Some(json!("")));
        assert_eq!(empty_value(&Kind::Action), None);

        // The tally comes at once, with the empty value; the device's first value replaces it; a null keeps the last.
        let mut known = std::collections::HashSet::new();
        let parameter = Parameter::boolean("t", "t8/1/on", "T 1 · ON");
        publish(&Entry { param: parameter.clone(), value: Value::Null, rev: 0 }, &mut known);
        assert_eq!(crate::state().lock().unwrap().tallies["t8/1/on"].value, json!(false));
        publish(&Entry { param: parameter.clone(), value: json!(true), rev: 1 }, &mut known);
        publish(&Entry { param: parameter, value: Value::Null, rev: 2 }, &mut known);
        assert_eq!(crate::state().lock().unwrap().tallies["t8/1/on"].value, json!(true));
    }
}
