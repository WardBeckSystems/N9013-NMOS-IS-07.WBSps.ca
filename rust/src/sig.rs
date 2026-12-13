// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! SIG: the signal tallies that the Tap makes itself.
//!
//! Why: the user asked for "there is signal... yes" (user, 2026-12-09). The Tap knows the truth; the face's signal
//! lamps sleep while they are off screen. It is a separate file because it reads the MXL flows. lib.rs starts run().
//!
//! Each MXL flow is one boolean tally "SIG · <flow>". It is true when a channel peaks over −50 dBFS, and false after 1 s
//! under it. Lazy: the thread measures only while somebody hears the tallies (a WebSocket subscriber, the MQTT broker,
//! the face).

use serde_json::json;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// −50 dBFS, the level of "signal". Why: a level over this line is signal; noise under it is not.
pub const ON: f32 = 0.003_162;
/// The time that SIG stays true after the last peak. Why: short gaps must not make the tally blink.
const HOLD: Duration = Duration::from_secs(1);
/// The number of samples read from each flow in each cycle. Why: the last 2400 samples (50 ms at 48 kHz) are enough.
const WINDOW: usize = 2400;

/// Tells if one sample of these channels is over −50 dBFS. Why: run() sets SIG from it.
pub fn present(chans: &[Vec<f32>]) -> bool {
    chans.iter().any(|c| c.iter().any(|s| s.abs() > ON))
}

/// The SIG thread: each 250 ms (while somebody hears), it reads each flow and sets its SIG tally.
///
/// Why: lib.rs start() starts it when the node serves.
pub fn run() {
    let mut heard: HashMap<String, Instant> = HashMap::new();
    loop {
        std::thread::sleep(Duration::from_millis(250));
        if wbs_common::is_shutting_down() {
            return;
        }
        if !crate::listened() {
            continue;
        }
        let mxl = wbs_plugin::services::mxl();
        for id in mxl.flow_ids() {
            let Some(info) = mxl.flow_info(&id) else { continue };
            let Some(head) = mxl.write_head(&id) else { continue };
            let n = WINDOW.min(info.buffer_length);
            if n == 0 {
                continue;
            }
            let start = (head + info.buffer_length - n) % info.buffer_length;
            if present(&mxl.read_planar(&id, start, n)) {
                heard.insert(id.clone(), Instant::now());
            }
            let on = heard.get(&id).is_some_and(|t| t.elapsed() < HOLD);
            let label = if info.label.is_empty() { id.clone() } else { info.label.clone() };
            crate::set(&format!("tap/sig/{id}"), &format!("SIG · {label}"), "SIG", json!(on), "tap");
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn minus_fifty_is_the_line() {
        assert!(!super::present(&[vec![0.0, 0.003, -0.003]]));
        assert!(super::present(&[vec![0.0], vec![0.0, -0.004]]));
    }
}
