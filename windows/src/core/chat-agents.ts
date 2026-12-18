// The agents a chat's answer started, and the chat's sign of life (concept:
// concepts/sotto-agenti). Pure, so it can be tested without a webview: the
// chat (views/chat.ts) feeds it the `chat-agent` and `chat-signal` events
// (chat_agents.rs) and draws what it holds (views/agents-card.ts).
//
// A CLI that answers in the chat (Claude Code above all) can start agents of
// its own, often in the background: its turn ends, the dots go, and the chat
// looked finished while eight agents worked. Each one is now a row, kept per
// chat, in the batch of the answer that started it. And for every provider,
// the time of the last sign of life tells "working" from "stuck": past a
// threshold that depends on who answers and what it is doing, the row or the
// typing line says "no signal for 6 min" (`stallOf`). Waiting for the user's
// permission is never stuck: it says so instead.

import type { AgentWebTab, AgentWebTabs, ChatActivity, ChatAgent, ChatAgentEvent, ChatSignalEvent } from "./bridge";
import type { AskQuote, SavedAgent, SavedTalk, SavedTurn } from "./chats";
import type { AgentsPeek } from "./compact";
import { isApiProvider, isCliProvider, usesLumoTools } from "./providers";
import { N_, t, tn } from "../i18n/i18n";

// ── Thresholds ────────────────────────────────────────────────────────────────

/**
 * A CLI's agent with no news for this long (s), and no command of its at
 * work, is said to give no sign (concepts/segnale-agenti): silent for a few
 * minutes, it is most often writing its answer or a long file.
 */
export const AGENT_STALL_S = 600;
/** Claude Code's own limit on one command (its Bash tool, in minutes): the warning says it. */
export const COMMAND_LIMIT_MIN = 10;
/** An agent's command at work this long (s), past that limit with a margin, is said. */
export const COMMAND_STALL_S = 720;
/** An agent silent this long (s) with no command and no call waiting is said to write. */
export const WRITING_AFTER_S = 60;
/** No word at all from a CLI that beats (Claude Code) for this long (s): it no longer answers. */
export const CLI_LOST_S = 180;
/** A retry still said this long (ms) after it was due: its news was missed, it is at work again. */
const RETRY_STALE_MS = 120_000;
/** A provider called by its API (Anthropic, OpenAI, Google, OpenRouter) streams all along. */
export const CLOUD_STALL_S = 45;
/** A local model writing or calling its tools sends something every moment… */
export const LOCAL_STREAM_STALL_S = 20;
/** …but starting its server, loading the model or reading a long prompt takes its time. */
export const LOCAL_START_STALL_S = 90;
/** A CLI thinking between its tools. */
export const CLI_STALL_S = 120;
/** A CLI running a command, a sub-task or a tool: slow ones are common. */
export const CLI_TOOL_STALL_S = 300;
/**
 * CLIs that say nothing while their model writes a step: Antigravity CLI
 * streams only the text of its answers, never its thinking nor a tool call
 * being written. A long file, or Orchestrator's executor writing its next
 * change, is minutes of tokens with no word, so its silence counts as a
 * tool's (CLI_TOOL_STALL_S), not a CLI's thinking.
 */
const CLI_QUIET_WRITERS = new Set(["antigravity-cli"]);

/**
 * What a local model's agent does between two steps (local_chat.rs
 * agent_doing): reads the prompt, reasons, writes a call. Its row says it
 * now, but it is none of its steps.
 */
const PASSING = new Set(["prompt", "reasoning", "calling"]);

/** The steps kept per agent, newest first, for its open row. */
export const MAX_AGENT_STEPS = 5;
/** The agents kept with a saved answer. */
export const MAX_SAVED_AGENTS = 24;

/** What a local model does before its first word: slow, but alive (a retry reads the prompt again). */
const LOCAL_STARTING = new Set(["starting", "reloading", "loading", "prompt", "retry"]);
/** What a CLI does that can rightly last minutes without a word. */
const CLI_LONG = new Set(["command", "subtask", "agents", "tool", "calling"]);

// ── The store ─────────────────────────────────────────────────────────────────

/** One thing an agent did, as its `now` said, and when. */
export interface AgentStep {
  now: ChatActivity;
  at: number;
}

/** One agent as the island keeps it: its last whole state, what it did lately. */
export interface AgentEntry {
  row: ChatAgent;
  /** Newest first, at most MAX_AGENT_STEPS. */
  steps: AgentStep[];
  /** The user said Wait: no warning about it before then (epoch ms). */
  snoozedUntil?: number;
  /** The last word of any kind from its CLI (`chat-signal`, epoch ms): only a CLI's that beats. */
  cliAt?: number;
}

/**
 * The agents one answer started, shown together under it. `anchor` is that
 * answer's place among the chat's answers (failed ones not counted), 0 first:
 * the answer being written when it is past the last one.
 */
