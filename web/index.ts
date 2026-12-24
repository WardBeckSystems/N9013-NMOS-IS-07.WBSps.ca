/*! Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca). */
/**
 * The face of NMOS (Networked Media Open Specifications) IS-07: a tab of its own in DISCOVERY, with its own IS-07
 * modules.
 *
 * Why: the user asked for it (user, 2026-12-09): it should be its own repository and a tab under discovery by itself.
 * The modules are the IS-07 modules (user, 2026-12-09: "these modules are called IS-07", "their own Module with all
 * the NMOS IS-07 stuff needed", "not M498"). Each module shows its model number N9013 (the port of the node) at the
 * top right, and IS-07 with its name at the foot (IS-07 NODE). The module's name is in green over its events. Each event is a line (its source, sender and type are in its title). The transports are at the
 * foot: `WS` (WebSocket) is lit while a receiver subscribes, MQTT (Message Queuing Telemetry Transport) is lit while
 * the broker takes the states.
 *
 * The modules:
 * - NODE: `REG` (registered) / `P2P` (peer to peer) lit while the node is on NMOS, `WS` lit while a receiver subscribes,
 *   MQTT lit while the broker
 *   takes the states, and the number of tallies that are on. The NMOS TOOLKIT key is below.
 * - <VIEW>: one module (or more) for each view: its tallies that are on now, lit ("if it glows it goes").
 * - PIPE: the latest IS-07 state messages, the newest at the top.
 * - WILD: the IS-07 senders of other nodes (WebSocket, MQTT) with their state. The `RX` key takes one into TALLY IN.
 * - TALLY IN: the node's receiver: what it hears, lit while true.
 *
 * The view polls GET /api/is07?since=rev only while it shows (page by page while the Tap says `more`). The tallies
 * are the Tap's own (its parameters, its signal tallies); the page does not post its lamps (XTM (Ward-Beck XTM console)
 * #42).
 *
 * Used by: the XTM's src/views/discovery-view.ts (Is07View).
 */

import { shownEvery } from '../../src/modules/visible-loop';
import { layoutFootTitles } from '../../src/modules/foot-title';
import { mountToolkit } from '../../src/modules/nmos';
import { tapBase } from '../../src/core/tap-base';

