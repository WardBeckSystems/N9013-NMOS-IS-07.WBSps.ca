/*! Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca). */
/**
 * Tests the lines of the RECEIPTS module of the face (web/receipts.ts). No Tap, no browser.
 *
 *     node NMOS-IS-07.WBSps.ca/test/receipts.test.mjs      (Node 22.18 or newer: it reads the TypeScript source)
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { FAULT_LINES, receiptLines } from '../web/receipts.ts';

const tally = (path, state) => ({ path, state, receivers: [] });

test('no book, or no tally with a receiver: no line, so no module', () => {
  assert.deepEqual(receiptLines(null), []);
  assert.deepEqual(receiptLines({ wait_seconds: 1, faults: [], tallies: [] }), []);
});

test('all received: one lit line', () => {
  const lines = receiptLines({ wait_seconds: 1, faults: [], tallies: [tally('a', 'received'), tally('b', 'received')] });
  assert.deepEqual(lines.map((line) => [line.lit, line.name, line.words, line.remove]), [[true, '2 RECEIVED', 'of 2', '']]);
});

test('the faults come first, each with REMOVE; then the states; RECEIVED is dark while a fault stands', () => {
  const report = {
    wait_seconds: 2,
    faults: [{ receiver: 'lamp-2', label: 'BOOTH', count: 3, path: 'tally/lamp/3/colour', since: 0, lost: false }, { receiver: 'websocket-10-0-0-9', label: '', count: 1, path: 'faders/1/on_air', since: 0, lost: true }],
    tallies: [tally('a', 'received'), tally('b', 'not_received'), tally('c', 'waiting'), tally('d', 'cannot'), tally('e', 'cannot')],
  };
  const lines = receiptLines(report);
  assert.deepEqual(lines.map((line) => [line.lit, line.name, line.words, line.remove]), [
    [false, 'BOOTH', 'NOT RECEIVED · 3', 'lamp-2'],
    [false, 'websocket-10-0-0-9', 'LOST', 'websocket-10-0-0-9'],
    [false, '1 RECEIVED', 'of 5', ''],
    [false, '1 WAITING', 'of 5', ''],
    [false, '1 NOT RECEIVED', 'of 5', ''],
    [false, '2 SENT ONLY', 'of 5', ''],
  ]);
  assert.match(lines[0].title, /tally\/lamp\/3\/colour/);
  assert.match(lines[3].title, /2 s/);
});

test('many faults: the first ones and a count of the rest', () => {
  const faults = Array.from({ length: FAULT_LINES + 4 }, (_, index) => ({ receiver: `lamp-${index + 1}`, label: '', count: 1, path: 'a', since: 0, lost: false }));
  const lines = receiptLines({ wait_seconds: 1, faults, tallies: [tally('a', 'not_received')] });
  assert.equal(lines.filter((line) => line.remove).length, FAULT_LINES);
  assert.deepEqual([lines[FAULT_LINES].name, lines[FAULT_LINES].words], ['+ 4', 'MORE FAULTS']);
});
