// The chats between the PC and this device, for when the PC is off (Settings
// → Other devices → Chat with the PC off): each time they meet, what was said
// here goes to the PC first, then the PC's chats, their files and the keys
// come here, only what changed.

import type { KeptChat, RemoteHome, RemoteKeep, RemoteMerge, RemoteModel } from "../core/remote";
import { N_, t } from "../i18n/i18n";
import { answers, fromHere, inPlaceOf, modelOf, onEnded, quit, resume, say } from "./alone";
import { HERE, ownName, type Outgoing, type SentFile } from "./keep";
import { fileKey, Kept, type Own, type OwnTurn, type Stored } from "./kept";
import { ask, flush, lend, Now, queue, Refused, takeWaiting, told } from "./link";
import { Shelf } from "./shelf";
import { toast } from "./ui";
import { Vault } from "./vault";

/** The files kept here, at most, the newest chats' first; a bigger one stays on the PC. */
const MOST_BYTES = 500_000_000;
const MOST_ONE = 32 * 1024 * 1024;
/** The chats change several times in a row: asked for once they settle. */
const SETTLES_MS = 1500;
/** Each of them may be a long one, on a slow network. */
const PATIENCE_MS = 60_000;

const ARRIVED = N_("The chats from this device are on the PC");

/** What was kept, read when the page opens. */
let loaded: Promise<void> = Promise.resolve();
/** Something is kept here, or was once. */
let holding = false;

const there = () => Now.phase === "open" && !document.hidden;

// ── To the PC ─────────────────────────────────────────────────────────────────

/** A file kept here goes to the PC, which names it. */
async function give(f: SentFile): Promise<SentFile> {
  if (!f.file.startsWith(HERE)) return f;
  const had = await Shelf.get<Stored>("files", f.file);
  if (!had) throw new Refused("request", t("{name} is no longer on this device.", { name: f.name }));
  const answer = await fetch(`/api/file?name=${encodeURIComponent(had.name)}`, { method: "POST", headers: { "Content-Type": "application/octet-stream" }, body: had.bytes });
  if (!answer.ok) throw new Refused(answer.status === 502 ? "away" : "request", t("The PC didn't take it."));
  const said = (await answer.json()) as SentFile;
  return { file: said.file, name: said.name };
}

const together = (a: OwnTurn, b: OwnTurn): OwnTurn => ({ ...a, ...b, at: a.at, text: [a.text, b.text].filter(Boolean).join("\n\n"), ...(a.files || b.files ? { files: [...(a.files ?? []), ...(b.files ?? [])] } : {}), ...(a.made || b.made ? { made: [...(a.made ?? []), ...(b.made ?? [])] } : {}) });

/** The questions with their answers, one each in turn, and the last question when nothing answered it. */
export function settled(turns: readonly OwnTurn[]): { said: OwnTurn[]; asked: OwnTurn | null } {
  const said: OwnTurn[] = [];
  for (const turn of turns) {
    const last = said[said.length - 1];
    if (last?.role === turn.role) said[said.length - 1] = together(last, turn);
    else said.push(turn);
  }
  return { said, asked: said[said.length - 1]?.role === "user" ? said.pop()! : null };
}

/** One chat's turns go to the PC, and what still waits for an answer goes with the messages for it. */
async function hand(own: Own) {
  const { said, asked } = settled(own.turns);
  let to: string | null = own.from ? own.id : null;
  if (said.length) {
    const turns: RemoteMerge["turns"] = [];
    for (const { role, text, at, files, made, stopped } of said) {
      const given: NonNullable<RemoteMerge["turns"][number]["files"]> = [];
      for (const f of files ?? []) given.push({ file: (await give(f)).file, ...(f.thumb ? { thumb: f.thumb } : {}) });
      const gave: NonNullable<RemoteMerge["turns"][number]["made"]> = [];
      for (const f of made ?? []) gave.push({ file: (await give(f)).file, kind: f.kind });
      turns.push({ role, text, at, ...(given.length ? { files: given } : {}), ...(gave.length ? { made: gave } : {}), ...(stopped ? { stopped } : {}) });
    }
    const { provider, model, effort } = own.on;
    const body: RemoteMerge = { chat: own.id, as: own.as, from: own.from, turns, on: { provider, model, ...(effort ? { effort } : {}), picked: own.picked } };
    to = (await ask<{ chat: string }>("merge", body, PATIENCE_MS)).chat;
  } else if (own.from && own.picked) {
    // Gone meanwhile: nothing to pick for.
    await ask("model", { chat: own.id, provider: own.on.provider, model: own.on.model, effort: own.on.effort }).catch((err) => {
      if (!(err instanceof Refused) || err.code === "away" || err.code === "late") throw err;
    });
  }
  const left = [...(asked && !own.dropped ? [asked] : []), ...own.queued];
  for (const { text, files } of left) {
    const one: Outgoing = { key: ownName(), chat: to, text, at: Date.now(), ...(files ? { files } : {}), ...(to ? {} : { draft: own.id, provider: own.on.provider, model: own.on.model, effort: own.on.effort }) };
    queue(one);
  }
  await Kept.handed(own, to, said);
}

