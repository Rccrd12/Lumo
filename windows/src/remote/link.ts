// The page's link with Lumo on the PC: what the PC said last, the stream it
// says it over (remote/src/server.rs), and what is asked of it.
//
// The stream is open only while the page is on screen: it goes with it, and
// the PC then sends notifications instead. Lost, it is opened again by itself.

import { resolveLanguage, setLanguage, systemLanguages, t, N_ } from "../i18n/i18n";
import { afterStep, agentPlace, type RemoteAgent, type RemoteChat, type RemoteHome, type RemoteStep, type RemoteWhole } from "../core/remote";
import { State } from "../core/state";
import { Keep, type Outgoing, type SentFile } from "./keep";

export interface Hello {
  paired: boolean;
  /** Reached over HTTPS, through Tailscale. */
  secure: boolean;
  lang?: string;
  device?: string;
  /** The requests can be answered from here. */
  answers?: boolean;
  /** Allow asks for Face ID first. */
  confirms?: boolean;
  /** The key to subscribe to notifications with; null where there are none. */
  push?: string | null;
  pushOn?: boolean;
  pc?: string;
  user?: string;
  version?: string;
  /** Settings → Security → Images from the web. */
  images?: boolean;
}

/** "connect": this device isn't connected yet; "away": the PC doesn't answer. */
export type Phase = "opening" | "connect" | "open" | "away";

/** The page's state: the views draw it, only this file writes it. */
export const Now = {
  phase: "opening" as Phase,
  hello: null as Hello | null,
  /** Lumo is opening on the PC. */
  starting: false,
  home: Keep.home(),
  /** The chat on screen, and what the PC said of it: null while it hasn't, or once it is deleted. */
  chatId: null as string | null,
  chat: null as RemoteChat | null,
  /** The PC says that chat isn't there. */
  gone: false,
  /** The agent on screen, with no chat; null as above. */
  agentId: null as string | null,
  agent: null as RemoteAgent | null,
  agentGone: false,
  outbox: Keep.outbox(),
  /** The new chat being written, "" until its first message (keep.ts Outgoing.draft). */
  draft: "",
};

const listeners = new Set<() => void>();
export const onNow = (fn: () => void) => void listeners.add(fn);
export function told() {
  for (const fn of listeners) fn();
}

// ── Asking ────────────────────────────────────────────────────────────────────

/** Why the PC didn't do it: `code` is the server's word, `message` is for the user. */
export class Refused extends Error {
  readonly code: string;
  readonly left: number;
  constructor(code: string, message: string, left = 0) {
    super(message);
    this.code = code;
    this.left = left;
  }
}

const REFUSED: Record<string, string> = {
  away: N_("Lumo is opening on the PC. Try again in a moment."),
  late: N_("The PC took too long. Try again."),
  answers: N_("Answer this one on the PC."),
  insecure: N_("Allowing needs Lumo's Tailscale address."),
};

/** The PC didn't answer at all: it is off, asleep or out of reach. */
export class Unreached extends Error {}

const POST = (body: unknown): RequestInit => (body === undefined ? {} : { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) });

export async function ask<T>(path: string, body?: unknown, limit = 20_000): Promise<T> {
  const over = new AbortController();
  const timer = setTimeout(() => over.abort(), limit);
  let answer: Response;
  try {
    answer = await fetch(`/api/${path}`, { signal: over.signal, cache: "no-store", ...POST(body) });
  } catch {
    throw new Unreached();
  } finally {
    clearTimeout(timer);
  }
  return answered<T>(answer.status, await answer.text().catch(() => ""));
}

/** This long without a byte, what was coming is lost. */
const STALLED_MS = 25_000;