export interface AgentBatch {
  anchor: number;
  ids: string[];
  /** Resume was sent for its agents that stopped halfway. */
  resumed?: boolean;
  /** Its answer is over and a new one began: no agent joins it any more (`sealAgents`). */
  sealed?: boolean;
}

/** Everything known of one chat's agents and sign of life. */
export interface ChatAgents {
  rows: Map<string, AgentEntry>;
  batches: AgentBatch[];
  /** The last sign of life of the chat's answer, or of any of its agents (epoch ms); 0 for none. */
  lastSignalAt: number;
  /** The answer waits for the user: a permission card is up. */
  waiting: "permission" | null;
  /** Agents of answers the user took back (an edited question, `rewindAgents`): their late news is ignored. */
  dropped?: Set<string>;
  /** The messages the chat's CLI sent its agents, oldest first: a "Talking to …" box each, under its answer. */
  talks: TalkEntry[];
  /** The last `chat-signal` (epoch ms): its CLI said something, about any of its agents or none. */
  cliAt?: number;
}

/** A message the CLI sent one of its agents (`ChatAgent.talk`), under the answer `anchor`. */
export interface TalkEntry {
  call: string;
  agentId: string;
  /** The agent's title when it was sent. */
  title: string;
  anchor: number;
  message: string;
  sentAt: number;
  reply?: string;
  repliedAt?: number;
  failed?: string;
  /** Its agent was stopped before it answered. */
  stopped?: boolean;
  /** From a chat saved before it was answered: its answer will never come. */
  stale?: boolean;
}

/** The talks kept per chat. */
export const MAX_TALKS = 40;

/** Every chat's, by chat id. */
export type AgentStore = Map<string, ChatAgents>;

/** The chats the user deleted, by store (`forgetChat`): late news of theirs is ignored, never a chat again. */
const deletedChats = new WeakMap<AgentStore, Set<string>>();

/** The chat `chat` was deleted. */
function isDeleted(store: AgentStore, chat: string): boolean {
  return deletedChats.get(store)?.has(chat) ?? false;
}

export function newAgentStore(): AgentStore {
  return new Map();
}

/** The chat's agents, made the first time. */
export function chatAgentsOf(store: AgentStore, chat: string): ChatAgents {
  let c = store.get(chat);
  if (!c) {
    c = { rows: new Map(), batches: [], lastSignalAt: 0, waiting: null, talks: [] };
    store.set(chat, c);
  }
  return c;
}

/** Done, failed and stopped never change again. */
export function isFinal(state: ChatAgent["state"]): boolean {
  return state === "done" || state === "failed" || state === "stopped";
}

/** The agents of a chat still at work (or waiting). */
export function openCount(c: ChatAgents | undefined): number {
  if (!c) return 0;
  let n = 0;
  for (const e of c.rows.values()) if (!isFinal(e.row.state)) n++;
  return n;
}

function sameActivity(a: ChatActivity | undefined, b: ChatActivity | undefined): boolean {
  return !!a && !!b && a.kind === b.kind && a.detail === b.detail;
}

/**
 * A `chat-agent` event: the agent's whole state, which replaces what was
 * known. One that already ended keeps its end (a late event never brings it
 * back), unless a message took it up again (a higher `round`); an event of
 * an earlier round is late. A new one joins the batch of its answer `anchor`
 * (asked only then, when a function): agents started together, or between
 * two turns under the same answer, share a card; one a later answer started
 * has a card of its own under that answer, even while an earlier answer's
 * agents still work. Its talk (a message its CLI, or the user, sent it)
 * joins the chat's talks, under `talkAnchor` when given. True when something changed.
 */
export function applyAgent(store: AgentStore, ev: ChatAgentEvent, anchor: number | (() => number), talkAnchor?: () => number): boolean {
  const agent = ev?.agent;
  if (!ev?.chat || !agent?.id || isDeleted(store, ev.chat)) return false;
  const c = chatAgentsOf(store, ev.chat);
  if (c.dropped?.has(agent.id)) return false;
  const known = c.rows.get(agent.id);
  const round = agent.round ?? 0;
  const knownRound = known?.row.round ?? 0;
  if (known && (round < knownRound || (round === knownRound && isFinal(known.row.state) && !isFinal(agent.state)))) return false;
  const entry: AgentEntry = known ?? { row: agent, steps: [] };
  // Worked out only when needed: the chat may have to be read from Past chats.
  const at = () => (typeof anchor === "function" ? (anchor = anchor()) : anchor);
  if (agent.talk) noteTalk(c, agent, talkAnchor ?? at);
  if (!known) {
    const anchor = at();
    // Started by one of the chat's agents: on its starter's card, wherever that is.
    let mine = agent.parent ? c.batches.find((b) => b.ids.includes(agent.parent!)) : undefined;
    for (let i = c.batches.length - 1; i >= 0 && !mine; i--) if (c.batches[i].anchor === anchor && !c.batches[i].sealed) mine = c.batches[i];
    if (mine) mine.ids.push(agent.id);
    else c.batches.push({ anchor, ids: [agent.id] });
    c.rows.set(agent.id, entry);
  }
  entry.row = agent;
  // News of it is a word of its CLI's.
  entry.cliAt = Math.max(entry.cliAt ?? 0, c.cliAt ?? 0, agent.lastSignalAt || 0) || undefined;
  if (agent.now && !PASSING.has(agent.now.kind) && !sameActivity(entry.steps[0]?.now, agent.now)) {
    entry.steps = [{ now: agent.now, at: agent.lastSignalAt || Date.now() }, ...entry.steps].slice(0, MAX_AGENT_STEPS);
  }
  c.lastSignalAt = Math.max(c.lastSignalAt, agent.lastSignalAt || 0);
  return true;
}

