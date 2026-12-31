# Block diagrams: NMOS-IS-07.WBSps.ca

Written from `blocks.json` by `tools/block_diagrams.py`; do not edit by hand. Solid lines: audio or data. Dotted lines: side chain or control.

## N9013-NODE NMOS IS-07 Node, Tallies and Pipe

Read from: [rust/src/plugin.rs](rust/src/plugin.rs), [rust/src/lib.rs](rust/src/lib.rs), [rust/src/node.rs](rust/src/node.rs), [rust/src/http.rs](rust/src/http.rs), [rust/src/websocket.rs](rust/src/websocket.rs), [rust/src/mqtt.rs](rust/src/mqtt.rs), [rust/src/registrar.rs](rust/src/registrar.rs), [rust/src/connection.rs](rust/src/connection.rs), [rust/src/published.rs](rust/src/published.rs), [rust/src/parameters.rs](rust/src/parameters.rs), [rust/src/signal.rs](rust/src/signal.rs)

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

| Block | Role | What it does | Parameters |
|---|---|---|---|
| PARAMETER REGISTRY | input | Every Tap parameter as a tally; changes taken each 100 ms | – |
| SIGNAL TALLIES | detector | Each 250 ms while heard: each MXL flow over -50 dBFS, held 1 s, last 2400 samples | – |
| POSTED LAMPS | input | POST /api/is07 {lamps} from LOGIC or a script | – |
| TALLY STORE | store | Boolean, number, string or enum per path, with revision and events (wbs-tally) | – |
| PUBLISHED SET | filter | WBS_IS07_PUBLISH all (default) or asked: groups NDI, SHOWS, SIG, TALLY, VISION MIXER plus switched-on entries | – |
| WRITE GUARD | switch | PATCH and bulk POST need an allowed peer or token and an allowed web origin; WebSocket checks the origin | – |
| IS-05 SENDERS | control | staged/active, immediate or scheduled activation, master_enable, bulk; 423 while pending | – |
| IS-04 + EVENTS API | output | HTTP on :9013: node, sources, flows, senders, receivers; type and state of each source | – |
| WEBSOCKET | output | /x-nmos/events/v1.0/ws: subscribe, state, changes; closed after 12 s without health | – |
| MQTT CLIENT | output | MQTT 3.1.1 QoS 0, retained x-nmos/events/1.0/{source}/{type}, Last Will, retry 5 s | – |
| REGISTRATION | control | Registry with heartbeat each 5 s, else peer to peer on _nmos-node._tcp after 5 s | – |
| GET /api/is07 | output | Tallies since a revision, at most 500 per reply, events and node state | – |

## N9013-WILD NMOS IS-07 Wild

Read from: [rust/src/lib.rs](rust/src/lib.rs), [rust/src/wild.rs](rust/src/wild.rs), [rust/src/receiver.rs](rust/src/receiver.rs)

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

| Block | Role | What it does | Parameters |
|---|---|---|---|
| BONJOUR BROWSE | input | _nmos-node._tcp and _nmos-query._tcp of other nodes | – |
| WATCHED GATE | switch | Looks each 3 s, only within 10 s of GET /api/is07 | – |
| SENDER LISTING | processor | IS-07 senders, at most 200; listed again after 30 s; own node skipped | – |
| SENDER STATE | processor | IS-05 active transport (kept 60 s) and Events API state of each sender | – |
| WILD LIST | output | Label, type, transport, value and source, in GET /api/is07 | – |

## N9013-TALLY-IN NMOS IS-07 Tally In

Read from: [rust/src/plugin.rs](rust/src/plugin.rs), [rust/src/receiver.rs](rust/src/receiver.rs), [rust/src/connection.rs](rust/src/connection.rs), [rust/src/node.rs](rust/src/node.rs)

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

| Block | Role | What it does | Parameters |
|---|---|---|---|
| FACE PICK | input | POST /api/is07 {rx}: connection_uri and source_id, or null to let go | – |
| CONTROLLER PATCH | input | IS-05 PATCH of the one receiver's staged on :9013 | – |
| IS-05 ACTIVATION | control | Checks and activates; the face pick is an immediate activation | – |
| WEBSOCKET CLIENT | input | Subscribes to the sender, health each 5 s, connects again after 5 s | – |
| TALLY VALUE | store | Connected, label, value and error | – |
| RECEIVED TALLY | output | Shown as rx in GET /api/is07 | – |
