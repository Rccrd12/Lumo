// What this PC and the page of another device (Settings → Other devices) tell
// each other: the island answers and publishes these (island/remote.ts), the
// page on a phone, a tablet or another computer shows them (src/remote/).
// Between the two is the server in remote/ (crate lumo-remote), which passes
// them on as they are.

import type { ChatPermissions } from "./chats";
import type { ComputerStep } from "./computer-use";
import type { PlanKind } from "./plan";

/** What the page shows whole when it opens, then again each time it changes. */
export interface RemoteHome {
  /** The requests waiting for the user, the one on the island's card first. */
  requests: RemoteRequest[];
  /** The agents' sessions at work. */
  working: RemoteWork[];
  /** Those that ended a short while ago, the newest first. */
  ended: RemoteWork[];
  /** The projects, the newest first. */
  projects: RemoteProjectRow[];
  /** The chats, the newest first. */
  chats: RemoteChatRow[];
  /** The model a new chat starts with. */
  model: RemoteModel;
  /** What a new chat may do without asking. */
  permissions?: ChatPermissions;
  /** The plans whose use the PC's home shows too. */
  usage?: RemoteUsage[];
}

/** How much of a plan is used (core/plan.ts). */
export interface RemoteUsage {
  id: PlanKind;
  name: string;
  /** `group`: the models a limit is for, when the plan has more than one. */
  limits: { group?: string; weekly: boolean; usedPct: number; resetsAt: number; low?: true }[];
  /** It can be asked again from here: it is being asked now, or why the last time brought nothing. Absent: it can't. */
  refresh?: { busy?: true; problem?: string };
}

/** One agent's session, as a row of the home. */
export interface RemoteWork {
  id: string;
  name: string;
  /** Whose it is, when the name doesn't say. */
  aside: string;
  color: string;
  line: string;
  /** "4/5": how far it is, when it says. */
  count: string;
  /** When it ended (epoch ms). */
  at?: number;
  /** It ended on an error. */
  failed?: boolean;
  /** It sends no notifications. */
  muted?: true;
}

/** An agent's session opened: what it did so far, and what it says at the end. */
export interface RemoteAgent extends RemoteWork {
  /** Where it works. */
  folder: string;
  state: "working" | "waiting" | "done" | "failed";
  plan: RemotePlan;
  /** Its steps, the newest last. `more`: what a step's line cuts short. `at`: when it came. */
  steps: { text: string; more?: string; code?: string; at?: number }[];
  /** How many steps came before those: the island keeps the last ones only. */
  before: number;
  /** The files it changed, the newest first. */
  changes: RemoteChange[];
  /** Its last words, in Markdown, or what went wrong. */
  says: string;
}

/** A file a session changed. */
export interface RemoteChange {
  name: string;
  added: number;
  removed: number;
  created?: boolean;
}

/** A project, as a row of the home. `id` is its coordinator's chat: a tap opens it. */
export interface RemoteProjectRow {
  id: string;
  title: string;
  color: string;
  line: string;
  /** "3/8": its plan. */
  count: string;
  dot: "waiting" | "working" | null;
  /** None of its chats sends notifications. */
  muted?: true;
}

export interface RemoteChatRow {
  id: string;
  title: string;
  /** Epoch ms of its last answer. */
  at: number;
  color: string;
  /** What it is doing or waiting for, else its model. */
  line: string;
  /** Its dot (core/chat-marks.ts), when there is something to know. */
  dot: "waiting" | "working" | "error" | "unread" | null;
  /** It sends no notifications. */
  muted?: true;
}

export interface RemoteModel {
  provider: string;
  /** Its id, "" when the provider has none picked. */
  model: string;
  /** As it is shown: "Opus 5.6", "Qwen4-35B-A3B". */
  name: string;
  color: string;
  /** How hard it thinks: "high", "" for its own; and in words, "High", where it can be picked. */
  effort?: string;
  effortName?: string;
}