/**
 * A new answer of `chat` begins: the agents it starts get a card of their
 * own, even where the answer before failed and so shares its place among
 * the answers (anchor).
 */
export function sealAgents(store: AgentStore, chat: string) {
  for (const b of store.get(chat)?.batches ?? []) b.sealed = true;
}

/** The talk an agent's row carries, added to the chat's talks or brought up to date. */
function noteTalk(c: ChatAgents, agent: ChatAgent, anchor: () => number) {
  const talk = agent.talk!;
  const known = c.talks.find((x) => x.call === talk.call);
  if (known) {
    known.reply = talk.reply;
    known.repliedAt = talk.repliedAt;
    known.failed = talk.failed;
    known.stopped = talk.stopped;
    return;
  }
  c.talks.push({
    call: talk.call, agentId: agent.id, title: agent.title, anchor: anchor(), message: talk.message, sentAt: talk.sentAt,
    reply: talk.reply, repliedAt: talk.repliedAt, failed: talk.failed, stopped: talk.stopped,
  });
  if (c.talks.length > MAX_TALKS) c.talks.splice(0, c.talks.length - MAX_TALKS);
}

/** A talk still waiting for its agent's answer. */
export function talkWaits(talk: { reply?: string; failed?: string; stopped?: boolean; stale?: boolean }): boolean {
  return !talk.reply && !talk.failed && !talk.stopped && !talk.stale;
}

/** The newest talk of the chat still waiting for its answer, if any. */
export function waitingTalk(c: ChatAgents | undefined): TalkEntry | undefined {
  for (let i = (c?.talks.length ?? 0) - 1; i >= 0; i--) if (talkWaits(c!.talks[i])) return c!.talks[i];
  return undefined;
}

// ── Ask ───────────────────────────────────────────────────────────────────────
//
// Ask on an agent's row puts it over the field, as a quote (WhatsApp's
// Reply); what is typed then goes to the chat's CLI with what it takes to
// pass it on to that agent (Claude Code's SendMessage), and the CLI's
// message and the agent's answer show in a "Talking to …" box.

/** Whether the chat can pass this agent a message: its CLI said so (Claude Code with SendMessage, still running). */
export function askable(e: AgentEntry | undefined): boolean {
  // Claude Code never takes up an agent it stopped (its SendMessage says success:false).
  return !!e?.row.canAsk && !(e.row.source === "claude-code" && e.row.state === "stopped");
}

/**
 * What goes to the CLI for a question asked of one agent: pass it on with
 * SendMessage, and say what came back. English, as toolAsk: it is for the AI,
 * which answers in the user's language. Of an agent with no sign of life, or
 * one that ended, the CLI is told to look at what it did when no answer comes.
 */
export function agentAsk(q: AskQuote, question: string, provider = "claude-code"): string {
  const to = JSON.stringify(q.agentId);
  const how = provider === "antigravity-cli"
    ? `send_message (Recipient: ${to})`
    : `SendMessage (to: ${to})`;
  let ask = `My question below is for your agent "${q.title}" (agentId: ${q.agentId}). Send it to that agent with ${how}, then tell me its answer.`;
  if (q.look === "stalled") ask += " It has given no sign of life for a while: if it does not answer, look at what it did last and tell me why it is stuck.";
  else if (q.look === "done" || q.look === "failed") ask += " It had ended: the message takes it up again.";
  return `${ask}\n\n${question}`;
}

