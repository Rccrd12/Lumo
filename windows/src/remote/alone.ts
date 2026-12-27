// Lumo on this device with the PC off: it answers from here, asking Claude
// or Google by itself (direct.ts) with the key the user made for the devices,
// over the chats it keeps (kept.ts).
//
// The page may be closed at any moment. What came of an answer is written
// down as it comes, and when the page is back the answer goes on from there.

import { MAX_THUMB } from "../core/sent";
import { chatTitle, newChatId } from "../core/chats";
import type { KeptChat, KeptTurn, RemoteModel } from "../core/remote";
import { N_, t } from "../i18n/i18n";
import type { Desk } from "./container";
import { answer, Declined, forgetAt, type Piece, type Said } from "./direct";
import { HERE, ownName, type Outgoing, type SentFile } from "./keep";
import { fileKey, Kept, type MadeHere, type Own, type OwnTurn, type Stored } from "./kept";
import { Now } from "./link";
import { forAi, thumb } from "./pictures";
import { Shelf } from "./shelf";
import { Vault } from "./vault";

const NO_NET = N_("The connection keeps breaking. Try again when it is steady.");
const WAITS_NET = N_("Waiting for the connection…");
const NOT_READ = N_("With the PC off, Lumo reads pictures, PDFs and text files.");

/** What is written of an answer is put down this often. */
const SAVE_MS = 1000;
/** Back on screen, a connection that says nothing for this long is dead: iOS leaves it hanging. */
const DEAD_MS = 12_000;
/** The same with the page on screen all the while: the AIs say something at least every few seconds. */
const SILENT_MS = 120_000;
/** Broken this many times in a row with nothing new, the answer is given up. */
const MAX_TRIES = 6;
/** The files that go with one question, in bytes: the APIs take about 30 MB, Google 20, written a third longer. */
const MOST_BYTES: Record<string, number> = { google: 14_000_000 };
const MOST = 20_000_000;

/** The files the AIs read, by the end of their names. */
const TYPES: [RegExp, string][] = [
  [/\.png$/i, "image/png"], [/\.jpe?g$/i, "image/jpeg"], [/\.gif$/i, "image/gif"], [/\.webp$/i, "image/webp"],
  [/\.pdf$/i, "application/pdf"],
  [/\.(txt|md|markdown|csv|tsv|json|jsonl|xml|html?|css|m?[jt]sx?|py|rs|java|kt|c|h|cpp|hpp|cs|go|rb|php|swift|sh|ps1|bat|sql|ya?ml|toml|ini|log|tex|srt|vtt)$/i, "text/plain"],
];
export const typeOf = (name: string) => TYPES.find(([end]) => end.test(name))?.[1] ?? null;

// ── Who can answer ────────────────────────────────────────────────────────────

/** This device answers by itself now. */
export const fromHere = () => Now.phase === "away" && Vault.state() === "open";
/** `m` can be asked from here. */
export const answers = (m: RemoteModel | null) => m != null && Vault.has(m.provider);

/** A model of the lists the PC gave, as the page shows it. */
export function modelOf(provider: string, model: string, effort = ""): RemoteModel | null {
  const p = Kept.providers().find((x) => x.id === provider);
  if (!p) return null;
  const m = p.models.find((x) => x.id === model) ?? { id: model, name: model };
  const level = "levels" in m ? m.levels?.find((l) => l.id === effort) : undefined;
  return { provider, model: m.id, name: m.name, color: p.color, effort: level?.id ?? "", ...(level?.id ? { effortName: level.name } : {}) };
}

/** Who answers from here in place of `m`, whose model runs on the PC: the same one by its API where there is one. */
export function inPlaceOf(m: RemoteModel | null): RemoteModel | null {
  if (answers(m)) return m;
  const all = Kept.providers();
  const same = all.find((p) => p.models.some((x) => x.id === m?.model));
  if (same) return modelOf(same.id, m!.model, m!.effort);
  const maker = /claude/i.test(m?.provider ?? "") ? "anthropic" : /gemini|antigravity/i.test(m?.provider ?? "") ? "google" : Now.home?.model.provider;
  const p = all.find((x) => x.id === maker) ?? all[0];
  return p ? modelOf(p.id, p.first) : null;
}

