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
| **N9013 NMOS IS-07 Tallies** | THE TALLIES OF ONE BUCKET THAT ARE ON | [#discovery-4](https://xtm.wbsps.ca/#discovery-4) | new module | [wbs-is07](https://github.com/WardBeckSystems/N9013-NMOS-IS-07.WBSps.ca/tree/main/rust/src) |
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

A parameter that its module marks `own_tally` (the on-air tallies of the FADERS, `faders/<n>/on_air`, XTM #401) has
its tally set by the module itself, at the change. For such a parameter the value of the registry is written only when
it differs from the tally and the tally did not change for 1 second (`rust/src/parameters.rs`). So a quick on, off, on
gives three events and no more, and a store that lost the tally gets it again from the registry.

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

## Manual

<!-- made:manual -->
The same manual is in the console: put the pointer on the module and press **?**.

- N9013 NMOS IS-07 Node
- N9013 NMOS IS-07 Tallies
- N9013 NMOS IS-07 Pipe
- N9013 NMOS IS-07 Wild
- N9013 NMOS IS-07 Tally In
- N9013 NMOS IS-07 Publish

### N9013 NMOS IS-07 Node

#### What it is for

This module sends the lamps, keys and parameters of the console as tallies to other equipment. NMOS IS-07 is the standard for events and tallies on a network. Use it to light a tally lamp in another room or on another make of equipment.

#### How it works

The Audio Tap runs an NMOS node on port 9013. Each published tally is one sender on it: true while the lamp or key is on, or the value of a parameter. A receiver connects by WebSocket at ws://\<computer>:9013/x-nmos/events/v1.0/ws. When the network has an MQTT (Message Queuing Telemetry Transport) broker, the Tap also sends the tallies there. The node registers with an NMOS registry, or it announces itself when there is none.

#### On the face

| No. | Control | What it does |
|---|---|---|
| 1 | **REG or P2P** | Shows how the node is on the network. REG is registered, with the address of the registry. P2P is peer to peer, with the port. NODE in the dark means that it is not announced. |
| 2 | **WS** | Lights while a receiver is connected by WebSocket. RX gives the number of receivers. |
| 3 | **MQTT** | Lights while the MQTT broker is connected, and shows its address. It shows “no broker” when there is none. |
| 4 | **ON** | Shows how many tallies are on, and the total number. |
| 5 | **TOOLKIT** | Installs, starts and stops the NMOS toolkit: a registry and the test tool of AMWA (Advanced Media Workflow Association) in Docker. It says INSTALL, LAUNCH, TOOLKIT or DOCKER, as the state is. |
| 6 | **REGISTRY and TESTING** | Shown only while the toolkit runs. Open the pages of the toolkit. |

#### How to send a tally to another device

1. Look at the first line. Wait until it shows REG or P2P in green.
2. Open the NMOS controller of your network.
3. Find the sender with the name of the lamp or key.
4. Connect that sender to the receiver of your device.
5. Push the key on the console and look at the device.

**Result:** WS lights, and the device follows the key.

#### How to connect a device that has no NMOS controller

1. Push the key on the console, and find its line in the tallies modules.
2. Hold the pointer on the line and read the source number.
3. Set the device to ws://\<computer>:9013/x-nmos/events/v1.0/ws.
4. Set the source number in the device.

**Result:** WS shows one more RX, and the device follows the tally.

#### If something is wrong

| What you see or hear | Why | What to do |
|---|---|---|
| The first line shows NO TAP. | The Audio Tap does not run on this computer. | Start the Ward-Beck Audio Tap on this computer. If you do not have it, push the NO TAP screen to download it. |
| The first line shows NODE and is dark. | The install profile of the Tap does not permit it to announce on the network. | Install the Tap again with a profile that announces. |
| WS stays dark after you connect a receiver. | The receiver cannot reach port 9013 of this computer. | Open port 9013 in the firewall. Then connect the receiver again. |
| A tally is not in the list of the NMOS controller. | The Tap publishes only the groups that were switched on. | Look for the IS-07 PUBLISH module at the end of the tab. Push the key of the group there until it says ON. |
| RECEIPTS shows a receiver with NOT RECEIVED or LOST. | The receiver did not confirm the last value of a tally within the wait, or its connection stopped without a close. | Look at the device: its power, its network and what it shows. Push × on the line only when the device is gone for good. |

#### Good to know

- IS-07 PUBLISH shows only when the Tap starts with WBS\_IS07\_PUBLISH=asked. Without that setting, all tallies are published.
- A RECEIPTS module comes in when a tally has a receiver that the Tap knows, such as a tally lamp or a WebSocket receiver. It lists each receiver that did not confirm the last value, and counts the tallies that are RECEIVED, WAITING, NOT RECEIVED and SENT ONLY. Push × on a line to take away a receiver that will not come back.

### N9013 NMOS IS-07 Tallies

#### What it is for

These modules show the tallies that are on now, one module for each bucket. Use them to see at a glance which microphones, keys and signals are active.

#### How it works

Each lit lamp, pushed key and picked selection of the console is a tally. The Audio Tap keeps them all, and this module draws only those that are on. The title at the foot is IS-07 and the name of the bucket. A line comes when the tally goes on, and goes away when it goes off.

#### On the face

| No. | Control | What it does |
|---|---|---|
| 1 | **Green titles** | Shown while a tally of a module is on. Show the module that the lines below it belong to. |
| 2 | **List** | Shows one line for each tally that is on: the name of the key or lamp, and its value if it has one. Hold the pointer on a line to read its path, type and identifiers. |
| 3 | **WS** | Lights while a receiver is connected by WebSocket. |
| 4 | **MQTT** | Lights while the MQTT (Message Queuing Telemetry Transport) broker is connected. |

#### How to see if a channel is on

1. Push CH ON at an M470F fader until it lights.
2. Look at the module of its bucket on this tab.
3. Find the line of the channel.
4. Push CH ON again.

**Result:** The line comes when the channel goes on, and goes away when it goes off.

#### How to read the identifiers of a tally

1. Set the lamp or key on.
2. Hold the pointer on its line.
3. Read the source and sender numbers.

**Result:** You have the numbers that a receiver needs.

#### If something is wrong

| What you see or hear | Why | What to do |
|---|---|---|
| The module of a bucket is not there. | No tally of that bucket is on. | No action is necessary. The module comes with the first tally that goes on. |
| A tally shows here, but the other device does not follow it. | The device is not connected, or it takes another source. | Look at WS. Then compare the source number in the device with that of the line. |
| A bucket has a second module with a number. | More than 16 lines are on. | Read both modules. The number at the foot gives the order. |

### N9013 NMOS IS-07 Pipe

#### What it is for

This module shows the last eight changes of the tallies with their time. Use it to see that a key or lamp really gave a tally, and when.

#### How it works

The Audio Tap writes down each change of a tally. The newest change is at the top, and the ninth goes away. A lit line is a tally that went on. A dark line is one that went off.

#### On the face

| No. | Control | What it does |
|---|---|---|
| 1 | **List** | Shows the name of the tally, the time in hours, minutes and seconds, and the value if it has one. Hold the pointer on a line to read the path. |

#### How to test a tally

1. Look at the top line of the list.
2. Push the key on the console.
3. Look for a new line at the top.
4. Push the key again.

**Result:** A lit line comes for on, and a dark line comes for off.

#### If something is wrong

| What you see or hear | Why | What to do |
|---|---|---|
| The list shows “No change yet”. | No tally changed since the Tap started. | Push a key that lights, and look again. |
| The change that you look for is not there. | More than eight changes came after it. | Make the change again, and look at the list at once. |
| The list moves too fast to read. | A signal lamp or a parameter changes all the time. | Look at the module of the bucket for the state of one tally. |

### N9013 NMOS IS-07 Wild

#### What it is for

This module lists the tallies that other NMOS nodes send. Use it to bring the tally of another device into the Audio Tap.

#### How it works

The Audio Tap finds the IS-07 senders of other nodes and reads their state. RX takes one of them into IS-07 TALLY IN. There is one receiver, so a new pick replaces the old one.

#### On the face

| No. | Control | What it does |
|---|---|---|
| 1 | **List** | Shows each sender with its name, its transport (websocket or mqtt) and its value. A line lights while its tally is on. Hold the pointer on a line to read its address and where it was found. |
| 2 | **RX** | On each line with the websocket transport. Takes this sender into IS-07 TALLY IN. The key lights while it is taken. Push it again to let the sender go. |

#### How to follow the tally of another device

1. Set the tally on at the other device.
2. Find its line in the list.
3. Push RX on the line.
4. Look at IS-07 TALLY IN beside it.

**Result:** RX lights, and IS-07 TALLY IN shows CONNECTED.

#### If something is wrong

| What you see or hear | Why | What to do |
|---|---|---|
| The list shows “No IS-07 senders heard”. | No other node sends IS-07 tallies, or the network stops the announcement. | Make sure that the device is in IS-04 NODES. If not, repair the network or the registry first. |
| A line has no RX key. | That sender uses MQTT (Message Queuing Telemetry Transport), and this receiver takes only websocket. | Pick the websocket sender of the same tally, if the device has one. |
| RX does not light. | The other device refused the connection. | Look at the second line of IS-07 TALLY IN for the cause. |

#### Good to know

- The list has room for 200 senders.

### N9013 NMOS IS-07 Tally In

#### What it is for

This module shows one tally from another device, live. Use it to see that the tally arrives before you depend on it.

#### How it works

The Audio Tap has one IS-07 receiver. You connect it with RX in IS-07 WILD, or an NMOS controller connects it over IS-05. The Tap first reads the state, then follows each change. When the connection stops, the Tap tries again after 5 s.

#### On the face

| No. | Control | What it does |
|---|---|---|
| 1 | **Tally line** | Shown while a sender is connected. Shows the name of the sender and its value. It lights while the tally is on. |
| 2 | **CONNECTED or WAITING** | Shown while a sender is connected. Lights while the connection is good, and shows how many changes were heard. WAITING shows the cause. |
| 3 | **×** | Shown while a sender is connected. Lets the sender go. |

#### How to make sure that an outside tally arrives

1. Push RX on the sender in IS-07 WILD.
2. Wait until the second line shows CONNECTED.
3. Set the tally on at the other device.
4. Look at the first line.
5. Push × when you do not need it.

**Result:** The first line lights and goes dark with the other device.

#### If something is wrong

| What you see or hear | Why | What to do |
|---|---|---|
| The module shows “RX a WILD sender, or IS-05”. | No sender is picked. | Push RX on a line in IS-07 WILD. |
| The second line stays at WAITING. | The other device does not answer at its address. | Read the cause on the line. Then make sure that this computer can reach the device. |
| CONNECTED is lit, but the tally never changes. | You took the wrong sender. | Push ×, and pick the sender again by its name in IS-07 WILD. |

### N9013 NMOS IS-07 Publish

#### What it is for

This module chooses which tallies the node lists on NMOS. Use it to give other equipment only the tallies that it needs.

#### How it works

The module shows only when the Audio Tap was started with WBS\_IS07\_PUBLISH=asked. Then the node lists only the groups and the tallies that are switched on here. A group that is on lists each of its tallies. Without that setting the node lists every tally.

#### On the face

| No. | Control | What it does |
|---|---|---|
| 1 | **PUB** | On the list of the groups. Shows how many tallies the node lists, and the total number. |
| 2 | **›** | On each group. Opens the tallies of the group. |
| 3 | **ON or OFF** | On each group and on each tally. Shows if the node lists it. Push the key to change it. The key of a tally does not move while its group is on. |
| 4 | **‹** | On the top line of an open group. Goes back to the list of the groups. |
| 5 | **Page keys** | On the last line. ‹ and › turn the pages of a long list. The line shows the page and the number of pages. |

#### How to list one tally on NMOS

1. Push › on the group of the tally.
2. Find the line of the tally.
3. Push OFF on the line.
4. Push ‹ on the top line.

**Result:** The key says ON, and PUB counts one more tally.

#### If something is wrong

| What you see or hear | Why | What to do |
|---|---|---|
| The module is not on the tab. | The Audio Tap was started without WBS\_IS07\_PUBLISH=asked, so the node lists every tally. | Start the Audio Tap with WBS\_IS07\_PUBLISH=asked. |
| The key of a tally does not move. | Its group is on, so the node lists each tally of the group. | Push ON on the top line to turn the group off. Then push the key of the tally. |
<!-- /made:manual -->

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

The steps of each job are in the [Manual](#manual).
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
| `fn devices() -> Vec<wbs_plugin::Device>` | Gives IS-07's devices (GET /api/plugins): its NMOS node (:9013, IS-04 + IS-05 + IS-07 WebSocket, each published tally a source of it), the TALLY IN receiver … |
| `fn live() -> bool` | Tells if the node serves: not when the install profile announces nothing (listen, local) or in a dry run. |
| `fn start()` | Starts the module's threads: parameters, the node (and its registrar), MQTT, signal and WILD. |
| `fn shutdown()` | Sends IS-07 "shutdown" for each tally to each subscriber, then waits 100 milliseconds. |

### Face

| Export | File | What it is |
|---|---|---|
| `class Is07View` | [web/index.ts](web/index.ts) | The IS-07 view: NODE, one module for each view, PIPE, WILD and TALLY IN. |
| `const FAULT_LINES` | [web/receipts.ts](web/receipts.ts) | The most fault lines on the module; the rest is a count. |
| `receiptLines(report)` | [web/receipts.ts](web/receipts.ts) | Gives the lines of the RECEIPTS module: the faults first, then how many tallies are in each state. |
| `class ReceiptBook` | [web/receipts.ts](web/receipts.ts) | The book of the Tap; null when the Tap has none or does not answer. |

`data-*` handles (the code looks for them): `data-is07-group`, `data-is07-page`, `data-is07-publish`, `data-is07-remove`, `data-is07-rx`, `data-nmos-kit`.

`data-*` marks (the face writes them; the XTM's shell or CSS reads them): `data-is07-skip`, `data-kit`, `data-kit-open`, `data-rack-break`, `data-rack-group`.
<!-- /made:hooks -->

## Build with it

<!-- made:build -->
The crate `wbs-is07` is a member of the workspace of the [Ward-Beck Audio Tap](https://github.com/WardBeckSystems/Ward-Beck-Audio-Tap), where this repo is `modules/SUB MODULE - NMOS-IS-07.WBSps.ca`. It builds there, and alone in a clone of this repository. Another crate of the workspace uses it with:

```toml
[dependencies]
wbs-is07 = { path = "../../SUB MODULE - NMOS-IS-07.WBSps.ca/rust" }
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
cargo test --manifest-path rust/Cargo.toml
cargo run --manifest-path rust/Cargo.toml --example use_it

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
- **As a face**: the XTM mounts this repo as `SUB MODULE - NMOS-IS-07.WBSps.ca/`. The face imports the parts that it shares (the module shell, the dot screens) from the `src/` of the XTM, so it runs inside the XTM or a page with that folder. The XTM uses it so (`src/views/discovery-view.ts`):

  ```ts
  import { Is07View } from '../../SUB MODULE - NMOS-IS-07.WBSps.ca/web';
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

## Which tallies are published

| `WBS_IS07_PUBLISH` | The NMOS node lists |
|---|---|
| `all` (the default) | every tally |
| `asked` | only the switched-on groups and paths |

Under `asked`, the groups `TALLY`, `SIG`, `NDI`, `VISION MIXER` and `SHOWS` are on until somebody changes the set.
`SHOWS` holds the state of each show and the ON AIR tally of each venue (`venue/<name>/on_air`). Where a set was
already saved before `SHOWS` existed, switch `SHOWS` on by hand. An entry is a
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

## Receipts: did each receiver take the tally

A tally that is sent is not yet a tally that is shown. The Tap keeps a book of the receivers of each tally and of
what each one last confirmed (`wbs-tally`, `receipts.rs`; XTM #451). One dead lamp is one fault.

```sh
curl -s 'localhost:8467/api/is07/receipts?path=faders/3/on_air'
# {"wait_seconds": 1,
#  "faults": [{"receiver": "lamp-2", "label": "BOOTH", "count": 1, "path": "faders/3/on_air", "since": 1798750000.2, "lost": false}],
#  "tallies": [{"path": "faders/3/on_air", "value": true, "at": 1798750000.2, "state": "not_received", "receivers": [
#    {"name": "lamp-1", "label": "STUDIO DOOR", "can": "shown", "proof": "shown", "state": "received", "value": true, "at": 1798750000.3, "lost": false},
#    {"name": "lamp-2", "label": "BOOTH", "can": "shown", "proof": null, "state": "not_received", "value": false, "at": 1798749990.0, "lost": false}]}]}
```

| State | Meaning |
|---|---|
| `none` | The tally has no receiver that is known |
| `cannot` | Its receivers cannot confirm. This is not a fault |
| `waiting` | A receiver has not confirmed the last value yet, and the wait is not over |
| `received` | Each receiver that can confirm did confirm the value that the tally has now |
| `not_received` | A receiver did not confirm within the wait, or its connection is lost |

- Proof has three steps: `sent` (it left the Tap), `taken` (the receiver's program answered), `shown` (the device says
  that its light shows the value). A receiver says the best step that it can give; the answer never claims more.
- The wait is 1 second at the start: `POST /api/is07/receipts {"wait_seconds": 2}` (1 to 30, saved in
  `is07-receivers.json`).
- Each tally with a receiver that can confirm has a second tally, `<path>/received`, in the same group. It is true
  while the state is `received`. So a panel, LOGIC, SNMP and a second console can show the receipt.
- A receipt that is missing is a fault for the health view: the thread `is07-receipts` posts the list to
  `/api/health/report` (source `receipts`, key `receipt:<path>:<receiver>`, kind `connection`). A Tap without the
  health view ignores it.
- `GET /api/is07/receipts` without `path` lists each tally that has a receiver. `faults` has one entry for each
  receiver with a tally that is not received, however many tallies it follows.

How a receiver confirms:

| Receiver | How |
|---|---|
| Any IS-07 WebSocket receiver | After each batch of states the node sends a WebSocket Ping with a number. The Pong with that number confirms the batch as `taken`. Each WebSocket answers a Ping, so equipment of others confirms too. This proves the connection, not the lamp. The receiver has the name of its address: `websocket-192-168-1-20` |
| An IS-07 WebSocket receiver that knows the receipts | The answer of the handshake has the header `X-WBS-Receipts: 1`. The receiver then adds `"receiver": {"name", "label"}` to its subscription, and sends `{"command": "receipt", "source_id", "origin_timestamp", "value"}` after it has shown a state. That is `shown` |
| TALLY IN of another Tap | It sees the header and sends a `receipt` for each state that it took into its own store |
| An MQTT receiver | It is not in the book: the broker stands between |
| The TALLY LAMPS (X749) | The module declares each lamp with the tallies that it follows, and confirms `shown` while the lamp reports the light that it shows (`docs/TALLY-LAMPS.md` in the Tap) |
| A module or a device of your own | `POST /api/is07/receipts {"owner": "my-panel", "receivers": [{"name": "door", "label": "DOOR", "can": "shown", "paths": ["faders/3/on_air"]}]}`, then `{"receipt": {"path": "faders/3/on_air", "receiver": "door", "value": true, "proof": "shown"}}` at each change. `{"remove": "my-panel"}` takes the receivers away |

The face shows the book in a RECEIPTS module (`web/receipts.ts`), only while a tally has a receiver: the faults first,
each with a × key that takes the receiver out of the book, then the count of tallies in each state.

A WebSocket that closes with a Close frame leaves the book. One that falls silent is `not_received` until it comes
back. The WebSocket receivers are not kept over a restart of the Tap.

## Files

| File | Job |
|---|---|
| `rust/src/lib.rs` | The crate root: `GET`/`POST /api/is07`, the devices list, the start and the shutdown |
| `rust/src/node.rs` | The NMOS node's resources and routes (IS-04 Node API, IS-05, IS-07 Events API) |
| `rust/src/http.rs` | The node's HTTP/1.1 listener on :9013 (and the WebSocket upgrade) |
| `rust/src/registrar.rs` | The registration with a registry, or the advertisement peer to peer |
| `rust/src/connection.rs` | The IS-05 Connection API: staged, active, activations, bulk |
| `rust/src/websocket.rs` | The IS-07 WebSocket, the sending side |
| `rust/src/follower.rs` | One WebSocket receiver in the book of receipts: its name, its numbered pings and its pongs |
| `rust/src/receipt_route.rs` | `GET`/`POST /api/is07/receipts`, and the thread that settles the receipts and reports the missing ones |
| `rust/src/mqtt.rs` | The IS-07 MQTT client |
| `rust/src/receiver.rs` | TALLY IN, the node's IS-07 receiver |
| `rust/src/wild.rs` | WILD: the IS-07 senders of other nodes, with their state |
| `rust/src/signal.rs` | The SIG tallies (signal on each MXL flow) |
| `rust/src/parameters.rs` | The Tap's parameter registry as typed tallies, every parameter from the start |
| `rust/src/plugin.rs` | The plugin for the Tap host: the route, the devices and the start |
| `rust/examples/use_it.rs` | The example: a tally in, its IS-07 message out |
| `rust/build.rs` | Writes the plugin's endpoint catalogue |
| `web/index.ts` | The face: the NMOS IS-07 tab of DISCOVERY (`Is07View`) |
| `web/receipts.ts` | The lines of the RECEIPTS module, and the reads of `/api/is07/receipts` |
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
