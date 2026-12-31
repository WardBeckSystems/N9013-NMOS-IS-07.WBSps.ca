/*! Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca). */
/**
 * Tests the PUBLISH module of the face (web/index.ts) in headless Chrome: its picker, what it posts, and the focus of the
 * keyboard, which stays on its key when the module is drawn again.
 *
 *     node NMOS-IS-07.WBSps.ca/test/page.test.mjs      in a checkout of the XTM (Ward-Beck XTM console)
 *
 * The IS-07 view alone is on the page: Vite, the build tool of the XTM, serves its source on a free port of this
 * computer. That server is also the stand-in for the Audio Tap: it answers /api/is07 with tallies made here. The port of a real Tap
 * (8467) is blocked under every host name before the first page loads, because a page of the XTM calls it by itself;
 * the first test proves the block.
 */
import { test, before, after, beforeEach, afterEach } from 'node:test';
import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { mkdtempSync, rmSync } from 'node:fs';
import { hostname, tmpdir } from 'node:os';
import { basename, dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const module = resolve(dirname(fileURLToPath(import.meta.url)), '..'), shell = resolve(module, '..');
const { startChrome } = await import(pathToFileURL(join(shell, 'tools', 'check-looks.mjs')).href);
const { createServer: createVite } = await import(pathToFileURL(join(shell, 'node_modules', 'vite', 'dist', 'node', 'index.js')).href);
const sleep = (milliseconds) => new Promise((wake) => setTimeout(wake, milliseconds));

/** The port of an Audio Tap: one can run on this computer with live sound. */
const TAP_PORT = 8467;
const PAGE = `<!doctype html><meta charset="utf-8"><link rel="stylesheet" href="/css/xtm.css"><style>#stage { display: flex; }</style><div id="stage"></div>
  <script type="module">import { Is07View } from ${JSON.stringify(`/${basename(module)}/web/index.ts`)}; new Is07View(document.getElementById('stage')).build();</script>`;
const HEADERS = { 'content-type': 'text/html', 'content-security-policy': "default-src 'self' data: 'unsafe-inline' 'unsafe-eval'" };

/** The stand-in Tap: its tallies, its published set, and every body that was posted. */
let tallies, entries, posts, revision;
const put = (path, group, value = false) => {
  tallies.set(path, { path, label: path.toUpperCase(), group, value, type: 'boolean', from: 'test', at: 0, rev: ++revision, source_id: `source-${path}`, sender_id: `sender-${path}` });
};
function answerIs07(request, answer) {
  const reply = (body) => answer.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify(body));
  if (request.method === 'POST') {
    let text = '';
    request.on('data', (part) => { text += part; }).on('end', () => {
      const body = JSON.parse(text);
      posts.push(body);
      for (const entry of body.unpublish ?? []) entries.delete(entry);
      for (const entry of body.publish ?? []) entries.add(entry);
      revision++;
      reply({ publish: { mode: 'asked', entries: [...entries] } });
    });
    return;
  }
  const since = Number(new URL(request.url, 'http://stand-in').searchParams.get('since')), all = [...tallies.values()];
  reply({
    node: { mode: 'peer-to-peer', port: 9013, live: true }, mqtt: {}, subscribers: 0, rev: revision, head: revision, more: false, count: all.length,
    published: all.filter((tally) => entries.has(tally.group) || entries.has(tally.path)).length, publish: { mode: 'asked', entries: [...entries] },
    tallies: all.filter((tally) => tally.rev > since), events: [], wild: [], rx: null,
  });
}

let vite, server, chrome, send, cache, browserContextId;
const errors = [];