/** One of a model's efforts: "" is its own. */
export interface RemoteLevel {
  id: string;
  name: string;
  /** Antigravity CLI has a model for each. */
  model?: string;
}

export interface RemoteQuestion {
  question: string;
  options: { label: string; description?: string }[];
  multiSelect?: boolean;
}

/** An email an AI wants to send, whole: a device sends it only as it reads it there. */
export interface RemoteEmail {
  from: string;
  to: string[];
  cc: string[];
  subject: string;
  body: string;
  /** What is attached: its name and "182 KB". */
  files: { name: string; size: string }[];
}

/** A request of an agent, as its card on the island says it. */
export interface RemoteRequest {
  id: string;
  /** The project or the agent that asks, and whose agent it is. */
  name: string;
  aside: string;
  color: string;
  /** The chat it comes from, when one of Lumo's own asks; else "". */
  chat: string;
  /** What it asks, in Lumo's words: "Can I run this?". */
  title: string;
  /** The agent that asks, whose session a tap opens; "" for a chat's. */
  agent: string;
  /** Where its session works. */
  folder: string;
  /** The files that session changed so far, the newest first. */
  changes: RemoteChange[];
  /** The tool ("Bash"), "" when `command` says it all. */
  tool: string;
  /** The whole of what is asked: a command, a file, an address. */
  command: string;
  /** Its end, when the middle was taken out because it was too long. */
  tail: string;
  /** What it is for, or what it does. */
  about: string;
  /** Said in amber: part of it isn't shown, or it reaches the internet. */
  warning: string;
  /** The lines a file tool adds and removes. */
  edit: { added: number; removed: number } | null;
  /** The steps of a plan that asks to start. */
  plan: string[];
  questions: RemoteQuestion[];
  email?: RemoteEmail;
  /** What can be answered here besides Deny. */
  allow: boolean;
  /** "Allow for this session" (or this chat), in words; "" when it isn't offered. */
  always: string;
  /** A plan's "let it edit files without asking". */
  edits: boolean;
  /** Only on the PC: a click on its screen. */
  onlyHere: boolean;
}

/** A file that went with a question. */
export interface RemoteFile {
  name: string;
  /** A small picture of it (a data URL), when it is one. */
  thumb?: string;
  /** What the page asks for it by, as for an answer's (RemoteMade), while the PC has it; and its bytes. */
  id?: string;
  size?: number;
}

/**
 * A file an answer made or changed. The page asks for it by `id`, which stays
 * the same file's for good; where it is on the PC is never said.
 */
export interface RemoteMade {
  id: string;
  name: string;
  kind: "created" | "edited";
  /** In bytes; null when it is no longer there. */
  size: number | null;
}

/** A question a project puts to the user, with its options. */
export interface RemoteCard {
  options: { label: string; about: string; best: boolean }[];
  /** The option picked; -1 when it was closed by a message instead. */
  chose?: number;
}

/** The steps an AI said it follows, and where each stands. */
export type RemotePlan = { text: string; status: "pending" | "active" | "done" }[];

/** One message of a chat. */
export interface RemoteTurn {
  /** Only in a project: "relay", a message between its members; "card", a question; "note", a line of Lumo's. */
  role: "user" | "assistant" | "relay" | "card" | "note";
  /** Its text, in Markdown. */
  text: string;
  /** The files that went with a question. */
  files?: RemoteFile[];
  /** The files the answer made or changed. */
  made?: RemoteMade[];
  /** Its name in the chat, for a question that can be asked again or a card that can be answered; on an answer, its question's. */
  id?: string;
  /** Who it is from or to ("From the coordinator"). */
  who?: string;
  /** The project's chat a tap on it opens. */
  to?: string;
  card?: RemoteCard;
  /** Cut short by Stop. */
  stopped?: boolean;
  /** No answer: `text` says what went wrong. */
  failed?: boolean;
  /** The problem said under an answer. */
  warning?: string;
  /** When it was sent, or the answer came. */
  at?: number;
}

