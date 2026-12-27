// The chat's messages (views/chat.ts): a question's and an answer's bubble,
// what went with a question, warnings, long questions folded, the copies an
// answer made, what the answer is doing beside the typing dots, the answer's
// checklists, and the chips above the field.

import { h, svg, clear } from "./dom";
import { ICONS } from "./icons";
import { checklistsIn, copyButton, renderMarkdown, withoutScheduledLines } from "./markdown";
import { renderAnswer } from "./context-card";
import { Bridge, type ChatActivity, type ChatContext, type ScreenContext } from "../core/bridge";
import { activeModel, isCliProvider, providerDef } from "../core/providers";
import { State, type ChatMessage, type TokenSpeed } from "../core/state";
import { outsideSourceOf } from "../core/outside";
import { chatChecklists, fromSavedTurn, setChatChecklists, toSavedTurn, type AnswerWarning } from "../core/chats";
import type { AskQuote } from "../core/chats";
import { THUMB_EDGE, groupKey, keptItems, readSent, sentGroups, type SentGroup, type SentItem } from "../core/sent";
import type { ChatPermissions, SavedTurn } from "../core/chats";
import { checklistNote, lineagesOf, listsInChat, noteChatChecklists, withTold, type Checklist } from "../core/checklists";
import { ageLabel } from "../core/plan";
import { SCREEN_STRINGS } from "../core/screen";
import { COMPUTER_TEXT } from "../core/computer";
import { currentStep } from "../core/computer-use";
import { computerRecapBox } from "./computer-recap";
import { durationText } from "../core/duration";
import { commandEnd, type RanCommand } from "../core/terminal";
import { N_, dayMonth, language, t, tl } from "../i18n/i18n";
import { type CopyDiff, type CopyView, type Pair, type Segment, copyView, counts, pairs, wordMarks } from "../core/copy-diff";
import { COMPACT_TEXT, UPLOADED_TEXT, compactNotice, speakerName, takeTimers } from "../core/compact";
import { takeListens } from "../core/listen";
import { draftIn, isWorkshopChat, stripDraft } from "../core/tools";
import { FORGE_STRINGS, draftChip } from "./forge";
import { COMPACT_STRINGS, STRINGS } from "./chat-strings";
import { fixCard } from "./chat-fix";
import { changedCopy, type ReplyFile } from "../core/file-names";
import { FILE_LINK_STRINGS, linkFiles, replyFilesBox } from "./file-links";

let nextId = 1;

/** A new message's id, for the chat's history. */
export function newMessageId(): number {
  return nextId++;
}

/** The folder open in File Explorer is asked again at most this often while the field takes focus. */
export const PEEK_EVERY_MS = 1500;

/** How long a plan that just came up over the field ignores clicks (as the permission card). */
export const PLAN_ASK_GUARD_MS = 600;
/**
 * The screen menu waits at most this long for the browsers' tabs (read from
 * their windows on Windows); a slow browser adds its entry when it answers.
 */
export const TABS_WAIT_MS = 1200;

/** How a message is drawn: `onEdit` puts a question back in the text field. */
export interface BubbleOptions {
  onEdit?: (message: ChatMessage) => void;
  /** Retry, on the last question and its answer while nothing is answered: the question goes again. */
  onRetry?: () => void;
  /** Its actions stay in sight without the mouse: the last answer, or a question left without one. */
  shown?: boolean;
  /** The question being edited, and what sending it would drop. */
  editing?: boolean;
  dropped?: boolean;
  /** A tool workshop's answer: the draft's blocks show as one line naming it. */
  workshop?: boolean;
  /** Which message it is (core/checklists.ts messageScope): its cards keep their own state. */
  scope?: string;
  /** A click on one of the things that went with a question, in the list under it. */
  onOpenSent?: (message: ChatMessage, item: SentItem) => void;
  /** Settings → Agents, for a card that sets up the chat's CLI there (views/chat-fix.ts). */
  onOpenAgents?: () => void;
  /** The chat it is in: a local model's changed copies show what changed (workspace.rs). */
  chat?: string;
}

/** Sends a message as if typed, for a card's button (the quiz's next questions): set once the chat is built. */
export let sendFromCard: ((text: string) => boolean) | undefined;

export function setSendFromCard(send: (text: string) => boolean) {
  sendFromCard = send;
}

/** The "2 min ago" under the messages on screen, kept fresh as the chat is drawn and hovered. */
export let sentTimes: { el: HTMLElement; at: number }[] = [];

export function setSentTimes(times: { el: HTMLElement; at: number }[]) {
  sentTimes = times;
}

/** "just now", "12 min ago", "3 h ago", then the day: when a message was sent or answered. */
/** The chat's messages as Past chats keeps them: what failed left out, what went with a question kept small. */
export function savedTurns(history: readonly ChatMessage[]): SavedTurn[] {
  return history.filter((m) => !m.failed).map((m) => ({
    ...toSavedTurn(m),
    ...(m.sent?.length ? { sent: keptItems(m.sent) } : {}),
  }));
}

/** A kept message back on screen: Rust takes every turn back as it is, so its place there is its index. */
export function messageOf(turn: SavedTurn, i: number): ChatMessage {
  const sent = readSent(turn.sent);
  return {
    id: nextId++, role: turn.role, content: turn.content, turn: i, ...fromSavedTurn(turn),
    ...(sent ? { sent } : {}),
  };
}

/** A message as Rust's conversation holds it (chat_restore): what it kept, when not what shows. */
export function conversationTurn(m: { role: "user" | "assistant"; content: string; kept?: string }): { role: "user" | "assistant"; content: string } {
  return { role: m.role, content: m.kept ?? m.content };
}

export function sentAgo(at: number, now = Date.now()): string {
  if (now - at < 86_400_000) return ageLabel(at, now);
  const d = new Date(at);
  return dayMonth(d.getMonth(), d.getDate());
}

export function refreshTimes(times = sentTimes, now = Date.now()) {
  for (const { el, at } of times) {
    const text = sentAgo(at, now);
    if (el.textContent !== text) el.textContent = text;
  }
}

/** A message's action button: an icon, its name under the mouse. */
function msgAction(cls: string, name: string, icon: SVGElement, run: () => void): HTMLElement {
  const btn = h("button", { class: `msg-action ${cls}`, title: tl(name), "aria-label": tl(name) }, icon);
  btn.addEventListener("click", (e) => {
    e.stopPropagation();
    run();
  });
  return btn;
}

/**
 * One message, rendered as Markdown on both sides, its actions on a line
 * under it as in Claude's app: under an answer Copy, Retry and when it came;
 * under a question when it was sent, Retry, Edit and Copy. They show under
 * the mouse, and always under the last answer (or a question whose answer
 * failed). Retry is only on the last question and its answer: anywhere else
 * it would drop what follows unseen, which Edit shows first. Copy takes the
 * text as it was written, Markdown included.
 */
