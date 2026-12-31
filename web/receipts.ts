/*! Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca). */
/**
 * RECEIPTS: who took each tally, for the NMOS (Networked Media Open Specifications) IS-07 view (XTM (Ward-Beck XTM console) issue 451). The faults come
 * first: one line for each receiver that did not confirm, with a REMOVE key for one that will not come back.
 *
 * The Tap keeps the book (GET /api/is07/receipts). An older Tap answers 404: the view then shows no RECEIPTS module
 * and stops asking.
 *
 * Why a separate file: index.ts draws the modules; this file reads the book and says its lines. `receiptLines` is
 * pure, for the test (test/receipts.test.mjs).
 */

/** One receiver with a tally that it did not confirm, as the Tap gives it. */
export interface ReceiptFault { receiver: string; label: string; count: number; path: string; since: number; lost: boolean }
/** One tally of the book with its state: none, cannot, waiting, received, not_received. */
export interface ReceiptTally { path: string; state: string; receivers: { name: string; label: string; can: string; state: string }[] }
/** The answer of GET /api/is07/receipts. */
export interface ReceiptReport { wait_seconds: number; faults: ReceiptFault[]; tallies: ReceiptTally[] }

/** One line of the module: lit, its name, its smaller words, the receiver that REMOVE takes away ('' : no key), its tooltip. */
export interface ReceiptLine { lit: boolean; name: string; words: string; remove: string; title: string }

/** The most fault lines on the module; the rest is a count. */
export const FAULT_LINES = 10;

/**
 * Gives the lines of the RECEIPTS module: the faults first, then how many tallies are in each state.
 * No tally with a receiver: no line, and no module.
 */
export function receiptLines(report: ReceiptReport | null): ReceiptLine[] {
  if (!report || !report.tallies?.length) return [];
  const faults = report.faults ?? [];
  const lines: ReceiptLine[] = faults.slice(0, FAULT_LINES).map((fault) => ({
    lit: false, name: fault.label || fault.receiver, words: `${fault.lost ? 'LOST' : 'NOT RECEIVED'}${fault.count > 1 ? ` · ${fault.count}` : ''}`, remove: fault.receiver,
    title: `${fault.receiver}: ${fault.count} ${fault.count === 1 ? 'tally' : 'tallies'} not received, the first is ${fault.path}. REMOVE takes the receiver out of the book.`,
  }));
  if (faults.length > FAULT_LINES) lines.push({ lit: false, name: `+ ${faults.length - FAULT_LINES}`, words: 'MORE FAULTS', remove: '', title: 'GET /api/is07/receipts lists each one' });
  const count = (state: string): number => report.tallies.filter((tally) => tally.state === state).length;
  const states: [state: string, name: string, title: string][] = [
    ['received', 'RECEIVED', 'Each receiver that can confirm did confirm the value that the tally has now'],
    ['waiting', 'WAITING', `A receiver has not confirmed yet; the wait is ${report.wait_seconds} s`],
    ['not_received', 'NOT RECEIVED', 'A receiver did not confirm within the wait, or its connection is lost'],
    ['cannot', 'SENT ONLY', 'The receivers of these tallies cannot confirm: they are never shown as received'],
  ];
  for (const [state, name, title] of states) {
    const total = count(state);
    if (total || state === 'received') lines.push({ lit: state === 'received' && total > 0 && !faults.length, name: `${total} ${name}`, words: `of ${report.tallies.length}`, remove: '', title });
  }
  return lines;
}

/** The book of the Tap; null when the Tap has none or does not answer. `absent` is true after a 404. */
export class ReceiptBook {
  report: ReceiptReport | null = null;
  absent = false;

  /** Reads the book one time. Why: the view asks with each poll, until a 404 says that the Tap has no receipts. */
  async read(base: string): Promise<void> {
    if (this.absent) return;
    try {
      const response = await fetch(`${base}/api/is07/receipts`, { cache: 'no-store' });
      if (response.status === 404) { this.absent = true; this.report = null; return; }
      this.report = response.ok ? await response.json() as ReceiptReport : null;
    } catch { this.report = null; }
  }

  /** Takes a receiver out of the book, then reads again. Why: a lamp that was taken away stays a fault until this. */
  async remove(base: string, receiver: string): Promise<void> {
    await fetch(`${base}/api/is07/receipts`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ remove: receiver }) }).catch(() => {});
    await this.read(base);
  }
}