/** The bytes of a file or a picture. `progress` hears how many came; `stop` gives up. */
export async function bytes(path: string, body?: unknown, progress?: (came: number) => void, stop?: AbortSignal): Promise<Blob> {
  const over = new AbortController();
  const end = () => over.abort();
  stop?.addEventListener("abort", end);
  let timer = setTimeout(end, STALLED_MS);
  try {
    const answer = await fetch(`/api/${path}`, { signal: over.signal, cache: "no-store", ...POST(body) });
    if (!answer.ok) answered(answer.status, await answer.text());
    const parts: Uint8Array<ArrayBuffer>[] = [];
    let came = 0;
    const from = answer.body!.getReader();
    for (;;) {
      const { done, value } = await from.read();
      if (done) break;
      parts.push(value as Uint8Array<ArrayBuffer>);
      came += value.length;
      progress?.(came);
      clearTimeout(timer);
      timer = setTimeout(end, STALLED_MS);
    }
    return new Blob(parts, { type: answer.headers.get("Content-Type") ?? "" });
  } catch (err) {
    throw err instanceof Refused ? err : new Unreached();
  } finally {
    clearTimeout(timer);
    stop?.removeEventListener("abort", end);
  }
}

/** What the PC said, or why it refused. */
export function answered<T>(status: number, body: string): T {
  // What `tailscale serve` says when Lumo is closed.
  if (status === 502) throw new Unreached();
  let said = {} as T & { error?: string; text?: string; left?: number };
  try {
    said = JSON.parse(body);
  } catch {
    // Not Lumo's words: its status says enough.
  }
  if (status >= 200 && status < 300) return said;
  const code = said.error ?? "";
  if (code === "device") disconnected();
  throw new Refused(code, said.text || t(REFUSED[code] ?? N_("The PC didn't take it.")), said.left ?? 0);
}

/** This device is no longer connected: nothing stays on it. */
export function disconnected() {
  close();
  Keep.clear();
  Now.phase = "connect";
  Now.home = null;
  Now.chat = null;
  Now.agent = null;
  Now.outbox = [];
  if (Now.hello) Now.hello = { paired: false, secure: Now.hello.secure, lang: Now.hello.lang };
  told();
}

// ── The stream ────────────────────────────────────────────────────────────────

/** The server says something at least this often; past it, the PC is gone. */
const SILENCE_MS = 45_000;
/** A short gap (the phone changes network) isn't worth a word. */
const GRACE_MS = 2500;
const RETRY_MS = [800, 1500, 3000, 6000, 10_000];

let source: EventSource | null = null;
let silence: ReturnType<typeof setTimeout> | undefined;
let retry: ReturnType<typeof setTimeout> | undefined;
let grace: ReturnType<typeof setTimeout> | undefined;
let tries = 0;

function close() {
  source?.close();
  source = null;
  clearTimeout(silence);
  clearTimeout(retry);
}

/** The PC is there: whatever it said, it answers. */
function heard() {
  clearTimeout(grace);
  grace = undefined;
  clearTimeout(silence);
  silence = setTimeout(lost, SILENCE_MS);
}

function lost() {
  close();
  if (document.hidden) return;
  grace ??= setTimeout(() => {
    Now.phase = "away";
    Now.starting = false;
    told();
  }, GRACE_MS);
  retry = setTimeout(() => void start(), RETRY_MS[Math.min(tries++, RETRY_MS.length - 1)]);
}

function read<T>(e: Event): T {
  return JSON.parse((e as MessageEvent<string>).data) as T;
}

function open() {
  close();
  const id = Now.chatId;
  const place = id ?? (Now.agentId && agentPlace(Now.agentId));
  const stream = new EventSource(`/api/events${place ? `?chat=${encodeURIComponent(place)}` : ""}`);
  source = stream;
  const on = <T>(name: string, fn: (said: T) => void) =>
    stream.addEventListener(name, (e) => {
      if (source !== stream) return;
      heard();
      fn(read<T>(e));
    });
  on<RemoteWhole>("whole", (whole) => {
    tries = 0;
    Now.phase = "open";
    Now.starting = false;
    takeHome(whole.home);
    if (id) takeChat(whole.chat);
    else if (place) takeAgent(whole.agent ?? null);
    told();
    void flush();
  });
  on("wait", () => {
    Now.starting = true;
    told();
  });
  on("still", () => Keep.setSeen(Date.now()));
  on<RemoteHome>("home", (home) => {
    takeHome(home);
    told();
  });
  on<RemoteChat | null>("chat", (chat) => {
    takeChat(chat);
    told();
  });
  on<RemoteAgent | null>("agent", (agent) => {
    takeAgent(agent);
    told();
  });
  on<RemoteStep>("live", (step) => {
    if (!Now.chat || step.chat !== Now.chat.id) return;
    const live = afterStep(Now.chat.live, step);
    // Something was missed on the way: the whole of it again.
    if (!live) return open();
    Now.chat = { ...Now.chat, live };
    told();
  });
  stream.onerror = () => {
    if (source === stream) lost();
  };
}