/** The Tap's address. Why: the face reads and writes /api/is07 on the local Tap. */
const DAEMON = tapBase();
/** The time between two polls, in milliseconds. Why: tallies change fast; the poll runs only while the view shows. */
const POLL_MILLISECONDS = 1000;
/** Escapes text for HTML (HyperText Markup Language). Why: labels and values come from the network and go into innerHTML. */
const escapeHtml = (value: unknown) => String(value ?? '').replace(/[&<>"]/g, (character) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[character]!));

/** One tally as GET /api/is07 gives it. Why: the view keeps each tally by its path between polls. */
interface Tally { path: string; label: string; group: string; value: unknown; type: string; from: string; at: number; rev: number; source_id: string; sender_id: string }

/** Tells if a value is "on": true, a number other than 0, or a text that is not empty. Why: only "on" tallies show. */
const isOn = (value: unknown) => value === true || (typeof value === 'number' && value !== 0) || (typeof value === 'string' && value !== '');
/** Gives a value as text (nothing for a boolean, 2 decimals for a number). Why: the lamp shows a boolean. */
const shown = (value: unknown) => (typeof value === 'boolean' ? '' : escapeHtml(typeof value === 'number' ? +value.toFixed(2) : value));

/**
 * The IS-07 view: NODE, one module for each view, PIPE, WILD and TALLY IN.
 *
 * Why: the Discovery bay shows this view in its IS-07 tab.
 */
export class Is07View {
  private tallies = new Map<string, Tally>();
  private rev = 0;
  private answer: any = null;
  private key = '';

  /** Keeps the host element. Why: build() draws the view into it. */
  constructor(private element: HTMLElement) {}

  /** Draws the first module, connects the clicks, and starts the poll. Why: discovery-view.ts calls it once. */
  build(): this {
    // The API (Application Programming Interface) card skips the face (it has its own; params-api-card.ts OUT).
    this.element.setAttribute('data-is07-skip', '');
    this.element.addEventListener('click', (event) => this.click(event));
    // Draw the first module at once (the rack makes the tab from it), then the Tap's answer. Later, poll only while it
    // shows.
    this.draw();
    // The view itself is display: contents in the bucket (no box to watch): watch its first module, which stays (put()).
    shownEvery(this.element.querySelector('.is07-mod')!, POLL_MILLISECONDS, () => this.poll());
    return this;
  }

  /**
   * Writes the modules. The first one (NODE) stays the same element: only its content changes.
   *
   * Why: the poll runs while that element shows. A new element at each draw would not be watched.
   */
  private put(html: string): void {
    const template = document.createElement('template');
    template.innerHTML = html;
    const keep = this.element.querySelector('.is07-mod'), first = template.content.firstElementChild;
    if (!keep || !first) { this.element.replaceChildren(template.content); return; }
    keep.innerHTML = first.innerHTML;
    first.remove();
    for (const child of [...this.element.children]) if (child !== keep) child.remove();
    this.element.append(template.content);
    layoutFootTitles(this.element); // a new foot is one plain line: a long one is split again (IS-07 TALLY IN)
  }

  /** Sends POST /api/is07, then polls. Why: the `RX` key and × pick or drop the TALLY IN source. */
  private async post(body: unknown): Promise<void> {
    await fetch(`${DAEMON}/api/is07`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) }).catch(() => {});
    this.poll();
  }

  /** Handles the `RX` key (take a WILD sender into TALLY IN, or let it go) and ×. Why: one listener serves each new draw. */
  private click(event: Event): void {
    const button = (event.target as HTMLElement).closest<HTMLElement>('[data-is07-rx]');
    if (!button) return;
    const id = button.dataset.is07Rx!;
    if (!id || this.answer?.rx?.sender_id === id) { void this.post({ rx: null }); return; }
    const wildSender = (this.answer?.wild ?? []).find((candidate: any) => candidate.sender_id === id);
    if (wildSender) void this.post({ rx: { sender_id: wildSender.sender_id, connection_uri: wildSender.connection_uri, source_id: wildSender.source_id, rest: wildSender.rest } });
  }

  /**
   * Reads the tallies changed since the last revision, then draws. The Tap answers at most 500 tallies at a time;
   * while it says `more`, the view asks again from the revision it gave (at most 100 pages, 50,000 tallies).
   *
   * Why: thousands of tallies exist; only the changes come in each poll, and a whole list in one answer was 2-5 megabytes
   * (XTM #42). A lower revision means that the Tap started again, and the view reads all again.
   */
  private async poll(): Promise<void> {
    let answer: any = null;
    for (let pages = 0; pages < 100; pages++) {
      try {
        const response = await fetch(`${DAEMON}/api/is07?since=${this.rev}`);
        if (!response.ok) throw new Error(String(response.status));
        answer = await response.json();
      } catch {
        answer = null;
      }
      if (!answer) break;
      // The Tap started again: read all from the start.
      if ((answer.head ?? answer.rev) < this.rev) { this.rev = 0; this.tallies.clear(); continue; }
      for (const tally of answer.tallies as Tally[]) this.tallies.set(tally.path, tally);
      this.rev = answer.rev;
      if (!answer.more) break;
    }
    this.answer = answer;
    this.draw();
  }

  /**
   * Draws all modules from the last poll. When nothing changed, it draws nothing.
   *
   * Why: the face shows the Tap's tallies, the node, the transports, WILD and TALLY IN.
   */
  private draw(): void {
    const answer = this.answer;
    const on = [...this.tallies.values()].filter((tally) => isOn(tally.value));
    const key = JSON.stringify([answer ? [answer.node, answer.mqtt, answer.subscribers, answer.rev, answer.wild, answer.rx, answer.events?.[0]?.at] : null, on.length]);
    if (answer && key === this.key) return;
    this.key = key;
    // A line of the IS-07's scribble card. Its square key is green while true ("if it glows it goes").
    const row = (lit: boolean, name: string, sub = '', extra = '', title = '') =>
      `<div class="dv-row is07-row${lit ? ' dv-live' : ''}"${title ? ` title="${escapeHtml(title)}"` : ''}><span class="dv-strip${extra ? ' is07-keyed' : ''}"><span class="dv-name">${escapeHtml(name)}</span>${sub ? `<span class="dv-sub">${sub}</span>` : ''}${extra}</span><span class="dv-sq" aria-hidden="true"></span></div>`;
    const firstNode = answer?.node ?? {}, firstMqtt = answer?.mqtt ?? {};
    // The transports that an IS-07 sends on, lit while they carry ("if it glows it goes").
    const transports = `<div class="is07-tx"><span class="is07-lamp${firstNode.live && answer?.subscribers > 0 ? ' on' : ''}" title="${escapeHtml(`WebSocket ${firstNode.ws ?? ''}: ${answer?.subscribers ?? 0} receiver(s)`)}">WS</span><span class="is07-lamp${firstMqtt.connected ? ' on' : ''}" title="${escapeHtml(firstMqtt.connected ? `MQTT ${firstMqtt.broker}: ${firstMqtt.published} published` : 'MQTT: no broker')}">MQTT</span></div>`;
    const moduleHtml = (label: string, rows: string[], empty = '', first = '', cards?: string[][]) => {
      const chunks: string[][] = cards ?? [];
      if (!cards) for (let rowIndex = 0; rowIndex < Math.max(1, rows.length); rowIndex += 16) chunks.push(rows.slice(rowIndex, rowIndex + 16));
      return chunks.map((chunk, chunkIndex) => `<div class="dv-m498 is07-m is07-mod"${chunkIndex ? '' : first}>
        <div class="dv-m498-top"><span>WBS</span><i class="dv-screw"></i><span>N9013</span></div><div class="wbs-mod-does">IS-07 ${escapeHtml(label)}${chunks.length > 1 ? ` ${chunkIndex + 1}` : ''}</div>
        <div class="dv-m498-body">${chunk.length ? chunk.join('') : `<div class="dv-empty">${escapeHtml(empty)}</div>`}</div>${cards ? transports : ''}
        <i class="dv-screw dv-screw-bottom"></i>
      </div>`).join('');
    };
    const tab = ' data-rack-break="page" data-rack-group="NMOS IS-07"';
    if (!answer) {
      this.put(moduleHtml('NODE', [row(false, 'NO TAP', 'the tallies need the Audio Tap')], '', tab));
      this.key = 'none';
      return;
    }
    const node = answer.node ?? {}, mqtt = answer.mqtt ?? {};
    const nodeRows = [
      row(!!node.mode, node.mode === 'registered' ? 'REG' : node.mode === 'peer-to-peer' ? 'P2P' : 'NODE', escapeHtml(node.mode === 'registered' ? node.registry : `:${node.port}`), '', `IS-04 node ${node.node_id} on ${node.url}`),
      row(answer.subscribers > 0, 'WS', `${answer.subscribers} RX`, '', `${node.ws}: ${answer.subscribers} receiver(s) subscribed`),
      row(!!mqtt.connected, 'MQTT', escapeHtml(mqtt.broker ?? 'no broker'), '', mqtt.error ?? (mqtt.connected ? `${mqtt.published} published` : 'WBS_IS07_MQTT=host:port or _nmos-mqtt._tcp')),
      row(on.length > 0, `${on.length} ON`, `of ${this.tallies.size} tallies`),
    ];
    // The tallies of each view that are on now, one module for each view.
    const groups = new Map<string, Tally[]>();
    for (const tally of on) groups.set(tally.group || 'TAP', [...(groups.get(tally.group || 'TAP') ?? []), tally]);
    // The module's name shows one time, as a green title over its controls, not on each line (user, 2026-12-09: "a
    // Green Title of the module can replace a lot of the repeating text"): "M470R ASSIGNMENT CHAIR · MASTER 1" → title
    // + MASTER 1. A module that continues on the next card has its title again at the top.
    const head = (name: string) => `<div class="is07-head" title="${escapeHtml(name)}">${escapeHtml(name)}</div>`;
    const titled = (groupTallies: Tally[]): string[][] => {
      const cards: string[][] = [];
      let card: string[] = [], last = '';
      const split = (label: string) => { const separator = label.indexOf(' · '); return separator > 0 ? [label.slice(0, separator), label.slice(separator + 3)] : ['', label]; };
      let parts = groupTallies.sort((first, second) => first.label.localeCompare(second.label)).map((tally) => split(tally.label));
      // One control in each module (the faders' `CH ON`): one title for all, with the words that they share and that
      // control (`M470F FADER · CH ON`). Each line shows only its own part (CHAIR, COFFEE …).
      const modules = parts.map(([moduleName]) => moduleName);
      const one = parts.length > 1 && modules.every((moduleName) => moduleName) && new Set(modules).size === modules.length;
      let common = '';
      if (one) {
        const words = modules.map((moduleName) => moduleName.split(' '));
        let shared = 0;
        while (shared < words[0].length - 1 && words.every((moduleWords) => moduleWords.length > shared + 1 && moduleWords[shared] === words[0][shared])) shared++;
        common = words[0].slice(0, shared).join(' ');
        const same = parts.every(([, control]) => control === parts[0][1]);
        if (common || same) {
          parts = parts.map(([moduleName, control]) => [common + (same ? ` · ${control}` : ''), (common ? moduleName.slice(common.length + 1) : moduleName) + (same ? '' : ` · ${control}`)]);
        }
      }
      for (const [tallyIndex, tally] of groupTallies.entries()) {
        const [moduleName, control] = parts[tallyIndex];
        const line = row(true, control, shown(tally.value), '', `${tally.label} · ${tally.path} · ${tally.type} · source ${tally.source_id} · sender ${tally.sender_id}`);
        // A title is never alone at the foot of a card.
        if (card.length >= 16 || (moduleName !== last && card.length >= 15)) { cards.push(card); card = []; }
        if (moduleName && (moduleName !== last || !card.length)) card.push(head(moduleName));
        card.push(line);
        last = moduleName;
      }
      cards.push(card);
      return cards;
    };
    const views = [...groups.entries()].sort(([first], [second]) => first.localeCompare(second)).map(([group, groupTallies]) => moduleHtml(group, [], '', '', titled(groupTallies))).join('');
    const pipe = (answer.events ?? []).slice(0, 8).map((tallyEvent: any) =>
      row(isOn(tallyEvent.value), tallyEvent.label, `${new Date(tallyEvent.at * 1000).toLocaleTimeString([], { hour12: false })} ${shown(tallyEvent.value)}`, '', tallyEvent.path));
    const wild = (answer.wild ?? []).map((wildSender: any) => {
      const mine = answer.rx?.sender_id === wildSender.sender_id && answer.rx?.active;
      const receiveKey = wildSender.transport === 'websocket' ? `<button type="button" class="wbs-key dv-key${mine ? ' dv-on' : ''}" data-is07-rx="${escapeHtml(wildSender.sender_id)}" aria-pressed="${!!mine}" title="Into TALLY IN">RX</button>` : '';
      return row(isOn(wildSender.value), wildSender.label || wildSender.sender_id, `${escapeHtml(wildSender.transport)} ${shown(wildSender.value)}`, receiveKey, `${wildSender.description ?? ''} · ${wildSender.connection_uri ?? wildSender.topic ?? ''} · from ${wildSender.from}`);
    });
    const tallyIn = answer.rx ?? {};
    const tallyInRows = tallyIn.active ? [
      row(isOn(tallyIn.value), tallyIn.label || (answer.wild ?? []).find((wildSender: any) => wildSender.sender_id === tallyIn.sender_id)?.label || 'SOURCE', shown(tallyIn.value)),
      row(!!tallyIn.connected, tallyIn.connected ? 'CONNECTED' : 'WAITING', escapeHtml(tallyIn.error ?? `${tallyIn.received} heard`), `<button type="button" class="dv-x" data-is07-rx="" aria-label="Let go">×</button>`, tallyIn.connection_uri),
    ] : [];
    // The NMOS TOOLKIT key under the node's lines (NMOS-IS-04.WBSps.ca/web/toolkit.ts through the shell; user,
    // 2026-12-09: "a button on an IS-12 and IS-07 module"). It is mounted again with each draw.
    this.put(moduleHtml('NODE', [...nodeRows, '<div class="is07-kit" data-nmos-kit></div>'], '', tab) + views + moduleHtml('PIPE', pipe, 'No change yet')
      + moduleHtml('WILD', wild, 'No IS-07 senders heard') + moduleHtml('TALLY IN', tallyInRows, 'RX a WILD sender, or IS-05'));
    const kit = this.element.querySelector<HTMLElement>('[data-nmos-kit]');
    if (kit) mountToolkit(kit);
  }
}
