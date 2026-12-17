/*! Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca). */
/**
 * The face of NMOS IS-07: a tab of its own in DISCOVERY, with its own IS-07 modules.
 *
 * Why: the user asked for it (user, 2026-12-09: "this should be it's own repo and a tab under discovery by itself").
 * The modules are the IS-07 modules (user, 2026-12-09: "these modules are called IS-07", "their own Module with all
 * the nmos IS-07 stuff needed", "not M498"). Each module shows its model number N9013 (the port of the node) at the
 * top right, and IS-07 with its name at the foot (IS-07 NODE). The module's name is in green over its events. Each event is a line (its source, sender and type are in its title). The transports are at the
 * foot: WS is lit while a receiver subscribes, MQTT is lit while the broker takes the states.
 *
 * The modules:
 * - NODE: REG / P2P lit while the node is on NMOS, WS lit while a receiver subscribes, MQTT lit while the broker
 *   takes the states, and the number of tallies that are on. The NMOS TOOLKIT key is below.
 * - <VIEW>: one module (or more) for each view: its tallies that are on now, lit ("if it glows it goes").
 * - PIPE: the latest IS-07 state messages, the newest at the top.
 * - WILD: the IS-07 senders of other nodes (WebSocket, MQTT) with their state. RX takes one into TALLY IN.
 * - TALLY IN: the node's receiver: what it hears, lit while true.
 *
 * The view polls GET /api/is07?since=rev only while it shows (page by page while the Tap says `more`). The tallies
 * are the Tap's own (its parameters, SIG); the page does not post its lamps (XTM #42).
 *
 * Used by: the XTM's src/views/discovery-view.ts (Is07View).
 */

import { shownEvery } from '../../src/modules/visible-loop';
import { layoutFootTitles } from '../../src/modules/foot-title';
import { mountToolkit } from '../../src/modules/nmos';
import { tapBase } from '../../src/core/tap-base';

/** The Tap's address. Why: the face reads and writes /api/is07 on the local Tap. */
const DAEMON = tapBase();
/** The time between two polls, in ms. Why: tallies change fast; the poll runs only while the view shows. */
const POLL_MS = 1000;
/** Escapes text for HTML. Why: labels and values come from the network and go into innerHTML. */
const esc = (v: unknown) => String(v ?? '').replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]!));

/** One tally as GET /api/is07 gives it. Why: the view keeps each tally by its path between polls. */
interface Tally { path: string; label: string; group: string; value: unknown; type: string; from: string; at: number; rev: number; source_id: string; sender_id: string }

/** Tells if a value is "on": true, a number other than 0, or a text that is not empty. Why: only "on" tallies show. */
const isOn = (v: unknown) => v === true || (typeof v === 'number' && v !== 0) || (typeof v === 'string' && v !== '');
/** Gives a value as text (nothing for a boolean, 2 decimals for a number). Why: the lamp shows a boolean. */
const shown = (v: unknown) => (typeof v === 'boolean' ? '' : esc(typeof v === 'number' ? +v.toFixed(2) : v));

/**
 * The IS-07 view: NODE, one module for each view, PIPE, WILD and TALLY IN.
 *
 * Why: the Discovery bay shows this view in its IS-07 tab.
 */
export class Is07View {
  private tallies = new Map<string, Tally>();
  private rev = 0;
  private d: any = null;
  private key = '';

  /** Keeps the host element. Why: build() draws the view into it. */
  constructor(private el: HTMLElement) {}

  /** Draws the first module, connects the clicks, and starts the poll. Why: discovery-view.ts calls it once. */
  build(): this {
    // The API card skips the face (it has its own; params-api-card.ts OUT).
    this.el.setAttribute('data-is07-skip', '');
    this.el.addEventListener('click', (e) => this.click(e));
    // Draw the first module at once (the rack makes the tab from it), then the Tap's answer. Later, poll only while it
    // shows.
    this.draw();
    // The view itself is display: contents in the bucket (no box to watch): watch its first module, which stays (put()).
    shownEvery(this.el.querySelector('.is07-mod')!, POLL_MS, () => this.poll());
    return this;
  }

