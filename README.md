# NMOS IS-07 (N9013)

<!-- made:blocks -->
## Block diagrams

Solid lines: audio or data. Dotted lines: side chain or control. What each block does: [BLOCKS.md](BLOCKS.md).

### N9013-NODE NMOS IS-07 Node, Tallies and Pipe

```mermaid
flowchart LR
    N9013_NODE__parameters(["PARAMETER REGISTRY"])
    N9013_NODE__signal>"SIGNAL TALLIES"]
    N9013_NODE__lamps(["POSTED LAMPS"])
    N9013_NODE__tallies[("TALLY STORE")]
    N9013_NODE__published["PUBLISHED SET"]
    N9013_NODE__access{{"WRITE GUARD"}}
    N9013_NODE__is05[["IS-05 SENDERS"]]
    N9013_NODE__node(["IS-04 + EVENTS API"])
    N9013_NODE__websocket(["WEBSOCKET"])
    N9013_NODE__mqtt(["MQTT CLIENT"])
    N9013_NODE__registrar[["REGISTRATION"]]
    N9013_NODE__face(["GET /api/is07"])
    N9013_NODE__parameters --> N9013_NODE__tallies
    N9013_NODE__signal --> N9013_NODE__tallies
    N9013_NODE__lamps --> N9013_NODE__tallies
    N9013_NODE__tallies --> N9013_NODE__published
    N9013_NODE__published --> N9013_NODE__node
    N9013_NODE__tallies --> N9013_NODE__websocket
    N9013_NODE__published --> N9013_NODE__mqtt
    N9013_NODE__tallies --> N9013_NODE__face
    N9013_NODE__node --> N9013_NODE__registrar
    N9013_NODE__access -.-> N9013_NODE__is05
    N9013_NODE__is05 -.-> N9013_NODE__websocket
    N9013_NODE__is05 -.-> N9013_NODE__mqtt
    N9013_NODE__published -.-> N9013_NODE__registrar
```

### N9013-WILD NMOS IS-07 Wild

```mermaid
flowchart LR
    N9013_WILD__bonjour(["BONJOUR BROWSE"])
    N9013_WILD__ask{{"WATCHED GATE"}}
    N9013_WILD__list["SENDER LISTING"]
    N9013_WILD__state["SENDER STATE"]
    N9013_WILD__wild(["WILD LIST"])
    N9013_WILD__bonjour --> N9013_WILD__list
    N9013_WILD__list --> N9013_WILD__state
    N9013_WILD__state --> N9013_WILD__wild
    N9013_WILD__ask -.-> N9013_WILD__list
```

### N9013-TALLY-IN NMOS IS-07 Tally In

```mermaid
flowchart LR
    N9013_TALLY_IN__pick(["FACE PICK"])
    N9013_TALLY_IN__patch(["CONTROLLER PATCH"])
    N9013_TALLY_IN__is05[["IS-05 ACTIVATION"]]
    N9013_TALLY_IN__subscribe(["WEBSOCKET CLIENT"])
    N9013_TALLY_IN__value[("TALLY VALUE")]
    N9013_TALLY_IN__face(["RECEIVED TALLY"])
    N9013_TALLY_IN__subscribe --> N9013_TALLY_IN__value
    N9013_TALLY_IN__value --> N9013_TALLY_IN__face
    N9013_TALLY_IN__pick -.-> N9013_TALLY_IN__is05
    N9013_TALLY_IN__patch -.-> N9013_TALLY_IN__is05
    N9013_TALLY_IN__is05 -.-> N9013_TALLY_IN__subscribe
```

<!-- /made:blocks -->