/** Gives the value of an expression in the page. */
async function read(expression) {
  const { result, exceptionDetails } = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
  if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
  return result.value;
}
/** Waits until the expression is true, and says what did not come. */
async function until(expression, what, milliseconds = 10000) {
  for (const end = Date.now() + milliseconds; Date.now() < end; await sleep(30)) if (await read(expression)) return;
  assert.fail(`did not come: ${what}`);
}
const push = (selector) => read(`(() => { const key = document.querySelector(${JSON.stringify(selector)}); key.focus(); key.click(); })()`);
const press = async (key, code, windowsVirtualKeyCode, text) => {
  await send('Input.dispatchKeyEvent', { type: 'keyDown', key, code, windowsVirtualKeyCode, text });
  await send('Input.dispatchKeyEvent', { type: 'keyUp', key, code, windowsVirtualKeyCode });
};
const enter = () => press('Enter', 'Enter', 13, '\r');
const publishKey = (entry) => `[data-is07-publish="${entry}"]`, groupKey = (group) => `[data-is07-group="${group}"]`;
const isOn = (entry) => `document.querySelector(${JSON.stringify(publishKey(entry))})?.getAttribute('aria-pressed') === 'true'`;
const hasFocus = (selector) => `document.activeElement.matches(${JSON.stringify(selector)})`;
/** The names on the lines of the list, without the first line and the line of the pages. */
const lines = () => read(`[...document.querySelector('[data-is07-page]').closest('.is07-mod').querySelectorAll('.dv-name')].map((name) => name.textContent).slice(1, -1)`);
/** Changes a tally that is not in the picker's sight, and waits until the face drew it. */
async function drawAgain() {
  await read(`document.querySelector('.is07-mod .dv-row').marked = true`);
  put('sig/new', 'SIG', !tallies.get('sig/new')?.value);
  await until(`!document.querySelector('.is07-mod .dv-row').marked`, 'the next draw');
}

before(async () => {
  cache = mkdtempSync(join(tmpdir(), 'is07-page-'));
  vite = await createVite({ root: shell, configFile: false, logLevel: 'error', cacheDir: cache, appType: 'custom', server: { middlewareMode: true, hmr: false, ws: false, watch: null }, optimizeDeps: { noDiscovery: true, include: [] } });
  server = createServer((request, answer) => {
    if (request.url === '/is07-test') answer.writeHead(200, HEADERS).end(PAGE);
    else if (request.url.startsWith('/api/is07')) answerIs07(request, answer);
    else if (request.url.startsWith('/api/')) answer.writeHead(404).end();
    else vite.middlewares(request, answer, () => answer.writeHead(404).end());
  });
  await new Promise((listening) => server.listen(0, '127.0.0.1', listening));
  chrome = await startChrome();
  chrome.on((message) => { if (message.method === 'Runtime.exceptionThrown') errors.push(message.params.exceptionDetails.exception?.description ?? message.params.exceptionDetails.text); });
});
after(async () => {
  await chrome?.close();
  server?.close();
  await vite?.close();
  if (cache) rmSync(cache, { recursive: true, force: true });
});
beforeEach(async () => {
  [tallies, entries, posts, revision] = [new Map(), new Set(['SIG']), [], 0];
  for (let channel = 1; channel <= 20; channel++) put(`faders/${channel}/on`, 'FADERS');
  for (let line = 1; line <= 3; line++) put(`coms/${line}/talk`, 'COMS');
  put('sig/1', 'SIG', true);
  put('loose/1', '');
  ({ browserContextId } = await chrome.send('Target.createBrowserContext'));
  const { targetId } = await chrome.send('Target.createTarget', { url: 'about:blank', browserContextId });
  const { sessionId } = await chrome.send('Target.attachToTarget', { targetId, flatten: true });
  send = (method, parameters) => chrome.send(method, parameters, sessionId);
  await send('Page.enable');
  await send('Runtime.enable');
  await send('Network.enable');
  await send('Network.setBlockedURLs', { urls: [`*:${TAP_PORT}/*`] });
  await send('Page.addScriptToEvaluateOnNewDocument', { source: `try { localStorage.setItem('xtm.tap', location.origin); } catch { /* the blank page has no storage */ }` });
  await send('Page.navigate', { url: `http://127.0.0.1:${server.address().port}/is07-test` });
  await until(`document.querySelector('[data-is07-publish]') !== null`, 'the PUBLISH module', 60000);
});
afterEach(() => chrome.send('Target.disposeBrowserContext', { browserContextId }));