/** This device has the chat (or it is a new one), to answer in it. */
export const has = (chat: string | null) => chat == null || Kept.model(chat) != null;

// ── Asking ────────────────────────────────────────────────────────────────────

/** The answers being written here now. */
const runs = new Map<string, { stop: AbortController; heard: number }>();

function begin(m: Outgoing, on: RemoteModel): Own {
  const id = m.chat ?? newChatId();
  const line = Kept.lines.get(id);
  return {
    id, as: newChatId(), from: line ? { turns: line.turns, at: line.at } : null,
    title: line?.title ?? (chatTitle([{ role: "user", content: m.text }]) || (m.files ?? []).map((f) => f.name).join(", ")), at: m.at,
    turns: [], on, picked: false, queued: [],
  };
}

/** `m` is answered from here, by `on`. Gives its chat. */
export function say(m: Outgoing, on: RemoteModel): string {
  const own = (m.chat && Kept.owns.get(m.chat)) || begin(m, on);
  own.on = on;
  own.at = Date.now();
  own.queued.push({ text: m.text, ...(m.files?.length ? { files: m.files } : {}) });
  if (!own.writing) ask(own, { role: "user", at: own.at, ...own.queued.shift()! });
  void Kept.save(own).catch(() => {});
  return own.id;
}

/** `from`: what had come of the answer already. */
function ask(own: Own, question?: OwnTurn, from?: OwnTurn) {
  if (question) own.turns.push(question);
  own.writing = { text: from?.text ?? "", id: "", ...(from?.made ? { made: from.made } : {}) };
  delete own.failed;
  delete own.dropped;
  void run(own);
}

/** The model picked for a chat with the PC away: the PC takes it too, later. */
export function pick(chat: string, on: RemoteModel) {
  const own = Kept.owns.get(chat) ?? begin({ key: "", chat, text: "", at: Kept.lines.get(chat)?.at ?? Date.now() }, on);
  own.on = on;
  own.picked = true;
  void Kept.save(own).catch(() => {});
}

/** The last question again, after it failed: from what had come of its answer. */
export function again(chat: string) {
  const own = Kept.owns.get(chat);
  if (!own?.failed) return;
  const last = own.turns[own.turns.length - 1];
  ask(own, undefined, last?.role === "assistant" ? own.turns.pop() : undefined);
  void Kept.save(own).catch(() => {});
}

export const writes = (chat: string) => Kept.owns.get(chat)?.writing != null;

export function stop(chat: string) {
  const own = Kept.owns.get(chat);
  if (!own?.writing) return;
  const { writing } = own;
  const key = Vault.secrets()?.keys[own.on.provider];
  if (writing.id && key) forgetAt(key, writing.id);
  delete own.writing;
  runs.get(chat)?.stop.abort();
  runs.delete(chat);
  Kept.doing.delete(chat);
  if (!cameOf(own, writing)) own.dropped = true;
  next(own);
}

/** What came of an answer cut short, better than none; false: nothing did. */
function cameOf(own: Own, { text, made }: NonNullable<Own["writing"]>): boolean {
  if (!text.trim() && !made?.length) return false;
  own.turns.push({ role: "assistant", text: text.trim(), at: Date.now(), stopped: true, ...(made?.length ? { made } : {}) });
  return true;
}

/** The answer is over, one way or another: the question that waited goes. */
function next(own: Own) {
  own.at = Date.now();
  own.unread = Now.chatId !== own.id || document.hidden;
  // After one that failed, the others wait for it to be asked again.
  const waited = own.failed ? undefined : own.queued.shift();
  if (waited) ask(own, { role: "user", at: own.at, ...waited });
  void Kept.save(own).catch(() => {});
  if (!own.writing) ended?.();
}

