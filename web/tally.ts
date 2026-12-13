/*! Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca). */
/**
 * The tally reporter: each lamp and latching key of the console, reported to the Tap as an IS-07 tally.
 *
 * Why: the user asked for it (user, 2026-12-09: "all channel on lights on light and truth selection switches to become
 * IS-07 tally events. The mic is on yes. there is signal... yes"). It is a separate file because it watches the whole
 * page, not the IS-07 view. index.ts re-exports startTally(). Since XTM commit e74af0e ("no page-side IS-07 tally
 * scan"), no XTM file calls it: the Tap makes its own tallies (SIG, params).
 *
 * What counts, anywhere in a view (an element under a `…Stage`), but never in Settings or in the IS-07 face itself
 * ([data-is07-skip]):
 * - A LAMP: an element with a data-…-lamp / data-…-led attribute, or a class …lamp / …led / …led-dot. It is true while
 *   it is lit (lit, lit-green, on, active, live, dv-on, dm-lit).
 * - A KEY: a button[aria-pressed], or [role=switch|checkbox][aria-checked]. It is true while pressed or checked.
 * - A PICK: any other button, from the first time that it lights (a selection switch: on, active, lit, selected). It
 *   is true while it stays lit.
 *
 * Each one becomes one tally in the Tap (rust/ in this repo, /api/is07). Its path comes from its view, its module and
 * its own name ("faders/FADER 3/ON"). The Tap sends each change as an IS-07 state message (WebSocket, MQTT). Only the
 * changes go: one MutationObserver, in batches each 100 ms. All tallies go one time when the Tap comes.
 */

/** The Tap's address. Why: the reporter posts to /api/is07 on the local Tap. */
const DAEMON = 'http://localhost:8467';
/** The classes that make an element lit. Why: the XTM's modules use these classes for a lit lamp or key. */
const LIT = ['lit', 'lit-green', 'on', 'active', 'live', 'dv-on', 'dm-lit', 'selected', 'is-on'];
/** A class that marks a lamp. Why: kind() finds the lamps by class. */
const LAMP_CLASS = /(^|[-_])(lamp|led|led-dot)$/;
/** An attribute that marks a lamp. Why: kind() finds the lamps by attribute; nameRaw() takes the lamp's name from it. */
const LAMP_ATTR = /^data-[a-z0-9-]*-(lamp|led)$|^data-ir-lamp$/;
/** The selector of a latching key. Why: kind() and lit() read its aria state. */
const KEY_SEL = 'button[aria-pressed], [role="switch"][aria-checked], [role="checkbox"][aria-checked]';
/** The selector of what can be a lamp or a key. Why: a new subtree and everything() look only at these. */
const CANDIDATES = `${KEY_SEL}, [data-ir-lamp], [class*="lamp"], [class*="led"], [data-tcr-lamp], [data-sk-lamp]`;
/** The parts of the page that never give tallies. Why: Settings and the IS-07 face itself must not report. */
const OUT = '#settingsStage, [data-is07-skip]';

/** The kind of a tally element. Why: a key reads aria; a lamp and a pick read classes. */
type Kind = 'lamp' | 'key' | 'pick';
/** What the reporter knows of one element: its path, label, group and last value. Why: only changes go out. */
interface Seen { path: string; label: string; group: string; value: boolean }

/** Each element seen, and what the reporter knows of it. Why: describe() runs only one time for each element. */
const seen = new WeakMap<Element, Seen>();
/** The pick buttons seen lit one time. Why: they stay tallies, also when they go dark. */
const picks = new WeakSet<Element>();
/** The elements to check at the next flush. Why: the observer collects them; flush() checks them in one batch. */
const dirty = new Set<Element>();
/** The changes to send: path → {label, group, value}. Why: flush() sends max. 1000 of them in each POST. */
let batch: Record<string, { label: string; group: string; value: boolean }> = {};
/** True while the Tap answers. Why: no POST goes while the Tap is not there. */
let online = false;
/** The time when the Tap that this page reports to started. Why: a new time means that the Tap has none of the page's tallies. */
let boot = 0;
/** The timer of the next flush (0: none). Why: changes within 100 ms go in one batch. */
let timer = 0;

/** Tells if an element has one of the lit classes. Why: lamps and picks are lit by class. */
const classLit = (el: Element) => LIT.some((c) => el.classList.contains(c));

