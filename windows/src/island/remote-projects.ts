// The projects (views/orchestra.ts) on the user's other devices: each member's
// chat as the page shows any chat, with its project over it, and what is done
// in it from there. island/remote.ts asks this file for the chats whose id is
// a member's.
//
// The projects view follows only the project open on this PC, so what the
// others write is heard here: the text as it comes, what they are doing, and
// the files their turns make, kept with the answer (orchestra.rs keep_answer).

import { Bridge, onEvent, type ChatActivity, type ChatFileEvent } from "../core/bridge";
import { isProjectChat } from "../core/chat-files";
import { baseName, withReplyFile, type ReplyFile } from "../core/file-names";
import {
  COORDINATOR, Orchestra, memberByChat, memberOf, membersOf, openCards, planProgress,
  type OrchestraMember, type OrchestraMessage, type OrchestraSnapshot, type OrchestraStep, type OrchestraSummary, type OrchestraThreadNote,
} from "../core/orchestra-bridge";
import { ORCHESTRA_ACCENT, agyLed, orchestraAllowed, orchestraProviders, resolvePick } from "../core/orchestra-picks";
import { providerDef, type ProviderDef } from "../core/providers";
import type { SentItem } from "../core/sent";
import type { RemoteChat, RemoteFile, RemoteMade, RemoteModel, RemoteNewProject, RemoteProject, RemoteProjectRow, RemoteRepos, RemoteTurn } from "../core/remote";
import { State, type OrchestraPick } from "../core/state";
import { saveSettings } from "../views/chat-attach";
import { chatDoor } from "../views/chat-door";
import { splitFix } from "../views/chat-fix";
import { THINKING, activityLabel } from "../views/chat-messages";
import { readyProviders } from "../views/chat-models";
import { COMPACT_STRINGS } from "../views/chat-strings";
import { cleanAnswer, quietText, retryable, summaryOf } from "../views/orchestra";
import { ORCHESTRA_STRINGS as S } from "../views/orchestra-strings";
import { stateOf } from "../views/projects";
import { language, t } from "../i18n/i18n";

/** A file of an answer: where it is, and when the answer came. */
export interface AnswerFile {
  path: string;
  at: number;
}

/** What island/remote.ts lends. */
interface Host {
  /** Something a page shows changed. */
  changed(): void;
  /** A model as the page shows it. */
  model(provider: string, model: string, effort: string): RemoteModel;
  /** An answer's files as the page has them. */
  made(files: readonly ReplyFile[]): RemoteMade[];
  /** What went with a question, as the page has it. */
  sent(items: readonly SentItem[]): RemoteFile[];
  /** The notification of a member's question; `open` false: it was answered. */
  asks(card: string, open: boolean, who: string, question: string, chat: string): void;
}

/** The list is read from the disk again after this, for the projects made meanwhile. */
const LIST_MS = 30_000;
const STATE_COLORS = { waiting: "#f5a524", working: "#3b9eff" } as const;

let host: Host;
let summaries: OrchestraSummary[] = [];
let listedAt = -Infinity;
/** The projects a page shows, or that owe one an answer, whole. */
const snaps = new Map<string, OrchestraSnapshot>();
/** By member's chat: its answer as far as it is written, what it does, and the files its turn made so far. */
const live = new Map<string, string>();
const acts = new Map<string, ChatActivity>();
const files = new Map<string, { made: ReplyFile[]; since: number }>();
/** The members whose text stopped for what they do next, and those told to stop. */
const paused = new Set<string>();
const stopping = new Set<string>();
/** The questions already told to the devices; the ones older than Lumo's start were seen. */
const told = new Set<string>();
const started = Date.now();

/** The project and the member of a member's chat ("orch-…-m-t1", orchestra.rs member_chat). */
export function memberAt(chat: string): { project: string; member: string } | null {
  const found = isProjectChat(chat) ? /^orch-(.+)-m-([^-]+)$/.exec(chat) : null;
  return found ? { project: found[1], member: found[2] } : null;
}

