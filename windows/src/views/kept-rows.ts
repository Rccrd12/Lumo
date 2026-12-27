// The chat's log is drawn again whenever a question goes or an answer ends
// (views/chat.ts sync). Every message was built again each time, its Markdown
// read and its row laid out: a chat of hundreds of messages froze Lumo at each
// question. A message that has not changed keeps the row it has.

import { language } from "../i18n/i18n";
import { State, type ChatMessage } from "../core/state";
import { bubble, refreshTimes, sentTimes, type BubbleOptions } from "./chat-messages";
import { linkFiles } from "./file-links";

interface KeptRow {
  key: string;
  row: HTMLElement;
  /** Its "2 min ago", kept fresh with the others on screen. */
  times: typeof sentTimes;
}

/**
 * A card or a checklist in the text: what it shows depends on the messages
 * after it (a list written again further down) and on what was done in it.
 */
const LIVE_TEXT = /```(?:lumo|mantissa)-|^[ \t>]*(?:[-*+]|\d+[.)])[ \t]+\[[ xX]\]/m;

/**
 * Whether a message's row says the same until the message changes: not one
 * with Retry (it asks the question it was drawn with), nor with files, a fix
 * or what went with it (they are looked at again each time), nor one read
 * mid-turn (it says how long ago).
 */
export function keeps(m: ChatMessage, opts: BubbleOptions): boolean {
  return !opts.onRetry && !opts.workshop && !m.failed && !m.fix && !m.sent?.length && !m.files?.length && !m.computer && !m.midTurn && !LIVE_TEXT.test(m.content);
}

/** The rows of the messages on screen, from one drawing of the log to the next. */
export class KeptRows {
  private before = new Map<number, KeptRow>();
  private now = new Map<number, KeptRow>();

  /** `m`'s row: the one it had when nothing in it changed, else a new one. */
  row(m: ChatMessage, opts: BubbleOptions): HTMLElement {
    if (!keeps(m, opts)) return bubble(m, opts);
    const { chatTokenSpeed, webImages } = State.settings;
    const key = JSON.stringify([language(), chatTokenSpeed, webImages, opts.chat, opts.scope, !!opts.shown, !!opts.editing, !!opts.dropped, m]);
    let kept = this.before.get(m.id);
    if (kept?.key === key) {
      sentTimes.push(...kept.times);
      refreshTimes(kept.times);
      // A file it names may have been made since.
      const reply = m.role === "assistant" ? kept.row.querySelector<HTMLElement>(".reply") : null;
      if (reply) void linkFiles(reply);
    } else {
      const from = sentTimes.length;
      const row = bubble(m, opts);
      kept = { key, row, times: sentTimes.slice(from) };
    }
    this.now.set(m.id, kept);
    return kept.row;
  }

  /** The log is drawn: the rows it no longer has are let go. */
  drawn() {
    this.before = this.now;
    this.now = new Map();
  }
}

/** Makes `rows` the children of `el`, in order, leaving in place those already there. */
export function setChildren(el: HTMLElement, rows: readonly HTMLElement[]) {
  const wanted = new Set<Node>(rows);
  for (const child of Array.from(el.childNodes)) if (!wanted.has(child)) child.remove();
  rows.forEach((row, i) => {
    if (el.childNodes[i] !== row) el.insertBefore(row, el.childNodes[i] ?? null);
  });
}
