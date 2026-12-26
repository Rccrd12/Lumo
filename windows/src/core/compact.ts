// What the closed island says next to Lumo, like Apple's Dynamic Island: what
// the AI is doing right now, a note when something happened ("Haiku
// answered"), an email that just came in, and the everyday live activities (a
// timer, the music playing). Nothing at all while nothing is going on.
//
// Pure: the inputs come from the chat, the Gemini Live call, the agents and the
// pollers; island/compact.ts draws what `shown` picks.

import { N_, t } from "../i18n/i18n";
import { eventSoon, type CalEvent } from "./calendar";
import { planFinished, planProgress, type PlanStep } from "./agent-plan";
import { splitEffort } from "./effort-groups";
import { prettyModel } from "./model-names";
import { parseOrchestrator } from "./orchestrator";

/** One line of text, in a colour. */
export interface CompactLine {
  text: string;
  color: string;
  /**
   * Who it is about, when `text` starts with it and " · ": the closed island
   * shortens it first, so what is going on stays readable (island/compact.ts).
   */
  lead?: string;
  /**
   * A chat whose agents work after its answer: a segment each after the words
   * (concept: sotto-agenti). Or the plan its agent follows: a segment a step
   * (planPeek, concepts/piano-isola-chiusa).
   */
  agents?: AgentsPeek;
}

/** A chat's agents at a glance on the closed island (core/chat-agents.ts looksOf). */
export interface AgentsPeek {
  /** Each agent's look, in their order: done, working, stalled, waiting, failed. */
  looks: string[];
  done: number;
  total: number;
  /** One gives no sign of life: the words are amber. */
  stalled: boolean;
}

/** An email that came in (mail.rs). */
export interface MailPeek {
  /** Stable for the message (the server's UID and folder), to show it once. */
  id: string;
  from: string;
  address: string;
  subject: string;
  preview: string;
  /** Where to read it in the browser, when the server is a known webmail. */
  link?: string;
  /** Its text, as much as the poller keeps (mail.rs BODY_CHARS). */
  body?: string;
  /** Its Date header, as the server wrote it. */
  date?: string;
}

/**
 * An email on the closed island, open under the mouse: wider, as tall as its
 * text up to this, which then scrolls (island/compact.ts mailCard).
 */
export const MAIL_OPEN_W = 600;
export const MAIL_OPEN_MAX_H = 380;
/** How long the mouse rests on an email before it opens. */
export const MAIL_OPEN_DELAY_MS = 450;

/** A piece of an email's text: words, or an address on the web shown as a small link. */
export type MailPiece = { kind: "text"; text: string } | { kind: "link"; url: string; label: string };

/** An email's text to read on the closed island: its lines kept, no run of blank ones. */
export function mailReadable(m: Pick<MailPeek, "body" | "preview">): string {
  const text = (m.body?.trim() ? m.body : m.preview).replace(/\r\n?/g, "\n").replace(/[ \t]+\n/g, "\n");
  return text.replace(/\n{3,}/g, "\n\n").trim();
}

/**
 * An address as written in a sentence, without the punctuation that closes
 * the sentence. A ")" is the address's own when the address opened it (a
 * Wikipedia page, "…/Roma_(città)"), the sentence's otherwise ("(see https://…)").
 */
function addressEnd(found: string): string {
  let url = found;
  for (;;) {
    const last = url.at(-1) ?? "";
    const unopened = last === ")" && url.split(")").length > url.split("(").length;
    if (!".,;:!?']".includes(last) && !unopened) return url;
    url = url.slice(0, -1);
  }
}

/**
 * The text cut where it names a web address: each one becomes a link
 * labelled with its site, so a long tracking URL never fills the card.
 */