/** Hears each answer that ends: with the PC back meanwhile, the chat goes to it (sync.ts). */
let ended: (() => void) | null = null;
export const onEnded = (fn: () => void) => void (ended = fn);

/** Until the page is on screen and the device has a network, `ms` at least. */
function steady(ms: number, signal: AbortSignal): Promise<void> {
  const ready = () => !document.hidden && navigator.onLine !== false;
  return new Promise((done) => {
    const look = () => {
      if (!signal.aborted && !ready()) return;
      for (const name of ["online", "visibilitychange"]) removeEventListener(name, look, true);
      done();
    };
    setTimeout(() => {
      for (const name of ["online", "visibilitychange"]) addEventListener(name, look, true);
      signal.addEventListener("abort", look, { once: true });
      look();
    }, ms);
  });
}

async function run(own: Own) {
  const secrets = Vault.secrets();
  if (runs.has(own.id) || !own.writing || !secrets) return;
  const stop = new AbortController();
  const me = { stop, heard: Date.now() };
  runs.set(own.id, me);
  const mine = () => runs.get(own.id) === me && own.writing != null;
  const free = keepAwake();
  let saved = 0;
  let tries = 0;
  try {
    while (mine()) {
      const writing = own.writing!;
      const had = writing.text.length;
      // One connection: it may be given up and the answer asked for over another.
      const line = new AbortController();
      const off = () => line.abort();
      stop.signal.addEventListener("abort", off);
      me.heard = Date.now();
      const watch = setInterval(() => {
        if (!document.hidden && Date.now() - me.heard > SILENT_MS) off();
      }, 5000);
      cut.set(own.id, off);
      try {
        const chat = await Kept.whole(own.id);
        const said = await saidIn(own, chat);
        const desk = await deskOf(own, chat, writing, mine);
        const text = await answer({ provider: own.on.provider, model: own.on.model, effort: own.on.effort ?? "", key: secrets.keys[own.on.provider], system: `${secrets.system} ${today()}`, said, written: writing.text, id: writing.id, container: own.container ?? "", desk }, {
          text(whole) {
            if (!mine()) return;
            writing.text = whole;
            Kept.draw(own.id);
            if (Date.now() - saved > SAVE_MS) {
              saved = Date.now();
              void Shelf.change(["own", own.id, own]).catch(() => {});
            }
          },
          doing(words) {
            if (!mine()) return;
            Kept.doing.set(own.id, words);
            Kept.draw(own.id);
          },
          id(id) {
            if (!mine()) return;
            writing.id = id;
            void Shelf.change(["own", own.id, own]).catch(() => {});
          },
          container(id) {
            if (!mine()) return;
            if (id) own.container = id;
            else delete own.container;
            void Shelf.change(["own", own.id, own]).catch(() => {});
          },
          alive: () => (me.heard = Date.now()),
        }, line.signal);
        if (!mine()) return;
        own.turns.push({ role: "assistant", text, at: Date.now(), ...(writing.made?.length ? { made: writing.made } : {}) });
        break;
      } catch (err) {
        if (!mine()) return;
        if (err instanceof Declined) {
          own.failed = err.message;
          // The files it had made stay.
          if (writing.made?.length) cameOf(own, writing);
          break;
        }
        // The connection broke: from where it was, once there is one again.
        tries = writing.text.length > had ? 1 : tries + 1;
        if (tries > MAX_TRIES) {
          own.failed = t(NO_NET);
          cameOf(own, writing);
          break;
        }
        void Shelf.change(["own", own.id, own]).catch(() => {});
        if (navigator.onLine === false || tries > 2) {
          Kept.doing.set(own.id, t(WAITS_NET));
          Kept.draw(own.id);
        }
        await steady(tries === 1 ? 300 : 1000 * 2 ** (tries - 1), stop.signal);
      } finally {
        clearInterval(watch);
        cut.delete(own.id);
        stop.signal.removeEventListener("abort", off);
      }
    }
  } finally {
    free();
    if (runs.get(own.id) === me) runs.delete(own.id);
  }
  if (!own.writing) return;
  delete own.writing;
  Kept.doing.delete(own.id);
  next(own);
}