export function bubble(message: ChatMessage, opts: BubbleOptions = {}): HTMLElement {
  const state = opts.editing ? " editing" : opts.dropped ? " dropped" : "";
  // The answer failed: what went wrong stays under the question, the CLI's
  // own words for it apart and smaller when Lumo said it in plain words.
  if (message.role === "assistant" && message.failed) {
    const [said, words] = failedParts(message.content);
    // Something Lumo can put right (signed out, not installed): a card that does, in its place.
    if (message.fix) {
      const card = fixCard(message.fix, words, { onRetry: opts.onRetry, openAgents: opts.onOpenAgents });
      return h("div", { class: `chat-row${state}` }, h("div", { class: "reply-wrap" }, card));
    }
    const detail = words ? h("div", { class: "msg-warning-detail", text: words }) : null;
    return h("div", { class: `chat-row${state}` }, h("div", { class: "reply-wrap" }, h("div", { class: "msg-failed", text: said }), detail));
  }
  const copy = copyButton(withoutScheduledLines(message.content), "msg-action msg-copy", 12);
  const retry = opts.onRetry ? msgAction("msg-retry", STRINGS.retry, svg(ICONS.arrowClockwise, 12, { stroke: 1.9 }), opts.onRetry) : null;
  const times: typeof sentTimes = [];
  let when: HTMLElement | null = null;
  if (message.at != null) {
    const at = message.at;
    when = h("span", { class: "msg-time", text: sentAgo(at), title: new Date(at).toLocaleString(language()) });
    times.push({ el: when, at });
    sentTimes.push(...times);
  }
  // An answer with a warning keeps its bar in sight, the warning on it.
  const bar = h("div", { class: opts.shown || message.warning ? "msg-actions shown" : "msg-actions" });
  let row: HTMLElement;
  if (message.role === "user") {
    const onEdit = opts.onEdit;
    const edit = onEdit ? msgAction("msg-edit", STRINGS.edit, svg(ICONS.pencil, 12, { stroke: 1.8 }), () => onEdit(message)) : null;
    // Only attachments sent, nothing written: nothing to copy, and no bubble.
    const bare = !message.content.trim() && !!message.sent?.length && !message.ask;
    bar.append(...[when, retry, edit, bare ? null : copy].filter((x): x is HTMLElement => x != null));
    if (bare && message.sent) {
      // What went is the message: its list, always open, where the bubble would be.
      const list = sentList(message, message.sent, opts.onOpenSent);
      list.classList.add("sent-alone");
      const alone = h("div", { class: `chat-row user${state}` }, list, bar);
      alone.style.setProperty("--row-h", `${ROW_EXTRA + message.sent.length * SENT_PX}px`);
      return alone;
    }
    const sent = sentBubble(message.content);
    // Asked of an agent: that agent on top of the question, as WhatsApp's quoted Reply.
    if (message.ask) sent.insertBefore(askQuote(message.ask), sent.firstChild);
    foldLong(sent, message.content);
    // Delivered mid-turn while the assistant worked: subtle note under the bubble, as in Projects.
    const seen = message.midTurn
      ? h("div", { class: "chat-seen", text: message.at != null ? `${t(STRINGS.readMidTurn)} · ${sentAgo(message.at)}` : t(STRINGS.readMidTurn) })
      : null;
    row = h("div", { class: `chat-row user${state}` }, sent, seen, bar);
    const went = message.sent?.length ? message.sent : null;
    if (went) {
      // What went with it: its icons on the bubble's top right corner, and their list under it on a click.
      sent.classList.add("has-sent");
      const key = `${State.chatId}:${message.id}`;
      const list = sentList(message, went, opts.onOpenSent);
      list.hidden = openSentList !== key;
      const badges = sentBadges(went, "sent-badges");
      badges.classList.toggle("open", !list.hidden);
      badges.addEventListener("click", (e) => {
        e.stopPropagation();
        openSentList = list.hidden ? key : null;
        list.hidden = !list.hidden;
        badges.classList.toggle("open", !list.hidden);
        badges.setAttribute("aria-expanded", String(!list.hidden));
        if (!list.hidden) list.scrollIntoView?.({ block: "nearest" });
      });
      badges.setAttribute("aria-expanded", String(!list.hidden));
      row.replaceChildren(...[h("div", { class: "bubble-wrap" }, sent, badges), list, seen, bar].filter((x): x is HTMLElement => x != null));
    }
  } else {
    const reply = h("div", { class: "reply" });
    drawReply(reply, message.content, !!opts.workshop, opts.scope);
    // A stopped answer says so on the same line.
    const stopped = message.stopped ? h("span", { class: "msg-stopped", text: tl(STRINGS.stopped) }) : null;
    // The CLI ended with an error after this answer: one line on the bar,
    // which stays in sight, what to know on a click.
    const warned = message.warning ? warningWords(message.warning) : null;
    const detail = warned ? h("div", { class: "msg-warning-detail", text: warned.detail }) : null;
    let warning: HTMLElement | null = null;
    if (warned && detail) {
      detail.hidden = !openWarnings.has(message);
      warning = h("button", { class: "msg-warning", "aria-expanded": String(!detail.hidden) }, svg(ICONS.warning, 11, { stroke: 2.2 }), h("span", { text: warned.line }));
      warning.addEventListener("click", (e) => {
        e.stopPropagation();
        detail.hidden = !detail.hidden;
        if (detail.hidden) openWarnings.delete(message);
        else openWarnings.add(message);
        warning?.setAttribute("aria-expanded", String(!detail.hidden));
        // Opened at the bottom of the log: what it says comes in sight.
        if (!detail.hidden) detail.scrollIntoView?.({ block: "nearest" });
      });
    }
    bar.append(...[copy, retry, stopped, warning, when].filter((x): x is HTMLElement => x != null));
    // The turn used the computer: how it went, under the answer (views/computer-recap.ts).
    const computer = message.computer ? computerRecapBox(message.computer, message.id) : null;
    // The files it made or changed, on the computer or in a local model's folder
    // of copies: cards to open (views/file-links.ts), a changed copy with what changed.
    const chat = opts.chat;
    const files = message.files?.length ? replyFilesBox(message.files, chat ? (f, card) => copyChanges(chat, f, card) : undefined) : null;
    // What would have let the CLI do more (agy skipped commands): a card under the answer.
    const fix = message.fix ? fixCard(message.fix, "", { openAgents: opts.onOpenAgents }) : null;
    // The commands its local model ran in its terminal, above what it says of them.
    const commands = message.commands?.length ? commandsBox(message.commands) : null;
    // A local model's: the tokens it made and how many a second, on the bar
    // beside Copy and Retry (it shows and hides with them), its details on hover.
    const speed = message.speed ? speedOnBar(message.speed) : null;
    if (speed) bar.append(speed);
    row = h("div", { class: `chat-row${state}` }, h("div", { class: "reply-wrap" }, commands, reply, computer, files, fix, bar, detail));
  }
  // Hovered after a while: its time says how long ago it is now.
  if (times.length) row.addEventListener("mouseenter", () => refreshTimes(times));
  row.style.setProperty("--row-h", `${rowHeight(message)}px`);
  return row;
}

/**
 * About how tall a message is, in px, for the log to give it that room before
 * it is first laid out (styles/05-chat.css): the scrollbar is right from the
 * start and hardly moves as the chat is scrolled up.
 */
function rowHeight(message: ChatMessage): number {
  let lines = 0;
  for (const line of message.content.split("\n")) lines += line.trim() ? Math.ceil(line.length / LINE_CHARS) : 0.4;
  // A long question is folded (foldLong).
  if (message.role === "user") lines = Math.min(lines, FOLD_OVER / LINE_PX);
  return Math.round(ROW_EXTRA + lines * LINE_PX);
}
const LINE_CHARS = 70;
const LINE_PX = 18;
/** The bubble's own room and the bar under it. */
const ROW_EXTRA = 34;
/** A line of what went with a question. */
const SENT_PX = 50;

export const SPEED_TEXT = {
  rate: N_("{rate} tok/sec"),
  tokens: N_("{tokens} tokens"),
  reasoning: N_("Reasoning"),
  answer: N_("Answer"),
  speed: N_("Speed"),
  reading: N_("Reading the question"),
  total: N_("Total time"),
};

/** `n` as the island's language writes it, with at most `digits` decimals. */
function localNumber(n: number, digits = 0): string {
  return n.toLocaleString(language(), { maximumFractionDigits: digits });
}

/** "870 tokens". */
function tokensText(n: number): string {
  return t(SPEED_TEXT.tokens, { tokens: localNumber(Math.round(n)) });
}

/** "43 tok/sec", or null while it would mean nothing (under half a second, a single token). */
function rateText(speed: TokenSpeed): string | null {
  if (speed.secs < 0.5 || speed.tokens < 2) return null;
  const perSec = speed.tokens / speed.secs;
  return t(SPEED_TEXT.rate, { rate: localNumber(perSec, perSec < 10 ? 1 : 0) });
}

/** "1,2 s", "4 min 39 s": a tenth under a minute. */
function secondsText(secs: number): string {
  return durationText(secs * 1000, { tenthsUnder: 60 });
}

/**
 * "698 tokens · 44 tok/sec": what a local model made for an answer
 * (reasoning and tool calls included) and how fast, from its first token to
 * its last. The speed only once it means something (half a second in).
 */
