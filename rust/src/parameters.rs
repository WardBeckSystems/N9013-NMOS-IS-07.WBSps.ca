// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The Tap's parameter registry (`wbs_plugin::params`) as IS-07 tallies, with no page open.
//!
//! Why: a controller must see each parameter of the Tap, also when no XTM (Ward-Beck XTM console) page is open. It is a separate file because
//! it reads the registry. lib.rs starts run().
//!
//! Each parameter with a value is one tally:
//! - Its path is the parameter's path ("faders/3/level"), its label the parameter's label ("FADERS 3 · LEVEL"), and
//!   its group the module ("FADERS").
//! - Its type follows IS-07: boolean; number (its /type has minimum, maximum and step in hundredths, and its unit); an enum as
//!   string/enum/<name> with its values; text as string.
//! - Actions (keys with no value) are not tallies.
//!
//! Each change in the registry is a change here within 100 milliseconds. While somebody hears the tallies, the registry reads
//! its modules at its quick rate.

use serde_json::{json, Value};
use std::time::Duration;
use wbs_plugin::params::{Kind, Param};

/// Gives the (event type, /type) of a parameter, or None for an action.
///
/// Why: a controller must know the range, the unit and the values of each parameter.
pub fn type_of(parameter: &Param) -> Option<(String, Value)> {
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

/// The parameters thread: each 100 milliseconds, it sets a tally for each parameter that changed.
///
/// Why: lib.rs start() starts it, also in a dry run (GET /api/is07 shows the parameters).
pub fn run() {
    let mut rev = 0;
    let mut known = std::collections::HashSet::new();
    while !wbs_common::is_shutting_down() {
        if crate::listened() {
            wbs_plugin::params::want();
        }
        let (now, changed) = wbs_plugin::params::since(rev);
        for change in changed {
            if change.value.is_null() {
                continue;
            }
            let Some((event_type, type_json)) = type_of(&change.param) else { continue };
            if known.insert(change.param.path.clone()) {
                crate::typed(&change.param.path, event_type, type_json);
            }
            crate::set(&change.param.path, &change.param.label, &change.param.module.to_uppercase(), change.value, "tap");
        }
        rev = now;
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_carry_range_and_unit_and_enums_their_values() {
        let number = Param::number("faders", "faders/3/level", "FADERS 3 · LEVEL", -80.0, 0.0, "dB", 0.1);
        let (event_type, type_json) = type_of(&number).unwrap();
        assert_eq!(event_type, "number");
        assert_eq!(type_json["min"], json!({"value": -8000, "scale": 100}));
        assert_eq!(type_json["unit"], "dB");
        let options = Param::options("coms", "coms/ifb/2/order/1", "IFB 2 · ORDER 1", &["", "TB1"]);
        let (event_type, type_json) = type_of(&options).unwrap();
        assert_eq!(event_type, "string/enum/coms-ifb-order");
        assert_eq!(type_json["values"][1]["value"], "TB1");
        assert!(type_of(&Param::action("x", "x/go", "GO")).is_none());
    }

    #[test]
    fn a_number_parameter_is_a_number_tally() {
        let parameter = Param::number("t", "t7/3/level", "T 3 · LEVEL", -80.0, 0.0, "dB", 0.1);
        let (event_type, type_json) = type_of(&parameter).unwrap();
        crate::typed(&parameter.path, event_type, type_json);
        assert!(crate::set(&parameter.path, &parameter.label, "T", json!(-12.5), "tap"));
        let tally = crate::state().lock().unwrap().tallies["t7/3/level"].clone();
        assert_eq!(tally.event_type(), "number");
        assert_eq!(tally.state()["payload"], json!({"value": -1250, "scale": 100}));
        assert_eq!(tally.type_json()["unit"], "dB");

    }
}