const chatOf = (project: string, member: string) => `orch-${project}-m-${member}`;
const nameOf = (m: OrchestraMember | undefined) => (!m ? "" : m.id === COORDINATOR ? t(S.coordinator) : m.title);

function at(chat: string): { snap: OrchestraSnapshot; m: OrchestraMember } | null {
  const place = memberAt(chat);
  const snap = place ? snaps.get(place.project) : undefined;
  const m = snap && memberOf(snap, place!.member);
  return snap && m ? { snap, m } : null;
}

/** Who plays `m`, its blanks filled as the projects view fills them. */
function pickOf(snap: OrchestraSnapshot, m: OrchestraMember): OrchestraPick {
  const coordinator = m.id === COORDINATOR;
  const own = m.pick?.provider ? m.pick : coordinator ? snap.coordinator.pick : snap.threadPick;
  if (!coordinator && snap.led && own?.provider === snap.led) return own;
  return resolvePick(own, State.settings, readyProviders, coordinator ? "coordinator" : "thread");
}

/** The list, as new as it needs to be. */
export async function readProjects(): Promise<void> {
  if (performance.now() - listedAt < LIST_MS) return;
  listedAt = performance.now();
  summaries = await Orchestra.list();
}

/** The project of `chat` whole, before a page shows it. */
export async function openProject(chat: string): Promise<void> {
  const place = memberAt(chat);
  if (!place || snaps.has(place.project)) return;
  const snap = await Orchestra.open(place.project).catch(() => null);
  if (snap) take(snap);
}

/** Only these projects' chats are still needed. */
export function keepProjects(chats: Iterable<string>) {
  const needed = new Set([...chats].flatMap((c) => memberAt(c)?.project ?? []));
  for (const id of snaps.keys()) if (!needed.has(id)) snaps.delete(id);
}

export const projectRows = (): RemoteProjectRow[] => [...summaries].sort((a, b) => b.updated - a.updated).map((p) => {
  const dot = p.state === "waiting" || p.state === "working" ? p.state : null;
  return {
    // One that asks opens on who asks.
    id: chatOf(p.id, p.asking || COORDINATOR),
    title: p.title || t(S.untitled),
    color: dot ? STATE_COLORS[dot] : p.color || ORCHESTRA_ACCENT,
    line: stateOf({ ...p, planTotal: 0 }).text,
    count: p.planTotal ? `${p.planDone}/${p.planTotal}` : "",
    dot,
  };
});

/** The name of the project whose member asks something in `chat`. */
export function projectTitle(chat: string): string | null {
  const project = memberAt(chat)?.project;
  if (!project) return null;
  return (snaps.get(project)?.title ?? summaries.find((p) => p.id === project)?.title) || t(S.untitled);
}

const planOf = (steps: readonly OrchestraStep[] | undefined): RemoteProject["plan"] =>
  (steps ?? []).map((s) => ({ text: s.step, status: s.status === "completed" ? "done" : s.status === "in_progress" ? "active" : "pending" }));

function clock(when: number): string {
  return new Date(when > 1e11 ? when : when * 1000).toLocaleTimeString(language(), { hour: "2-digit", minute: "2-digit" });
}

const doing = (m: OrchestraMember) => activityLabel(acts.get(m.chat) ?? m.activity ?? THINKING);

/** A member's line in the project's row of chats. */
function memberLine(m: OrchestraMember): string {
  switch (m.state) {
    case "working": return m.id === COORDINATOR && !acts.get(m.chat) && !m.activity ? t(S.planning) : doing(m);
    case "waiting": return t(S.waiting);
    case "done": return t(S.done);
    case "failed": return t(S.failed);
    case "stopped": return t(S.stopped);
    case "paused": return m.resumeAt ? t(S.resumesAt, { time: clock(m.resumeAt) }) : t(S.paused);
    default: return m.queued > 0 ? t(S.queued) : t(S.idle);
  }
}

