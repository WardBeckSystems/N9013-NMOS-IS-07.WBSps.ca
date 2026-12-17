# NMOS IS-07 (N9013)

**N9013** is the NMOS IS-07 module of the Ward-Beck console. Its number is the port of its node. In the XTM:
NMOS → NMOS IS-07. It sends every channel-on lamp, lit lamp and selection key of the Ward-Beck console as an
[AMWA IS-07](https://specs.amwa.tv/is-07/) tally event, and it hears the tallies of other nodes. The mic is on: `true`. There is signal: `true`.

| What lights | Its tally |
|---|---|
| a lamp on the face (`data-…-lamp`, `…-led`, lit / on / active / live) | true while lit |
| a latching key (`aria-pressed`, a switch) | true while pressed |
| a selection key (a button that lights when picked) | true while picked |
| **SIG** on every MXL flow, from the TAP itself | true while any channel peaks over −50 dBFS (1 s hold) |
| **every parameter** of the Tap's registry (`/api/params`, from the TAP itself, no page needed) | its value, typed: `faders/3/level` a `number` (/type: min, max, step in hundredths, unit `dB`), a bool `boolean`, an enum `string/enum/<name>` with its values, text `string` |

Each tally is one IS-07 event source, flow and sender on this module's own NMOS node:

| :9013 (`WBS_IS07_PORT`) | |
|---|---|
| `/x-nmos/node/v1.3/` | IS-04: sources and flows `urn:x-nmos:format:data`, `application/json`, `event_type`; senders `urn:x-nmos:transport:websocket` (and `:mqtt` with a broker); receiver TALLY IN |
| `/x-nmos/connection/v1.1/` | IS-05: `staged` / `active` (PATCH, immediate and scheduled activations, 423 while one is pending), `constraints`, `transporttype`, bulk POST; for each sender and TALLY IN |
| `/x-nmos/events/v1.0/sources/{id}/type`, `/state` | IS-07 Events API |
| `ws://…:9013/x-nmos/events/v1.0/ws` | IS-07 WebSocket: `subscription`, `state`, `health` (closed after 12 s without), `shutdown` |
| MQTT | `WBS_IS07_MQTT=host:port` or `_nmos-mqtt._tcp`: state retained on `x-nmos/events/1.0/{source_id}/{event_type}`, `connection_status` with a Last Will |

Registered with an NMOS registry when one is heard (`_nmos-register._tcp`), else advertised peer to peer
(`_nmos-node._tcp`). WILD lists the IS-07 senders out there with their state; RX takes one into TALLY IN.
AMWA nmos-testing (in a network namespace of its own, so that no other node on the LAN answers its registry): IS-04-01
47 pass, IS-05-01 57 pass, IS-07-01 17 pass, none failing. Under `WBS_DRY_RUN`, or when the install profile announces
nothing (listen, local), the Tap serves no node (`WBS_IS07_LIVE=1` serves it in all cases).

## Controls

Each module has N9013 at the top right. The name at its foot tells them apart.

| Module | Part | What it does |
|---|---|---|
| IS-07 NODE | REG / P2P | Green while the node is on NMOS: registered, or peer to peer |
| | WS, MQTT | Green while a receiver subscribes, and while the broker takes the states |
| | ON | The number of tallies that are on |
| | TOOLKIT key | Installs, starts and stops the NMOS toolkit (it says INSTALL, LAUNCH, TOOLKIT or DOCKER) |
| IS-07 and the name of a view | One line for each tally that is on | The green title is the module. The line is the key or lamp |
| IS-07 PIPE | The last 8 changes | The newest first, with its time and value |
| IS-07 WILD | RX | Takes the sender of that line into TALLY IN. Push it again to let go |
| IS-07 TALLY IN | × | Lets the sender go |

Without the Tap, IS-07 NODE shows **NO TAP**.

## Use it in your own work

- **As a tally source:** point any IS-07 receiver at the WebSocket or the MQTT topics above. No change to the console.
- **As a place for your own tallies:** `POST /api/is07` with
  `{"lamps": {"demo/on-air": {"label": "ON AIR", "group": "DEMO", "value": true}}}`. It is an NMOS sender at once.
- **As a crate:** `wbs-is07` builds in the workspace of the Ward-Beck Audio Tap.
  [rust/examples/use_it.rs](rust/examples/use_it.rs) sets a tally and reads its IS-07 message:
  `cargo run -p wbs-is07 --example use_it`.

## Files

| File | Job |
|---|---|
| `rust/src/lib.rs` | The crate root: `GET`/`POST /api/is07`, the devices list, the start and the shutdown |
| `rust/src/node.rs` | The NMOS node's resources and routes (IS-04 Node API, IS-05, IS-07 Events API) |
| `rust/src/http.rs` | The node's HTTP/1.1 listener on :9013 (and the WebSocket upgrade) |
| `rust/src/registrar.rs` | The registration with a registry, or the advertisement peer to peer |
| `rust/src/conn.rs` | The IS-05 Connection API: staged, active, activations, bulk |
| `rust/src/wsock.rs` | The IS-07 WebSocket, the sending side |
| `rust/src/mqtt.rs` | The IS-07 MQTT client |
| `rust/src/rx.rs` | TALLY IN, the node's IS-07 receiver |
| `rust/src/wild.rs` | WILD: the IS-07 senders of other nodes, with their state |
| `rust/src/sig.rs` | The SIG tallies (signal on each MXL flow) |
| `rust/src/params.rs` | The Tap's parameter registry as typed tallies |
| `rust/src/plugin.rs` | The plugin for the Tap host: the route, the devices and the start |
| `rust/examples/use_it.rs` | The example: a tally in, its IS-07 message out |
| `rust/build.rs` | Writes the plugin's endpoint catalogue |
| `web/index.ts` | The face: the NMOS IS-07 tab of DISCOVERY (`Is07View`) |
| `web/is07.css` | The face's styles |
| `module.json` | The cards: model, name, engine and guide of each face |
| `test/module-test.json` | The checks for `tools/module-test.mjs` (see [TEST.md](TEST.md)) |

The store of tallies and one tally's IS-07 messages (state, payload, type, ids, TAI times) are the library
`wbs-tally` (the Tap's `utils/tally`), so that SNMP reads the same one store without a dependency on this plugin
(Ward-Beck-Audio-Tap #19). `lib.rs` re-exports it.

The face imports the NMOS TOOLKIT key through the XTM shell (`src/modules/nmos.ts`), not from NMOS-IS-04.WBSps.ca.

## Mounted

- Tap: `modules/NMOS-IS-07.WBSps.ca` (crate `wbs-is07`).
- XTM: `NMOS-IS-07.WBSps.ca/` (`Is07View` in `src/views/discovery-view.ts`).

## Licence

Licensed under the Apache License 2.0 (see LICENSE and NOTICE). © 2016 Tony Kuzub, contributor and maintainer
(i@like.audio). Ward-Beck Systems is a trademark.