/** How to give up each connection, to ask over another. */
const cut = new Map<string, () => void>();

/** Nothing more is asked or written here. */
export function quit() {
  for (const [id, me] of runs) {
    runs.delete(id);
    me.stop.abort();
  }
}

/** The page is back, or opened again: the answers it left half way go on. */
export function resume() {
  for (const own of Kept.owns.values()) if (own.writing) void run(own);
}

document.addEventListener("visibilitychange", () => {
  if (document.hidden) return;
  resume();
  const since = Date.now();
  setTimeout(() => {
    if (document.hidden) return;
    for (const [id, me] of runs) if (me.heard < since) cut.get(id)?.();
  }, DEAD_MS);
});

// ── What the AI is told ───────────────────────────────────────────────────────

const today = () => `Today is ${new Date().toLocaleDateString("en-GB", { weekday: "long", day: "numeric", month: "long", year: "numeric" })}.`;

/** How a summary goes in place of the turns it sums up, as in the app (chat.rs). */
const summed = (summary: string): Turn[] => [
  { role: "user", text: `Summary of our conversation so far, written when it was compacted:\n\n${summary}`, files: [] },
  { role: "assistant", text: "Understood. I'll continue from this summary.", files: [] },
];

interface Turn {
  role: "user" | "assistant";
  text: string;
  /** `key`: its place in Shelf, "" for one that was gone from the PC too. */
  files: { name: string; key: string }[];
}

/** The chat's turns, with where each file is here. */
export function turnsOf(id: string, chat: KeptChat | null, own: Pick<Own, "from" | "turns">): Turn[] {
  const kept = chat && own.from ? chat.turns.slice(0, own.from.turns) : [];
  const compact = chat?.compact && chat.compact.upto <= kept.length ? chat.compact : null;
  const all: Turn[] = [
    ...(compact ? summed(compact.summary) : []),
    ...kept.slice(compact?.upto ?? 0).filter((turn) => !turn.failed).map((turn: KeptTurn) => ({
      role: turn.role,
      text: turn.kept ?? [turn.text, ...(turn.files ?? []).flatMap((f) => (f.text ? [`${f.name}:\n${f.text}`] : []))].join("\n\n"),
      files: (turn.files ?? []).flatMap((f) => (f.text ? [] : [{ name: f.name, key: f.id ? fileKey(id, f.id, f.name) : "" }])),
    })),
    ...own.turns.map((turn) => ({ role: turn.role, text: turn.text, files: (turn.files ?? []).map((f) => ({ name: f.name, key: f.file })) })),
  ];
  // One turn each, the user's first: what the AIs take.
  const out: Turn[] = [];
  for (const turn of all) {
    const last = out[out.length - 1];
    if (!last && turn.role !== "user") continue;
    if (last?.role === turn.role) Object.assign(last, { text: [last.text, turn.text].filter(Boolean).join("\n\n"), files: [...last.files, ...turn.files] });
    else out.push({ ...turn });
  }
  return out;
}