export function mailPieces(text: string): MailPiece[] {
  const out: MailPiece[] = [];
  const re = /<?(https?:\/\/[^\s<>"]+)>?/g;
  let at = 0;
  let m: RegExpExecArray | null;
  while ((m = re.exec(text))) {
    // Between < and >, the address is all of it: they say where it ends.
    const raw = m[0].startsWith("<") && m[0].endsWith(">") ? m[1] : addressEnd(m[1]);
    let label: string;
    try {
      label = new URL(raw).hostname.replace(/^www\./, "");
    } catch {
      continue;
    }
    if (!label) continue;
    if (m.index > at) out.push({ kind: "text", text: text.slice(at, m.index) });
    out.push({ kind: "link", url: raw, label });
    const end = m[0].startsWith("<") || m[0].endsWith(">") ? m.index + m[0].length : m.index + raw.length;
    at = end;
    re.lastIndex = end;
  }
  if (at < text.length) out.push({ kind: "text", text: text.slice(at) });
  return out;
}

/** When the email was sent: its time today, its day otherwise; nothing when the date can't be read. */
export function mailTime(date: string | undefined, now: Date, lang: string): string {
  const d = date ? new Date(date) : null;
  if (!d || Number.isNaN(d.getTime())) return "";
  const today = d.getFullYear() === now.getFullYear() && d.getMonth() === now.getMonth() && d.getDate() === now.getDate();
  try {
    return today
      ? d.toLocaleTimeString(lang, { hour: "2-digit", minute: "2-digit" })
      : d.toLocaleDateString(lang, { day: "numeric", month: "short" });
  } catch {
    return "";
  }
}

/** The open email's height: what it needs, never less than at rest nor more than MAIL_OPEN_MAX_H. */
export function mailOpenHeight(natural: number, rest: number): number {
  return Math.round(Math.min(MAIL_OPEN_MAX_H, Math.max(rest, natural)));
}

export interface TimerActivity {
  id: number;
  label: string;
  /** Date.now() at which it rings. */
  endsAt: number;
  /** Its length, ms: the ring round Lumo fills with it. */
  total: number;
  /** Paused (the new look's home), with this much left: `endsAt` then stays that far ahead. */
  pausedLeft?: number;
}

/** What a media player says it plays (media.rs). */
export interface MediaActivity {
  title: string;
  artist: string;
  app: string;
  playing: boolean;
  /** The player's own icon, as Windows draws it (a PNG data: URL); "" when none was found. */
  icon?: string;
}

/** A music app installed on the computer (media.rs music_apps): the home's Music tile opens it. */
export interface MusicApp {
  /** Its id in the Start menu's app list (an AppUserModelID or a path). */
  id: string;
  name: string;
  /** Its icon, a PNG data: URL, or "". */
  icon: string;
}

/** A dropped file on its way into the chat (island/island.ts swallow). */
export interface UploadActivity {
  name: string;
}

/** One live activity on the closed island. */
export type CompactItem =
  | { kind: "upload"; upload: UploadActivity }
  | { kind: "line"; line: CompactLine; notice: boolean }
  | { kind: "timer"; timer: TimerActivity }
  | { kind: "media"; media: MediaActivity };

/** A simple request waiting for Deny or Allow (core/approvals.ts). */
export interface ApprovalPeek {
  requestId: string;
  /** Who asks, in its colour. */
  who: string;
  color: string;
  /** What it wants to run or read. */
  command: string;
}

/**
 * A simple request takes the closed island, then a new email; otherwise the
 * live activities share it.
 */
export type CompactShown =
  | { kind: "approval"; approval: ApprovalPeek }
  | { kind: "mail"; mail: MailPeek }
  | { kind: "items"; items: CompactItem[] }
  | null;

/** At most this many live activities at once on the closed island. */
export const MAX_COMPACT_ITEMS = 4;
/** Of them, at most this many say what is going on (the chat, the call, each agent at work). */
export const MAX_ACTIVITY_LINES = 2;

/** Gemini Live's colour on the closed island. */
export const LIVE_COLOR = "#4285F4";

/** How long a note stays. */
export const NOTICE_MS = 4500;
/** How long a new email shows unless the mouse rests on it. */
export const MAIL_PEEK_MS = 14_000;
/** At most this many notes wait their turn: a burst keeps the newest. */
const MAX_NOTICES = 4;
/** A timer between a few seconds and a day. */
export const MIN_TIMER_MS = 5_000;
export const MAX_TIMER_MS = 24 * 3_600_000;

// Short on purpose: the closed island has room for a few words, so what the
// AI is doing is said in a verb and, at most, a file's name or a PR's number.
export const COMPACT_TEXT = {
  thinking: N_("Thinks…"),
  writing: N_("Writes…"),
  speaking: N_("Speaking"),
  listening: N_("Listening"),
  connecting: N_("Connecting…"),
  // The same words as the call view's (live/strings.ts).
  muted: N_("Microphone off"),
  working: N_("Working…"),
  command: N_("Runs a command"),
  searching: N_("Searches the files"),
  waiting: N_("Waits for your OK"),
  question: N_("Has a question"),
  // The same words as under a Gemini Live call (live/strings.ts).
  answered: N_("{helper} answered"),
  // The answer came, but its CLI ended the turn with an error (ChatReply.warning).
  answeredWithProblem: N_("{helper} answered, with a problem"),
  failed: N_("{helper} · Error"),
  finished: N_("{helper} finished"),
  timerDone: N_("Time's up"),
  inMinutes: N_("in {n} min"),
  now: N_("now"),
  timer: N_("Timer"),
};

/** Said once a dropped file is in the chat: on the closed island, and in the chat. */
export const UPLOADED_TEXT = N_("File uploaded");

// ── What the AI is doing ──────────────────────────────────────────────────────

export interface ChatActivityInput {
  /** Who answers: "Haiku", "Claude Code"… */
  who: string;
  /** What it is doing, already in words ("Reading main.ts"); null once text streams. */
  label: string | null;
  color: string;
  /** Its answer is done while its agents still work: their segments. */
  agents?: AgentsPeek | null;
  /** The plan its agent follows, a segment a step (planPeek): its agents' segments come first. */
  plan?: AgentsPeek | null;
}

export interface LiveActivityInput {
  phase: "off" | "connecting" | "listening" | "thinking" | "speaking" | "reconnecting";
  /** What a tool or the helper is doing, if anything; done lines are notes, not activity. */
  doing: string | null;
  /** The call is paused: the microphone is off. */
  muted?: boolean;
  color: string;
}

export interface AgentActivityInput {
  name: string;
  state: string;
  /** Its newest step, if it said one. */
  step: string | null;
  color: string;
  /** The plan it follows, a segment a step (planPeek). */
  plan?: AgentsPeek | null;
}

/**
 * A plan on the closed island as its agents are (views/agent-segments.ts): a
 * segment a step, green done, blue the one under way, grey those to come, and
 * how many are done. Past eight, only the steps left have one; past eight
 * left, how many. Nothing for a plan done: it is about to fold.
 */
export function planPeek(steps: readonly PlanStep[] | null | undefined): AgentsPeek | null {
  if (!steps?.length || planFinished(steps)) return null;
  const looks = steps.map((s) => (s.status === "done" || s.status === "skipped" ? "done" : s.status === "active" ? "working" : "queued"));
  return { looks, ...planProgress(steps), stalled: false };
}

/** The line for what is going on, the chat first, then the call, then the agents. */
export function activityLine(
  chat: ChatActivityInput | null,
  live: LiveActivityInput | null,
  agent: AgentActivityInput | null,
): CompactLine | null {
  if (chat) {
    const line: CompactLine = { text: `${chat.who} · ${chat.label ?? t(COMPACT_TEXT.writing)}`, color: chat.color, lead: chat.who };
    const peek = chat.agents ?? chat.plan;
    if (peek) line.agents = peek;
    return line;
  }
  if (live && live.phase !== "off") {
    const what = live.doing ?? (live.muted && live.phase === "listening" ? t(COMPACT_TEXT.muted) : liveWords(live.phase));
    return { text: `Gemini Live · ${what}`, color: live.color };
  }
  if (agent) {
    const what = agentWords(agent);
    if (what) return { text: `${agent.name} · ${what}`, color: agent.color, lead: agent.name, ...(agent.plan ? { agents: agent.plan } : {}) };
  }
  return null;
}

/**
 * Every line for what is going on: the chat or the call first, then each
 * agent at work (the ones waiting on the user first), then what the services
 * are doing (`others`: GitHub's CI running…), at most MAX_ACTIVITY_LINES.
 */
export function activityLines(
  chat: ChatActivityInput | null,
  live: LiveActivityInput | null,
  agents: AgentActivityInput[],
  others: CompactLine[] = [],
): CompactLine[] {
  const out: CompactLine[] = [];
  const first = activityLine(chat, live, null);
  if (first) out.push(first);
  for (const agent of agents) {
    const line = activityLine(null, null, agent);
    if (line) out.push(line);
  }
  out.push(...others);
  return out.slice(0, MAX_ACTIVITY_LINES);
}

function liveWords(phase: LiveActivityInput["phase"]): string {
  switch (phase) {
    case "connecting":
    case "reconnecting":
      return t(COMPACT_TEXT.connecting);
    case "thinking":
      return t(COMPACT_TEXT.thinking);
    case "speaking":
      return t(COMPACT_TEXT.speaking);
    default:
      return t(COMPACT_TEXT.listening);
  }
}

/**
 * An agent's step (island/hooks.ts stepLabel, "Runs · npm test") in fewer
 * words: the name of a file it reads or edits stays, a command or what it
 * looks for is left to the open island.
 */
export function shortStep(step: string): string {
  const at = step.indexOf(" · ");
  if (at < 0) return step;
  const label = step.slice(0, at);
  if (label === t("Runs")) return t(COMPACT_TEXT.command);
  if (label === t("Searches")) return t(COMPACT_TEXT.searching);
  const name = step.slice(at + 3);
  for (const [tool, words] of FILE_STEPS) if (label === t(tool)) return t(words, { name });
  return label;
}

/** The steps whose file's name stays, with their words: "Edits · app.ts" is "Edits app.ts". */
const FILE_STEPS: [string, string][] = [
  ["Reads", N_("Reads {name}")],
  ["Writes", N_("Writes {name}")],
  ["Edits", N_("Edits {name}")],
  ["Lists", N_("Lists {name}")],
];

function agentWords(a: AgentActivityInput): string | null {
  // One line: the closed island draws its text as it is (white-space: pre).
  const one = a.step?.replace(/\s+/g, " ").trim();
  const step = one ? shortStep(one) : null;
  switch (a.state) {
    case "working":
    case "searching":
      return step || t(COMPACT_TEXT.working);
    case "thinking":
      return step || t(COMPACT_TEXT.thinking);
    case "approval":
      return t(COMPACT_TEXT.waiting);
    case "question":
      return t(COMPACT_TEXT.question);
    default:
      return null;
  }
}

/**
 * A short name for who answers: the model's family ("Haiku"), else the
 * provider. Antigravity CLI's models by their whole name without their
 * effort ("Gemini 3.8 Flash"), its Orchestrator by the planner's until the
 * executor's is known (concept: nome-modello-isola).
 */
export function speakerName(provider: string, providerName: string, model: string): string {
  let m = model.trim();
  if (!m || m === "default") return providerName;
  if (provider === "antigravity-cli") {
    m = parseOrchestrator(m)?.planner ?? m;
    if (!/claude/i.test(m)) {
      // A name agy gives with its effort ("Gemini 3.8 Flash (Low)") without it.
      const name = prettyModel(splitEffort(m)?.base ?? m).replace(/\s*\([^)]*\)$/, "");
      return name && name.length <= 28 ? name : providerName;
    }
  }
  const family = /\b(opus|sonnet|haiku|fable)\b/i.exec(m.replace(/[-_.]/g, " "));
  if (family && (provider === "anthropic" || provider === "claude-code" || /claude/i.test(m))) {
    return family[1][0].toUpperCase() + family[1].slice(1).toLowerCase();
  }
  // "openai/gpt-4o" → "gpt-4o", "qwen2.5:7b" stays.
  const last = m.split("/").pop() || m;
  return last.length > 28 ? providerName : last;
}

// ── Notes, the email, the live activities ─────────────────────────────────────

interface Notice extends CompactLine {
  until: number;
}

export class CompactFeed {
  private notices: Notice[] = [];
  private mail: { mail: MailPeek; until: number } | null = null;
  private seenMail = new Set<string>();
  timers: TimerActivity[] = [];
  media: MediaActivity | null = null;
  /** The file being uploaded: its bar carries on on the closed island. */
  upload: UploadActivity | null = null;
  /** The calendar's coming events (island/activities.ts), for "in 5 min". */
  events: CalEvent[] = [];
  private nextTimer = 1;

  /** A note for a few seconds, after the ones already waiting. */
  notice(text: string, color: string, now: number, ms = NOTICE_MS) {
    const clean = text.replace(/\s+/g, " ").trim();
    if (!clean) return;
    this.drop(now);
    // The same note twice in a row is once.
    const last = this.notices[this.notices.length - 1];
    if (last && last.text === clean) {
      last.until = Math.max(last.until, now + ms);
      return;
    }
    const start = this.notices.length ? this.notices[this.notices.length - 1].until : now;
    this.notices.push({ text: clean, color, until: Math.max(start, now) + ms });
    while (this.notices.length > MAX_NOTICES) this.notices.shift();
  }

  /** A new email: shown once, for a while. False when it was already shown. */
  showMail(mail: MailPeek, now: number, ms = MAIL_PEEK_MS): boolean {
    if (this.seenMail.has(mail.id)) return false;
    this.seenMail.add(mail.id);
    if (this.seenMail.size > 500) this.seenMail = new Set([...this.seenMail].slice(-250));
    this.mail = { mail, until: now + ms };
    return true;
  }

  /** The email stays until `until` (Infinity while the mouse rests on it). */
  holdMail(until: number) {
    if (this.mail) this.mail.until = until;
  }

  dismissMail() {
    this.mail = null;
  }

  get currentMail(): MailPeek | null {
    return this.mail?.mail ?? null;
  }

  /** A timer of `ms`, clamped to a sensible length; returns it. */
  startTimer(ms: number, label: string, now: number): TimerActivity {
    const total = Math.min(MAX_TIMER_MS, Math.max(MIN_TIMER_MS, Math.round(ms)));
    const timer = { id: this.nextTimer++, label: label.trim(), endsAt: now + total, total };
    this.timers.push(timer);
    this.timers.sort((a, b) => a.endsAt - b.endsAt);
    return timer;
  }

  cancelTimer(id: number): boolean {
    const before = this.timers.length;
    this.timers = this.timers.filter((x) => x.id !== id);
    return this.timers.length !== before;
  }

  /**
   * Pauses a timer, or starts it again. Paused, its `endsAt` keeps moving
   * with the clock, always `pausedLeft` ahead: it never rings, and whatever
   * shows what is left (the closed island, the panel, Gemini) shows it still.
   */
  toggleTimerPause(id: number, now: number): boolean {
    const timer = this.timers.find((x) => x.id === id);
    if (!timer) return false;
    if (timer.pausedLeft != null) {
      const left = timer.pausedLeft;
      Object.defineProperty(timer, "endsAt", { value: now + left, writable: true, configurable: true, enumerable: true });
      delete timer.pausedLeft;
      // Soonest first again: the one that waited may now ring before others.
      this.timers.sort((a, b) => a.endsAt - b.endsAt);
    } else {
      const left = Math.max(0, timer.endsAt - now);
      timer.pausedLeft = left;
      Object.defineProperty(timer, "endsAt", { get: () => Date.now() + left, configurable: true, enumerable: true });
    }
    return true;
  }

  /** The timers that rang by `now`, taken off the list. */
  takeRung(now: number): TimerActivity[] {
    const rung = this.timers.filter((x) => x.endsAt <= now);
    if (rung.length) this.timers = this.timers.filter((x) => x.endsAt > now);
    return rung;
  }

  /** Forgets what is over. */
  private drop(now: number) {
    this.notices = this.notices.filter((n) => n.until > now);
    if (this.mail && this.mail.until <= now) this.mail = null;
  }

  /**
   * What the closed island shows now: the email, else the live activities
   * side by side — the file being uploaded, a note (each in its turn) or what the AI is doing, the
   * event about to start, the two soonest timers, the music.
   * `show` leaves out the notes and the activity, or the music (Settings → Island).
   */
  shown(activity: CompactLine | CompactLine[] | null, now: number, show = { notes: true, media: true }): CompactShown {
    this.drop(now);
    if (this.mail) return { kind: "mail", mail: this.mail.mail };
    const items: CompactItem[] = [];
    if (this.upload) items.push({ kind: "upload", upload: this.upload });
    const doing = show.notes ? (Array.isArray(activity) ? activity : activity ? [activity] : []) : [];
    // A note stands in for the first line of what is going on while it shows.
    const notice = show.notes ? this.currentNotice(now) : null;
    if (notice) items.push({ kind: "line", line: { text: notice.text, color: notice.color }, notice: true });
    for (const line of doing.slice(notice ? 1 : 0)) items.push({ kind: "line", line, notice: false });
    const soon = show.notes ? eventSoon(this.events, now) : null;
    if (soon) items.push({ kind: "line", line: { text: `${soon.title} · ${soonWords(soon.start, now)}`, color: CALENDAR_COLOR }, notice: false });
    for (const timer of this.timers.filter((x) => x.endsAt > now).slice(0, 2)) items.push({ kind: "timer", timer });
    if (show.media && this.media && (this.media.title || this.media.artist)) items.push({ kind: "media", media: this.media });
    return items.length ? { kind: "items", items: items.slice(0, MAX_COMPACT_ITEMS) } : null;
  }

  /** Notes take turns: each one's window ends at its `until`. */
  private currentNotice(now: number): Notice | null {
    return this.notices.find((n) => n.until > now) ?? null;
  }

  /** When what is shown changes on its own (a note or the email going), if ever. */
  nextChange(now: number): number | null {
    const times: number[] = [];
    if (this.mail) times.push(this.mail.until);
    const notice = this.currentNotice(now);
    if (notice) times.push(notice.until);
    // The soonest one running: a paused one never rings, and the list may be
    // out of order since one was paused.
    const running = this.timers.filter((x) => x.pausedLeft == null);
    if (running.length) times.push(Math.min(...running.map((x) => x.endsAt)));
    // An event about to start: its minutes count down; a later one comes in 15 minutes before.
    if (eventSoon(this.events, now)) times.push(now + 60_000 - (now % 60_000));
    const upcoming = this.events.find((e) => !e.allDay && e.start - 15 * 60_000 > now);
    if (upcoming) times.push(upcoming.start - 15 * 60_000);
    const next = times.filter((x) => x > now);
    return next.length ? Math.min(...next) : null;
  }
}

const CALENDAR_COLOR = "#4285F4";

/** "in 5 min", or "now" once it has started. */
function soonWords(start: number, now: number): string {
  const min = Math.ceil((start - now) / 60_000);
  return min <= 0 ? t(COMPACT_TEXT.now) : t(COMPACT_TEXT.inMinutes, { n: min });
}

/** "4:05" or "1:02:05" for what is left of a timer. */
export function timerLeft(ms: number): string {
  const s = Math.max(0, Math.ceil(ms / 1000));
  const hh = Math.floor(s / 3600);
  const mm = Math.floor((s % 3600) / 60);
  const ss = s % 60;
  const pad = (n: number) => String(n).padStart(2, "0");
  return hh > 0 ? `${hh}:${pad(mm)}:${pad(ss)}` : `${mm}:${pad(ss)}`;
}

/** Reads what a person (or Gemini) typed for a timer: "5m", "1h30", "90s", "10". null for no time at all ("0"). */
export function parseDuration(raw: string): number | null {
  const s = raw.trim().toLowerCase().replace(/\s+/g, "");
  if (!s) return null;
  if (/^\d+(\.\d+)?$/.test(s)) return Math.round(parseFloat(s) * 60_000) || null;
  const clock = /^(\d+):(\d{1,2})(?::(\d{1,2}))?$/.exec(s);
  if (clock) {
    const [a, b, c] = [clock[1], clock[2], clock[3]].map((x) => (x == null ? null : parseInt(x, 10)));
    return (c == null ? ((a ?? 0) * 60 + (b ?? 0)) * 1000 : ((a ?? 0) * 3600 + (b ?? 0) * 60 + c) * 1000) || null;
  }
  const re = /(\d+(?:\.\d+)?)(hours?|hrs|hr|h|ore|ora|minutes?|minuti|mins|min|m|secondi|seconds?|secs|sec|s)?/g;
  let total = 0;
  let matched = "";
  // What a number with no unit is: minutes, then one step under the last unit said.
  let next = 60_000;
  let m: RegExpExecArray | null;
  while ((m = re.exec(s))) {
    if (!m[0]) break;
    matched += m[0];
    const n = parseFloat(m[1]);
    const unit = m[2] ?? "";
    if (unit.startsWith("h") || unit.startsWith("or")) {
      total += n * 3_600_000;
      next = 60_000;
    } else if (unit.startsWith("s")) {
      total += n * 1000;
      next = 0;
    } else if (unit) {
      total += n * 60_000;
      next = 1000;
    } else {
      // "1h30": what follows the hours is minutes; "20m30", the minutes, seconds; the seconds, nothing.
      if (!next) return null;
      total += n * next;
    }
  }
  if (matched !== s) return null;
  return total > 0 ? Math.round(total) : null;
}

// ── The island's feed ─────────────────────────────────────────────────────────

/** What the closed island draws from (island/compact.ts). */
export const Feed = new CompactFeed();

let onNews: (() => void) | null = null;

/** The island: something new to show, so the closed island comes out for it. */
export function setCompactNewsHandler(fn: (() => void) | null) {
  onNews = fn;
}

/**
 * Something new the closed island draws by itself, with no note of its own
 * (what a watch heard for a chat, island/compact.ts serviceLines): it comes
 * out for it, as for a note.
 */
export function compactNews() {
  onNews?.();
}

/** A note on the closed island ("Haiku answered"). */
export function compactNotice(text: string, color: string, ms = NOTICE_MS) {
  Feed.notice(text, color, Date.now(), ms);
  onNews?.();
}

/** A timer on the closed island (Gemini Live, the chat's /timer). */
export function compactTimer(ms: number, label: string): TimerActivity {
  const timer = Feed.startTimer(ms, label, Date.now());
  onNews?.();
  return timer;
}

/**
 * The timers a chat answer asked for (`[[timer 10m: pasta]]`, chat.rs
 * timer_note), and the answer without those lines. A marker still being
 * written (`[[tim…`) is hidden too, so it never flashes up while streaming.
 */
export function takeTimers(text: string): { text: string; timers: { ms: number; label: string }[] } {
  const timers: { ms: number; label: string }[] = [];
  let out = text.replace(/[ \t]*\[\[\s*timer\s+([^\]:]+?)\s*(?::\s*([^\]]*?))?\s*\]\][ \t]*\n?/gi, (_all, length: string, label?: string) => {
    const ms = parseDuration(length);
    if (ms != null) timers.push({ ms, label: (label ?? "").trim() });
    return "";
  });
  out = out.replace(/\[\[[^\]]*$/, "");
  return { text: out.replace(/\n{3,}/g, "\n\n").trim(), timers };
}