function takeHome(home: RemoteHome) {
  Now.home = home;
  Keep.setSeen(Date.now());
  if (Now.hello?.secure) Keep.setHome(home);
  const waiting = asking(home);
  const badge = navigator as Navigator & { setAppBadge?: (n: number) => Promise<void>; clearAppBadge?: () => Promise<void> };
  void (waiting ? badge.setAppBadge?.(waiting) : badge.clearAppBadge?.())?.catch(() => {});
}

/** How many wait for the user: the requests, and the projects with a question. */
export const asking = (home: RemoteHome | null) => (home ? home.requests.length + home.projects.filter((p) => p.dot === "waiting").length : 0);

function takeAgent(agent: RemoteAgent | null) {
  Now.agent = agent;
  Now.agentGone = !agent;
}

function takeChat(chat: RemoteChat | null) {
  Now.chat = chat;
  Now.gone = !chat;
  if (!chat) {
    if (Now.chatId) Keep.dropChat(Now.chatId);
    return;
  }
  settle(chat);
  // Read later with the PC off: only where the page opens then.
  if (Now.hello?.secure && !chat.live && !chat.computer) Keep.addChat(chat);
}

/** Asks the PC who this device is, then opens the stream. */
export async function start() {
  clearTimeout(retry);
  let hello: Hello;
  try {
    hello = await ask<Hello>("hello", undefined, 8000);
  } catch {
    const known = Keep.known();
    if (known) settled(known);
    if (Now.phase === "opening") {
      Now.phase = "away";
      told();
    }
    lost();
    return;
  }
  settled(hello);
  Now.hello = hello;
  if (!hello.paired) {
    clearTimeout(grace);
    grace = undefined;
    // Disconnected on the PC meanwhile.
    if (Keep.known()) Keep.clear();
    Object.assign(Now, { phase: "connect", home: null, chat: null, agent: null, outbox: [] });
    told();
    return;
  }
  Keep.setKnown({ user: hello.user ?? "", pc: hello.pc ?? "", lang: hello.lang ?? "", images: hello.images });
  // The page may have gone off screen meanwhile.
  if (!document.hidden) open();
  told();
}

/** The PC's language and its images from the web are the page's. */
function settled({ lang, images }: Pick<Hello, "lang" | "images">) {
  setLanguage(resolveLanguage(lang, systemLanguages()));
  State.settings.webImages = images === true;
}

/** The chat on screen is `id` now, or the agent `agent` (null: none). */
export function look(id: string | null, agent: string | null = null) {
  if (id === Now.chatId && agent === Now.agentId) return;
  Object.assign(Now, { chatId: id, gone: false, agentId: agent, agent: null, agentGone: false });
  // As it was last seen, until the PC says.
  Now.chat = id ? Keep.chats().find((c) => c.id === id) ?? null : null;
  if (Now.hello?.paired && !document.hidden) open();
}

document.addEventListener("visibilitychange", () => {
  if (document.hidden) {
    // Off screen: the PC sends notifications from here on.
    clearTimeout(grace);
    grace = undefined;
    close();
  } else if (Now.phase !== "connect") {
    tries = 0;
    void start();
  }
});
window.addEventListener("online", () => {
  if (Now.phase !== "connect" && !document.hidden) void start();
});