<!-- made:top -->
| Module | What it does | Live module | Archive document | Core code |
|---|---|---|---|---|
| **N9013 NMOS IS-07 Node** | EVERY TALLY AS AN NMOS EVENT | [#discovery-4](https://xtm.wbsps.ca/#discovery-4) | new module | [wbs-is07](https://github.com/WardBeckSystems/N9013-NMOS-IS-07.WBSps.ca/tree/main/rust/src) |
| **N9013 NMOS IS-07 Tallies** | THE TALLIES OF ONE VIEW THAT ARE ON | [#discovery-4](https://xtm.wbsps.ca/#discovery-4) | new module | [wbs-is07](https://github.com/WardBeckSystems/N9013-NMOS-IS-07.WBSps.ca/tree/main/rust/src) |
| **N9013 NMOS IS-07 Pipe** | THE LAST CHANGES OF THE TALLIES | [#discovery-4](https://xtm.wbsps.ca/#discovery-4) | new module | [wbs-is07](https://github.com/WardBeckSystems/N9013-NMOS-IS-07.WBSps.ca/tree/main/rust/src) |
| **N9013 NMOS IS-07 Wild** | THE TALLIES OF OTHER NODES | [#discovery-4](https://xtm.wbsps.ca/#discovery-4) | new module | [wbs-is07](https://github.com/WardBeckSystems/N9013-NMOS-IS-07.WBSps.ca/tree/main/rust/src) |
| **N9013 NMOS IS-07 Tally In** | ONE TALLY FROM ANOTHER NODE | [#discovery-4](https://xtm.wbsps.ca/#discovery-4) | new module | [wbs-is07](https://github.com/WardBeckSystems/N9013-NMOS-IS-07.WBSps.ca/tree/main/rust/src) |
<!-- /made:top -->

**N9013** is the NMOS IS-07 module of the Ward-Beck console. Its number is the port of its node. In the XTM:
NMOS → NMOS IS-07. It sends every channel-on lamp, lit lamp and selection key of the Ward-Beck console as an
[AMWA IS-07](https://specs.amwa.tv/is-07/) tally event, and it hears the tallies of other nodes. The mic is on: `true`. There is signal: `true`.

| What lights | Its tally |
|---|---|
| a lamp on the face (`data-…-lamp`, `…-led`, lit / on / active / live) | true while lit |
| a latching key (`aria-pressed`, a switch) | true while pressed |
| a selection key (a button that lights when picked) | true while picked |
| **SIG** on every MXL flow, from the TAP itself | true while any channel peaks over −50 dBFS (1 s hold) |
| **every parameter** of the Tap's registry (`/api/params`, from the TAP itself, no page needed) | its value, typed: `faders/3/level` a `number` (/type: min, max, step in hundredths, unit `dB`), a bool `boolean`, an enum `string/enum/<name>` with its values, text `string`; a tally from the start, with the empty value of its type (false, 0, "") until its device answers |

Each published tally is one IS-07 event source, flow and sender on this module's own NMOS node (which tallies are
published: [Which tallies are published](#which-tallies-are-published)):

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

## Which tallies are published

| `WBS_IS07_PUBLISH` | The NMOS node lists |
|---|---|
| `all` (the default) | every tally |
| `asked` | only the switched-on groups and paths |

Under `asked`, the groups `TALLY`, `SIG`, `NDI` and `VISION MIXER` are on until somebody changes the set. An entry is a
group or one exact path. A tally with no group (from an outside client) is switched by its path; the face lists it under
NO GROUP. Switch entries on the face (the IS-07 PUBLISH module), or:

```sh
curl -s localhost:8467/api/is07 -d '{"publish": ["COMS", "faders/3/level"], "unpublish": ["NDI"]}'
```

The Tap checks who calls before this module gets the request: a program on this computer can change the set, and one on
another computer needs the token of the Tap (`WBS_API_TOKEN`), as for each other POST.

The set is saved in `is07-published.json`, beside `tap.json`. A tally that its group publishes stays published until
the group is off.

Every tally stays in the store, on `/api/is07`, for SNMP and for the faces, and it comes back with the same ids. A
tally that is not published:

- has no source, flow or sender in IS-04, IS-05, the Events API's list, the registry or MQTT (its retained MQTT state
  is cleared). A controller cannot ask for it over NMOS: switch it on in the Tap.
- still answers a WebSocket subscription and `/x-nmos/events/v1.0/sources/{id}/state` and `/type`, so a receiver
  connected before keeps working. An MQTT receiver gets nothing.

## Front

<!-- made:front -->
<img src="docs/front.png" alt="The front of the N9013 NMOS IS-07 Node" height="420">
<img src="docs/front-n9013-nmos-is-07-tallies.png" alt="The front of the N9013 NMOS IS-07 Tallies" height="420">
<img src="docs/front-n9013-is-07-pipe.png" alt="The front of the N9013 NMOS IS-07 Pipe" height="420">
<img src="docs/front-n9013-is-07-wild.png" alt="The front of the N9013 NMOS IS-07 Wild" height="420">
<img src="docs/front-n9013-is-07-tally-in.png" alt="The front of the N9013 NMOS IS-07 Tally In" height="420">
<!-- /made:front -->

## In its bucket

<!-- made:bucket -->
<img src="docs/bucket.png" alt="The whole bucket: DISCOVERY in the XTM" width="100%">
<!-- /made:bucket -->

## Its board

<!-- made:board -->
Hold the model number N9013 for 0.6 s: the board opens.

<img src="docs/pcb.png" alt="The board: IN, GUIDE, CIRCUIT, SETTINGS, OUT" width="100%">
<!-- /made:board -->

## How to use

<!-- made:use -->
Open the XTM at [#discovery-4](https://xtm.wbsps.ca/#discovery-4). The [Ward-Beck Audio Tap](https://github.com/WardBeckSystems/Ward-Beck-Audio-Tap) must run on the same computer.

**N9013 NMOS IS-07 Node**

1. WATCH NODE turn green.
2. PUSH CH ON at an M470F until lit.
3. WATCH ON count the tallies that are on.
4. WATCH WS turn green when a receiver connects.

**N9013 NMOS IS-07 Tallies**

1. PUSH CH ON at an M470F until lit.
2. WATCH its line come in under its title.
3. PUSH CH ON again to turn it off.
4. WATCH its line go away.

**N9013 NMOS IS-07 Pipe**

1. PUSH CH ON at an M470F until lit.
2. WATCH its line come in at the top.
3. WATCH the time on the line.

**N9013 NMOS IS-07 Wild**

1. WATCH the list fill with outside tallies.
2. PUSH RX on a line.
3. WATCH RX light. The receiver follows it.

**N9013 NMOS IS-07 Tally In**

1. PUSH RX on a sender in WILD.
2. WATCH CONNECTED turn green.
3. WATCH the top line. Green means on.
4. PUSH × to let the sender go.
5. WATCH the lines go away.
<!-- /made:use -->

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
| IS-07 PUBLISH (only with `WBS_IS07_PUBLISH=asked`) | ON / OFF, ›, ‹ | Switches a group or one tally into the node's senders; › opens a group; the last line turns the pages |

Without the Tap, IS-07 NODE shows **NO TAP**.

## Ins and outs

<!-- made:io -->
In: data only, no audio; out: data only, no audio.
<!-- /made:io -->

## API

<!-- made:api -->
The Tap answers on `http://localhost:8467`. The answers below are from a Tap with no settings, cut where "…" stands. Send a body with `curl -s localhost:8467/<route> -d '<body>'`.

**`GET /api/is07`**

```json
{
  "node": {
    "port": 9013,
    "url": "http://192.0.2.20:9013",
    "ws": "ws://192.0.2.20:9013/x-nmos/events/v1.0/ws",
    "node_id": "c9187c42-b450-50b9-897d-2c219c73bf22",
    "receiver_id": "1a8650f1-9dab-5214-a1eb-284cd859b0b3",
    "live": false,
    "mode": null,
    "registry": null
  },
  "mqtt": { "broker": null, "connected": false, "published": 0, "error": null },
  "rev": 500,
  "head": 10461,
  "more": true,
  "count": 10461,
  "subscribers": 0,
  "since": 0,
  "tallies": [
    {
      "path": "paging/zone1/busy",
      "label": "PAGING ZONE 1 · BUSY",
      "group": "PAGING",
      "value": false,
      "type": "boolean",
      "…": "5 more keys"
    },
    "… 499 more"
  ],
  "events": [
    { "at": 1797520000, "path": "racks/m466-48/out_db", "label": "M466.48 · OUT", "value": 0 },
    "… 63 more"
  ],
  "wild": [],
  "rx": {
    "sender_id": null,
    "active": false,
    "connection_uri": null,
    "source_id": null,
    "connected": false,
    "label": "",
    "value": null,
    "event_type": "",
    "…": "3 more keys"
  }
}
```

**`POST /api/is07`**

```jsonc
{"advertise":true}
   → { "rev": 10490, "boot": 1000000000 }
```
<!-- /made:api -->

## Hooks and handles

<!-- made:hooks -->
### DSP and engine

Crate [`wbs-is07`](https://github.com/WardBeckSystems/N9013-NMOS-IS-07.WBSps.ca/tree/main/rust/src)

| Public item | What it does |
|---|---|
| `fn plug()` | Registers the IS-07 plugin with the host. |
| `fn status(since: u64, limit: usize) -> Value` | GET /api/is07: what the face draws (the tallies changed after `since`, the events, node, MQTT, WILD, TALLY IN). |
| `fn devices() -> Vec<wbs_plugin::Device>` | Gives IS-07's devices (GET /api/plugins): its NMOS node (:9013, IS-04 + IS-05 + IS-07 WebSocket, each tally a source of it), the TALLY IN receiver and the MQTT client. |
| `fn live() -> bool` | Tells if the node serves: not when the install profile announces nothing (listen, local) or in a dry run. |
| `fn start()` | Starts the module's threads: parameters, the node (and its registrar), MQTT, signal and WILD. |
| `fn shutdown()` | Sends IS-07 "shutdown" for each tally to each subscriber, then waits 100 milliseconds. |

### Face

| Export | File | What it is |
|---|---|---|
| `class Is07View` | [web/index.ts](web/index.ts) | The IS-07 view: NODE, one module for each view, PIPE, WILD and TALLY IN. |

`data-*` handles (the code looks for them): `data-is07-group`, `data-is07-page`, `data-is07-publish`, `data-is07-rx`, `data-nmos-kit`.

`data-*` marks (the face writes them; the XTM's shell or CSS reads them): `data-is07-skip`, `data-rack-break`, `data-rack-group`.
<!-- /made:hooks -->

## Build with it

<!-- made:build -->
The crate `wbs-is07` is a member of the workspace of the [Ward-Beck Audio Tap](https://github.com/WardBeckSystems/Ward-Beck-Audio-Tap), where this repo is `modules/NMOS-IS-07.WBSps.ca`. It builds there, not alone. Another crate of the workspace uses it with:

```toml
[dependencies]
wbs-is07 = { path = "../../NMOS-IS-07.WBSps.ca/rust" }
```

The example [rust/examples/use_it.rs](rust/examples/use_it.rs):

```rust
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
```

Build and test:

```sh
git clone --recurse-submodules https://github.com/WardBeckSystems/Ward-Beck-Audio-Tap && cd Ward-Beck-Audio-Tap
cargo test -p wbs-is07
cargo run -p wbs-is07 --example use_it

# the face, in the XTM
git clone --recurse-submodules https://github.com/WardBeckSystems/XTM.WBSps.ca && cd XTM.WBSps.ca
npm install && npx vite
```
<!-- /made:build -->

## Reuse it

<!-- made:reuse -->
- **As a Tap plugin**: `wbs-is07` plugs into the Audio Tap. Put it in the dependencies of `host/`; the host finds its `plug()`. Leave it out, and the Tap runs without it.
- **As a face**: the XTM mounts this repo as `NMOS-IS-07.WBSps.ca/`. The face imports the parts that it shares (the module shell, the dot screens) from the `src/` of the XTM, so it runs inside the XTM or a page with that folder. The XTM uses it so (`src/views/discovery-view.ts`):

  ```ts
  import { Is07View } from '../../NMOS-IS-07.WBSps.ca/web';
  ```
- **Licence**: Apache 2.0 ([LICENSE](LICENSE), [NOTICE](NOTICE)). Keep the notices. Ward-Beck Systems is a trademark; the licence does not cover the name.
<!-- /made:reuse -->

## Test

<!-- made:test -->
The tests and the procedure by hand: [TEST.md](TEST.md). From the XTM's folder:

```sh
node tools/module-test.mjs NMOS-IS-07.WBSps.ca
```
<!-- /made:test -->

## Use it in your own work

- **As a tally source:** point any IS-07 receiver at the WebSocket or the MQTT topics above. No change to the console.
- **As a place for your own tallies:** `POST /api/is07` with
  `{"lamps": {"demo/on-air": {"label": "ON AIR", "group": "DEMO", "value": true}}}`. It is an NMOS sender at once.
- **The reply:** `POST` gives `{changed, rx, rev, boot}`. `changed` and `rx` show only when you send `lamps` or `rx`.
  A refused `rx` pick is in `rx.error`.
- **To take a source into TALLY IN:** send `{"rx": {"connection_uri": "ws://…", "source_id": "…"}}`.
  Send `{"rx": null}` to let it go.
- **To read:** `GET /api/is07?since=<rev>&limit=<count>`. While `more` is true, ask again with `since=<rev>`.
- **Writes to :9013:** a web page that the Tap does not know cannot write (403). See `WBS_ALLOW_ORIGINS`.
- **The WebSocket:** a web page that the Tap does not know cannot open it (403). A program that sends no `Origin`, or
  the node's own address, connects. The HTTP reads stay open to every page, as IS-04, IS-05 and IS-07 require.
- **As a crate:** `wbs-is07` builds in the workspace of the Ward-Beck Audio Tap.
  [rust/examples/use_it.rs](rust/examples/use_it.rs) sets a tally and reads its IS-07 message:
  `cargo run -p wbs-is07 --example use_it`.

## Install and deploy

The IS-07 node is part of the Ward-Beck Audio Tap. You do not install it separately.

1. Install the Audio Tap. Do the steps in the [Quick Start of the Tap](https://github.com/WardBeckSystems/Ward-Beck-Audio-Tap#readme).
2. Open the XTM at [#discovery-4](https://xtm.wbsps.ca/#discovery-4).

To deploy a change (maintainer):

1. Commit the change in its repository. Then move the submodule pointer in the XTM and in the Tap.
2. Engine: in the Tap, run `cargo build --release`. Then run `bash linux/install.sh`.
3. Face: in the XTM, run `python3 deploy.py --dry-run --no-bump`. This builds and tests, but does not upload.
4. Run `python3 deploy.py` to upload the XTM.

## MIDI 2.0

MIDI (Musical Instrument Digital Interface) 2.0 profile: [midi/README.md](midi/README.md) and
[midi/profile.json](midi/profile.json). A tool writes these files. Do not edit them.

- The profile is a draft. It uses the development manufacturer identifier 7D.
- The profile is not registered with the MIDI Association.
- Bucket CONTROL (19), profile `7D 00 00 13 01`.
- This module publishes no parameters of its own. Thus the profile lists none.
- The [MIDI module](https://github.com/WardBeckSystems/MIDI.WBSps.ca) of the Tap serves the MIDI devices.

## Files

| File | Job |
|---|---|
| `rust/src/lib.rs` | The crate root: `GET`/`POST /api/is07`, the devices list, the start and the shutdown |
| `rust/src/node.rs` | The NMOS node's resources and routes (IS-04 Node API, IS-05, IS-07 Events API) |
| `rust/src/http.rs` | The node's HTTP/1.1 listener on :9013 (and the WebSocket upgrade) |
| `rust/src/registrar.rs` | The registration with a registry, or the advertisement peer to peer |
| `rust/src/connection.rs` | The IS-05 Connection API: staged, active, activations, bulk |
| `rust/src/websocket.rs` | The IS-07 WebSocket, the sending side |
| `rust/src/mqtt.rs` | The IS-07 MQTT client |
| `rust/src/receiver.rs` | TALLY IN, the node's IS-07 receiver |
| `rust/src/wild.rs` | WILD: the IS-07 senders of other nodes, with their state |
| `rust/src/signal.rs` | The SIG tallies (signal on each MXL flow) |
| `rust/src/parameters.rs` | The Tap's parameter registry as typed tallies, every parameter from the start |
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

## Test this repository alone

A clone of this repository is enough: the shared crates come from git.

```sh
cargo test --locked --manifest-path rust/Cargo.toml
```

## Licence

Licensed under the Apache License 2.0 (see LICENSE and NOTICE). © 2016 Tony Kuzub, contributor and maintainer
(i@like.audio). Ward-Beck Systems is a trademark.