export interface RemoteChat {
  id: string;
  title: string;
  /** Who answers it. */
  model: RemoteModel;
  /** What it may do without asking (the shield); a project's chats have none. */
  permissions?: ChatPermissions;
  turns: RemoteTurn[];
  /** The answer being written; null when none is. */
  live: RemoteLive | null;
  /** The messages the answer being written hasn't read. */
  queued: RemoteQueued[];
  /** Asked from a device, it is using the computer. */
  computer?: RemoteComputer;
  /** The plan its AI follows, or the last one it followed. */
  plan?: RemotePlan;
  /** The project it is a chat of. */
  project?: RemoteProject;
}

/** A project's chats: the coordinator's first, then its threads'. */
export interface RemoteProject {
  members: { chat: string; name: string; color: string; line: string; state: "waiting" | "working" | "done" | "failed" | "idle" }[];
  plan: RemotePlan;
  /** Why the chat on screen can't be written to, or "". */
  locked: string;
}

/** The work on the PC's screen of a chat asked from a device, which sees it live (src/remote/screen.ts). */
export interface RemoteComputer {
  /** Who is at it, by name and colour. */
  agent: string;
  color: string;
  /** Paused by who is at the PC: the screen is theirs meanwhile, and isn't shown. */
  paused: boolean;
  /** Paused from a device: the screen stays on, and a device resumes it. */
  held?: boolean;
  /** Its plan. */
  steps: ComputerStep[];
  /** What it says of its plan, or "". */
  says: string;
  /** The look of its mouse picked in the wardrobe; none: the dark arrow. */
  cursor?: string;
}

export interface RemoteQueued {
  text: string;
  files?: RemoteFile[];
  /** Read at the next step, without waiting for the answer to end. */
  next?: boolean;
}

export interface RemoteLive {
  /** The text so far. */
  text: string;
  /** What it is doing, when it isn't writing ("Reading notes.md…"). */
  label: string;
  /** Stop was pressed. */
  stopping: boolean;
}

/** A chat's answer went on: `text` from its character `at` is `add` now. */
export interface RemoteStep {
  chat: string;
  at: number;
  add: string;
  label: string;
  stopping: boolean;
}

/** The page's first event: the home, and the chat or the agent it looks at if it still is there. */
export interface RemoteWhole {
  home: RemoteHome;
  chat: RemoteChat | null;
  agent?: RemoteAgent | null;
}

/** What a page looks at when it is an agent, not a chat: said to the PC in the chat's place. */
const AGENT = "agent:";
export const agentPlace = (id: string) => AGENT + id;
/** The agent `place` is, or null for a chat. */
export const agentAt = (place: string) => (place.startsWith(AGENT) ? place.slice(AGENT.length) : null);

/** The chats a search found, the newest first: where the words are, and them in it. */
export interface RemoteHits {
  hits: { id: string; line: string; match: [number, number] }[];
}

/**
 * The name `path` has for the devices: the same each time, and nothing of the
 * path can be read in it (128 bits, cyrb53's mixing twice).
 */