/** A `chat-signal` event: the answer moved, and maybe started or stopped waiting. True when that changes what shows. */
export function applySignal(store: AgentStore, ev: ChatSignalEvent): boolean {
  if (!ev?.chat || isDeleted(store, ev.chat)) return false;
  const c = chatAgentsOf(store, ev.chat);
  let changed = false;
  if (typeof ev.at === "number" && ev.at > c.lastSignalAt) {
    c.lastSignalAt = ev.at;
    changed = true;
  }
  // Its CLI said something: none of its agents is lost with it.
  if (typeof ev.at === "number" && ev.at > (c.cliAt ?? 0)) {
    c.cliAt = ev.at;
    for (const e of c.rows.values()) if (!isFinal(e.row.state) && ev.at > (e.cliAt ?? 0)) e.cliAt = ev.at;
  }
  if ("waiting" in ev) {
    const waiting = ev.waiting === "permission" ? "permission" : null;
    if (waiting !== c.waiting) {
      c.waiting = waiting;
      changed = true;
    }
  }
  return changed;
}

/** The answer of `chat` moved at `at` (a piece of text, a tool call shown): a sign of life too. */
export function noteSignal(store: AgentStore, chat: string, at = Date.now()) {
  if (isDeleted(store, chat)) return;
  const c = chatAgentsOf(store, chat);
  if (at > c.lastSignalAt) c.lastSignalAt = at;
}

/** A batch's agents, in the order they started. */
export function batchEntries(c: ChatAgents, batch: AgentBatch): AgentEntry[] {
  return batch.ids.map((id) => c.rows.get(id)).filter((e): e is AgentEntry => !!e);
}

// ── Liveness ──────────────────────────────────────────────────────────────────

/** What is checked for a sign of life: one agent, or the answer being written. */
export type Liveness =
  | { kind: "agent"; lastSignalAt: number; snoozedUntil?: number; waiting?: boolean; source?: string }
  | { kind: "turn"; provider: string; activity: ChatActivity | null; lastSignalAt: number; waiting?: boolean };

/** How long (s) `l` may go without a sign of life before it is said. */
export function stallAfter(l: Liveness): number {
  if (l.kind === "agent") {
    // Lumo's own agents of a model called by its API, or of a model server
    // (api_agents.rs): as their chat's answer would; a CLI's, its own threshold.
    if (l.source && isApiProvider(l.source)) return CLOUD_STALL_S;
    if (l.source && usesLumoTools(l.source)) return LOCAL_START_STALL_S;
    return AGENT_STALL_S;
  }
  const kind = l.activity?.kind ?? "";
  if (isCliProvider(l.provider)) return CLI_LONG.has(kind) || CLI_QUIET_WRITERS.has(l.provider) ? CLI_TOOL_STALL_S : CLI_STALL_S;
  if (isApiProvider(l.provider)) return CLI_LONG.has(kind) ? CLI_TOOL_STALL_S : CLOUD_STALL_S;
  // The model servers: Ollama, LM Studio, Unsloth Studio, Mantissa, a custom one.
  return LOCAL_STARTING.has(kind) ? LOCAL_START_STALL_S : LOCAL_STREAM_STALL_S;
}

/**
 * Whether `l` has given no sign of life for too long: null while it is fine
 * (or waiting for the user, which is never stuck), else for how many seconds.
 */
export function stallOf(l: Liveness, now = Date.now()): { seconds: number } | null {
  if (l.waiting || !l.lastSignalAt) return null;
  if (l.kind === "agent" && l.snoozedUntil && now < l.snoozedUntil) return null;
  const seconds = Math.floor((now - l.lastSignalAt) / 1000);
  return seconds >= stallAfter(l) ? { seconds } : null;
}

/** How an agent shows: its colour and its marker (concept 3). */
export type AgentLook = "done" | "working" | "stalled" | "waiting" | "failed";

/** An agent's look now. `permission`: the agents a card waits on (`permissionMatch`). */
export function lookOf(e: AgentEntry, now = Date.now(), permission?: ReadonlySet<string>): AgentLook {
  const s = e.row.state;
  if (s === "done") return "done";
  if (s === "failed" || s === "stopped") return "failed";
  if (agentStall(e, now)?.why === "lost") return "stalled";
  if ((s === "waiting" && !retryOver(e.row, now)) || permission?.has(e.row.id) || computerOf(e.row.id)?.waits) return "waiting";
  return agentStall(e, now) ? "stalled" : "working";
}

/** Why an agent is said to need a look (concepts/segnale-agenti): its command past the limit, its silence with none, its CLI gone quiet. */
export type StallWhy = "overlong" | "silent" | "lost";

/** A retry its CLI said, long past due: its news was missed, the agent is at work again. */
export function retryOver(row: ChatAgent, now = Date.now()): boolean {
  if (row.waitingFor !== "retry") return false;
  const r = row.retry;
  return !r || now > r.at + r.delayMs + RETRY_STALE_MS;
}