test('the page cannot call a Tap of this computer', async () => {
  for (const host of ['localhost', '127.0.0.1', '[::1]', hostname()]) {
    const reached = await read(`fetch('http://${host}:${TAP_PORT}/api/version', { mode: 'no-cors' }).then(() => true, () => false)`);
    assert.equal(reached, false, `${host} is blocked`);
  }
});

test('the list of groups switches a group on and off', async () => {
  assert.deepEqual(await lines(), ['NO GROUP', 'COMS', 'FADERS', 'SIG']);
  assert.equal(await read(isOn('SIG')), true);
  assert.equal(await read(isOn('COMS')), false);
  await push(publishKey('COMS'));
  await until(isOn('COMS'), 'COMS on');
  await push(publishKey('SIG'));
  await until(`!(${isOn('SIG')})`, 'SIG off');
  assert.deepEqual(posts, [{ publish: ['COMS'] }, { unpublish: ['SIG'] }]);
});

test('a group opens its tallies page by page; each is switched by its path, and is locked while its group is on', async () => {
  await push(groupKey('FADERS'));
  assert.deepEqual(await lines(), Array.from({ length: 14 }, (_, channel) => `FADERS/${channel + 1}/ON`));
  await push('[data-is07-page][aria-label="Next page"]');
  assert.deepEqual(await lines(), Array.from({ length: 6 }, (_, channel) => `FADERS/${channel + 15}/ON`));
  await push(publishKey('faders/17/on'));
  await until(isOn('faders/17/on'), 'the tally on');
  assert.equal(await read(isOn('FADERS')), false);
  await push(publishKey('FADERS'));
  await until(isOn('FADERS'), 'the group on');
  assert.equal(await read(`document.querySelector('${publishKey('faders/18/on')}').disabled`), true);
  assert.deepEqual(posts, [{ publish: ['faders/17/on'] }, { publish: ['FADERS'] }]);
});

test('a tally with no group is in the list, and is switched by its path only', async () => {
  assert.equal(await read(`document.querySelectorAll('${groupKey(' ')}').length`), 1);
  assert.equal(await read(`document.querySelector('${publishKey(' ')}, ${publishKey('')}')`), null, 'no key for a group with no name');
  await push(groupKey(' '));
  assert.deepEqual(await lines(), ['LOOSE/1']);
  assert.equal(await read(`document.querySelector('${publishKey(' ')}, ${publishKey('')}')`), null);
  await push(publishKey('loose/1'));
  await until(isOn('loose/1'), 'the tally on');
  assert.deepEqual(posts, [{ publish: ['loose/1'] }]);
});

test('the focus stays on its key when a tally changes, and the keyboard goes on from there', async () => {
  await read(`document.querySelector('${publishKey('COMS')}').focus()`);
  await drawAgain();
  assert.equal(await read(hasFocus(publishKey('COMS'))), true);
  await enter();
  await until(isOn('COMS'), 'COMS on');
  assert.equal(await read(hasFocus(publishKey('COMS'))), true, 'the pushed key has the focus still');
  await enter();
  await until(`!(${isOn('COMS')})`, 'COMS off');
  // into a group and back
  await read(`document.querySelector('${groupKey('FADERS')}').focus()`);
  await enter();
  assert.equal(await read(hasFocus('[aria-label="All groups"]')), true);
  await enter();
  assert.equal(await read(hasFocus(groupKey('FADERS'))), true);
  await enter();
  // the last page has no next page: the key of the page before takes the focus
  await read(`document.querySelector('[data-is07-page][aria-label="Next page"]').focus()`);
  await enter();
  assert.equal(await read(hasFocus('[data-is07-page][aria-label="Page before"]')), true);
});

test('a draw does not take the focus from another part of the page', async () => {
  await read(`document.body.insertAdjacentHTML('beforeend', '<input id="other">'); document.getElementById('other').focus()`);
  await drawAgain();
  assert.equal(await read(hasFocus('#other')), true);
});

test('no script of the page failed', () => assert.deepEqual(errors, []));