/** Gives the kind of an element (key, lamp, pick), or null when it is not a tally. Why: check() needs it first. */
function kind(el: Element): Kind | null {
  if (el.matches(KEY_SEL)) return 'key';
  if ([...el.classList].some((c) => LAMP_CLASS.test(c)) || el.getAttributeNames().some((n) => LAMP_ATTR.test(n))) return 'lamp';
  if (el.tagName === 'BUTTON' && (picks.has(el) || classLit(el))) return 'pick';
  return null;
}

/** Tells if an element is lit or pressed, for its kind. Why: it is the value of the tally. */
function lit(el: Element, k: Kind): boolean {
  if (k === 'key') return el.getAttribute('aria-pressed') === 'true' || el.getAttribute('aria-checked') === 'true';
  return classLit(el);
}

/** Gives text on one line, trimmed, max. 40 characters. Why: names come from the page's text. */
const clean = (t: string | null | undefined) => (t ?? '').replace(/\s+/g, ' ').trim().slice(0, 40);

/** Gives the view that an element is on ("faders"), or null when it is not in a view. Why: it starts the path. */
function stageOf(el: Element): string | null {
  const s = el.closest('[id$="Stage"]');
  return s ? s.id.replace(/Stage$/, '') : null;
}

/** Gives the element's module: the nearest module with a label, numbered when more have that name. Why: the path and the label use it. */
function moduleOf(el: Element, stage: Element): [string, Element] {
  const m = el.closest('.wbs-mod, .dv-m498, section, [aria-label]:not(button):not([role="switch"])');
  if (!m || !stage.contains(m) || m === stage) return ['', stage];
  const top = m.querySelector(':scope > .wbs-mod-top span:last-child, :scope > .dv-m498-top span:last-child');
  const name = short(m.getAttribute('aria-label')) || clean(top?.textContent) || clean(m.className.split(' ')[0]);
  const same = [...stage.querySelectorAll(m.tagName)].filter((x) => x.getAttribute('aria-label') === m.getAttribute('aria-label') && x.className === m.className);
  const i = same.indexOf(m);
  return [same.length > 1 ? `${name} ${i + 1}` : name, m];
}

/** Each element's own name, made one time. Why: describe() compares the names of many elements. */
const names = new WeakMap<Element, string>();
/** Gives the element's own name: its words, its lamp name, its label or its title. Why: the path and the label end with it. */
function nameOf(el: Element): string {
  let n = names.get(el);
  if (n === undefined) names.set(el, (n = nameRaw(el)));
  return n;
}
/** Makes the element's own name, short first. Why: nameOf() keeps the result. */
function nameRaw(el: Element): string {
  // Short first ("less is more"): the words on the key, the lamp's name, then the label cut short.
  const words = clean(el.textContent);
  if (words && words.length <= 14) return words.toUpperCase();
  const attr = el.getAttributeNames().find((n) => LAMP_ATTR.test(n));
  if (attr) return clean(el.getAttribute(attr) || attr.replace(/^data-|-(lamp|led)$/g, '')).toUpperCase();
  return (short(el.getAttribute('aria-label')) || short(el.getAttribute('title')) || words.slice(0, 14) || clean((el as HTMLElement).dataset?.key) || el.tagName.toLowerCase()).toUpperCase();
}