const asksUser = (m: OrchestraMember) => m.state === "waiting" || openCards(m).length > 0;

function projectOf(snap: OrchestraSnapshot, m: OrchestraMember): RemoteProject {
  const { done, total } = planProgress(snap.plan);
  const all = membersOf(snap);
  return {
    members: [...all.filter((x) => !x.resolved), ...all.filter((x) => x.resolved)].map((x) => ({
      chat: x.chat,
      name: nameOf(x),
      color: providerDef(pickOf(snap, x).provider).accent,
      line: x.id === COORDINATOR && x.state !== "working" && total ? t(S.planPill, { done, total }) : memberLine(x),
      state: asksUser(x) ? "waiting" : x.state === "working" || x.state === "failed" ? x.state : x.state === "done" || x.resolved ? "done" : "idle",
    })),
    plan: planOf(m.id === COORDINATOR ? snap.plan : m.plan),
    locked: snap.led && m.id !== COORDINATOR ? t(S.followsPlan) : "",
  };
}

const sentAt = (msg: OrchestraMessage) => (Number.isFinite(msg.at) && msg.at > 0 ? { at: msg.at } : {});
const note = (text: string, extra: Partial<RemoteTurn> = {}): RemoteTurn => ({ role: "note", text, ...extra });

/** Lumo's own lines in a member's chat, in the projects view's words. */
function noteTurn(snap: OrchestraSnapshot, m: OrchestraMember, msg: OrchestraMessage): RemoteTurn | null {
  const other = memberOf(snap, msg.from);
  const name = other?.title || msg.text;
  const to = other ? { to: other.chat } : {};
  const you = msg.holder === "user";
  switch (msg.note as OrchestraMessage["note"] | OrchestraThreadNote) {
    case "answer": return null;
    case "started": return note(t(S.started, { name }), to);
    case "resolved": return note(t(you ? S.resolvedLineYou : S.resolvedLine, { name }), to);
    case "reopened": return note(t(you ? S.reopenedLineYou : S.reopenedLine, { name }), to);
    case "lock": {
      const words = { holder: nameOf(memberOf(snap, msg.holder ?? "")), path: baseName(msg.text) };
      return note(msg.from === m.id ? t(S.lockMine, words) : t(S.lockOther, { ...words, name: nameOf(other) }));
    }
    case "stopped": return note(t(S.stopped));
    case "went-on": return note(t(S.wentOn, { count: msg.text }));
    case "compacted": return note(t(COMPACT_STRINGS.mark));
    case "compact-nothing": return note(t(COMPACT_STRINGS.nothing));
    case "error": return { role: "assistant", text: splitFix(msg.text)[0], failed: true };
    case "cloned": return note(t(S.cloned, { repo: msg.text }));
    case "clone-failed": return note(t(S.cloneFailed, { repo: msg.text.split(": ")[0] }));
    case "limit": return note(msg.until ? t(S.limitResumes, { time: clock(msg.until) }) : t(S.limitStops));
    case "resumed": return note(t(S.limitResumed));
    default: return msg.text ? note(msg.text) : null;
  }
}

/** A message between two members: in the coordinator's chat only who it is from, the way to that thread. */
function relayTurn(snap: OrchestraSnapshot, m: OrchestraMember, msg: OrchestraMessage): RemoteTurn | null {
  if (msg.from === "lumo") return msg.text ? note(msg.text) : null;
  const mine = msg.from === m.id;
  const other = memberOf(snap, mine ? msg.to ?? "" : msg.from);
  const who = other?.id === COORDINATOR ? t(mine ? S.toCoordinator : S.fromCoordinator) : t(mine ? S.to : S.from, { name: nameOf(other) });
  return { role: "relay", who, text: m.id === COORDINATOR ? "" : msg.text, ...(other && m.id === COORDINATOR ? { to: other.chat } : {}) };
}