/** The command an agent waits on now, and since when: its CLI's word (Claude Code), else its last step when that is one. */
export function runningCommand(e: AgentEntry): { text: string; since: number } | null {
  const r = e.row;
  if (r.running) return { text: r.running.text, since: r.running.since };
  // Its CLI tells whether a call of its waits (Claude Code in the chat): no word of a command is none.
  if (r.inCall !== undefined) return null;
  const step = e.steps[0];
  return r.now?.kind === "command" && step?.now.kind === "command" ? { text: r.now.detail, since: step.at } : null;
}

/**
 * How long a CLI that beats has said nothing at all, when that is too long
 * (CLI_LOST_S); null otherwise. Only Claude Code beats, and only in the chat
 * (`heartbeat`): a session in a terminal speaks through its hooks alone.
 */
export function cliSilence(e: AgentEntry, now = Date.now()): number | null {
  if (!e.row.heartbeat || isFinal(e.row.state)) return null;
  const last = Math.max(e.cliAt ?? 0, e.row.lastSignalAt || 0);
  const seconds = last ? Math.floor((now - last) / 1000) : 0;
  return seconds >= CLI_LOST_S ? seconds : null;
}

/**
 * An agent at work that needs a look, and why: its CLI no longer answers
 * ("lost"), the command it waits on is past Claude Code's limit
 * ("overlong"), or it gave no sign for long with no command at work
 * ("silent"). Never one waiting (for the user, the computer, its turn), nor
 * one the user told to wait.
 */
export function agentStall(e: AgentEntry, now = Date.now()): { seconds: number; why: StallWhy } | null {
  const r = e.row;
  if (isFinal(r.state) || computerOf(r.id)?.waits) return null;
  if (r.state === "waiting" && r.waitingFor !== "retry") return null;
  const lost = cliSilence(e, now);
  if (lost != null) return { seconds: lost, why: "lost" };
  if (r.state === "waiting" && !retryOver(r, now)) return null;
  if (e.snoozedUntil && now < e.snoozedUntil) return null;
  const command = runningCommand(e);
  if (command) {
    const seconds = Math.floor((now - command.since) / 1000);
    return seconds >= COMMAND_STALL_S ? { seconds, why: "overlong" } : null;
  }
  const quiet = stallOf({ kind: "agent", lastSignalAt: r.lastSignalAt, source: r.source }, now);
  return quiet ? { seconds: quiet.seconds, why: "silent" } : null;
}

/** An agent at work silent a while with no command and no call waiting: it writes (its answer, a long file); since how long (s). */
export function agentWriting(e: AgentEntry, now = Date.now()): number | null {
  const r = e.row;
  if (r.state !== "working" || r.inCall !== false || r.running || agentStall(e, now)) return null;
  const seconds = Math.floor((now - r.lastSignalAt) / 1000);
  return seconds >= WRITING_AFTER_S ? seconds : null;
}

/** The user said Wait on an agent with no sign: no warning for another threshold. */
export function snooze(e: AgentEntry, now = Date.now()) {
  e.snoozedUntil = now + stallAfter({ kind: "agent", lastSignalAt: 0, source: e.row.source }) * 1000;
}

/** How many of `entries` need a look, and whether their CLI no longer answers for one. */
export function toCheck(entries: AgentEntry[], now = Date.now()): { count: number; lost: boolean } {
  let count = 0;
  let lost = false;
  for (const e of entries) {
    const s = agentStall(e, now);
    if (!s) continue;
    count++;
    lost ||= s.why === "lost";
  }
  return { count, lost };
}

export interface AgentCounts {
  total: number;
  done: number;
  working: number;
  stalled: number;
  waiting: number;
  failed: number;
  /** Still going: working, stalled or waiting. */
  open: number;
}

/** How many agents show each way, for the card's header and the closed island. */
export function countAgents(entries: AgentEntry[], now = Date.now(), permission?: ReadonlySet<string>): AgentCounts {
  const n: AgentCounts = { total: entries.length, done: 0, working: 0, stalled: 0, waiting: 0, failed: 0, open: 0 };
  for (const e of entries) n[lookOf(e, now, permission)]++;
  n.open = n.working + n.stalled + n.waiting;
  return n;
}

/** A segment per agent, in their order: what the header's bar draws. */
export function looksOf(entries: AgentEntry[], now = Date.now(), permission?: ReadonlySet<string>): AgentLook[] {
  return entries.map((e) => lookOf(e, now, permission));
}

// ── The computer, one agent at a time ─────────────────────────────────────────
//
// Rust keeps the line for the one screen (computer_turns.rs) and sends it
// whole as `computer-turns` when it changes: who holds the computer, and who
// waits for it, in order, since when. One line for every chat.

/** The line for the computer, as Rust sends it. */
export interface ComputerTurns {
  holder: { chat: string; agent: string; sinceMs: number } | null;
  waiting: { chat: string; agent: string; sinceMs: number; place: number }[];
}