/** Gives a label cut before its explanation (":", "(", " - ") and to 24 characters. Why: names stay short. */
const short = (t: string | null | undefined) => clean((t ?? '').split(/[:(]| - | — /)[0]).slice(0, 24).trim();

/** Gives the path, label and group of an element, or null when it is not in a view. Why: check() needs it one time. */
function describe(el: Element): Seen | null {
  if (el.closest(OUT)) return null;
  const stageId = stageOf(el);
  if (!stageId) return null;
  const stage = el.closest('[id$="Stage"]')!;
  const [mod, root] = moduleOf(el, stage);
  const name = nameOf(el);
  // The number of this one among the elements with that name in its module (two ON keys: ON, ON 2).
  const twins = [...root.querySelectorAll(CANDIDATES)].filter((x) => x === el || nameOf(x) === name);
  const n = twins.indexOf(el);
  const nm = n > 0 ? `${name} ${n + 1}` : name;
  const group = stageId.toUpperCase();
  return { path: `${stageId}/${mod || '-'}/${nm}`, label: mod ? `${mod.toUpperCase()} · ${nm}` : `${group} · ${nm}`, group, value: false };
}

/** Checks one element, and puts a change into the batch. Why: flush() calls it for each dirty element. */
function check(el: Element): void {
  const k = kind(el);
  if (!k) return;
  const v = lit(el, k);
  if (k === 'pick' && v) picks.add(el);
  let s = seen.get(el);
  if (!s) {
    const d = describe(el);
    if (!d) return;
    s = { ...d, value: !v };
    seen.set(el, s);
  }
  if (s.value === v) return;
  s.value = v;
  batch[s.path] = { label: s.label, group: s.group, value: v };
}

/**
 * True while a POST is out. The next POST waits for it.
 *
 * Why: the user sent a HAR (user, 2026-12-09): fourteen POSTs at once held the page's connections to the Tap.
 */
let sending = false;

/** Checks the dirty elements and sends max. 1000 changes in one POST. Why: the timer calls it each 100 ms while changes come. */
function flush(): void {
  timer = 0;
  dirty.forEach(check);
  dirty.clear();
  if (!online || sending) return;
  // Send 1000 at a time, one POST after the other. The rest stays in the batch for the next POST.
  const keys = Object.keys(batch).slice(0, 1000);
  if (!keys.length) return;
  const lamps = Object.fromEntries(keys.map((k) => [k, batch[k]]));
  keys.forEach((k) => delete batch[k]);
  sending = true;
  void fetch(`${DAEMON}/api/is07`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ lamps }) })
    .then((r) => r.json()).then(heard).catch(() => { online = false; })
    .finally(() => { sending = false; if (Object.keys(batch).length) later(); });
}

/** Reads a reply from the Tap. When the Tap started again since the last reply, all tallies go again. Why: a new Tap has none. */
function heard(d: { boot?: number }): void {
  const b = d?.boot ?? 0;
  const restarted = !!boot && b !== boot;
  boot = b;
  if (restarted) everything();
}

/** Starts the flush timer (100 ms) when it is not running. Why: changes in 100 ms go in one batch. */
const later = () => { if (!timer) timer = window.setTimeout(flush, 100); };

/** Puts all tallies into the batch, one time. Why: the Tap just came, or it started again. */
function everything(): void {
  document.querySelectorAll(CANDIDATES).forEach((el) => {
    const s = seen.get(el);
    if (s) batch[s.path] = { label: s.label, group: s.group, value: s.value };
    else dirty.add(el);
  });
  // Also the pick buttons that are lit now.
  LIT.forEach((c) => document.querySelectorAll(`button.${c}`).forEach((el) => dirty.add(el)));
  later();
}

/**
 * Starts the reporter: lamps and keys as they change, and all tallies when the Tap comes (it looks each 15 s).
 *
 * Why: a page calls it one time to report its lamps. The XTM stopped the call in commit e74af0e.
 */
export function startTally(): void {
  new MutationObserver((recs) => {
    for (const r of recs) {
      if (r.type === 'attributes') dirty.add(r.target as Element);
      else r.addedNodes.forEach((n) => {
        if (!(n instanceof Element)) return;
        if (n.matches(CANDIDATES)) dirty.add(n);
        n.querySelectorAll(CANDIDATES).forEach((x) => dirty.add(x));
      });
    }
    later();
  }).observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ['class', 'aria-pressed', 'aria-checked'] });
  const look = () => {
    if (online) {
      // Is the Tap still there, and is it the same Tap? A restart between two changes leaves it without the page's tallies.
      void fetch(`${DAEMON}/api/is07`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: '{}' })
        .then((r) => r.json()).then(heard).catch(() => { online = false; });
      return;
    }
    // Use a POST: a GET joins the page's lazy flow and keeps the Tap's SIG awake.
    void fetch(`${DAEMON}/api/is07`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: '{}' }).then((r) => {
      if (!r.ok) return;
      online = true;
      void r.json().then((d) => { boot = d?.boot ?? 0; }).catch(() => {});
      everything();
    }).catch(() => {});
  };
  window.setTimeout(look, 1500);
  window.setInterval(look, 15000);
}