  /**
   * Writes the modules. The first one (NODE) stays the same element: only its content changes.
   *
   * Why: the poll runs while that element shows. A new element at each draw would not be watched.
   */
  private put(html: string): void {
    const t = document.createElement('template');
    t.innerHTML = html;
    const keep = this.el.querySelector('.is07-mod'), first = t.content.firstElementChild;
    if (!keep || !first) { this.el.replaceChildren(t.content); return; }
    keep.innerHTML = first.innerHTML;
    first.remove();
    for (const c of [...this.el.children]) if (c !== keep) c.remove();
    this.el.append(t.content);
    layoutFootTitles(this.el); // a new foot is one plain line: a long one is split again (IS-07 TALLY IN)
  }

  /** Sends POST /api/is07, then polls. Why: RX and × pick or drop the TALLY IN source. */
  private async post(body: unknown): Promise<void> {
    await fetch(`${DAEMON}/api/is07`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) }).catch(() => {});
    this.poll();
  }

  /** Handles RX (take a WILD sender into TALLY IN, or let it go) and ×. Why: one listener serves each new draw. */
  private click(e: Event): void {
    const b = (e.target as HTMLElement).closest<HTMLElement>('[data-is07-rx]');
    if (!b) return;
    const id = b.dataset.is07Rx!;
    if (!id || this.d?.rx?.sender_id === id) { void this.post({ rx: null }); return; }
    const w = (this.d?.wild ?? []).find((x: any) => x.sender_id === id);
    if (w) void this.post({ rx: { sender_id: w.sender_id, connection_uri: w.connection_uri, source_id: w.source_id, rest: w.rest } });
  }

  /**
   * Reads the tallies changed since the last revision, then draws. The Tap answers at most 500 tallies at a time;
   * while it says `more`, the view asks again from the revision it gave (max. 100 pages, 50,000 tallies).
   *
   * Why: thousands of tallies exist; only the changes come in each poll, and a whole list in one answer was 2-5 MB
   * (XTM #42). A lower revision means that the Tap started again, and the view reads all again.
   */
  private async poll(): Promise<void> {
    let d: any = null;
    for (let pages = 0; pages < 100; pages++) {
      try {
        const r = await fetch(`${DAEMON}/api/is07?since=${this.rev}`);
        if (!r.ok) throw new Error(String(r.status));
        d = await r.json();
      } catch {
        d = null;
      }
      if (!d) break;
      // The Tap started again: read all from the start.
      if ((d.head ?? d.rev) < this.rev) { this.rev = 0; this.tallies.clear(); continue; }
      for (const t of d.tallies as Tally[]) this.tallies.set(t.path, t);
      this.rev = d.rev;
      if (!d.more) break;
    }
    this.d = d;
    this.draw();
  }

  /**
   * Draws all modules from the last poll. When nothing changed, it draws nothing.
   *
   * Why: the face shows the Tap's tallies, the node, the transports, WILD and TALLY IN.
   */
  private draw(): void {
    const d = this.d;
    const on = [...this.tallies.values()].filter((t) => isOn(t.value));
    const key = JSON.stringify([d ? [d.node, d.mqtt, d.subscribers, d.rev, d.wild, d.rx, d.events?.[0]?.at] : null, on.length]);
    if (d && key === this.key) return;
    this.key = key;
    // A line of the IS-07's scribble card. Its square key is green while true ("if it glows it goes").
    const row = (lit: boolean, name: string, sub = '', extra = '', title = '') =>
      `<div class="dv-row is07-row${lit ? ' dv-live' : ''}"${title ? ` title="${esc(title)}"` : ''}><span class="dv-strip${extra ? ' is07-keyed' : ''}"><span class="dv-name">${esc(name)}</span>${sub ? `<span class="dv-sub">${sub}</span>` : ''}${extra}</span><span class="dv-sq" aria-hidden="true"></span></div>`;
    const n0 = d?.node ?? {}, mq0 = d?.mqtt ?? {};
    // The transports that an IS-07 sends on, lit while they carry ("if it glows it goes").
    const tx = `<div class="is07-tx"><span class="is07-lamp${n0.live && d?.subscribers > 0 ? ' on' : ''}" title="${esc(`WebSocket ${n0.ws ?? ''}: ${d?.subscribers ?? 0} receiver(s)`)}">WS</span><span class="is07-lamp${mq0.connected ? ' on' : ''}" title="${esc(mq0.connected ? `MQTT ${mq0.broker}: ${mq0.published} published` : 'MQTT: no broker')}">MQTT</span></div>`;
    const mod = (label: string, rows: string[], empty = '', first = '', cards?: string[][]) => {
      const chunks: string[][] = cards ?? [];
      if (!cards) for (let i = 0; i < Math.max(1, rows.length); i += 16) chunks.push(rows.slice(i, i + 16));
      return chunks.map((c, i) => `<div class="dv-m498 is07-m is07-mod"${i ? '' : first}>
        <div class="dv-m498-top"><span>WBS</span><i class="dv-screw"></i><span>N9013</span></div><div class="wbs-mod-does">IS-07 ${esc(label)}${chunks.length > 1 ? ` ${i + 1}` : ''}</div>
        <div class="dv-m498-body">${c.length ? c.join('') : `<div class="dv-empty">${esc(empty)}</div>`}</div>${cards ? tx : ''}
        <i class="dv-screw dv-screw-bottom"></i>
      </div>`).join('');
    };
    const tab = ' data-rack-break="page" data-rack-group="NMOS IS-07"';
    if (!d) {
      this.put(mod('NODE', [row(false, 'NO TAP', 'the tallies need the Audio Tap')], '', tab));
      this.key = 'none';
      return;
    }
    const n = d.node ?? {}, mq = d.mqtt ?? {};
    const node = [
      row(!!n.mode, n.mode === 'registered' ? 'REG' : n.mode === 'peer-to-peer' ? 'P2P' : 'NODE', esc(n.mode === 'registered' ? n.registry : `:${n.port}`), '', `IS-04 node ${n.node_id} on ${n.url}`),
      row(d.subscribers > 0, 'WS', `${d.subscribers} RX`, '', `${n.ws}: ${d.subscribers} receiver(s) subscribed`),
      row(!!mq.connected, 'MQTT', esc(mq.broker ?? 'no broker'), '', mq.error ?? (mq.connected ? `${mq.published} published` : 'WBS_IS07_MQTT=host:port or _nmos-mqtt._tcp')),
      row(on.length > 0, `${on.length} ON`, `of ${this.tallies.size} tallies`),
    ];
    // The tallies of each view that are on now, one module for each view.
    const groups = new Map<string, Tally[]>();
    for (const t of on) groups.set(t.group || 'TAP', [...(groups.get(t.group || 'TAP') ?? []), t]);
    // The module's name shows one time, as a green title over its controls, not on each line (user, 2026-12-09: "a
    // Green Title of the module can replace a lot of the repeating text"): "M470R ASSIGNMENT CHAIR · MASTER 1" → title
    // + MASTER 1. A module that continues on the next card has its title again at the top.
    const head = (name: string) => `<div class="is07-head" title="${esc(name)}">${esc(name)}</div>`;
    const titled = (ts: Tally[]): string[][] => {
      const cards: string[][] = [];
      let card: string[] = [], last = '';
      const split = (l: string) => { const k = l.indexOf(' · '); return k > 0 ? [l.slice(0, k), l.slice(k + 3)] : ['', l]; };
      let parts = ts.sort((a, b) => a.label.localeCompare(b.label)).map((t) => split(t.label));
      // One control in each module (the faders' CH ON): one title for all, with the words that they share and that
      // control ("M470F FADER · CH ON"). Each line shows only its own part (CHAIR, COFFEE …).
      const mods = parts.map(([m]) => m);
      const one = parts.length > 1 && mods.every((m) => m) && new Set(mods).size === mods.length;
      let common = '';
      if (one) {
        const ws = mods.map((m) => m.split(' '));
        let n = 0;
        while (n < ws[0].length - 1 && ws.every((w) => w.length > n + 1 && w[n] === ws[0][n])) n++;
        common = ws[0].slice(0, n).join(' ');
        const same = parts.every(([, c]) => c === parts[0][1]);
        if (common || same) {
          parts = parts.map(([m, c]) => [common + (same ? ` · ${c}` : ''), (common ? m.slice(common.length + 1) : m) + (same ? '' : ` · ${c}`)]);
        }
      }
      for (const [i, t] of ts.entries()) {
        const [mod, ctl] = parts[i];
        const line = row(true, ctl, shown(t.value), '', `${t.label} · ${t.path} · ${t.type} · source ${t.source_id} · sender ${t.sender_id}`);
        // A title is never alone at the foot of a card.
        if (card.length >= 16 || (mod !== last && card.length >= 15)) { cards.push(card); card = []; }
        if (mod && (mod !== last || !card.length)) card.push(head(mod));
        card.push(line);
        last = mod;
      }
      cards.push(card);
      return cards;
    };
    const views = [...groups.entries()].sort(([a], [b]) => a.localeCompare(b)).map(([g, ts]) => mod(g, [], '', '', titled(ts))).join('');
    const pipe = (d.events ?? []).slice(0, 8).map((e: any) =>
      row(isOn(e.value), e.label, `${new Date(e.at * 1000).toLocaleTimeString([], { hour12: false })} ${shown(e.value)}`, '', e.path));
    const wild = (d.wild ?? []).map((w: any) => {
      const mine = d.rx?.sender_id === w.sender_id && d.rx?.active;
      const rx = w.transport === 'websocket' ? `<button type="button" class="dv-key${mine ? ' dv-on' : ''}" data-is07-rx="${esc(w.sender_id)}" aria-pressed="${!!mine}" title="Into TALLY IN">RX</button>` : '';
      return row(isOn(w.value), w.label || w.sender_id, `${esc(w.transport)} ${shown(w.value)}`, rx, `${w.description ?? ''} · ${w.connection_uri ?? w.topic ?? ''} · from ${w.from}`);
    });
    const rx = d.rx ?? {};
    const tin = rx.active ? [
      row(isOn(rx.value), rx.label || (d.wild ?? []).find((w: any) => w.sender_id === rx.sender_id)?.label || 'SOURCE', shown(rx.value)),
      row(!!rx.connected, rx.connected ? 'CONNECTED' : 'WAITING', esc(rx.error ?? `${rx.received} heard`), `<button type="button" class="dv-x" data-is07-rx="" aria-label="Let go">×</button>`, rx.connection_uri),
    ] : [];
    // The NMOS TOOLKIT key under the node's lines (NMOS-IS-04.WBSps.ca/web/toolkit.ts through the shell; user,
    // 2026-12-09: "a button an an IS-12 and IS-07 module"). It is mounted again with each draw.
    this.put(mod('NODE', [...node, '<div class="is07-kit" data-nmos-kit></div>'], '', tab) + views + mod('PIPE', pipe, 'No change yet')
      + mod('WILD', wild, 'No IS-07 senders heard') + mod('TALLY IN', tin, 'RX a WILD sender, or IS-05'));
    const kit = this.el.querySelector<HTMLElement>('[data-nmos-kit]');
    if (kit) mountToolkit(kit);
  }
}