export function speedText(speed: TokenSpeed): string {
  const rate = rateText(speed);
  return rate ? `${tokensText(speed.tokens)} · ${rate}` : tokensText(speed.tokens);
}

/** The line under the answer being written, with `speedText` and a glowing dot. None when Settings → Chat turned it off. */
export function speedLine(speed: TokenSpeed): HTMLElement | null {
  if (State.settings.chatTokenSpeed === false) return null;
  return h("div", { class: "reply-speed live" }, h("span", { class: "reply-speed-text", text: speedText(speed) }));
}

/**
 * What a finished answer made, in detail: its reasoning and its answer, the
 * speed, the question read (its tokens when the server said, and how long)
 * and the whole turn's time, its tools included. Only what is known.
 */
export function speedDetails(speed: TokenSpeed): HTMLElement {
  const row = (label: string, value: string): HTMLElement => h("div", { class: "speed-row" }, h("span", { text: label }), h("span", { text: value }));
  const reasoning = Math.min(speed.reasoning ?? 0, speed.tokens);
  const rate = rateText(speed);
  const read = speed.promptSecs != null && speed.promptSecs > 0
    ? (speed.promptTokens != null ? `${tokensText(speed.promptTokens)} · ${secondsText(speed.promptSecs)}` : secondsText(speed.promptSecs))
    : null;
  const total = speed.totalSecs != null && speed.totalSecs > 0 ? secondsText(speed.totalSecs) : null;
  const first = [
    reasoning > 0 ? row(t(SPEED_TEXT.reasoning), tokensText(reasoning)) : null,
    row(t(SPEED_TEXT.answer), tokensText(speed.tokens - reasoning)),
    rate ? row(t(SPEED_TEXT.speed), rate) : null,
  ];
  const second = [read ? row(t(SPEED_TEXT.reading), read) : null, total ? row(t(SPEED_TEXT.total), total) : null];
  const rule: HTMLElement | null = second.some((x) => x) ? h("div", { class: "speed-rule" }) : null;
  return h("div", { class: "speed-details", role: "tooltip" }, ...[...first, rule, ...second].filter((x) => x != null));
}

/**
 * `speedText` on the bar under a finished answer, after its time: it shows
 * and hides with the bar (under the mouse, always under the last answer).
 * Hovered or focused, its details open above it, or below when the chat has
 * no room above. None when Settings → Chat turned it off.
 */
export function speedOnBar(speed: TokenSpeed): HTMLElement | null {
  if (State.settings.chatTokenSpeed === false) return null;
  const el = h("span", { class: "msg-speed", tabindex: "0" }, h("span", { class: "msg-speed-text", text: speedText(speed) }), speedDetails(speed));
  el.addEventListener("mouseenter", () => {
    const log = el.closest?.(".chat-log") as HTMLElement | null;
    const pop = el.querySelector<HTMLElement>(".speed-details");
    if (!log || !pop || !el.getBoundingClientRect) return;
    const room = el.getBoundingClientRect().top - log.getBoundingClientRect().top;
    el.classList.toggle("below", room < pop.offsetHeight + 12);
  });
  return el;
}

/** The question whose list of what went with it is open (chat id and message id): a redrawn log keeps it open. */
let openSentList: string | null = null;

/** Each kind's colour (the attachments' tiles) and icon, drawn as a stroke. */
const SENT_ICONS: Record<SentGroup["key"], { cls: string; path: string }> = {
  file: { cls: "attach-file", path: ICONS.docLine },
  picture: { cls: "attach-file", path: ICONS.photo },
  shot: { cls: "attach-shot", path: ICONS.display },
  window: { cls: "attach-window", path: ICONS.window },
  tab: { cls: "attach-tab", path: ICONS.globe },
  selection: { cls: "attach-selection", path: ICONS.textLines },
  folder: { cls: "attach-folder", path: ICONS.folder },
};

/**
 * What went with a question, small: one icon for each kind of thing, in its
 * colour, with how many beside it when more than one; a picture shows its
 * own small picture. A button on the bubble, a plain line elsewhere.
 */
export function sentBadges(items: readonly SentItem[], cls: string): HTMLElement {
  const groups = sentGroups(items);
  const names = items.map((i) => i.label).join("\n");
  const el = cls === "sent-badges"
    ? h("button", { class: cls, title: `${tl(STRINGS.sentWith)}\n${names}`, "aria-label": tl(STRINGS.sentWith) })
    : h("span", { class: cls, title: names });
  for (const g of groups) {
    const look = SENT_ICONS[g.key];
    const thumb = g.first.thumb;
    const mark = thumb
      ? h("img", { class: "sent-thumb", src: thumb, alt: "", draggable: "false" })
      : svg(look.path, 11, { stroke: 1.6 });
    el.append(h("span", { class: `sent-item ${look.cls}` }, mark, g.count > 1 ? h("span", { class: "sent-count", text: String(g.count) }) : null));
  }
  return el;
}

/** Under a question, once its icons are clicked: each thing that went with it, a click opening it. */
function sentList(message: ChatMessage, items: readonly SentItem[], onOpen?: (message: ChatMessage, item: SentItem) => void): HTMLElement {
  const list = h("div", { class: "sent-list" },
    h("div", { class: "sent-list-head" }, h("span", { text: tl(STRINGS.sentWith) }), h("span", { class: "sent-list-count", text: String(items.length) })));
  for (const item of items) {
    const look = SENT_ICONS[groupKey(item)];
    const tile = h("span", { class: `attach-tile ${look.cls}` },
      item.thumb ? h("img", { class: "attach-thumb", src: item.thumb, alt: "", draggable: "false" }) : svg(look.path, 15, { stroke: 1.6 }));
    const row = h("div", { class: "sent-row", title: item.title, role: "button", tabindex: "0" },
      tile,
      h("span", { class: "attach-text" },
        h("span", { class: "attach-name", text: item.label }),
        item.detail ? h("span", { class: "attach-detail", text: item.detail }) : null),
      h("span", { class: "sent-open" }, svg(ICONS.arrowUpRight, 10, { stroke: 1.8 })));
    const open = () => onOpen?.(message, item);
    row.addEventListener("click", (e) => {
      e.stopPropagation();
      open();
    });
    row.addEventListener("keydown", (e) => {
      if ((e as KeyboardEvent).key === "Enter") open();
    });
    list.append(row);
  }
  return list;
}

/** A picture made small and square (THUMB_EDGE), to keep with a question; none when it can't be drawn. */
export function smallPicture(src: string): Promise<string | undefined> {
  return new Promise((resolve) => {
    if (typeof Image === "undefined" || typeof document === "undefined") {
      resolve(undefined);
      return;
    }
    const img = new Image();
    img.onload = () => {
      try {
        const side = Math.min(img.naturalWidth, img.naturalHeight);
        const c = document.createElement("canvas");
        const g = side > 0 ? c.getContext("2d") : null;
        if (!g) {
          resolve(undefined);
          return;
        }
        c.width = c.height = THUMB_EDGE;
        g.drawImage(img, (img.naturalWidth - side) / 2, (img.naturalHeight - side) / 2, side, side, 0, 0, THUMB_EDGE, THUMB_EDGE);
        resolve(c.toDataURL("image/jpeg", 0.75));
      } catch {
        resolve(undefined);
      }
    };
    img.onerror = () => resolve(undefined);
    img.src = src;
  });
}

/** The answers whose warning (ChatMessage.warning) is open: a redrawn log keeps it open. */
const openWarnings = new WeakSet<ChatMessage>();

/** The compactions whose summary is open, by chat and place, across redraws. */
const openSummaries = new Set<string>();

/**
 * The line in a chat after the turns its summary replaced (chat.rs compact):
 * what was said stays on screen, the model starts again from the summary,
 * which opens under the line on a click.
 */