/** A member's messages as a chat's. The files it shared go under the answer that followed. */
function turnsOf(snap: OrchestraSnapshot, m: OrchestraMember): RemoteTurn[] {
  const again = retryable(m);
  const turns: RemoteTurn[] = [];
  let shared: ReplyFile[] = [];
  let asked = false;
  const hand = () => {
    if (shared.length) turns.push(note("", { made: host.made(shared) }));
    shared = [];
  };
  for (const msg of m.messages) {
    if (msg.kind === "file") {
      if (msg.file) shared = withReplyFile(shared, msg.file.path, "created");
      continue;
    }
    if (msg.kind === "assistant") {
      const own = [...shared, ...(msg.answer?.files ?? []).filter((f) => !shared.some((x) => x.path === f.path))];
      shared = [];
      const made = host.made(own);
      const text = cleanAnswer(msg.text);
      turns.push({ role: "assistant", text, ...(made.length ? { made } : {}), ...(asked && again ? { id: again } : {}), ...sentAt(msg) });
      continue;
    }
    hand();
    if (msg.kind === "user") {
      if (msg.delivered === "queued" || msg.note === "answer") continue;
      asked ||= msg.id === again;
      turns.push({
        role: "user", text: msg.text,
        ...(msg.sent?.length ? { files: host.sent(msg.sent) } : {}),
        ...(msg.id === again ? { id: msg.id } : {}), ...sentAt(msg),
      });
    } else if (msg.kind === "card" && msg.card) {
      const c = msg.card;
      turns.push({
        role: "card", id: msg.id, text: c.question, who: t(S.asks, { name: nameOf(memberOf(snap, msg.from) ?? m) }),
        card: { options: c.options.map((o, i) => ({ label: o.label, about: o.consequence, best: i === c.recommended })), ...(c.chose != null ? { chose: c.chose } : c.words ? { chose: -1 } : {}) },
      });
    } else {
      const turn = msg.kind === "relay" ? relayTurn(snap, m, msg) : noteTurn(snap, m, msg);
      if (turn) turns.push(turn);
    }
  }
  hand();
  return turns;
}

/** A member's chat as a page shows it, once `openProject` had it. */
export function projectChat(chat: string, most: number): RemoteChat | null {
  const here = at(chat);
  if (!here) return null;
  const { snap, m } = here;
  const pick = pickOf(snap, m);
  const written = live.get(chat) ?? "";
  const text = quietText(m, written) ? "" : cleanAnswer(written);
  return {
    id: chat,
    title: snap.title || t(S.untitled),
    model: host.model(pick.provider, pick.model, pick.effort),
    turns: turnsOf(snap, m).slice(-most),
    live: m.state === "working" ? { text, label: !text || paused.has(chat) ? memberLine(m) : "", stopping: stopping.has(chat) } : null,
    queued: m.messages.filter((x) => x.kind === "user" && x.delivered === "queued" && x.note !== "answer").map((x) => ({
      text: x.text, next: true, ...(x.sent?.length ? { files: x.sent.map((f) => ({ name: f.label })) } : {}),
    })),
    project: projectOf(snap, m),
  };
}

/** Where a message sent there from a device stands: with the coordinator, until the threads it set to work are done too. */
export function projectAnswer(chat: string): { title: string; busy: boolean; said: string } | null {
  const here = at(chat);
  if (!here) return null;
  const { snap, m } = here;
  const busy = (m.id === COORDINATOR ? membersOf(snap) : [m]).some((x) => x.state === "working" || x.queued > 0);
  return { title: snap.title || t(S.untitled), busy, said: cleanAnswer(m.messages.filter((x) => x.kind === "assistant").at(-1)?.text ?? "") };
}

/** The files a page may ask for in `chat`. */
export function projectFiles(chat: string): AnswerFile[] {
  return at(chat)?.m.messages.flatMap((x) => [...(x.file ? [x.file] : []), ...(x.answer?.files ?? []), ...(x.sent ?? [])].flatMap(({ path }) => (path ? { path, at: x.at } : []))) ?? [];
}