async function handOver() {
  let went = 0;
  for (const own of [...Kept.owns.values()].sort((a, b) => a.at - b.at)) {
    // Its answer first: `onEnded` comes back here.
    if (own.writing) continue;
    await hand(own);
    went++;
  }
  if (went) {
    toast(t(ARRIVED));
    told();
  }
}

// ── From the PC ───────────────────────────────────────────────────────────────

async function copy() {
  if (!there()) return;
  const said = await ask<RemoteKeep>("keep", undefined, PATIENCE_MS);
  const first = !holding;
  holding = true;
  await Vault.put({ keys: said.keys, system: said.system }, said.confirm);
  await Kept.setProviders(said.providers);
  resume();
  const all = new Set(said.chats.map((c) => c.id));
  for (const id of [...Kept.lines.keys()]) if (!all.has(id) && !Kept.owns.has(id)) await Kept.drop(id);
  for (const { id, was } of said.chats) {
    // One that goes on here stays as it was when it did, until the PC has it all.
    if (!was || Kept.lines.get(id)?.was === was || Kept.owns.has(id)) continue;
    if (!there()) return;
    try {
      await Kept.take(await ask<KeptChat>(`keep?chat=${encodeURIComponent(id)}`, undefined, PATIENCE_MS), was);
    } catch (err) {
      // Deleted, or being answered since the list was made.
      if (!(err instanceof Refused) || err.code !== "said") throw err;
    }
  }
  told();
  if (first) void navigator.storage?.persist?.().catch(() => {});
  await copyFiles();
  if (first) await openAgain();
}

async function copyFiles() {
  /** Those that came: their bytes, and when each had last changed in its chat. */
  const sizes = (await Shelf.get<Record<string, [bytes: number, at: number]>>("facts", "sizes")) ?? {};
  const want = [...Kept.lines.values()].sort((a, b) => b.at - a.at).flatMap((l) => l.files.filter((f) => f.size <= MOST_ONE).map((f) => ({ chat: l.id, ...f, key: fileKey(l.id, f.id, f.name) })));
  const wanted = new Set(want.map((f) => f.key));
  const old = Object.keys(sizes).filter((k) => !wanted.has(k));
  for (const k of old) delete sizes[k];
  if (old.length) await Shelf.change(["facts", "sizes", sizes], ...old.map((k): ["files", string] => ["files", k]));
  let room = MOST_BYTES - Object.values(sizes).reduce((all, [n]) => all + n, 0);
  for (const f of want) {
    if (sizes[f.key]?.[1] === f.at) continue;
    if (room <= 0 || !there()) return;
    const answer = await fetch(`/api/made?chat=${encodeURIComponent(f.chat)}&file=${encodeURIComponent(f.id)}`, { cache: "no-store" });
    if (answer.status >= 500 || answer.status === 404 || answer.status === 401) return;
    // The PC no longer has it: not asked for again.
    const bytes = answer.ok ? await answer.arrayBuffer() : null;
    const [had] = sizes[f.key] ?? [0];
    sizes[f.key] = [bytes?.byteLength ?? had, f.at];
    room += had - sizes[f.key][0];
    await Shelf.change(["facts", "sizes", sizes], ...(bytes ? [["files", f.key, { name: f.name, bytes } satisfies Stored] as ["files", string, Stored]] : []));
  }
}

// ── The page itself ───────────────────────────────────────────────────────────

/** The page asks only whom the PC said it may when it opened: with this just turned on, it opens once more. */
const RELOADED = "lumo.remote.reloaded";