export function compactMark(chatId: string, upto: number, summary: string): HTMLElement {
  const key = `${chatId}\u0000${upto}`;
  const open = openSummaries.has(key);
  const detail = h("div", { class: "msg-warning-detail compact-summary", text: summary });
  detail.hidden = !open;
  const chevron = h("span", { class: "compact-mark-chevron", text: open ? "▾" : "▸" });
  const label = h("button", { class: "compact-mark-label", "aria-expanded": String(open) }, chevron, h("span", { text: t(COMPACT_STRINGS.mark) }));
  label.addEventListener("click", (e) => {
    e.stopPropagation();
    detail.hidden = !detail.hidden;
    if (detail.hidden) openSummaries.delete(key);
    else openSummaries.add(key);
    chevron.textContent = detail.hidden ? "▸" : "▾";
    label.setAttribute("aria-expanded", String(!detail.hidden));
  });
  return h("div", { class: "chat-row compact-mark-row" }, h("div", { class: "compact-mark" }, h("span", { class: "compact-mark-rule" }), label, h("span", { class: "compact-mark-rule" })), detail);
}

/** The closed island's note for an answer with a warning: the island's amber (--amber). */
export const WARNING_COLOR = "#f5a524";

/** What a warning under an answer says (antigravity_cli.rs answer_warning). */
const WARNING_TEXT = {
  line: N_("Antigravity CLI reported a problem at the end"),
  malformed: N_("While working, the model sent an empty tool call, a mistake of the model's own, and Antigravity CLI had it try again. The answer above is the last one it wrote: check that the work is done, and if it isn't, write “continue”."),
  error: N_("Antigravity CLI ended this turn with an error after writing the answer above: check that the work is done, and if it isn't, write “continue”."),
  message: N_("Antigravity CLI's message: {error}"),
};

/** The same, for a local model's answer its server cut off halfway (ChatWarning "interrupted"). */
const INTERRUPTED_TEXT = {
  line: N_("The answer stopped before it was over"),
  why: N_("The model server stopped this answer before it was over, even after Lumo asked again. What the model wrote and did until then is kept: check that the work is done, and if it isn't, write “continue”."),
  message: N_("What went wrong: {error}"),
};

/** The same, for a text that gave the AI orders while it read it (core/outside.ts). */
const OUTSIDE_TEXT = {
  mail: N_("An email tried to give the AI orders"),
  web: N_("A web page tried to give the AI orders"),
  github: N_("A text on GitHub tried to give the AI orders"),
  file: N_("A file tried to give the AI orders"),
  why: N_("Lumo told the AI not to follow them. The text says: {text}"),
};

/**
 * A warning's line and what to know, in the island's language now (a chat
 * opened later in another language reads in that one); one saved by the
 * 0.22.2 betas keeps the words it was saved with.
 */
export function warningWords(w: AnswerWarning): { line: string; detail: string } {
  if ("line" in w) return w;
  // A local model's answer its server cut off after its tools ran (local_chat.rs).
  if (w.kind === "interrupted") {
    return { line: t(INTERRUPTED_TEXT.line), detail: `${t(INTERRUPTED_TEXT.why)}\n\n${t(INTERRUPTED_TEXT.message, { error: failedParts(w.message)[0] })}` };
  }
  const outside = outsideSourceOf(w.kind);
  if (outside) return { line: t(OUTSIDE_TEXT[outside]), detail: t(OUTSIDE_TEXT.why, { text: `«${w.message}»` }) };
  const why = t(w.kind === "malformed" ? WARNING_TEXT.malformed : WARNING_TEXT.error);
  return { line: t(WARNING_TEXT.line), detail: `${why}\n\n${t(WARNING_TEXT.message, { error: w.message })}` };
}

/**
 * A failed answer's text: what Lumo says, and the CLI's own words for it when
 * they come apart (after U+2063, chat.rs ERROR_DETAIL).
 */
export function failedParts(text: string): [string, string] {
  const at = text.indexOf("\u2063");
  return at < 0 ? [text, ""] : [text.slice(0, at).trim(), text.slice(at + 1).trim()];
}

/** The agent a question was asked of, inside its bubble: who, and its line then. */
function askQuote(quote: AskQuote): HTMLElement {
  const el = h("div", { class: "bubble-quote" },
    h("b", { text: t(STRINGS.asking, { name: quote.title }), title: quote.title }),
    h("span", { text: quote.line, title: quote.line }));
  el.dataset.look = quote.look;
  return el;
}

/**
 * A question as sent: Markdown and TeX as in the answers, inside its bubble,
 * but none of the answers' cards (plainQuestion). The prompt box stays plain
 * text; Copy and Edit take what was written.
 */
function sentBubble(text: string): HTMLElement {
  const el = h("div", { class: "bubble md" });
  renderMarkdown(el, plainQuestion(text));
  unmark(el);
  return el;
}

/** Taller than this (page px), a question is folded to its first lines (style.css `.bubble-body.folded`), with Show more in it. */
const FOLD_OVER = 240;
/**
 * The long questions opened with Show more, by chat and text: a redrawn log
 * keeps them open, and so does a chat opened again, whose messages are given
 * new ids (openChat). The oldest go past UNFOLDED_KEPT.
 */
const unfolded = new Set<string>();
const UNFOLDED_KEPT = 100;
/** Each bubble's own measure, once it is laid out and whenever its width changes. */
const foldMeasures = new WeakMap<Element, () => void>();
let foldObserver: ResizeObserver | null = null;

/**
 * A long question, folded: its first lines, fading, and Show more at the
 * bottom of its bubble, which turns into Show less once it is open. A short
 * one is left as it is drawn. Measured once laid out, so it never depends on
 * how many characters it has.
 */
function foldLong(bubble: HTMLElement, text: string): void {
  if (typeof ResizeObserver === "undefined") return;
  const key = `${State.chatId}\n${text}`;
  // Made the first time the question is found long: its text goes in `body`, the button under it.
  let body: HTMLElement | null = null;
  let btn: HTMLElement | null = null;
  const paint = () => {
    const long = (body ?? bubble).scrollHeight > FOLD_OVER;
    if (long && !body) {
      body = h("div", { class: "bubble-body" });
      body.append(...Array.from(bubble.childNodes));
      btn = h("button", { class: "msg-fold" });
      btn.addEventListener("click", (e) => {
        e.stopPropagation();
        const closing = unfolded.has(key);
        if (closing) unfolded.delete(key);
        else unfold(key);
        paint();
        // Folded again from far down: the question's top comes back in sight.
        if (closing) bubble.scrollIntoView?.({ block: "nearest" });
      });
      // Tab reaching a link in the hidden lines opens the question, so what has the keyboard is in sight.
      body.addEventListener("focusin", () => {
        if (!body?.classList.contains("folded")) return;
        unfold(key);
        paint();
      });
      bubble.append(body, btn);
    }
    if (!body || !btn) return;
    const open = unfolded.has(key);
    btn.hidden = !long;
    body.classList.toggle("folded", long && !open);
    // Only what changed: the island resizing measures every bubble at each frame,
    // and a rewritten label is a change in the log that its observers act on.
    const label = t(open ? STRINGS.showLess : STRINGS.showMore);
    if (btn.textContent !== label) btn.textContent = label;
    if (btn.getAttribute("aria-expanded") !== String(open)) btn.setAttribute("aria-expanded", String(open));
  };
  foldObserver ??= new ResizeObserver((entries) => {
    for (const entry of entries) foldMeasures.get(entry.target)?.();
  });
  foldMeasures.set(bubble, paint);
  foldObserver.observe(bubble);
}

/** Opened with Show more: kept, the oldest one going past UNFOLDED_KEPT. */
function unfold(key: string): void {
  unfolded.add(key);
  if (unfolded.size > UNFOLDED_KEPT) unfolded.delete(unfolded.values().next().value as string);
}

/** Takes plainQuestion's marks back out of the drawn text, so a selection copies what was written. */
function unmark(node: Node): void {
  if (node.nodeType === 3) {
    const text = node as Text;
    if (text.data.includes(NOT_A_CARD)) text.data = text.data.split(NOT_A_CARD).join("");
    return;
  }
  for (const child of Array.from(node.childNodes)) unmark(child);
}

/** An invisible mark that keeps a line from being read as a card. */
const NOT_A_CARD = "\u2060";