export function madeId(path: string): string {
  const text = path.trim().replace(/\//g, "\\").toLowerCase();
  const half = (seed: number) => {
    let a = 0xdeadbeef ^ seed;
    let b = 0x41c6ce57 ^ seed;
    for (let i = 0; i < text.length; i++) {
      const c = text.charCodeAt(i);
      a = Math.imul(a ^ c, 2654435761);
      b = Math.imul(b ^ c, 1597334677);
    }
    a = Math.imul(a ^ (a >>> 16), 2246822507) ^ Math.imul(b ^ (b >>> 13), 3266489909);
    b = Math.imul(b ^ (b >>> 16), 2246822507) ^ Math.imul(a ^ (a >>> 13), 3266489909);
    return [a, b].map((n) => (n >>> 0).toString(16).padStart(8, "0")).join("");
  };
  return half(1) + half(2);
}

/** The providers of the page's model list, then one provider's models. */
export interface RemoteProviders {
  providers: { id: string; name: string; color: string }[];
}
export interface RemoteModels {
  models: { id: string; name: string; older?: boolean; missing?: string; levels?: RemoteLevel[] }[];
}
/** What a new project starts from, as New project on the PC does. */
export interface RemoteNewProject {
  coordinator: RemoteModel;
  thread: RemoteModel;
  /** Antigravity CLI as the coordinator carries out the threads too: they take no model. */
  led: boolean;
  /** GitHub is connected: its repositories can be put in the project. */
  github: boolean;
}
export interface RemoteRepos {
  repos: { name: string; private?: boolean }[];
}
/** Whose models are asked for (`models`) before there is a project: its coordinator's, or its threads'. */
export const newMember = (role: "coordinator" | "thread") => `orch-new-m-${role === "coordinator" ? role : "t1"}`;

/** The efforts of one model, for a local server's, which is asked about each. */
export interface RemoteLevels {
  levels: RemoteLevel[];
}

// ── With the PC off ───────────────────────────────────────────────────────────
//
// A device that keeps the chats (Settings → Other devices → Chat with the PC
// off) has them whole, with their files, and asks an AI by itself.

/** What a device keeps, asked each time the chats change. */
export interface RemoteKeep {
  /** The chats, the newest first; `was` is another once the chat is, "" while it is being answered. */
  chats: { id: string; was: string }[];
  /** Who can answer there, each with its models. */
  providers: KeptProvider[];
  /** The keys made for the devices, by provider. */
  keys: Record<string, string>;
  /** Lumo's instructions for the AI. */
  system: string;
  /** The keys open only after the device's Face ID, fingerprint or Windows Hello. */
  confirm: boolean;
}

export interface KeptProvider {
  id: string;
  name: string;
  color: string;
  /** The model a chat starts on. */
  first: string;
  models: RemoteModels["models"];
}

export interface KeptFile extends RemoteFile {
  /** Selected text that went with the question. */
  text?: string;
}

export interface KeptTurn extends RemoteTurn {
  role: "user" | "assistant";
  /** What the conversation holds for it, when it isn't `text`. */
  kept?: string;
  files?: KeptFile[];
}

/** A chat whole, as a device keeps it. */
export interface KeptChat {
  id: string;
  title: string;
  /** When it was last saved on the PC (epoch ms). */
  at: number;
  model: RemoteModel;
  turns: KeptTurn[];
  /** /compact: `summary` stands for the first `upto` turns. */
  compact?: { upto: number; summary: string };
}

/** What was said on the device, for its chat on the PC (core/chat-merge.ts FromDevice). */
export interface RemoteMerge {
  chat: string;
  as: string;
  from: { turns: number; at: number } | null;
  turns: {
    role: "user" | "assistant"; text: string; at: number; stopped?: boolean;
    files?: { file: string; thumb?: string }[];
    /** The files an answer made there. */
    made?: { file: string; kind: RemoteMade["kind"] }[];
  }[];
  on: { provider: string; model: string; effort?: string; picked: boolean };
}

/** From `before` to `now`, as the shortest step: what they share at the start isn't sent again. */
export function stepOf(chat: string, before: string, now: RemoteLive): RemoteStep {
  let at = 0;
  const most = Math.min(before.length, now.text.length);
  if (now.text.startsWith(before)) at = before.length;
  else while (at < most && before[at] === now.text[at]) at++;
  // Never between the two halves of a character.
  if (at > 0 && at < now.text.length && /[\udc00-\udfff]/.test(now.text[at])) at--;
  return { chat, at, add: now.text.slice(at), label: now.label, stopping: now.stopping };
}

/** `live` after `step`; null when the page missed something and has to ask for the whole again. */
export function afterStep(live: RemoteLive | null, step: RemoteStep): RemoteLive | null {
  const text = live?.text ?? "";
  if (step.at > text.length) return null;
  return { text: text.slice(0, step.at) + step.add, label: step.label, stopping: step.stopping };
}