let computerTurns: ComputerTurns = { holder: null, waiting: [] };

/** A `computer-turns` event: true when the line changed. */
export function applyComputerTurns(ev: ComputerTurns | null | undefined): boolean {
  const next: ComputerTurns = {
    holder: ev?.holder && typeof ev.holder.agent === "string" ? ev.holder : null,
    waiting: Array.isArray(ev?.waiting) ? ev!.waiting.filter((w) => typeof w?.agent === "string") : [],
  };
  if (JSON.stringify(next) === JSON.stringify(computerTurns)) return false;
  computerTurns = next;
  return true;
}

/** Where agent `agentId` stands for the computer: it holds it, or waits at `place` of `of` since `since`; null if neither. */
export function computerOf(agentId: string): { holds: true; waits?: undefined } | { holds?: undefined; waits: true; place: number; of: number; since: number } | null {
  if (computerTurns.holder?.agent === agentId) return { holds: true };
  const w = computerTurns.waiting.find((x) => x.agent === agentId);
  return w ? { waits: true, place: w.place, of: computerTurns.waiting.length, since: w.sinceMs } : null;
}

/** Whether anyone holds or waits for the computer: the card's seconds then count. */
export function computerBusy(): boolean {
  return computerTurns.holder != null || computerTurns.waiting.length > 0;
}

// ── The agents' browser tabs ──────────────────────────────────────────────────
//
// Rust keeps the hidden tabs the agents browse in (browser.rs) and sends them
// all as `browser-tabs` when one opens, moves to another site or closes. A
// tab is the agent's in its chat: "main" in two chats are two owners.

let browserTabs: AgentWebTab[] = [];

/** A `browser-tabs` event: true when the tabs changed. */
export function applyBrowserTabs(ev: AgentWebTabs | null | undefined): boolean {
  const next: AgentWebTab[] = (Array.isArray(ev?.tabs) ? ev!.tabs : [])
    .filter((x) => typeof x?.agent === "string" && typeof x.tab === "number")
    .map((x) => ({
      chat: typeof x.chat === "string" ? x.chat : "",
      agent: x.agent,
      tab: x.tab,
      host: typeof x.host === "string" ? x.host : "",
      title: typeof x.title === "string" ? x.title : "",
      seq: typeof x.seq === "number" ? x.seq : 0,
    }));
  if (JSON.stringify(next) === JSON.stringify(browserTabs)) return false;
  browserTabs = next;
  return true;
}

/** The chats that have a tab open now: the ones whose rows say so. */
export function browserChats(): Set<string> {
  return new Set(browserTabs.map((x) => x.chat));
}

/**
 * The tab agent `agentId` of chat `chatId` browses in: the one it used last
 * (an agent may have several open at once), else its newest, since tabs are
 * numbered as they open. The one Watch shows (browser.rs newest). Undefined
 * when it has none.
 */
export function browserOf(chatId: string, agentId: string): AgentWebTab | undefined {
  let found: AgentWebTab | undefined;
  const later = (a: AgentWebTab, b: AgentWebTab) => (a.seq ?? 0) > (b.seq ?? 0) || ((a.seq ?? 0) === (b.seq ?? 0) && a.tab > b.tab);
  for (const x of browserTabs) {
    if (x.chat === chatId && x.agent === agentId && (!found || later(x, found))) found = x;
  }
  return found;
}

/**
 * The agents of `chatId` that have a tab, each with its newest, in the
 * order their tabs opened: the tabs of the island's Browser view.
 */
export function browserAgentsOf(chatId: string): AgentWebTab[] {
  const agents = new Set(browserTabs.filter((x) => x.chat === chatId).map((x) => x.agent));
  return [...agents].map((a) => browserOf(chatId, a)!).sort((a, b) => a.tab - b.tab);
}

// ── Permission cards ──────────────────────────────────────────────────────────

/** A permission card waiting for the user (state.ts ApprovalInfo, with the agent that asked when the hook said). */
export interface PendingCard {
  sessionId: string;
  agentId?: string;
  fromChat?: boolean;
}

/**
 * Which of a chat's agents, or its answer itself, a waiting card is for. A
 * card from inside an agent carries its id (Claude Code's `agent_id`); one
 * of the chat's session without it is the answer's own. `session` null (the
 * first question, not answered yet): the chat's cards are those of the chat on screen.
 */
export function permissionMatch(
  cards: readonly (PendingCard | null | undefined)[], session: string | null, onScreen: boolean, ids: Iterable<string>,
): { main: boolean; agents: Set<string> } {
  const known = new Set(ids);
  const agents = new Set<string>();
  let main = false;
  for (const card of cards) {
    if (!card?.fromChat) continue;
    if (card.agentId && known.has(card.agentId)) {
      agents.add(card.agentId);
      continue;
    }
    const ours = session ? card.sessionId === session : onScreen;
    if (ours) main = true;
  }
  return { main, agents };
}

