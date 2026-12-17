// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! A tally in, its IS-07 state message out. No network: start() is what serves the node on :9013.
use serde_json::json;

fn main() {
    let changes = wbs_is07::listen(); // each change from now on: (source id, IS-07 message)
    let changed = wbs_is07::set("demo/on-air", "ON AIR", "DEMO", json!(true), "demo");
    let again = wbs_is07::set("demo/on-air", "ON AIR", "DEMO", json!(true), "demo");
    assert!(changed && !again); // the same value is no event
    let (source, message) = changes.recv().unwrap();
    println!("source {source}: {message}");
    assert_eq!(wbs_is07::value("demo/on-air"), Some(json!(true)));
}