async function openAgain() {
  const worker = (await navigator.serviceWorker?.getRegistration().catch(() => undefined))?.active;
  // The one kept for when the PC is off, first (public/remote/sw.js).
  if (worker) {
    await new Promise<void>((done) => {
      const said = new MessageChannel();
      said.port1.onmessage = () => done();
      setTimeout(done, 15_000);
      worker.postMessage("page", [said.port2]);
    });
  }
  const writing = [...document.querySelectorAll<HTMLTextAreaElement>("#lumo textarea")].some((a) => a.value.trim());
  if (!writing && !Now.outbox.length) reload();
}

function reload() {
  try {
    if (sessionStorage.getItem(RELOADED)) return;
    sessionStorage.setItem(RELOADED, "1");
  } catch {
    return;
  }
  location.reload();
}

// ── When ──────────────────────────────────────────────────────────────────────

let going: Promise<void> | null = null;
let once = false;

/** What was said here first; then, on its own time, what the PC has. */
async function meet(): Promise<void> {
  await loaded;
  if (!Now.hello?.paired || !there()) return;
  if (!Now.hello.alone) {
    // Turned off, or reached at home without Tailscale, where nothing is given or taken.
    if (!Now.hello.secure || !holding) return;
    await handOver();
    if (!Kept.owns.size) await leave();
    return;
  }
  await handOver();
  void again();
}

/** One copy at a time, and once more if something changed meanwhile. */
function again(): Promise<void> {
  once = true;
  // `finally` comes after `going` is set, even with nothing to do.
  return (going ??= copies().finally(() => (going = null)));
}

async function copies(): Promise<void> {
  try {
    while (once && there()) {
      once = false;
      await copy();
    }
  } catch {
    // The PC went away, or the device has no more room: what came stays, the rest comes next time.
  }
}

async function leave() {
  quit();
  Kept.forget();
  holding = false;
  await Vault.clear();
  await Shelf.clear();
  told();
}

let meeting: Promise<void> | null = null;
const back = () => (meeting ??= meet().catch(() => {}).finally(() => (meeting = null)));

let row = "";
let settling: ReturnType<typeof setTimeout> | undefined;

function changed(home: RemoteHome) {
  const now = JSON.stringify(home.chats.map((c) => [c.id, c.at, c.title, c.line, c.dot === "working"]));
  if (now === row || !Now.hello?.alone) return;
  row = now;
  clearTimeout(settling);
  settling = setTimeout(() => void loaded.then(again), SETTLES_MS);
}

/** Who answers `m` from here; null: it waits for the PC. */
function whoFor(m: Outgoing): RemoteModel | null {
  const on = m.chat ? Kept.model(m.chat) : m.provider ? modelOf(m.provider, m.model ?? "", m.effort) : inPlaceOf(Now.home?.model ?? null);
  return answers(on) ? on : null;
}

/** Reads what is kept here, and lends it to the page. */
export function beginAlone() {
  lend({
    ready: () => Vault.state() === "open",
    back,
    changed,
    over: Kept.over,
    shown(id) {
      void Kept.whole(id).then((chat) => chat && Now.chatId === id && Now.phase !== "open" && Kept.draw(id), () => {});
      const own = Kept.owns.get(id);
      if (own?.unread) {
        delete own.unread;
        void Shelf.change(["own", id, own]).catch(() => {});
      }
      return Kept.shown(id);
    },
    holds: (chat) => chat != null && Kept.owns.has(chat),
    take(m, on) {
      // A file the PC has already isn't here to be read.
      if (!fromHere() || m.files?.some((f) => !f.file.startsWith(HERE))) return null;
      if (m.chat && !Kept.model(m.chat)) return null;
      const who = on ?? whoFor(m);
      return who && say(m, who);
    },
    give,
    drop: (id) => void Kept.drop(id).catch(() => {}),
    discard: (f) => void Shelf.change(["files", f.file]).catch(() => {}),
    leave: () => void leave(),
  });
  onEnded(() => {
    if (there()) void back().then(flush);
  });
  // A page kept from before the AIs were allowed on it: opened anew, it goes on from where it was.
  document.addEventListener("securitypolicyviolation", (e) => {
    if (e.effectiveDirective === "connect-src" && Vault.state() === "open") reload();
  });
  loaded = (async () => {
    await Kept.load();
    await Vault.load();
    holding = Vault.state() !== "none" || Kept.lines.size > 0 || Kept.owns.size > 0;
    if (Vault.state() === "open") opened();
    told();
  })().catch(() => {});
  return loaded;
}

/** The keys are open: what was left half way goes on, and what waits is answered. */
export function opened() {
  resume();
  if (Now.chatId) Kept.draw(Now.chatId);
  takeWaiting();
}