/** The providers that may play the member of `chat`. */
export function projectProviders(chat: string, ready: ReadonlySet<string> | null): ProviderDef[] {
  return orchestraProviders(State.settings, ready, memberAt(chat)?.member === COORDINATOR ? "coordinator" : "thread");
}

// ── What a device does there ──────────────────────────────────────────────────

/** `known` false: the chat is no longer there. */
export async function inProject(chat: string, does: (project: string, m: OrchestraMember, snap: OrchestraSnapshot) => unknown): Promise<boolean> {
  await openProject(chat);
  const here = at(chat);
  if (!here) return false;
  await does(here.snap.id, here.m, here.snap);
  return true;
}

export const sendToMember = (chat: string, text: string, given: { name: string; path: string }[]) =>
  inProject(chat, async (project, m) => Orchestra.send(project, m.id, text, given.length ? await chatDoor!.attach(chat, given) : undefined, undefined, true));

export const stopMember = (chat: string) => inProject(chat, (project, m) => {
  if (m.state !== "working") return;
  stopping.add(chat);
  host.changed();
  return Orchestra.stop(project, m.id);
});

export const askMemberAgain = (chat: string, message: string, text: string | null) =>
  inProject(chat, (project, m) => Orchestra.retry(project, m.id, message, text ?? undefined, true));

/** An option of a question picked there; false when it was answered meanwhile. */
export async function chooseFor(chat: string, message: string, choice: number): Promise<boolean> {
  await openProject(chat);
  const here = at(chat);
  const card = here && openCards(here.m).find((x) => x.id === message);
  if (!card?.card?.options[choice]) return false;
  await Orchestra.answer(here!.snap.id, here!.m.id, message, choice, true);
  return true;
}

export const setMemberModel = (chat: string, pick: OrchestraPick) => inProject(chat, async (project, m) => {
  const next = await Orchestra.setPick(project, m.id, { ...pick, effort: pick.effort || "" });
  if (next) take(next);
});

export const renameProject = (chat: string, title: string) => inProject(chat, (project) => Orchestra.rename(project, title));

// ── A new one ─────────────────────────────────────────────────────────────────

type Role = "coordinator" | "thread";
/** Who plays `role` in the next project: as in the last one made. */
const nextPick = (role: Role) => resolvePick(State.settings[role === "coordinator" ? "orchestraCoordinator" : "orchestraThread"], State.settings, readyProviders, role);

export async function newProject(): Promise<RemoteNewProject> {
  const model = (role: Role) => {
    const p = nextPick(role);
    return host.model(p.provider, p.model, p.effort);
  };
  return {
    coordinator: model("coordinator"), thread: model("thread"),
    led: agyLed({ provider: "antigravity-cli", model: "", effort: "" }),
    github: (await Bridge.secretPresent("github-token").catch(() => false)) === true,
  };
}

/** The user's GitHub repositories, as New project on the PC offers them. */
export async function projectRepos(): Promise<RemoteRepos> {
  const all = await Orchestra.repoNames();
  return { repos: (Array.isArray(all) ? all : []).map((r) => ({ name: r.name, ...(r.private ? { private: true } : {}) })) };
}

/** Makes a project, and says its coordinator's chat. Its folder is its own: a device never names one. */
export async function createProject(asked: { title: string; goal: string; repos: string[]; coordinator: OrchestraPick | null; thread: OrchestraPick | null }): Promise<string | null> {
  const [coordinator, thread] = (["coordinator", "thread"] as const).map((role) => {
    const pick = asked[role];
    return pick && orchestraAllowed(pick.provider, role) ? pick : nextPick(role);
  });
  const snap = await Orchestra.create({ title: asked.title, icon: "", color: "", goal: asked.goal, folder: "", repos: asked.repos, coordinator, thread, resume: true });
  if (!snap) return null;
  // The next one starts from these models.
  State.settings = { ...State.settings, orchestraCoordinator: coordinator, orchestraThread: thread };
  saveSettings();
  take(snap);
  summaries = [...summaries.filter((p) => p.id !== snap.id), summaryOf(snap)];
  host.changed();
  return chatOf(snap.id, COORDINATOR);
}

