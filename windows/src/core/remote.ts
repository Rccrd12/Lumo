// What this PC and the page of another device (Settings → Other devices) tell
// each other: the island answers and publishes these (island/remote.ts), the
// page on a phone, a tablet or another computer shows them (src/remote/).
// Between the two is the server in remote/ (crate lumo-remote), which passes
// them on as they are.

import type { ComputerStep } from "./computer-use";

/** What the page shows whole when it opens, then again each time it changes. */
export interface RemoteHome {
  /** The requests waiting for the user, the one on the island's card first. */
  requests: RemoteRequest[];
  /** The agents' sessions at work. */
  working: RemoteWork[];
  /** The chats, the newest first. */
  chats: RemoteChatRow[];
  /** The model a new chat starts with. */
  model: RemoteModel;
}

/** One agent's session at work, as a row of the home. */
export interface RemoteWork {
  id: string;
  name: string;
  /** Whose it is, when the name doesn't say. */
  aside: string;
  color: string;
  line: string;
  /** "4/5": how far it is, when it says. */
  count: string;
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
  /** Where its session works. */
  folder: string;
  /** The files that session changed so far, the newest first. */
  changes: { name: string; added: number; removed: number; created?: boolean }[];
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
}

/** One message of a chat. */
export interface RemoteTurn {
  role: "user" | "assistant";
  /** Its text, in Markdown. */
  text: string;
  /** The files that went with a question. */
  files?: RemoteFile[];
  /** Cut short by Stop. */
  stopped?: boolean;
  /** No answer: `text` says what went wrong. */
  failed?: boolean;
  /** The problem said under an answer. */
  warning?: string;
}

export interface RemoteChat {
  id: string;
  title: string;
  /** Who answers it. */
  model: RemoteModel;
  turns: RemoteTurn[];
  /** The answer being written; null when none is. */
  live: RemoteLive | null;
  /** The messages the answer being written hasn't read. */
  queued: RemoteQueued[];
  /** Asked from a device, it is using the computer. */
  computer?: RemoteComputer;
}

/** The work on the PC's screen of a chat asked from a device, which sees it live (src/remote/screen.ts). */
export interface RemoteComputer {
  /** Who is at it, by name and colour. */
  agent: string;
  color: string;
  /** Paused by who is at the PC: the screen is theirs meanwhile, and isn't shown. */
  paused: boolean;
  /** Its plan. */
  steps: ComputerStep[];
  /** What it says of its plan, or "". */
  says: string;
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

/** The page's first event: the home, and the chat it looks at if it still is there. */
export interface RemoteWhole {
  home: RemoteHome;
  chat: RemoteChat | null;
}

/** The providers of the page's model list, then one provider's models. */
export interface RemoteProviders {
  providers: { id: string; name: string; color: string }[];
}
export interface RemoteModels {
  models: { id: string; name: string; older?: boolean; missing?: string; levels?: RemoteLevel[] }[];
}
/** The efforts of one model, for a local server's, which is asked about each. */
export interface RemoteLevels {
  levels: RemoteLevel[];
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