// ── Saved with the chat ───────────────────────────────────────────────────────

/**
 * The agents kept with an answer, in short, at most MAX_SAVED_AGENTS. One
 * still at work is kept as Lumo closing under it would leave it: ended
 * halfway (`endedBy: "lumo"`), so a chat opened after Lumo closed says so and
 * offers Resume. Its end, when it comes, is saved over it. `resumed`: Resume
 * was sent for their batch.
 */
export function savedAgents(entries: AgentEntry[], resumed = false): SavedAgent[] {
  return entries.slice(-MAX_SAVED_AGENTS).map(({ row }) => {
    const open = !isFinal(row.state);
    const endedBy = open ? "lumo" : row.endedBy;
    const endedAt = open ? row.lastSignalAt || undefined : row.endedAt;
    return {
      id: row.id,
      title: row.title,
      state: (open ? "failed" : row.state) as SavedAgent["state"],
      ...(row.summary ? { summary: row.summary } : {}),
      ...(row.error && !open ? { error: row.error } : {}),
      steps: row.steps,
      ...(row.tokens != null ? { tokens: row.tokens } : {}),
      startedAt: row.startedAt,
      ...(endedAt != null ? { endedAt } : {}),
      ...(endedBy ? { endedBy } : {}),
      ...(endedBy && resumed ? { resumed: true } : {}),
      ...(row.parent ? { parent: row.parent } : {}),
      ...(row.noReport && !open ? { noReport: true } : {}),
    };
  });
}

/**
 * The turns to save, each answer with its agents and the messages sent to
 * them: an answer's place among the answers is their anchor.
 */
export function withAgents<T extends { role: string }>(c: ChatAgents | undefined, turns: T[]): (T & Pick<SavedTurn, "agents" | "talks">)[] {
  if (!c || (c.batches.length === 0 && c.talks.length === 0)) return turns;
  let answer = -1;
  const answers = turns.filter((x) => x.role === "assistant").length;
  // Anchored past the last answer (its answer was stopped or failed): with
  // the question still unanswered after it, else with that answer.
  const unanswered = turns.length > 0 && turns[turns.length - 1].role === "user";
  return turns.map((turn, i) => {
    let mine: (anchor: number) => boolean;
    if (turn.role === "assistant") {
      const at = ++answer;
      mine = (a) => a === at || (!unanswered && at === answers - 1 && a > at);
    } else if (unanswered && i === turns.length - 1) {
      mine = (a) => a >= answers;
    } else {
      return turn;
    }
    const agents = c.batches.filter((b) => mine(b.anchor)).flatMap((b) => savedAgents(batchEntries(c, b), b.resumed)).slice(-MAX_SAVED_AGENTS);
    const talks = c.talks.filter((x) => mine(x.anchor)).map(savedTalk);
    if (!agents.length && !talks.length) return turn;
    return { ...turn, ...(agents.length ? { agents } : {}), ...(talks.length ? { talks } : {}) };
  });
}

function savedTalk(x: TalkEntry): SavedTalk {
  return {
    call: x.call, agentId: x.agentId, title: x.title, message: x.message, sentAt: x.sentAt,
    ...(x.reply ? { reply: x.reply } : {}), ...(x.failed ? { failed: x.failed } : {}), ...(x.stopped ? { stopped: true } : {}),
  };
}

function isSavedTalk(x: unknown): x is SavedTalk {
  const v = x as SavedTalk;
  return !!v && typeof v.call === "string" && typeof v.agentId === "string" && typeof v.title === "string"
    && typeof v.message === "string" && typeof v.sentAt === "number";
}

function isSavedAgent(a: unknown): a is SavedAgent {
  const x = a as SavedAgent;
  return !!x && typeof x.id === "string" && typeof x.title === "string" && typeof x.state === "string" && isFinal(x.state);
}

/**
 * A chat opened from Past chats: its answers' agents come back,
 * unless the island still holds them (agents still at work there).
 */