/**
 * A question's Markdown with what would make a card in an answer kept as
 * the text it was before the cards: a task list (`- [ ] a`) stays a list of
 * bullets, an image line (`![a](https://…)`) a line of text, never fetched,
 * an alert (`> [!NOTE]`) a quote, and a ```diff or ```lumo-… block code. An
 * invisible mark goes before what the cards look for, outside code blocks.
 */
export function plainQuestion(text: string): string {
  // The backticks of the code block the line is in, 0 outside one: only a bare
  // fence at least as long closes it (as views/markdown.ts reads it), so a
  // ```js inside a ````markdown block does not.
  let fence = 0;
  return text
    .replace(/\r\n?/g, "\n")
    .split("\n")
    .map((line) => {
      const mark = /^([ \t]*)(`{3,})(.*)$/.exec(line);
      if (mark && !fence) {
        fence = mark[2].length;
        return `${mark[1]}${mark[2]}${NOT_A_CARD}${mark[3]}`;
      }
      if (mark && mark[2].length >= fence && !mark[3].trim()) {
        fence = 0;
        return line;
      }
      if (fence) return line;
      return line
        .replace(/^(\s*)(?=!\[)/, `$1${NOT_A_CARD}`)
        .replace(/^(\s*>\s*)(?=\[!)/, `$1${NOT_A_CARD}`)
        .replace(/^(\s*)(?=(?:\*\*)?\[!)/, `$1${NOT_A_CARD}`)
        .replace(/^(\s*[-*+][ \t]+)(?=\[[ xX]\])/, `$1${NOT_A_CARD}`);
    })
    .join("\n");
}

/** What a changed copy's card says of its changes (workspace.rs). */
const COPY_STRINGS = {
  confirm: N_("Write it over the original"),
  original: N_("The original: {path}"),
  rewritten: N_("rewritten"),
  line: N_("line {n}"),
  places: N_("{count} places"),
  newText: N_("New text"),
  changes: N_("Changes"),
  sideBySide: N_("Before and after"),
  before: N_("Before"),
  after: N_("After"),
  wasEmpty: N_("Before, it was empty."),
  was: N_("Before, it was: “{text}”"),
  wasLines: N_("Before, it had {count} lines."),
  wasLine: N_("Before, it had one line."),
  done: N_("Written over the original."),
  unchanged: N_("The copy is the same as the original."),
};

/** What a command's line says (terminal.rs, core/terminal.ts). */
const COMMAND_TEXT = {
  denied: N_("Access denied"),
  stopped: N_("Stopped after {time}"),
  failed: N_("Exit code {code}"),
  failedNoCode: N_("Failed"),
  internet: N_("With the internet"),
  output: N_("What it printed"),
};

/** A command's time on its line: tenths of a second under 10 s. */
function commandTime(ms: number): string {
  return durationText(ms, { tenthsUnder: 10 });
}

/** The commands whose output was folded away by a click: they stay so while the chat is drawn again. */
const foldedCommands = new WeakSet<RanCommand>();

/**
 * The commands an answer's local model ran (terminal.rs): each on a line, the
 * command, how it ended and in how long, and what it printed below, folded
 * away with a click on the line.
 */
function commandsBox(commands: RanCommand[]): HTMLElement {
  const box = h("div", { class: "reply-commands" });
  for (const c of commands) {
    const end = commandEnd(c);
    const state = end === "ok" ? `✓ ${commandTime(c.ms)}`
      : end === "denied" ? `✕ ${t(COMMAND_TEXT.denied)}`
        : end === "stopped" ? t(COMMAND_TEXT.stopped, { time: durationText(c.ms) })
          : `✕ ${c.code != null ? t(COMMAND_TEXT.failed, { code: c.code }) : t(COMMAND_TEXT.failedNoCode)}`;
    const output = c.output.trim();
    const out = output ? h("pre", { class: "reply-command-out", text: output, title: t(COMMAND_TEXT.output) }) : null;
    const head = h("div", { class: "reply-command-head" },
      h("span", { class: "reply-command-icon" }, svg(ICONS.terminal, 12, { stroke: 2 })),
      h("span", { class: "reply-command-line", text: c.command, title: c.command }),
      ...(c.internet ? [h("span", { class: "reply-command-net", title: t(COMMAND_TEXT.internet) }, svg(ICONS.globe, 11, { stroke: 2 }))] : []),
      h("span", { class: `reply-command-state ${end}`, text: state }),
      ...(out ? [h("span", { class: "reply-command-fold" }, svg(ICONS.chevronDown, 10, { stroke: 2.4 }))] : []));
    const item = h("div", { class: "reply-command" }, head, ...(out ? [out] : []));
    if (out) {
      const show = (open: boolean) => {
        out.hidden = !open;
        item.classList.toggle("open", open);
        head.setAttribute("aria-expanded", String(open));
      };
      show(!foldedCommands.has(c));
      head.setAttribute("role", "button");
      head.setAttribute("tabindex", "0");
      const toggle = () => {
        const open = out.hidden;
        if (open) foldedCommands.delete(c);
        else foldedCommands.add(c);
        show(open);
      };
      head.addEventListener("click", toggle);
      head.addEventListener("keydown", (e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          toggle();
        }
      });
    }
    box.append(item);
  }
  return box;
}

/** A path in a chat's folder of copies (workspace.rs). */
export { inWorkspace } from "../core/file-names";

/**
 * Under the card of a copy of a file of the computer that the model changed
 * (views/file-links.ts): what changed in it, and a button that writes it over
 * the original. Its card says where it changed and how much.
 */
function copyChanges(chat: string, file: ReplyFile, card: HTMLElement): HTMLElement | null {
  if (!changedCopy(file)) return null;
  const detail = h("div", { class: "reply-copy-detail" });
  void showDiff({ chat, path: file.path }, detail, card);
  return detail;
}

/** What a copy's card says of its changes: taken off when they are read again. */
const copyCounts = new WeakMap<HTMLElement, HTMLElement>();

/** `said`: why the differences are shown again, over them. */
async function showDiff(copy: { chat: string; path: string }, detail: HTMLElement, card: HTMLElement, said = "") {
  clear(detail);
  copyCounts.get(card)?.remove();
  let diff: CopyDiff | null;
  try {
    diff = await Bridge.workspaceDiff(copy.chat, copy.path);
  } catch (err) {
    detail.append(h("div", { class: "reply-copy-note", text: String(err) }));
    return;
  }
  // A file the AI made in the folder, saved as edited before Lumo told them
  // apart (workspace.rs kind_for): no original, so nothing under its card,
  // and its card says only where it is.
  if (!diff) {
    detail.remove();
    const where = card.querySelector(".attach-path");
    if (where) where.textContent = t(FILE_LINK_STRINGS.copies);
    return;
  }
  const { added, removed } = counts(diff);
  if (added + removed === 0) {
    detail.append(h("div", { class: "reply-copy-note", text: t(COPY_STRINGS.unchanged) }));
    return;
  }
  const best = copyView(diff);
  const found = pairs(diff);
  // Beside the name: how it changed.
  const where = best === "text" ? t(COPY_STRINGS.rewritten)
    : found.length === 1 ? t(COPY_STRINGS.line, { n: found[0].at }) : t(COPY_STRINGS.places, { count: found.length });
  const line = card.querySelector(".attach-detail");
  if (line && !card.classList.contains("missing")) {
    const count = h("span", {}, ` · ${where} · `, h("span", { class: "reply-copy-count" },
      h("span", { class: "plus", text: `+${added}` }), " ", h("span", { class: "minus", text: `−${removed}` })));
    copyCounts.set(card, count);
    line.append(count);
  }

  const body = h("div", { class: "reply-copy-body" });
  const show = (view: CopyView) => {
    clear(body);
    if (view === "text") body.append(newText(diff));
    else if (view === "pairs") body.append(sideBySide(found));
    else body.append(changedLines(diff));
    for (const [b, v] of tabs) b.classList.toggle("on", v === view);
  };
  // The rewritten file and the few changed lines can also be seen line by line.
  const tabs: [HTMLElement, CopyView][] = best === "byLine" ? [] : [
    [h("button", { class: "reply-copy-btn", text: t(best === "text" ? COPY_STRINGS.newText : COPY_STRINGS.sideBySide) }), best],
    [h("button", { class: "reply-copy-btn", text: t(COPY_STRINGS.changes) }), "byLine"],
  ];
  for (const [b, v] of tabs) b.addEventListener("click", () => show(v));

  const confirm = h("button", { class: "reply-copy-btn primary", text: t(COPY_STRINGS.confirm) });
  confirm.addEventListener("click", async () => {
    try {
      await Bridge.workspacePutBack(copy.chat, copy.path, diff.seen);
      clear(detail);
      detail.append(h("div", { class: "reply-copy-note", text: t(COPY_STRINGS.done) }));
    } catch (err) {
      const now = await Bridge.workspaceDiff(copy.chat, copy.path).catch(() => null);
      // Either file changed since they were drawn: they are drawn again, to be looked at first.
      if (now && now.seen !== diff.seen) void showDiff(copy, detail, card, String(err));
      else detail.append(h("div", { class: "reply-copy-note", text: String(err) }));
    }
  });
  if (said) detail.append(h("div", { class: "reply-copy-note", text: said }));
  if (tabs.length) detail.append(h("div", { class: "reply-copy-row" }, ...tabs.map(([b]) => b)));
  // Where the click writes, in full: the manifest says it, the user sees it.
  detail.append(
    body,
    h("div", { class: "reply-copy-note", text: t(COPY_STRINGS.original, { path: diff.original }) }),
    h("div", { class: "reply-copy-row" }, confirm));
  show(best);
}

/** The copy rewritten: its text, to read, and what it was. */
function newText(diff: CopyDiff): HTMLElement {
  const before = diff.before.trim();
  const was = before === "" ? t(COPY_STRINGS.wasEmpty)
    : before.length <= 80 && !before.includes("\n") ? t(COPY_STRINGS.was, { text: before })
    : diff.beforeLines === 1 ? t(COPY_STRINGS.wasLine) : t(COPY_STRINGS.wasLines, { count: diff.beforeLines });
  return h("div", { class: "reply-copy-view" },
    h("div", { class: "reply-copy-text", text: diff.text }),
    h("div", { class: "reply-copy-note", text: was }));
}

/** A few changed lines: before and after side by side, the changed words lit. */
function sideBySide(found: Pair[]): HTMLElement {
  const marked = (segments: Segment[]) => segments.map((s) => s.changed ? h("mark", { text: s.text }) : document.createTextNode(s.text));
  return h("div", { class: "reply-copy-view" }, ...found.map((p) => {
    const words = wordMarks(p.before.join("\n"), p.after.join("\n"));
    return h("div", { class: "reply-copy-pair" },
      h("div", { class: "reply-copy-side del" }, h("div", { class: "reply-copy-label", text: t(COPY_STRINGS.before) }), ...marked(words.before)),
      h("div", { class: "reply-copy-side add" }, h("div", { class: "reply-copy-label", text: t(COPY_STRINGS.after) }), ...marked(words.after)));
  }));
}

/** The changed lines with three of their neighbours, numbered, each wrapped. */
function changedLines(diff: CopyDiff): HTMLElement {
  return h("div", { class: "reply-copy-diff" }, ...diff.lines.slice(0, 400).map((l, i) => {
    if (l === "…") return h("div", { class: "copy-line gap", text: "⋯" });
    const kind = l[0] === "+" ? "add" : l[0] === "-" ? "del" : "same";
    return h("div", { class: `copy-line ${kind}` },
      h("span", { class: "num", text: String(diff.numbers[i] || "") }),
      h("span", { class: "sym", text: kind === "add" ? "+" : kind === "del" ? "−" : "" }),
      h("span", { class: "txt", text: l.slice(1) }));
  }));
}

/** What the line next to the typing dots says (claude_code.rs Activity). */
export const ACTIVITY_STRINGS = {
  thinking: N_("Thinking…"),
  reading: N_("Reading {name}"),
  readingFile: N_("Reading a file"),
  searchingFor: N_("Searching for {pattern}"),
  searchingFolder: N_("Searching the folder"),
  command: N_("Running a command"),
  commandFor: N_("Running a command: {what}"),
  editing: N_("Editing {name}"),
  editingFile: N_("Editing a file"),
  web: N_("Searching the web"),
  subtask: N_("Working on a sub-task"),
  /** Its subagents at work (antigravity_cli.rs): the answer, or an agent that started some, waits for them. */
  agents: N_("Waiting for its subagents"),
  /** An agent waiting for the subagents it started: how many finished ("done/total", antigravity_cli.rs settle). */
  agentsDone: N_("Its subagents: {done} of {total} finished"),
  /** Claude Code's SendMessage to one of its agents (claude_code.rs activity_for). */
  talking: N_("Talking to {name}"),
  message: N_("Sending a message"),
  /** A subagent's send_message to the agent that started it (antigravity_cli.rs transcript_line). */
  report: N_("Talking to the coordinator"),
  plan: N_("Planning"),
  screen: N_("Looking at the screen"),
  computer: COMPUTER_TEXT.using,
  tool: N_("Using {tool}"),
  // A local model (local_chat.rs): its server started (Unsloth Studio, unsloth_studio.rs),
  // loading it, then reading the prompt.
  starting: N_("Starting Unsloth Studio…"),
  startingMantissa: N_("Starting Mantissa…"),
  /** Mantissa loading Qwen4 again with the context picked in Settings (mantissa.rs set_qwen_context): the question waits. */
  reloadingMantissa: N_("Mantissa is reloading the model…"),
  loading: N_("Loading the model…"),
  loadingAt: N_("Loading the model: {percent}%"),
  prompt: N_("Processing the prompt…"),
  // A local model asked again after its server dropped the request, or sent
  // back once (lumo-local's Doing). Its reasoning and the calls it writes say
  // Thinking… and Using {tool}, as every provider's do.
  retry: N_("{name} stopped the answer: trying again ({attempt} of {of})…"),
  // The stream stopped halfway: the same request again, not streamed (lumo-local's Doing::Whole).
  whole: N_("The answer stopped: asking again all at once, it shows when it's done…"),
  correctWritten: N_("It wrote the tool instead of using it: asking again…"),
  correctDone: N_("It said it was done without doing it: asking again…"),
  correctStopped: N_("It stopped halfway: asking again…"),
};

const ISLAND_ACTIVITY_STRINGS = {
  subtask: N_("Sub-task"),
  tool: N_("Uses a tool"),
  retry: N_("Tries again"),
  correcting: N_("Asks again"),
};

/** What is timed next to the dots: the seconds it has been at it. */
export const TIMED = new Set(["starting", "reloading", "prompt", "reasoning", "thinking", "retry", "whole"]);

export const THINKING: ChatActivity = { kind: "thinking", detail: "" };

/**
 * An answer being written. It belongs to its chat: moving to another chat
 * leaves it going in the background, and it lands in its own chat when done.
 */
export interface Run {
  chatId: string;
  /** The chat's messages: State.chatHistory itself while the chat is on screen. */
  history: ChatMessage[];
  /** The CLI session the chat continues (State.chatSession while on screen). */
  session: string | null;
  provider: string;
  model: string;
  /** Its effort, as it was when the question went (providers.ts chatEffortOf); none on Antigravity CLI. */
  effort?: string;
  /**
   * The model at work, when the CLI says it: Antigravity CLI's own pick
   * (its init), the Orchestrator's executor once it works. The island names it.
   */
  served?: string;
  /** What the chat may do without asking, as it was when the question went (chats.ts permissionsFor). */
  permissions: ChatPermissions;
  /** The turn the question is in Rust's conversation (chat.rs), for the files it uses. */
  turn: number;
  /** The answer's text so far: "" until it shows. */
  text: string;
  /** What the answer is doing, shown next to the dots until its text does. */
  activity: ChatActivity;
  /** When `activity` began (epoch ms), for the seconds next to it. */
  since: number;
  /** The dots are back under the text: the CLI went back to its tools. */
  dots: boolean;
  /** Turns the first activity of a provider that streams no tools into Thinking…. */
  timer?: ReturnType<typeof setTimeout>;
  /** Stop was pressed: the answer is being ended. */
  stopping: boolean;
  /** How many pre-step assistant segments were split out by mid-turn messages during this run. */
  midTurnSplits?: number;
  /** How many queued user messages were delivered mid-turn during this run. */
  midTurnDelivered?: number;
  /** Deleted from Past chats meanwhile: its answer is stopped, and the chat is not saved again. */
  forgotten?: boolean;
  /** The commands the answer's local model ran in its terminal (terminal.rs), in order. */
  commands?: import("../core/terminal").RanCommand[];
  /** The files the answer changed or made, on the computer or in the chat's folder of copies (ChatMessage.files). */
  touched?: ReplyFile[];
  /** A text it read gave the AI orders (core/outside.ts): said under the answer (ChatMessage.warning), the first one. */
  outside?: AnswerWarning;
  /** A local model's: the tokens it made so far and their seconds (`chat-tokens`), shown under its text (ChatMessage.speed). */
  speed?: TokenSpeed;
  /** Its question was typed on another device (Settings → Other devices). */
  device?: boolean;
  /** Settles once the answer is over (answered, stopped or failed). */
  done: Promise<void>;
}

/** A provider that streams no tools shows the screenshots or the file this long, then Thinking…. */
export const FIRST_ACTIVITY_MS = 1200;
/** How long a question waits for its chat's model to be checked (checkChatModel). */
export const MODEL_CHECK_WAIT_MS = 3000;

/** How long Lumo shows that an answer came (his hop) or went wrong (his shake). */
export const SETTLE_MS = 2000;

/**
 * The answer is over: Lumo shows how it went for a moment, then goes back to
 * what he showed before. A newer answer or anything else that took over is
 * left alone.
 */
export let settled = 0;
export function settle(state: "finished" | "error" | null) {
  State.stateOverride = state;
  const mine = ++settled;
  if (state == null) return;
  setTimeout(() => {
    if (mine !== settled || State.stateOverride !== state) return;
    State.stateOverride = null;
    State.notify();
  }, SETTLE_MS);
}

/** Who answers in the chat, short ("Haiku", "Claude Code", "gpt-4o"), in its colour. */
export function chatSpeaker(): { who: string; color: string } {
  const p = providerDef(State.settings.chatProvider);
  return { who: speakerName(p.id, t(p.name), activeModel(State.settings)), color: p.accent };
}

/**
 * Who gives one answer: the provider and model it was asked of, kept with the
 * answer, so picking another model while it is written doesn't rename it.
 */
export function runSpeaker(run: { provider: string; model: string; served?: string }): { who: string; color: string } {
  const p = providerDef(run.provider);
  return { who: speakerName(p.id, t(p.name), run.served || run.model), color: p.accent };
}

/** Says on the closed island how the answer went, unless the chat is on screen. */
export function noticeAway(text: string, speaker: { who: string; color: string }) {
  if (State.mode === "expanded" && State.view === "prompt") return;
  compactNotice(t(text, { helper: speaker.who }), speaker.color);
}

/** The words for what the answer is doing; anything unknown is Thinking…. */
export function activityLabel(activity: ChatActivity | null): string {
  const detail = (activity?.detail ?? "").trim();
  switch (activity?.kind) {
    case "read":
      return detail ? t(ACTIVITY_STRINGS.reading, { name: detail }) : t(ACTIVITY_STRINGS.readingFile);
    case "search":
      return detail ? t(ACTIVITY_STRINGS.searchingFor, { pattern: detail }) : t(ACTIVITY_STRINGS.searchingFolder);
    case "command":
      return detail ? t(ACTIVITY_STRINGS.commandFor, { what: detail }) : t(ACTIVITY_STRINGS.command);
    case "edit":
      return detail ? t(ACTIVITY_STRINGS.editing, { name: detail }) : t(ACTIVITY_STRINGS.editingFile);
    case "web":
      return t(ACTIVITY_STRINGS.web);
    case "subtask":
      return t(ACTIVITY_STRINGS.subtask);
    case "agents": {
      const [done, total] = detail.split("/");
      return done && total ? t(ACTIVITY_STRINGS.agentsDone, { done, total }) : t(ACTIVITY_STRINGS.agents);
    }
    case "talk":
      return detail ? t(ACTIVITY_STRINGS.talking, { name: detail }) : t(ACTIVITY_STRINGS.message);
    case "report":
      return t(ACTIVITY_STRINGS.report);
    case "plan":
      return t(ACTIVITY_STRINGS.plan);
    // The step under way in its CLI's own words (Claude Code's task_progress).
    case "step":
      return detail || t(ACTIVITY_STRINGS.thinking);
    case "screen":
      return t(ACTIVITY_STRINGS.screen);
    case "computer": {
      // The step of its plan under way, while it uses the computer with one (computer-state).
      const step = State.computer && !State.computer.stopped ? currentStep(State.computer.steps)?.step.text.replace(/\s+/g, " ").trim() : "";
      return step || t(ACTIVITY_STRINGS.computer);
    }
    case "tool":
      return detail ? t(ACTIVITY_STRINGS.tool, { tool: detail }) : t(ACTIVITY_STRINGS.thinking);
    case "starting":
      // The server the chat started: Unsloth Studio (unsloth_studio.rs) or Mantissa (mantissa.rs).
      return t(State.settings.chatProvider === "mantissa" ? ACTIVITY_STRINGS.startingMantissa : ACTIVITY_STRINGS.starting);
    case "reloading":
      return t(ACTIVITY_STRINGS.reloadingMantissa);
    case "loading":
      return /^\d{1,3}$/.test(detail) ? t(ACTIVITY_STRINGS.loadingAt, { percent: detail }) : t(ACTIVITY_STRINGS.loading);
    case "prompt":
      return t(ACTIVITY_STRINGS.prompt);
    case "calling":
      return detail ? t(ACTIVITY_STRINGS.tool, { tool: detail }) : t(ACTIVITY_STRINGS.thinking);
    case "retry": {
      const [attempt, of] = detail.split("/");
      const name = t(providerDef(State.settings.chatProvider).name);
      return attempt && of ? t(ACTIVITY_STRINGS.retry, { name, attempt, of }) : t(ACTIVITY_STRINGS.thinking);
    }
    case "whole":
      return t(ACTIVITY_STRINGS.whole);
    case "correcting":
      return t(detail === "written" ? ACTIVITY_STRINGS.correctWritten : detail === "done" ? ACTIVITY_STRINGS.correctDone : ACTIVITY_STRINGS.correctStopped);
    default:
      return t(ACTIVITY_STRINGS.thinking);
  }
}

/**
 * The label with the time it has lasted ("14 s", "4 min 34 s"), for what is timed (thinking,
 * reading the prompt, trying again), from 2 s on, the same for every provider.
 * A prompt whose server says how far it has read it: its percentage, and
 * unless `brief` (the closed island) its tokens and how fast.
 */
export function timedLabel(label: string, _provider: string, activity: ChatActivity | null, since: number, now = Date.now(), brief = false): string {
  const seconds = Math.floor((now - since) / 1000);
  if (!activity || !TIMED.has(activity.kind)) return label;
  const time = seconds >= 2 ? durationText(now - since) : null;
  const read = activity.kind === "prompt" ? promptRead(activity.detail) : null;
  if (!read) return time ? `${label} ${time}` : label;
  // How far the server has read it: "Processing the prompt… 41% · 15 s · 3,618 of 8,772 tokens · 241 tok/sec".
  const fresh = read.read - read.cache;
  const perSec = read.ms >= 500 && fresh > 1 ? (fresh * 1000) / read.ms : null;
  return [
    `${label} ${Math.min(100, Math.floor((read.read * 100) / read.total))}%`,
    time,
    brief ? null : t(PROMPT_READ, { read: localNumber(read.read), total: localNumber(read.total) }),
    perSec != null && !brief ? t(SPEED_TEXT.rate, { rate: localNumber(perSec, perSec < 10 ? 1 : 0) }) : null,
  ]
    .filter((x) => x != null)
    .join(" · ");
}

const PROMPT_READ = N_("{read} of {total} tokens");

/**
 * How far a local model's server has read the prompt, from a "prompt"
 * activity's detail ("read/total/cache/ms", local_chat.rs, when the server
 * says it: Mantissa, llama.cpp): null when it didn't.
 */
export function promptRead(detail: string): { read: number; total: number; cache: number; ms: number } | null {
  const m = /^(\d+)\/(\d+)\/(\d+)\/(\d+)$/.exec(detail);
  if (!m) return null;
  const [read, total, cache, ms] = m.slice(1).map(Number);
  return total > 0 ? { read: Math.min(read, total), total, cache: Math.min(cache, read), ms } : null;
}

/**
 * When `activity` began. Unsloth Studio starting says the seconds its start has
 * taken (unsloth_studio.rs): a start the model picker began earlier goes on from
 * its seconds, as the picker shows them, not from 0.
 */
export function activitySince(activity: ChatActivity, now = Date.now()): number {
  const seconds = (activity.kind === "starting" || activity.kind === "reloading") && /^\d{1,4}$/.test(activity.detail) ? Number(activity.detail) : 0;
  return now - seconds * 1000;
}

/**
 * The same, in the closed island's fewer words (core/compact.ts): what it
 * looks for, runs or uses is left to the chat.
 */
export function islandActivityLabel(activity: ChatActivity | null): string {
  switch (activity?.kind) {
    case "search":
      return t(COMPACT_TEXT.searching);
    case "command":
      return t(COMPACT_TEXT.command);
    case "subtask":
    case "agents":
      return t(ISLAND_ACTIVITY_STRINGS.subtask);
    case "tool":
    case "calling":
      return activity.detail.trim() ? t(ISLAND_ACTIVITY_STRINGS.tool) : t(COMPACT_TEXT.thinking);
    case "retry":
    case "whole":
      return t(ISLAND_ACTIVITY_STRINGS.retry);
    case "correcting":
      return t(ISLAND_ACTIVITY_STRINGS.correcting);
    case "read":
    case "edit":
    case "web":
    case "talk":
    case "report":
    case "plan":
    case "screen":
    case "computer":
    case "starting":
    case "reloading":
    case "loading":
    case "prompt":
      return activityLabel(activity);
    default:
      return t(COMPACT_TEXT.thinking);
  }
}

/**
 * What the answer is shown doing first. The CLIs (Claude Code, Antigravity
 * CLI) say for themselves as they go (`chat-activity`); the other providers stream no tools, so the
 * screenshots or the file that ride along show first, then Thinking….
 */
export function firstActivity(provider: string, context: ChatContext | null, screen: ScreenContext | null): ChatActivity {
  if (!isCliProvider(provider)) {
    if (screen?.shots.length) return { kind: "screen", detail: "" };
    if (context?.kind === "file") return { kind: "read", detail: context.name };
  }
  return THINKING;
}

/** The dots while an answer is written, and what it is doing next to them. */
export function typingDots(label: string): HTMLElement {
  return h(
    "div",
    { class: "chat-row" },
    h("div", { class: "typing" }, h("i"), h("i"), h("i")),
    h("span", { class: "typing-label", text: label }),
  );
}

/**
 * A finished answer's text, in its bubble. `scope`: the message it is, so its
 * cards keep their state. `streaming`: the ink is still uncovering it (the
 * text is cut short), so a card not closed yet waits and none can send.
 */
export function drawReply(reply: HTMLElement, content: string, workshop: boolean, scope?: string, streaming = false) {
  if (workshop) {
    const shown = stripDraft(content);
    renderMarkdown(reply, shown.text, { scope, streaming });
    const draft = shown.draft ? draftIn(content) : null;
    if (draft) reply.append(draftChip(draft.name));
  } else {
    renderAnswer(reply, content, { scope, streaming, send: streaming ? undefined : sendFromCard });
  }
  // Written out: the files it names become buttons (views/file-links.ts).
  if (!streaming) void linkFiles(reply);
}

/** An answer's text so far without the lines it writes for Lumo (a timer, something to listen for). */
export function shownSoFar(text: string): string {
  return takeListens(takeTimers(text).text).text;
}

/**
 * An answer as far as it is written, without Lumo's lines; in the tool
 * workshop, the tool's blocks give way to a line saying it is being written.
 * `scope`: the message it will be, so its cards keep their state when the
 * finished answer replaces it.
 */
export function drawAnswer(into: HTMLElement, text: string, workshop: boolean, scope: string) {
  const shown = shownSoFar(text);
  if (!workshop) {
    renderAnswer(into, shown, { streaming: true, scope });
    return;
  }
  const words = stripDraft(shown);
  let line: HTMLElement | null = null;
  if (words.writing || words.draft) {
    // The same line from one draw to the next, so its dot pulses on.
    line = forgeLines.get(into) ?? h("div", { class: "forge-writing" }, h("i"), h("span", { text: t(FORGE_STRINGS.writing) }));
    forgeLines.set(into, line);
  }
  renderMarkdown(into, words.text, { streaming: true, scope, after: line });
}

/** The workshop's "Writing the tool…" line of each answer being written. */
const forgeLines = new WeakMap<HTMLElement, HTMLElement>();

/** The checklists read from each answer's text, so a redraw doesn't read them again. */
const answerLists = new Map<string, Checklist[]>();
/** More than the answers of a long chat: with fewer, each word written would read them all again. */
const ANSWER_LISTS_LIMIT = 2000;

function listsOfAnswer(text: string): Checklist[] {
  let lists = answerLists.get(text);
  if (!lists) {
    lists = checklistsIn(text);
    if (answerLists.size >= ANSWER_LISTS_LIMIT) answerLists.clear();
    answerLists.set(text, lists);
  }
  return lists;
}

/**
 * Tells core/checklists.ts which checklists `chatId`'s answers hold, the one
 * being written included, before they are drawn: a list written again
 * further down shows as updated there. In the tool workshop, only from what
 * its answers show: the tool's blocks are not drawn.
 */
export function noteChecklists(chatId: string, history: ChatMessage[], writing?: string) {
  const workshop = isWorkshopChat(chatId);
  const shown = (text: string) => (workshop ? stripDraft(text).text : text);
  const writ = writing ? checklistsIn(shown(writing), true) : undefined;
  noteChatChecklists(chatId, listsInChat(history, (text) => listsOfAnswer(shown(text)), writ));
}

/**
 * What the user ticked in `chatId`'s checklists, when it differs from what
 * the AI last wrote and it was not told yet: lines to send with the question
 * (never shown in its bubble, nor in Copy or Edit), and what to remember as
 * told once the question went (checklistsTold).
 */
export function checklistsToTell(chatId: string, history: ChatMessage[]): { text: string; told: Record<string, string> } {
  noteChecklists(chatId, history);
  return checklistNote(lineagesOf(chatId), chatChecklists(chatId));
}

/** The AI got the question and its checklist lines: they are not sent again. */
export function checklistsTold(chatId: string, told: Record<string, string>) {
  if (Object.keys(told).length) setChatChecklists(chatId, withTold(chatChecklists(chatId), told));
}

/** A chip above the chat (the message being edited), with a way to leave it. */
export function noteChip(label: string, title: string, onRemove: () => void): HTMLElement {
  const remove = h("button", { class: "chip-remove", title: tl(SCREEN_STRINGS.remove) }, svg(ICONS.xmark, 8));
  remove.addEventListener("click", (e) => {
    e.stopPropagation();
    onRemove();
  });
  const chip = h("div", { class: "chip", title }, h("i", { class: "chip-dot" }), h("span", { text: label }), remove);
  requestAnimationFrame(() => chip.classList.add("settled"));
  return chip;
}

/** "✓ File uploaded · name", a moment after a drop: no ×, it goes on its own. */
export function uploadedChip(name: string): HTMLElement {
  const label = `${t(UPLOADED_TEXT)} · ${name}`;
  const chip = h("div", { class: "chip uploaded", title: label },
    h("span", { class: "chip-check" }, svg(ICONS.check, 9, { stroke: 2.2 })), h("span", { text: label }));
  requestAnimationFrame(() => chip.classList.add("settled"));
  return chip;
}