/** The chat's files for the programs Claude runs, and where those they make go. */
async function deskOf(own: Own, chat: KeptChat | null, writing: NonNullable<Own["writing"]>, mine: () => boolean): Promise<Desk> {
  const here = new Set(await Shelf.keys("files"));
  // Of two with one name, the last.
  const at = new Map<string, string>();
  const put = (name: string, key: string) => {
    if (here.has(key)) at.delete(name), at.set(name, key);
  };
  for (const turn of own.from ? (chat?.turns ?? []).slice(0, own.from.turns) : []) for (const f of [...(turn.files ?? []), ...(turn.made ?? [])]) if (f.id) put(f.name, fileKey(own.id, f.id, f.name));
  for (const turn of [...own.turns, { files: [], made: writing.made }]) for (const f of [...(turn.files ?? []), ...(turn.made ?? [])]) put(f.name, f.file);
  return {
    names: [...at.keys()].reverse(),
    open: async (name) => {
      const key = at.get(name);
      return (key && (await Shelf.get<Stored>("files", key))?.bytes) || null;
    },
    async give(name, bytes) {
      if (!mine()) return;
      const file: MadeHere = { file: `${HERE}${ownName()}`, name, size: bytes.byteLength, kind: at.has(name) ? "edited" : "created" };
      const same = writing.made?.find((f) => f.name === name);
      if (same) file.kind = same.kind;
      await Shelf.change(["files", file.file, { name, bytes } satisfies Stored]);
      writing.made = [...(writing.made ?? []).filter((f) => f !== same), file];
      at.set(name, file.file);
      await Shelf.change(["own", own.id, own], ...(same ? [["files", same.file] as ["files", string]] : []));
    },
    given: () => (writing.made ?? []).map((f) => f.name),
  };
}

async function saidIn(own: Own, chat: KeptChat | null): Promise<Said[]> {
  const turns = turnsOf(own.id, chat, own);
  let room = MOST_BYTES[own.on.provider] ?? MOST;
  const out: Said[] = [];
  // The newest files first, for as long as there is room.
  for (const turn of [...turns].reverse()) {
    const files: Piece[] = [];
    const shut: string[] = [];
    const gone: string[] = [];
    for (const f of turn.files) {
      const type = typeOf(f.name);
      const had = f.key ? await Shelf.get<Stored>("files", f.key) : undefined;
      const fit = had && type && (type.startsWith("image/") ? await forAi(had.bytes, type) : { bytes: had.bytes, type });
      if (fit && fit.bytes.byteLength <= room) {
        room -= fit.bytes.byteLength;
        files.push({ name: f.name, ...fit });
      } else (had ? shut : gone).push(f.name);
    }
    out.unshift({ role: turn.role, text: turn.text, files, shut, gone });
  }
  return out;
}

// ── Files picked here ─────────────────────────────────────────────────────────

/** Keeps a file for the next message, on this device. */
export async function keepFile(name: string, file: Blob): Promise<SentFile> {
  const type = typeOf(name);
  // Claude opens any other with a program (container.ts).
  if (!type && !Vault.has("anthropic")) throw new Error(t(NOT_READ));
  let bytes = await file.arrayBuffer();
  let called = name;
  if (type?.startsWith("image/")) {
    const fit = await forAi(bytes, type);
    if (fit && fit.type !== type) called = `${name.replace(/\.\w+$/, "")}.jpg`;
    bytes = fit?.bytes ?? bytes;
  }
  const small = type?.startsWith("image/") ? await thumb(file) : "";
  const at = `${HERE}${ownName()}`;
  await Shelf.change(["files", at, { name: called, bytes } satisfies Stored]);
  return { file: at, name: called, size: bytes.byteLength, ...(small && small.length <= MAX_THUMB ? { thumb: small } : {}) };
}

// ── The screen stays on while an answer comes ─────────────────────────────────

/** iOS cuts the connection when it locks: not while an answer is being written. */
function keepAwake(): () => void {
  let lock: WakeLockSentinel | null = null;
  let over = false;
  const hold = () => {
    if (over || document.hidden) return;
    void navigator.wakeLock?.request("screen").then((got) => {
      if (over) void got.release();
      else lock = got;
    }, () => {});
  };
  hold();
  document.addEventListener("visibilitychange", hold);
  return () => {
    over = true;
    document.removeEventListener("visibilitychange", hold);
    void lock?.release().catch(() => {});
  };
}