export function restoreAgents(store: AgentStore, chat: string, turns: readonly Pick<SavedTurn, "role" | "agents" | "talks">[], source = "") {
  const known = store.get(chat);
  if (known && (known.batches.length > 0 || known.talks.length > 0)) return;
  const c = chatAgentsOf(store, chat);
  let answer = -1;
  for (const turn of turns) {
    // A question's: the agents of its answer that never came, past the last answer.
    const anchor = turn.role === "assistant" ? ++answer : answer + 1;
    const talks = Array.isArray(turn.talks) ? turn.talks.filter(isSavedTalk) : [];
    // Not answered when it was saved: its answer will not come any more.
    for (const x of talks) c.talks.push({ ...x, anchor, ...(x.reply || x.failed || x.stopped ? {} : { stale: true }) });
    const agents = Array.isArray(turn.agents) ? turn.agents.filter(isSavedAgent) : [];
    if (!agents.length) continue;
    for (const a of agents) {
      c.rows.set(a.id, {
        row: {
          id: a.id, source, title: a.title, state: a.state, summary: a.summary, error: a.error,
          steps: typeof a.steps === "number" ? a.steps : 0, tokens: a.tokens, startedAt: a.startedAt || 0,
          lastSignalAt: a.endedAt || a.startedAt || 0, endedAt: a.endedAt, background: false, canStop: false,
          ...(a.endedBy === "cli" || a.endedBy === "lumo" ? { endedBy: a.endedBy } : {}),
          ...(typeof a.parent === "string" ? { parent: a.parent } : {}),
          ...(a.noReport === true && a.state === "done" ? { noReport: true } : {}),
        },
        steps: [],
      });
    }
    // Resume is offered again only for agents that ended halfway and were never resumed.
    const halfway = agents.some((a) => a.state === "failed" && (a.endedBy === "cli" || a.endedBy === "lumo") && !a.resumed);
    c.batches.push({ anchor, ids: agents.map((a) => a.id), resumed: !halfway });
  }
}

/**
 * The user edited a question: the answers from it on leave the chat
 * (chat.ts rewindTo), and so do the agents they started. `answers` is how
 * many answers stay (failed ones not counted). The ids of the agents that
 * go are kept aside, so the end Rust still sends for those at work ("Claude
 * Code ended" once the next question starts a new session) makes no batch
 * of its own; the next agent starts a batch of its own under the new answer.
 */
export function rewindAgents(store: AgentStore, chat: string, answers: number) {
  const c = store.get(chat);
  if (!c) return;
  c.talks = c.talks.filter((x) => x.anchor < answers);
  const going = c.batches.filter((b) => b.anchor >= answers);
  if (!going.length) return;
  c.batches = c.batches.filter((b) => b.anchor < answers);
  const dropped = c.dropped ?? new Set<string>();
  for (const b of going) {
    for (const id of b.ids) {
      c.rows.delete(id);
      dropped.add(id);
    }
  }
  c.dropped = dropped;
}

/**
 * The chat was deleted: its agents are forgotten, and what its CLI still says
 * of them (it ends as the chat closes it, or a minute later) never makes the
 * chat show again, on the closed island or the home.
 */
export function forgetChat(store: AgentStore, chat: string) {
  store.delete(chat);
  let deleted = deletedChats.get(store);
  if (!deleted) deletedChats.set(store, (deleted = new Set()));
  deleted.add(chat);
}

// ── The closed island ─────────────────────────────────────────────────────────

/** The agents the closed island's chat line shows (set by views/chat.ts, read by island/compact.ts). */
let islandPeek: AgentsPeek | null = null;

/** What the closed island's chat line shows of the chat's agents now; null for none. */
export function islandAgents(): AgentsPeek | null {
  return islandPeek;
}

export function setIslandAgents(peek: AgentsPeek | null) {
  islandPeek = peek;
}

// ── Words ─────────────────────────────────────────────────────────────────────

export const AGENT_TEXT = {
  /** The closed island and the home: a chat whose agents work after its answer. */
  islandWorking: N_("{count} agents working"),
  islandStalled: N_("{count} agents with no signal for {time}"),
  /** Some need a look (concepts/segnale-agenti): said in amber. */
  islandToCheck: N_("{count} agents to check"),
  /** Only tasks on a timer are left (Antigravity CLI's `schedule`): none works, each waits for its next time. */
  islandNextRun: N_("Waiting for the next scheduled run"),
};

/** A length of time, as every timer says it (core/duration.ts): "45 s", "14 min 07 s", "1 h 20 min 05 s". */
export { durationText } from "./duration";

/**
 * What the closed island and the home say of a chat whose agents work with
 * no answer being written (concept 5): how many work, or, in amber, that one
 * gives no sign. How far they are ("3/8") is said apart: after the segments
 * on the closed island, after the words in the home's list.
 */
export function islandAgentsLine(entries: AgentEntry[], now = Date.now(), permission?: ReadonlySet<string>): { text: string; stalled: boolean } | null {
  const n = countAgents(entries, now, permission);
  if (n.open === 0) return null;
  if (n.stalled) return { text: tn("{count} agent to check", AGENT_TEXT.islandToCheck, n.stalled), stalled: true };
  const open = entries.filter((e) => !isFinal(e.row.state));
  if (open.every((e) => e.row.state === "waiting" && e.row.waitingFor === "schedule")) return { text: t(AGENT_TEXT.islandNextRun), stalled: false };
  return { text: tn("{count} agent working", AGENT_TEXT.islandWorking, n.open), stalled: false };
}