// ── Messages ──────────────────────────────────────────────────────────────────

/** A message the PC took shows from here for this long at most, until its chat has it. */
const ARRIVES_MS = 15_000;

function keepOutbox() {
  Keep.setOutbox(Now.outbox.filter((m) => !m.sent));
}

/** What `chat` shows by now no longer shows as on its way. */
function settle(chat: RemoteChat) {
  const asked = [...chat.turns].reverse().find((x) => x.role === "user")?.text;
  const left = Now.outbox.filter((m) => !(m.sent && m.chat === chat.id && (m.text === asked || chat.queued.some((q) => q.text === m.text) || Date.now() - m.at > ARRIVES_MS)));
  if (left.length !== Now.outbox.length) Now.outbox = left;
}

let flushing = false;

/** The messages waiting go, in their order; the PC away, they wait for it. */
async function flush() {
  if (flushing) return;
  flushing = true;
  try {
    for (;;) {
      const next = Now.outbox.find((m) => !m.sent && !m.why);
      if (!next) return;
      try {
        const { chat } = await ask<{ chat: string }>("send", { key: next.key, chat: next.chat ?? undefined, text: next.text, files: next.files?.map((f) => f.file), provider: next.provider, model: next.model, effort: next.effort });
        next.sent = true;
        next.at = Date.now();
        if (next.chat == null) {
          next.chat = chat;
          // What was written after it in the same new chat goes there too.
          for (const m of Now.outbox) if (m.chat == null && m.draft === next.draft) m.chat = chat;
          opened?.(next, chat);
        }
        if (chat !== Now.chatId) Now.outbox = Now.outbox.filter((m) => m !== next);
        else if (Now.chat) settle(Now.chat);
      } catch (err) {
        if (err instanceof Refused && err.code !== "away" && err.code !== "late") next.why = err.message;
        else return void setTimeout(() => Now.phase === "open" && void flush(), 3000);
      } finally {
        keepOutbox();
        told();
      }
    }
  } finally {
    flushing = false;
  }
}

/** Hears the chat a new one's first message opened. */
let opened: ((m: Outgoing, chat: string) => void) | null = null;
export const onOpened = (fn: NonNullable<typeof opened>) => void (opened = fn);

/** A name nothing else has. */
const ownName = () => [...crypto.getRandomValues(new Uint8Array(12))].map((b) => b.toString(16).padStart(2, "0")).join("");

/** `draft`: the new chat it is written in, with the model picked there (`on`). `files`: what the PC already has of it. */
export function send(chat: string | null, text: string, draft?: string, on?: { provider: string; model: string; effort?: string }, files: SentFile[] = []) {
  const m: Outgoing = { key: ownName(), chat, text, at: Date.now(), ...(files.length ? { files } : {}), ...(chat == null ? { draft } : {}), ...(chat == null && on?.model ? { provider: on.provider, model: on.model, effort: on.effort } : {}) };
  Now.outbox = [...Now.outbox, m];
  keepOutbox();
  told();
  if (Now.phase === "open") void flush();
}

export const newDraft = () => (Now.draft ||= ownName());

/** Files that won't go with a message after all: the PC lets go of them. */
export function forget(files: readonly SentFile[] = []) {
  for (const f of files) void ask("discard", { file: f.file }).catch(() => {});
}

/** A chat goes from the PC, and from here with what was still to send in it. */
export async function removeChat(id: string) {
  await ask("delete", { chat: id });
  for (const m of Now.outbox) if (m.chat === id) forget(m.files);
  Now.outbox = Now.outbox.filter((m) => m.chat !== id);
  if (Now.home) Now.home = { ...Now.home, chats: Now.home.chats.filter((c) => c.id !== id) };
  Keep.dropChat(id);
  keepOutbox();
  told();
}

/** A message still here is taken back, with its files. */
export function takeBack(key: string) {
  forget(Now.outbox.find((m) => m.key === key)?.files);
  Now.outbox = Now.outbox.filter((m) => m.key !== key);
  keepOutbox();
  told();
}