// ── What changes ──────────────────────────────────────────────────────────────

/** `snap` is the project now. */
function take(snap: OrchestraSnapshot) {
  const before = snaps.get(snap.id);
  snaps.set(snap.id, snap);
  for (const m of membersOf(snap)) {
    const answers = (x: OrchestraMember | undefined) => x?.messages.filter((y) => y.kind === "assistant").length ?? 0;
    if (m.state !== "working" || (before && answers(m) > answers(memberByChat(before, m.chat)))) for (const map of [live, acts]) map.delete(m.chat);
    if (m.state !== "working") for (const set of [paused, stopping]) set.delete(m.chat);
  }
}

/** The files a member's turn made go with its answer, unless the projects view has that project and does it. */
function keepFiles(snap: OrchestraSnapshot) {
  const theirs = chatDoor?.projectOnScreen() === snap.id;
  for (const m of membersOf(snap)) {
    const turn = files.get(m.chat);
    const answer = turn && m.messages.filter((x) => x.kind === "assistant" && x.at >= turn.since).at(-1);
    // Over with no answer: nothing to show them under.
    if (!answer && m.state === "working") continue;
    files.delete(m.chat);
    if (!turn || !answer || theirs || answer.answer?.files?.length) continue;
    answer.answer = { ...answer.answer, files: turn.made };
    void Orchestra.keepAnswer(snap.id, m.id, answer.id, { files: turn.made }).catch(() => {});
  }
}

function questions(snap: OrchestraSnapshot) {
  const open = new Map(membersOf(snap).flatMap((m) => openCards(m).map((c): [string, OrchestraMember] => [c.id, m])));
  for (const m of membersOf(snap)) {
    for (const c of m.messages) {
      if (c.kind !== "card") continue;
      const tag = `card-${snap.id}-${c.id}`;
      if (!open.has(c.id)) {
        if (told.delete(tag)) host.asks(tag, false, "", "", "");
      } else if (c.at >= started && !told.has(tag)) {
        told.add(tag);
        host.asks(tag, true, m.id === COORDINATOR ? snap.title || t(S.untitled) : m.title, c.card!.question, m.chat);
      }
    }
  }
}

export function followProjects(lent: Host) {
  host = lent;
  const on = () => State.settings.remoteOn;
  void Orchestra.onUpdate((snap) => {
    if (!snap || typeof snap.id !== "string" || !on()) return;
    keepFiles(snap);
    questions(snap);
    const row = summaryOf(snap, (m) => openCards(m).length > 0);
    summaries = [...summaries.filter((p) => p.id !== row.id), row];
    if (snaps.has(snap.id)) take(snap);
    host.changed();
  });
  // The files of a turn, whether a page is open or not: they show under its answer when one opens.
  void onEvent<ChatFileEvent>("chat-file", ({ chat, kind, path }) => {
    if (kind === "read" || !isProjectChat(chat) || !on()) return;
    const turn = files.get(chat);
    files.set(chat, { made: withReplyFile(turn?.made ?? [], path, kind), since: turn?.since ?? Date.now() });
  });
  void onEvent<{ chat: string; text: string }>("chat-delta", ({ chat, text }) => {
    if (!text || !at(chat)) return;
    live.set(chat, text);
    paused.delete(chat);
    host.changed();
  });
  void onEvent<{ chat: string; activity: ChatActivity }>("chat-activity", ({ chat, activity }) => {
    if (!activity || !at(chat)) return;
    acts.set(chat, activity);
    if (live.has(chat)) paused.add(chat);
    host.changed();
  });
}

/** Forgets all of it (tests). */
export function forgetProjects() {
  summaries = [];
  listedAt = -Infinity;
  for (const kept of [snaps, live, acts, files, paused, stopping, told]) kept.clear();
}
