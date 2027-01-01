# Test: NMOS IS-07

## Automated test

From a clone of this repository alone: `node test/run.mjs` (it fetches the shell that
[module-interface.json](module-interface.json) names and writes `test/results/`; the guide is "Test a module" in the XTM's
[docs/SDK.md](https://github.com/WardBeckSystems/XTM.WBSps.ca/blob/main/docs/SDK.md#test-a-module)).

Run this command in the XTM ([XTM.WBSps.ca](https://github.com/WardBeckSystems/XTM.WBSps.ca)):

```sh
node tools/module-test.mjs NMOS-IS-07.WBSps.ca
```

The command uses [test/module-test.json](test/module-test.json). It checks these items:

| Check | What it checks |
|---|---|
| `cargo test -p wbs-is07` | A change is one event and a repeat is none. Objects are not tallies. The state message is IS-07 (TAI time, 36-character ids). Numbers go in hundredths. The devices list (node, TALLY IN, MQTT). A tally is a data source, flow and WebSocket sender. HTTP and the WebSocket on a real socket (subscription, state, change, health). With 15,000 tallies held, a `since=0` answer is one page of 500, under 256 kB, and the cursor brings each tally one time. master_enable off and on. IS-05: an immediate activation resolves "auto"; bad PATCHes give 400; a scheduled activation gives 202, then 423. A TALLY IN pick is an IS-05 activation. SIG at −50 dBFS. The parameters' types (range, unit, enum values). The MQTT packets. The WebSocket commands. The WebSocket upgrade refuses a web page that the Tap does not know. With `asked`, the IS-04, IS-05 and Events API lists hold the published tallies only, an id comes back the same after off and on, and the state and type answer for any tally. The published entries are saved and read again. An IS-05 activation raises the sender's version. A node with 14,000 senders is listed by WILD, which keeps 200. A registration gets heartbeats while it runs, an idle pass builds nothing, and one removed resource is one DELETE. MQTT clears the retained state of a tally that is not published. |
| The face | The NMOS IS-07 tab of DISCOVERY shows N9013 at the top right, and nothing reaches past a module. With `--golden`: the same as `test/golden/` |
| `test/page.test.mjs` | PUBLISH in headless Chrome, against a stand-in Tap (port 8467 is blocked): the groups, the pages of a group, each POST, a tally with no group, and the focus of the keyboard when the module is drawn again |
| `test/receipts.test.mjs` | The lines of RECEIPTS: no module without a receiver, the faults first with their × key, the count of each state, and a count for many faults |
| `GET /api/is07` (only when the Tap answers) | The keys `node`, `mqtt`, `rev`, `count`, `subscribers`, `tallies`, `events`, `wild`, `rx` |

## Test by hand

1. Open NMOS → NMOS IS-07. Make sure that each module shows N9013 at the top right and IS-07 at its foot. Make sure that NODE shows REG (with a registry) or P2P, and the number of tallies.
2. Play audio into an MXL flow. Make sure that a SIG module shows `SIG · <flow>` lit, and that PIPE shows the change.
3. Run the NMOS toolkit (TOOLKIT key). Open TESTING and run IS-07-01 against `http://<host>:9013`. Make sure that no
   test fails.
4. Connect an IS-07 WebSocket receiver (for example the nmos-js controller). Make sure that WS lights and that the
   receiver gets the states.
5. With a second node on the network, make sure that WILD lists its IS-07 senders. Press RX on one. Make sure that
   TALLY IN shows CONNECTED and its value. Press × and make sure that it lets go.
6. Receipts (XTM #451). Connect TALLY IN of a second Tap to a tally of this one. Make sure that
   `GET /api/is07/receipts?path=<path>` says `received` with proof `taken` within 1 second of each change, and that the
   tally `<path>/received` is true. Pull the network cable of the second Tap and change the tally: make sure that the
   state is `not_received` within the wait, and `received` again after the cable is back.
7. With two TALLY LAMPS on one tally, take the power off one lamp. Make sure that the receipt names that lamp only.

Last test by hand: per the README, AMWA nmos-testing in a network namespace of its own gave IS-04-01 47 pass,
IS-05-01 57 pass, IS-07-01 17 pass, none failing (date not recorded).

## Test this repository alone

A clone of this repository is enough: the shared crates come from git.

```sh
cargo test --locked --manifest-path rust/Cargo.toml
```
