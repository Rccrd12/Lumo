// Lumo on the user's other devices (Settings → Other devices), from the
// island's side: it answers what their page asks (`remote-ask`, from
// remote.rs) and tells it what changes. The chats and the requests stay the
// island's; the page (src/remote/) only shows them.
//
// Nothing is worked out while no page is open (`remote-watched`) but the
// notifications, and those only while the switch is on.

import { Bridge, onEvent, type Decision } from "../core/bridge";
import { State, isSessionTask, stepDetailAt, type AgentTask, type ApprovalInfo, type ChatMessage, type OrchestraPick, type OutgoingEmail, type Settings } from "../core/state";
import { ASK_TITLES, CUT_TEXT, approvalOffer, askTitle, cutEnds } from "../core/approvals";
import { oneLine, DOT_COLORS, type ChatDot } from "../core/chat-marks";
import { isComputerTool } from "../core/computer";
import { alreadyIn, joinChat } from "../core/chat-merge";
import { shownChat } from "../core/computer-use";
import { isProjectChat } from "../core/chat-files";
import { cliOf, compactOf, loadChats, nameChat, newChatId, onChatsStored, permissionsFor, saveChat, searchChats, setChatModel, setChatPermissions, type SavedChat, type SavedTurn } from "../core/chats";
import { COMPACT_TEXT } from "../core/compact";
import { lastTextStep, parseDiffStep } from "../core/diff";
import { failureWords } from "../core/failure";
import { baseName, type ReplyFile } from "../core/file-names";
import { sessionAside } from "../core/pills";
import { planFinished, planKey, planProgress, type PlanStep } from "../core/agent-plan";
import { activeModel, apiCaps, asksLess, awayKey, AWAY_KEYS, effortFor, effortsFor, hasPermissions, isApiProvider, permissionModesFor, providerDef, visibleProviders, withPermissionMode, PROVIDERS, type ProviderDef } from "../core/providers";
import { groupByEffort, variantFor } from "../core/effort-groups";
import { defaultOrchestrator, isOrchestratorRow, offersOrchestrator, orchestratorModel, orchestratorName } from "../core/orchestrator";
import { agentAt, madeId, stepOf, type KeptChat, type KeptProvider, type KeptTurn, type RemoteAgent, type RemoteChange, type RemoteChat, type RemoteComputer, type RemoteEmail, type RemoteFile, type RemoteHits, type RemoteHome, type RemoteLevel, type RemoteLevels, type RemoteMade, type RemoteMerge, type RemoteModel, type RemoteModels, type RemotePlan, type RemoteRequest, type RemoteTurn, type RemoteWhole, type RemoteWork } from "../core/remote";
import { formatSize } from "../core/screen";
import { MAX_THUMB, type SentItem } from "../core/sent";
import { TERMINAL_TEXT } from "../core/terminal";
import { isWorkshopChat } from "../core/tools";
import { DEFAULT_COMPUTER_CURSOR, parseComputerCursor } from "../character/wardrobe";
import { atWork } from "../views/home";
import { AGY, fileDetail } from "../views/chat-attach";
import { chatDoor, type AgainRefused } from "../views/chat-door";
import { failedParts, warningWords } from "../views/chat-messages";
import { mutedNow, setMuted } from "../core/muted";
import { effortLabel } from "../views/chat-strings";
import { plansForDevices, refreshPlansForDevices, refreshPlansNow } from "../views/usage";
import { N_, t } from "../i18n/i18n";
import { answerQueued } from "./hooks";
import type { Island } from "./island";
import {
  type AnswerFile, askMemberAgain, chooseFor, createProject, followProjects, keepProjects, newProject, openProject, projectAnswer, projectChat, projectFiles, projectProviders, projectRepos,
  projectRows, projectTitle, readProjects, renameProject, sendToMember, setMemberModel, stopMember,
} from "./remote-projects";

/** How often an answer being written goes to the pages, at most. */
const EVERY_MS = 120;
/** A chat's messages sent to a page, at most: the newest. */
const MAX_TURNS = 80;
/** The changed files shown under a request, at most, and of an agent opened. */
const MAX_CHANGES = 6;
const MAX_AGENT_CHANGES = 40;
/** The agents that ended stay on the home for this long, this many at most. */
const ENDED_MS = 12 * 3_600_000;
const MAX_ENDED = 8;
/** A turn that ended says its last words a moment later (hooks.ts Stop). */
const LAST_WORDS_MS = 80;
/** The files that came from the devices and wait for their message, at most: past it the oldest goes. */
const MAX_WAITING_FILES = 40;

const TEXT = {
  gone: N_("Already answered."),
  onPc: N_("Answer this one on the PC."),
  noChat: N_("This chat is no longer there."),
  noName: N_("Write a name first."),
  noFile: N_("The PC no longer has this file. Attach it again."),
  asksPermission: N_("{name} needs a permission"),
  asksQuestion: N_("{name} has a question"),
  asksPlan: N_("{name} wants to start a plan"),
  answered: N_("The answer is ready."),
  failed: N_("The answer didn't come."),
  answering: N_("Answering"),
  waiting: N_("Waiting for you"),
  agentFailed: N_("{name} stopped on an error"),
  busy: N_("This chat is busy on the PC. Try again in a moment."),
  agents: N_("Its agents are still at work. Wait for them, or stop them on the PC."),
  changed: N_("This chat went on meanwhile. Look at it again."),
  noMade: N_("This file is no longer on the PC."),
};
const AGAIN: Record<AgainRefused, string> = { busy: TEXT.busy, agents: TEXT.agents, changed: TEXT.changed };

// ── What the pages show ───────────────────────────────────────────────────────

/** Past chats as last written, while something here needs them (`needed`): reading them back each time costs. */
let kept: SavedChat[] | null = null;
const chats = () => (kept ??= loadChats());

/** What the providers' lists said of their models, once a device asked for them: each one's name and efforts. */
const learnt = new Map<string, { name: string; levels: RemoteLevel[] }>();

/** A model's name for people: an API's model has one only in its provider's list. */
function nameOf(provider: string, model: string): string {
  const name = chatDoor?.modelName(provider, model) || model;
  return name === model ? learnt.get(`${provider} ${model}`)?.name ?? name : name;
}

function modelOf(settings: Settings): RemoteModel {
  const p = providerDef(settings.chatProvider);
  const model = activeModel(settings);
  const on = { provider: p.id, model, name: model ? nameOf(p.id, model) : t(p.name), color: p.accent };
  const known = learnt.get(`${p.id} ${model}`);
  // Antigravity CLI: a model for each effort, all with one name.
  const variant = p.id === AGY ? known?.levels.find((l) => l.model === model) : undefined;
  if (variant) return { ...on, name: known!.name, effort: variant.id, effortName: variant.name };
  if (p.id === AGY) return on;
  const effort = settings.chatEffort ?? "";
  const taken = known ? known.levels.some((l) => l.id === effort) : effortFor(p.id, effort) === effort;
  return effort && taken ? { ...on, effort, effortName: effortLabel(effort) } : { ...on, effort: "" };
}

const waiting = (): ApprovalInfo[] => [State.pendingApproval, ...State.approvalQueue].filter((r): r is ApprovalInfo => r != null && r.requestId !== "");

/** How many wait for the user, for the number on the page's icon: the projects with a question too. */
const owed = () => waiting().length + projectRows().filter((p) => p.dot === "waiting").length;

/** A request as its card says it (views/views.ts buildApproval), for a device. */
export function remoteRequest(req: ApprovalInfo, title: (chatId: string) => string | null = () => null): RemoteRequest {
  const task = State.tasks.find((x) => x.id === req.pillId);
  const offer = approvalOffer(req);
  const computer = isComputerTool(req.tool);
  const terminal = req.terminal ?? null;
  const target = req.command || req.tool;
  const tool = target.startsWith(`${req.tool} · `) ? req.tool : "";
  const whole = tool ? target.slice(req.tool.length + 3) : target;
  const ends = req.cut && !req.email && !req.plan?.length ? cutEnds(whole) : null;
  const chat = req.fromChat && req.chat ? title(req.chat) : null;
  const own = terminal?.agent ?? (req.fromChat ? "Lumo" : req.project ?? task?.name ?? "Lumo");
  const warning = offer.unreadNote ? t(CUT_TEXT.unread)
    : offer.cutNote ? (req.cutBytes && req.cutHidden ? t(CUT_TEXT.noteSize, { size: formatSize(req.cutBytes), hidden: formatSize(req.cutHidden) }) : t(CUT_TEXT.note))
    : terminal?.internet ? t(TERMINAL_TEXT.online) : "";
  return {
    id: req.requestId,
    name: chat || own,
    aside: chat ? own : !req.fromChat && task ? asideOf(task, own) : "",
    color: terminal?.color ?? task?.color ?? "#f5f6f8",
    chat: req.fromChat && req.chat ? req.chat : "",
    title: req.email ? t(ASK_TITLES.email) : req.plan?.length ? t(ASK_TITLES.plan) : computer ? t(ASK_TITLES.computer)
      : terminal ? t(ASK_TITLES.command) : req.questions?.[0]?.question ?? t(askTitle(req.tool)),
    agent: !req.fromChat && task && isSessionTask(task) ? task.id : "",
    folder: !req.fromChat ? task?.sessionCwd ?? "" : "",
    changes: req.fromChat ? [] : changesOf(req.pillId, MAX_CHANGES),
    tool: terminal && tool ? t(TERMINAL_TEXT.tool) : tool,
    command: req.questions || req.plan?.length ? "" : req.email ? req.email.subject || req.email.to.join(", ") : ends?.head ?? whole,
    tail: ends?.tail ?? "",
    about: req.reason ?? (req.kind ? t(req.kind.text, req.kind.vars) : ""),
    warning,
    edit: req.edit ? { added: req.edit.added, removed: req.edit.removed } : null,
    plan: (req.plan ?? []).map((s) => s.text),
    questions: (req.questions ?? []).map((q) => ({
      question: q.question,
      options: q.options.map((o) => ({ label: o.label, ...(o.description ? { description: o.description } : {}) })),
      ...(q.multiSelect ? { multiSelect: true } : {}),
    })),
    ...(req.email ? { email: emailOf(req.email) } : {}),
    allow: offer.allow,
    always: offer.sessionAllow && !req.email ? (terminal ? t(TERMINAL_TEXT.chatAllow) : t("Allow for this session")) : "",
    edits: offer.planEdits,
    // A click on the screen is seen where it lands: on the PC.
    onlyHere: computer && !State.settings.remoteComputer,
  };
}

/** An email whole, as its card has it before any change made there. */
const emailOf = (m: OutgoingEmail): RemoteEmail => ({
  from: m.from, to: m.to, cc: m.cc, subject: m.subject, body: m.body,
  files: m.attachments.map((f) => ({ name: f.name, size: formatSize(f.size) })),
});

/** The files a session changed, each once, the newest first. */
function changesOf(pillId: string, most: number): RemoteChange[] {
  const files = new Map<string, RemoteChange>();
  for (const d of State.sessionDiffs.get(pillId) ?? []) {
    const was = files.get(d.path);
    files.delete(d.path);
    files.set(d.path, {
      name: d.path.split(/[\\/]/).pop() || d.path,
      added: (was?.added ?? 0) + d.added,
      removed: (was?.removed ?? 0) + d.removed,
      ...(was?.created || d.isNewFile ? { created: true } : {}),
    });
  }
  return [...files.values()].reverse().slice(0, most);
}

/** What to say next to a session's name. */
function asideOf(task: AgentTask, name: string): string {
  const aside = sessionAside(task);
  return aside === name ? (task.name === name ? "" : task.name) : aside;
}

const planOf = (task: AgentTask) => State.plans.find((p) => p.pillId === task.id && p.steps.length > 0);
const planShown = (steps: readonly PlanStep[]): RemotePlan => steps.map((s) => ({ text: s.text, status: s.status === "skipped" ? "done" : s.status }));

function workRow(task: AgentTask): RemoteWork {
  const name = task.sessionTitle || task.name;
  const found = planOf(task);
  const plan = found && !planFinished(found.steps) ? found : undefined;
  const place = plan ? planProgress(plan.steps) : null;
  return {
    id: task.id,
    name,
    aside: task.sessionTitle ? task.name : asideOf(task, name),
    color: task.color,
    line: lastTextStep(task.steps) ?? t("Working"),
    count: place ? `${place.done}/${place.total}` : "",
  };
}

// ── The agents ────────────────────────────────────────────────────────────────

/** A session opened on a page: all it did, as far as the island has it. */
function agentOf(task: AgentTask, state: RemoteAgent["state"]): RemoteAgent {
  const last = task.steps.length - 1;
  const ends = state === "done" || state === "failed";
  const says = state === "failed" ? failureWords(task.failure)?.text ?? lastTextStep(task.steps) ?? ""
    : state === "done" && task.finalLine ? stepDetailAt(task, last)?.text ?? task.finalLine : "";
  const times = task.stepTimes?.length === task.steps.length ? task.stepTimes : [];
  const steps = task.steps.flatMap((step, i): RemoteAgent["steps"] => {
    // Its last words are said whole on their own.
    if (state === "done" && i === last && step === task.finalLine) return [];
    const at = times[i] ? { at: times[i] } : {};
    const diff = parseDiffStep(step);
    if (diff) return [{ text: `${diff.filename} +${diff.added} −${diff.removed}`, ...at }];
    const more = stepDetailAt(task, i);
    return [{ text: step, ...at, ...(more?.text && more.text !== step ? { more: more.text } : {}), ...(more?.code ? { code: more.code } : {}) }];
  });
  return {
    ...workRow(task),
    ...(ends ? { line: oneLine(says) || t(state === "done" ? COMPACT_TEXT.finished : TEXT.agentFailed, { helper: task.name, name: task.name }), at: Date.now(), count: "" } : {}),
    ...(state === "failed" ? { failed: true } : {}),
    folder: task.sessionCwd ?? "",
    state,
    plan: planShown(planOf(task)?.steps ?? []),
    steps,
    before: Math.max(0, (task.stepSeq ?? last) - last),
    changes: changesOf(task.id, MAX_AGENT_CHANGES),
    says,
  };
}

/** The sessions that ended, as they were then: the island lets go of them seconds later. */
const ended = new Map<string, RemoteAgent>();
/** The sessions at work when last looked at. */
const working = new Set<string>();

/** Follows the sessions from one state to the next, for those that end. */
function agents() {
  for (const task of State.tasks) {
    if (!isSessionTask(task) || task.background) continue;
    if (atWork(task)) {
      working.add(task.id);
      ended.delete(task.id);
    } else if (working.delete(task.id) && task.state !== "idle") setTimeout(() => agentEnded(task.id), LAST_WORDS_MS);
  }
}

function agentEnded(id: string) {
  const task = State.tasks.find((x) => x.id === id);
  if (!task || atWork(task)) return;
  const failed = task.state === "error";
  const agent = agentOf(task, failed ? "failed" : "done");
  ended.delete(id);
  ended.set(id, agent);
  while (ended.size > MAX_ENDED) ended.delete(ended.keys().next().value!);
  changed();
  if (State.paused || mutedNow()(id)) return;
  void Bridge.remoteNotify({
    tag: `agent-${id}`,
    title: failed ? t(TEXT.agentFailed, { name: agent.name }) : t(COMPACT_TEXT.finished, { helper: agent.name }),
    body: oneLine(agent.says),
    to: `#/agent/${encodeURIComponent(id)}`,
    waiting: owed(),
    hereFirst: false,
    awayOnly: true,
  });
}

function agent(id: string): RemoteAgent | null {
  const task = State.tasks.find((x) => x.id === id && isSessionTask(x));
  const now = task && atWork(task) ? agentOf(task, waiting().some((r) => !r.fromChat && r.pillId === id) ? "waiting" : "working") : ended.get(id);
  return now ? { ...now, ...quiet(id) } : null;
}

const endedRows = (): RemoteWork[] => [...ended.values()].reverse().filter((a) => Date.now() - a.at! < ENDED_MS)
  .map(({ id, name, aside, color, line, count, at, failed }) => ({ id, name, aside, color, line, count, at, ...(failed ? { failed } : {}) }));

/** What a row says of a chat, a project or a session that sends no notifications. */
const quiet = (id: string, muted = mutedNow()) => (muted(id) ? { muted: true as const } : {});

// ── The files of the answers ──────────────────────────────────────────────────

/** How big each file is, by its path; null: no longer there. */
const sizes = new Map<string, number | null>();
/** The files whose size was asked, by answer: one that changes a file again has it asked again. */
const measured = new Set<string>();
const measureKey = (f: AnswerFile) => `${f.at} ${f.path}`;

/** The files of these messages, where they are on this PC. */
const filesOf = (messages: readonly (ChatMessage | SavedTurn)[]): AnswerFile[] =>
  messages.flatMap((m) => [...(m.files ?? []), ...(m.sent ?? [])].flatMap(({ path }) => (path ? { path, at: m.at ?? 0 } : [])));

/** The files of the answers of the chat `id`, where they are on this PC: never said to a device. */
function filesIn(id: string): AnswerFile[] {
  if (isProjectChat(id)) return projectFiles(id);
  if (isWorkshopChat(id)) return [];
  return filesOf(chatDoor?.look(id, chats)?.messages ?? []);
}

const made = (files: readonly ReplyFile[]): RemoteMade[] =>
  files.map((f) => ({ id: madeId(f.path), name: baseName(f.path), kind: f.kind, size: sizes.get(f.path) ?? null }));

/** What went with a question: what the PC still has opens there too. */
const sentFiles = (items: readonly SentItem[]): RemoteFile[] => items.map((f) => {
  const size = f.path ? sizes.get(f.path) : null;
  return { name: f.label, ...(f.thumb ? { thumb: f.thumb } : {}), ...(size != null ? { id: madeId(f.path!), size } : {}) };
});

async function measure(files: readonly AnswerFile[]) {
  if (!files.length) return;
  for (const f of files) measured.add(measureKey(f));
  const paths = [...new Set(files.map((f) => f.path))];
  const found = await Bridge.chatFileSizes(paths);
  paths.forEach((path, i) => sizes.set(path, found?.[i] ?? null));
}

const DOT_LINES: Record<ChatDot["kind"], string> = {
  waiting: TEXT.waiting,
  working: TEXT.answering,
  error: TEXT.failed,
  unread: N_("New answer"),
};

function home(): RemoteHome {
  const usage = plansForDevices();
  const requests = waiting();
  const muted = mutedNow();
  const asking = new Set(requests.filter((r) => !r.fromChat).map((r) => r.pillId));
  return {
    requests: requests.map((r) => remoteRequest(r, titleOf)),
    working: State.tasks.filter((x) => isSessionTask(x) && atWork(x) && !asking.has(x.id)).map((x) => ({ ...workRow(x), ...quiet(x.id, muted) })),
    ended: endedRows().map((a) => ({ ...a, ...quiet(a.id, muted) })),
    projects: projectRows().map((p) => ({ ...p, ...quiet(p.id, muted) })),
    chats: chats().filter((c) => !isWorkshopChat(c.id)).map((c) => {
      const dot = chatDoor?.dot(c.id, chats) ?? null;
      const p = PROVIDERS.find((x) => x.id === c.provider);
      const model = p && c.model ? nameOf(p.id, c.model) : p ? t(p.name) : "";
      return {
        id: c.id,
        title: c.title,
        at: c.updatedAt,
        color: dot && dot.kind !== "unread" ? (dot.kind === "working" ? "#3b9eff" : DOT_COLORS[dot.kind]) : p?.accent ?? "#7d828b",
        line: dot ? (dot.kind === "working" && dot.detail) || t(DOT_LINES[dot.kind]) : model,
        dot: dot?.kind ?? null,
        ...quiet(c.id, muted),
      };
    }),
    model: modelOf(chatDoor?.settings(null) ?? State.settings),
    permissions: permissionsFor("", State.settings),
    ...(usage.length ? { usage } : {}),
  };
}

const titleOf = (id: string) => (isProjectChat(id) ? projectTitle(id) : chats().find((c) => c.id === id)?.title ?? null);

function turnOf(m: ChatMessage | SavedTurn): RemoteTurn {
  const now = m as ChatMessage;
  const files = made(m.files ?? []);
  return {
    role: m.role,
    text: now.failed ? failedParts(m.content)[0] : m.content,
    ...(m.sent?.length ? { files: sentFiles(m.sent) } : {}),
    ...(files.length ? { made: files } : {}),
    ...(now.stopped ? { stopped: true } : {}),
    ...(now.failed ? { failed: true } : {}),
    ...(m.warning ? { warning: warningWords(m.warning).line } : {}),
    ...(m.at != null ? { at: m.at } : {}),
  };
}

/** The work on the screen of the chat `id`, for the devices: only when one of them asked for it, and may. */
function computerOf(id: string, device: boolean): RemoteComputer | null {
  const c = State.computer;
  if (!c || c.stopped || c.chat == null || shownChat(c.chat) !== id || !device || !State.settings.remoteComputer) return null;
  const look = parseComputerCursor(State.settings.computerCursor);
  return {
    agent: c.agent, color: c.color, paused: c.paused && !c.afar, ...(c.paused && c.afar ? { held: true } : {}), steps: c.steps.map(({ text, status }) => ({ text, status })), says: c.explanation ?? "",
    ...(look === DEFAULT_COMPUTER_CURSOR ? {} : { cursor: look }),
  };
}

function chat(id: string): RemoteChat | null {
  if (isWorkshopChat(id)) return null;
  if (isProjectChat(id)) return projectChat(id, MAX_TURNS);
  const look = chatDoor?.look(id, chats);
  if (!look) return null;
  const first = Math.max(0, look.messages.length - MAX_TURNS);
  const turns = look.messages.slice(first).map(turnOf);
  // A question is asked again by its place in the chat, once nothing is being written.
  let question = "";
  if (!look.run && !look.queued.length) {
    turns.forEach((turn, i) => {
      if (turn.role === "user") turn.id = question = String(first + i);
    });
    // Under the last answer, Retry is of the question it answers.
    const end = turns[turns.length - 1];
    if (question && end.role === "assistant" && !look.problem) end.id = question;
  }
  if (look.problem) turns.push({ role: "assistant", text: look.problem, failed: true, ...(question ? { id: question } : {}) });
  const computer = computerOf(id, look.device);
  const plan = State.plans.find((p) => p.key === planKey("chat", id))?.steps;
  return {
    id, title: look.title || t("Chat"), model: modelOf(chatDoor!.settings(id)), permissions: permissionsFor(id, State.settings), turns, live: look.run, queued: look.queued,
    ...(computer ? { computer } : {}), ...(plan?.length ? { plan: planShown(plan) } : {}),
  };
}

// ── What a device asks ────────────────────────────────────────────────────────

type Body = Record<string, unknown>;
const word = (body: Body, name: string) => (typeof body[name] === "string" ? (body[name] as string) : "");

/** The answers picked on a device, checked against what was asked: only the options offered, every question answered. */
export function pickedAnswers(req: Pick<ApprovalInfo, "questions">, raw: unknown): Record<string, string | string[]> | null {
  if (!req.questions?.length || !raw || typeof raw !== "object") return null;
  const out: Record<string, string | string[]> = {};
  for (const q of req.questions) {
    const given = (raw as Record<string, unknown>)[q.question];
    const labels = new Set(q.options.map((o) => o.label));
    if (q.multiSelect) {
      if (!Array.isArray(given) || !given.length || !given.every((x) => labels.has(x as string))) return null;
      out[q.question] = given as string[];
    } else {
      if (typeof given !== "string" || !labels.has(given)) return null;
      out[q.question] = given;
    }
  }
  return out;
}

/** A tap on a request of a device: that one request, only with what its card offers. */
function decide(island: Pick<Island, "answered">, body: Body): unknown {
  const req = waiting().find((r) => r.requestId === body.request);
  if (!req) throw t(TEXT.gone);
  const d = word(body, "decision");
  const shown = remoteRequest(req);
  if (shown.onlyHere && d !== "deny") throw t(TEXT.onPc);
  let send: () => void;
  if (d === "answer") {
    const answers = pickedAnswers(req, body.answers);
    if (!answers) throw t(TEXT.gone);
    send = () => void Bridge.approvalAnswer(req.requestId, answers);
  } else {
    // A question is answered, not allowed.
    const offered = !req.questions?.length && (d === "deny" || (d === "allow" && shown.allow) || (d === "always" && shown.always !== "") || (d === "edits" && shown.edits));
    if (!offered) throw t(TEXT.onPc);
    send = () => void Bridge.approvalDecision(req.requestId, d as Decision);
  }
  void Bridge.log(`decide ${d} req=${req.requestId} (another device)`);
  if (State.pendingApproval === req) {
    send();
    island.answered();
  } else answerQueued(req.requestId, send);
  return {};
}

/**
 * The files the devices sent for a message not sent yet, by the name each was
 * given here: a device never says a path, nor hears one (remote.rs file).
 */
const files = new Map<string, { name: string; path: string }>();

function keepFile(name: string, path: string): string {
  const id = [...crypto.getRandomValues(new Uint8Array(16))].map((b) => b.toString(16).padStart(2, "0")).join("");
  files.set(id, { name, path });
  if (files.size > MAX_WAITING_FILES) dropFile(files.keys().next().value!);
  return id;
}

function dropFile(id: string) {
  const file = files.get(id);
  if (file && files.delete(id)) void Bridge.inboxRelease([file.path], []);
}

/** The messages the devices sent, by the key each gave its own, and the chat they went to. */
const went = new Map<string, string>();

/** The chats a device picked permissions for before their first message, which will name them. */
const begun = new Set<string>();

/**
 * What a chat may do without asking, picked on a device: "" is one not begun
 * yet, which gets its id here. A mode that asks less came with the user's leave
 * (lumo-remote's server.rs).
 */
function setMode(id: string, body: Body): { chat: string } {
  const fresh = !id || begun.has(id);
  if (!fresh && (isProjectChat(id) || isWorkshopChat(id) || !(asked.has(id) || chatDoor!.look(id, chats)))) throw t(TEXT.noChat);
  const provider = fresh ? word(body, "provider") : chatDoor!.settings(id).chatProvider;
  const mode = hasPermissions(provider) ? permissionModesFor(provider).find((m) => m === body.mode) : undefined;
  if (!mode) throw t(TEXT.changed);
  const chat = id || newChatId();
  const next = withPermissionMode(permissionsFor(chat, State.settings), provider, mode);
  setChatPermissions(chat, next);
  void Bridge.chatPermissions(chat, next);
  if (fresh) begun.add(chat);
  if (begun.size > 20) begun.delete(begun.values().next().value!);
  void Bridge.log(`permissions ${mode} in chat ${chat} (another device)`);
  State.notify();
  changed();
  return { chat };
}

async function models(body: Body): Promise<unknown> {
  const listed = await Bridge.chatProviders();
  const ready = Array.isArray(listed) ? new Set(listed) : null;
  const id = word(body, "provider");
  const of = word(body, "chat");
  if (!id) return { providers: (isProjectChat(of) ? projectProviders(of, ready) : visibleProviders(State.settings, ready)).map((p) => ({ id: p.id, name: t(p.name), color: p.accent })) };
  const p = providerDef(id);
  const model = word(body, "model");
  if (model) {
    const said: RemoteLevels = { levels: await levelsOf(p, model) };
    return said;
  }
  const list = await modelsOf(p);
  for (const m of list) for (const of of m.levels?.some((l) => l.model) ? m.levels.map((l) => l.model!) : [m.id]) learnt.set(`${p.id} ${of}`, { name: m.name, levels: m.levels ?? [] });
  const said: RemoteModels = { models: list };
  changed();
  return said;
}

const levelsIn = (efforts: readonly string[]): RemoteLevel[] => (efforts.length ? [...new Set(["", ...efforts])].map((e) => ({ id: e, name: effortLabel(e) })) : []);

/** The efforts of one model of a local server, which says them model by model. */
async function levelsOf(p: ProviderDef, model: string): Promise<RemoteLevel[]> {
  if (!p.urlField) return learnt.get(`${p.id} ${model}`)?.levels ?? [];
  const levels = levelsIn((await Bridge.localCaps(p.id, model)).reasoning);
  learnt.set(`${p.id} ${model}`, { name: nameOf(p.id, model), levels });
  changed();
  return levels;
}

/** A provider's models with their efforts, as the picker lists them (views/chat-models.ts). `ask`: who is asked for them. */
async function modelsOf(p: ProviderDef, ask = Bridge.chatModels): Promise<RemoteModels["models"]> {
  // A busy network now and then: once more before saying no.
  const listed = await ask(p.id).catch((err) => (isApiProvider(p.id) ? ask(p.id) : Promise.reject(err)));
  const name = (id: string, label: string) => {
    const said = chatDoor?.modelName(p.id, id) || id;
    return said === id && label ? label : said;
  };
  if (p.id !== AGY) {
    return listed.map((m) => {
      const levels = isApiProvider(p.id) ? levelsIn(apiCaps(m)?.reasoning ?? []) : p.urlField ? [] : levelsIn(effortsFor(p.id));
      return { id: m.id, name: name(m.id, m.label), ...(m.older ? { older: true } : {}), ...(m.missing ? { missing: m.missing } : {}), ...(levels.length ? { levels } : {}) };
    });
  }
  const ids = listed.map((m) => m.id);
  const groups = groupByEffort(ids);
  const both = offersOrchestrator(ids, groups) ? defaultOrchestrator(groups) : null;
  let once = false;
  return groups.flatMap((g): RemoteModels["models"] => {
    const id = variantFor(g, "");
    if (!isOrchestratorRow(id)) {
      const levels = g.levels.map((l) => ({ id: l, name: effortLabel(l), model: g.ids.get(l)! }));
      return [{ id, name: name(g.name, listed.find((m) => m.id === id && !levels.length)?.label ?? ""), ...(levels.length ? { levels } : {}) }];
    }
    // Its rows, one per planner, are one: a planner and an executor are picked on the PC.
    if (!both || once) return [];
    once = true;
    return [{ id: orchestratorModel(both), name: orchestratorName(both) }];
  });
}

// ── With the PC off ───────────────────────────────────────────────────────────
//
// A device keeps the chats with their files, and brings back what was said
// there meanwhile (src/remote/sync.ts). remote.rs adds the keys, which never
// come through here, and lets only a device it may ask.

/** A provider's list of models isn't asked again before this. */
const LIST_FOR_MS = 600_000;
const lists = new Map<string, { at: number; models: RemoteModels["models"] }>();

async function awayProviders(): Promise<KeptProvider[]> {
  const all = await Promise.all(Object.keys(AWAY_KEYS).map(async (id): Promise<KeptProvider | null> => {
    const key = awayKey(id, State.settings.remoteAlonePcKeys);
    if (!(await Bridge.secretPresent(key))) return null;
    const p = providerDef(id);
    const wanted = activeModel({ ...State.settings, chatProvider: p.id });
    let list = lists.get(key);
    if (!list || Date.now() - list.at > LIST_FOR_MS) {
      // With the devices' key: this PC may have none there.
      const models = await modelsOf(p, Bridge.remoteModels).catch(() => list?.models ?? []);
      list = { at: Date.now(), models };
      lists.set(key, list);
    }
    const { models } = list;
    if (!models.length) return { id, name: t(p.name), color: p.accent, first: wanted, models: [{ id: wanted, name: nameOf(id, wanted) }] };
    const first = models.find((m) => m.id === wanted) ?? models.find((m) => !m.older && p.prefer && m.id.includes(p.prefer)) ?? models[0];
    return { id, name: t(p.name), color: p.accent, first: first.id, models };
  }));
  return all.filter((p) => p != null);
}

/** Another text once the chat is another: its name and its model too. */
const stampOf = (c: SavedChat) => JSON.stringify([c.updatedAt, c.turns.length, c.title, c.provider, c.model ?? "", c.effort ?? "", compactOf(c.id)?.upto ?? 0]);

function keptTurn(turn: SavedTurn): KeptTurn {
  const { sent = [], kept } = turn;
  const files = sentFiles(sent).map((f, i) => ({ ...f, ...(sent[i].text ? { text: sent[i].text } : {}) }));
  // What the AI was told names each file by where it is here: there, by its name.
  const words = [...sent.map((f) => [f.path, f.label]), ...(turn.files ?? []).map((f) => [f.path, baseName(f.path)])]
    .reduce((all, [path, name]) => (path ? all.replaceAll(path, name!) : all), kept ?? "");
  return { ...turnOf(turn), role: turn.role, ...(files.length ? { files } : {}), ...(words ? { kept: words } : {}) };
}

async function keep(id: string): Promise<unknown> {
  const all = chats().filter((c) => !isWorkshopChat(c.id));
  // One being answered is kept once its answer is there: until then, as it was.
  if (!id) return { chats: all.map((c) => ({ id: c.id, was: chatDoor!.look(c.id, chats)?.run ? "" : stampOf(c) })), providers: await awayProviders() };
  const c = all.find((x) => x.id === id);
  if (!c) throw t(TEXT.noChat);
  const compact = compactOf(id);
  await measure(filesOf(c.turns));
  const whole: KeptChat = { id, title: c.title, at: c.updatedAt, model: modelOf(chatDoor!.settings(id)), turns: c.turns.map(keptTurn), ...(compact ? { compact } : {}) };
  return whole;
}

/** What was said on a device while this PC was off: into its chat, or a chat of its own beside it. */
async function merge(body: Body): Promise<{ chat: string }> {
  const { chat: id, as, from, turns: said, on } = body as unknown as RemoteMerge;
  const own = /^[\w-]{1,100}$/;
  if (!own.test(id) || !own.test(as) || isWorkshopChat(id) || isWorkshopChat(as) || !on?.provider) throw t(TEXT.noChat);
  const turns: SavedTurn[] = said.map((m) => ({ role: m.role === "user" ? "user" : "assistant", content: String(m.text ?? ""), at: Number(m.at) || Date.now() }));
  const x = {
    chat: id, as, turns, device: word(body, "device") || t("Other devices"),
    from: from ? { turns: Number(from.turns), at: Number(from.at) } : null,
    on: { provider: String(on.provider), model: String(on.model), ...(effortIn({ effort: on.effort }) != null ? { effort: on.effort } : {}), picked: on.picked === true },
  };
  const before = alreadyIn(loadChats(), x);
  if (before) return { chat: before };
  const ids = said.flatMap((m) => [...(m.files ?? []), ...(m.made ?? [])].map((f) => f.file));
  if (ids.some((f) => !files.has(f))) throw t(TEXT.noFile);
  // It goes in this chat: looked at only now, and again under its name once its files are in its folder.
  const busy = chatDoor!.look(id, loadChats)?.run != null;
  const to = joinChat(loadChats(), x, busy).chat.id;
  const taken = ids.map((f) => files.get(f)!);
  const paths = taken.length ? await Bridge.chatFilesAdopt(taken.map((f) => ({ chat: to, path: f.path, name: f.name }))) : [];
  for (const f of ids) files.delete(f);
  const placed = new Map(ids.map((f, i) => [f, { name: taken[i].name, path: paths?.[i] || taken[i].path }]));
  said.forEach((m, i) => {
    if (m.made?.length) {
      const files = m.made.map((f): ReplyFile => ({ path: placed.get(f.file)!.path, kind: f.kind === "edited" ? "edited" : "created" }));
      // The AI that goes on from here finds them.
      turns[i] = { ...turns[i], files, kept: `${turns[i].content}\n\nFiles made: ${files.map((f) => f.path).join(", ")}`.trim() };
    }
    if (!m.files?.length) return;
    const sent = m.files.map((f): SentItem => {
      const { name, path } = placed.get(f.file)!;
      const thumb = typeof f.thumb === "string" && f.thumb.length <= MAX_THUMB && /^data:image\/(png|jpeg);base64,[A-Za-z0-9+/=]+$/.test(f.thumb) ? f.thumb : "";
      return { kind: "file", label: name, detail: fileDetail({ name }), title: path, key: path, path, ...(thumb ? { thumb } : {}) };
    });
    turns[i] = { ...turns[i], sent, kept: `${sent.map((f) => `File: ${f.path}`).join("\n")}\n\n${turns[i].content}`.trim() };
  });
  const joined = joinChat(loadChats(), x, busy);
  // A CLI's session with nothing saying what it has seen would be taken as having seen all of it: a new one reads the whole chat.
  const session = cliOf(joined.chat.id) ? joined.chat.session : null;
  void Bridge.log(`merge ${turns.length} turns into chat ${joined.chat.id} (another device)`);
  saveChat({ ...joined.chat, session });
  if (x.on.picked) setChatModel(joined.chat.id, x.on.provider, x.on.model, x.on.effort);
  if (joined.name) nameChat(joined.chat.id, joined.name, "user");
  chatDoor!.joined(joined.chat.id, joined.first);
  return { chat: joined.chat.id };
}

/** An effort a device may ask for: one of the words the providers use. */
const effortIn = (body: Body) => (typeof body.effort === "string" && /^[a-z]{0,12}$/.test(body.effort) ? body.effort : undefined);

/** A GitHub repository by its name, "owner/name". */
const REPO = /^[\w.-]+\/[\w.-]+$/;
/** Who a device picked to play a role of a new project. */
function pickIn(said: unknown): OrchestraPick | null {
  const pick = (said ?? {}) as Body;
  return word(pick, "provider") && word(pick, "model") ? { provider: word(pick, "provider"), model: word(pick, "model"), effort: effortIn(pick) ?? "" } : null;
}

async function answerTo(island: Pick<Island, "answered">, what: string, body: Body): Promise<unknown> {
  if (!chatDoor) throw t(TEXT.noChat);
  const id = word(body, "chat");
  switch (what) {
    case "snapshot": {
      const looks = agentAt(id);
      await Promise.all([readProjects(), openProject(id)]);
      if (id && looks == null) {
        chatDoor.seen(id);
        // As its files are now: one may have gone since.
        await measure(filesIn(id));
      }
      // The pages already open get what they miss first: from here on they and this one are told the same.
      if (watched.pages) publish();
      const whole: RemoteWhole = { home: home(), chat: id && looks == null ? chat(id) : null, ...(looks != null ? { agent: agent(looks) } : {}) };
      if (looks != null) sent.set(id, { ...sentWhole(null), rest: JSON.stringify(whole.agent) });
      else if (id) sent.set(id, sentWhole(whole.chat));
      return whole;
    }
    case "search": {
      const said: RemoteHits = { hits: searchChats(chats().filter((c) => !isWorkshopChat(c.id)), word(body, "text")).map((hit) => ({ id: hit.chat.id, line: hit.snippet, match: hit.match })) };
      return said;
    }
    // Only for remote.rs, which reads the file: the path stays on this PC.
    case "made": {
      await openProject(id);
      const path = filesIn(id).find((f) => madeId(f.path) === body.file)?.path;
      if (!path) throw t(TEXT.noMade);
      return { path };
    }
    case "again": {
      const text = typeof body.text === "string" ? body.text.trim() : null;
      if (text === "") throw t(TEXT.changed);
      void Bridge.log(`${text == null ? "retry" : "edit"} in chat ${id} (another device)`);
      if (isProjectChat(id)) {
        if (!(await askMemberAgain(id, word(body, "turn"), text))) throw t(TEXT.noChat);
      } else {
        const why = await chatDoor.again(id, Number(word(body, "turn")), word(body, "was"), text);
        if (why) throw t(AGAIN[why]);
      }
      asked.add(id);
      changed();
      return {};
    }
    case "choose":
      if (!(await chooseFor(id, word(body, "turn"), Number(body.choice)))) throw t(TEXT.gone);
      asked.add(id);
      return {};
    case "send": {
      const own = !id && begun.has(word(body, "as")) ? word(body, "as") : "";
      const to = id || own || newChatId();
      if (isWorkshopChat(to) || (id && !isProjectChat(id) && !asked.has(id) && !chatDoor.look(id, chats))) throw t(TEXT.noChat);
      // A new chat starts on the model picked there.
      if (!id && word(body, "provider") && word(body, "model")) setChatModel(to, word(body, "provider"), word(body, "model"), word(body, "provider") === AGY ? undefined : effortIn(body));
      // Sent again because its answer got lost on the way: it went already.
      const key = word(body, "key");
      const before = key ? went.get(key) : undefined;
      if (before) return { chat: before };
      // Lumo opened again since its permissions were picked: never one that asks less without the user's leave again.
      if (own) begun.delete(own);
      else if (!id && word(body, "mode")) {
        const provider = word(body, "provider") || chatDoor.settings(null).chatProvider;
        setChatPermissions(to, withPermissionMode(permissionsFor(to, State.settings), provider, asksLess(word(body, "mode")) ? "default" : word(body, "mode")));
      }
      const ids = Array.isArray(body.files) ? body.files.map(String) : [];
      const taken = ids.flatMap((x) => files.get(x) ?? []);
      if (taken.length !== ids.length) throw t(TEXT.noFile);
      for (const x of ids) files.delete(x);
      if (key) went.set(key, to);
      if (went.size > 200) went.delete(went.keys().next().value!);
      asked.add(to);
      if (isProjectChat(to)) {
        if (!(await sendToMember(to, word(body, "text").trim(), taken))) throw t(TEXT.noChat);
      } else chatDoor.send(to, word(body, "text").trim(), taken);
      return { chat: to };
    }
    // Only remote.rs says this one, once the file is in the inbox.
    case "file":
      return { file: keepFile(word(body, "name"), word(body, "path")), name: word(body, "name") };
    case "discard":
      dropFile(word(body, "file"));
      return {};
    case "stop":
      // The mouse is let go at once, whatever the answer was doing.
      if (chat(id)?.computer) void Bridge.computerStop();
      if (isProjectChat(id)) await stopMember(id);
      else chatDoor.stop(id);
      return {};
    case "model":
      if (isProjectChat(id)) await setMemberModel(id, { provider: word(body, "provider"), model: word(body, "model"), effort: effortIn(body) ?? "" });
      else chatDoor.setModel(id, word(body, "provider"), word(body, "model"), effortIn(body));
      changed();
      return {};
    case "mode":
      return setMode(id, body);
    case "keys":
      void Bridge.log(`keyboard late on another device, ${word(body, "text").replace(/[^\x20-\x7e]/g, "").slice(0, 1000)}`);
      return {};
    case "rename":
    case "delete": {
      if (isProjectChat(id)) {
        // A project is deleted only on the PC, with all its threads in sight.
        if (what === "delete") throw t(TEXT.onPc);
        if (!word(body, "title").trim()) throw t(TEXT.noName);
        if (!(await renameProject(id, word(body, "title").trim()))) throw t(TEXT.noChat);
        return {};
      }
      if (isWorkshopChat(id) || !chatDoor.look(id, chats)) throw t(TEXT.noChat);
      void Bridge.log(`${what} chat ${id} (another device)`);
      if (what === "rename") {
        if (!chatDoor.rename(id, word(body, "title"))) throw t(TEXT.noName);
      } else {
        asked.delete(id);
        answering.delete(id);
        setMuted(id, false);
        chatDoor.remove(id);
      }
      changed();
      return {};
    }
    case "mute": {
      const it = word(body, "of");
      if (!agent(it) && (isProjectChat(it) ? !projectTitle(it) : isWorkshopChat(it) || !chatDoor.look(it, chats))) throw t(TEXT.noChat);
      setMuted(it, body.on === true);
      changed();
      return {};
    }
    // How it goes, and what comes, the home says.
    case "usage":
      refreshPlansNow();
      if (watched.pages) publish();
      return {};
    case "models":
      return models(body);
    case "project":
      return newProject();
    case "repos":
      return projectRepos();
    case "create": {
      if (!word(body, "title").trim()) throw t(TEXT.noName);
      const repos = Array.isArray(body.repos) ? body.repos.filter((r): r is string => typeof r === "string" && REPO.test(r)) : [];
      const chat = await createProject({ title: word(body, "title").trim(), goal: word(body, "goal"), repos, coordinator: pickIn(body.coordinator), thread: pickIn(body.thread) });
      if (!chat) throw t(TEXT.noChat);
      void Bridge.log(`new project ${chat} (another device)`);
      return { chat };
    }
    case "keep":
      return keep(id);
    case "merge":
      return merge(body);
    case "decide":
      return decide(island, body);
    default:
      throw t(TEXT.noChat);
  }
}

// ── What changes ──────────────────────────────────────────────────────────────

/** The pages open now, and the chats they show. */
let watched: { pages: number; chats: string[] } = { pages: 0, chats: [] };
let sentHome = "";
/** Each chat on a page, as it was last sent: all but its answer, the answer's text, and what it was said to be doing. */
const sent = new Map<string, { rest: string; text: string; does: string }>();
let last = -Infinity;
let timer: ReturnType<typeof setTimeout> | null = null;

const restOf = (c: RemoteChat) => JSON.stringify({ ...c, live: c.live != null });
const doesOf = (live: RemoteChat["live"] | undefined) => `${live?.label ?? ""}\n${live?.stopping ?? false}`;
/** A chat sent whole: what goes out next is told from here. */
const sentWhole = (c: RemoteChat | null) => ({ rest: c ? restOf(c) : "", text: c?.live?.text ?? "", does: doesOf(c?.live) });

function publish() {
  if (timer != null) clearTimeout(timer);
  timer = null;
  last = performance.now();
  if (!watched.pages) return;
  refreshPlansForDevices(false);
  const now = home();
  const key = JSON.stringify(now);
  if (key !== sentHome) {
    sentHome = key;
    void Bridge.remotePublish("home", now);
  }
  for (const id of watched.chats) {
    // A chat just opened there: its page gets it whole (`snapshot`) first.
    const before = sent.get(id);
    if (!before) continue;
    const looks = agentAt(id);
    if (looks != null) {
      const now = agent(looks);
      const rest = JSON.stringify(now);
      if (rest !== before.rest) void Bridge.remotePublish("agent", now, id);
      before.rest = rest;
      continue;
    }
    // An answer just made files: how big they are is asked first.
    const fresh = filesIn(id).filter((f) => !measured.has(measureKey(f)));
    if (fresh.length) {
      void measure(fresh).then(changed);
      continue;
    }
    const c = chat(id);
    if (!c) {
      // Deleted here.
      if (before.rest) void Bridge.remotePublish("chat", null, id);
      sent.set(id, sentWhole(null));
      continue;
    }
    const whole = sentWhole(c);
    if (whole.rest !== before.rest) {
      sent.set(id, whole);
      void Bridge.remotePublish("chat", c, id);
    } else if (c.live) {
      const step = stepOf(id, before.text, c.live);
      if (!step.add && step.at === before.text.length && whole.does === before.does) continue;
      sent.set(id, whole);
      void Bridge.remotePublish("live", step, id);
    }
  }
}

/** Past chats are read again only when needed: with no page open and no answer to tell of they aren't kept. */
const needed = () => watched.pages > 0 || asked.size > 0;

/** Something changed: the open pages hear of it, a few times a second at most. */
function changed() {
  notices();
  if (!watched.pages) return;
  const wait = last + EVERY_MS - performance.now();
  // Not left to the timer alone: with the PC locked, or something over the
  // island, the browser holds a page's timers back, and the answer would come whole.
  if (wait <= 0) publish();
  else timer ??= setTimeout(publish, wait);
}

// ── Notifications ─────────────────────────────────────────────────────────────

/** The requests a notification went out for, still waiting. */
const told = new Set<string>();
/** The chats asked from a device, whose answer is told to the devices when it comes. */
const asked = new Set<string>();
/** Those being answered now. */
const answering = new Set<string>();

/** Where the answer a device waits for in the chat `id` stands; `end`: what it came to, null with nothing to tell. */
function standing(id: string): { title: string; busy: boolean; waits: boolean; end: string | null } | null {
  if (isProjectChat(id)) {
    const p = projectAnswer(id);
    return p && { title: p.title, busy: p.busy, waits: false, end: oneLine(p.said) };
  }
  const look = chatDoor?.look(id, chats);
  if (!look) return null;
  const last = look.messages[look.messages.length - 1] as ChatMessage | undefined;
  // Stopped by the user: nothing to tell.
  const over = !last?.stopped && (last?.role === "assistant" || look.problem !== "");
  return {
    title: look.title || t("Chat"),
    busy: look.run != null,
    waits: look.queued.length > 0,
    end: !over ? null : look.problem || last?.failed ? t(TEXT.failed) : oneLine(last?.content ?? ""),
  };
}

function notices() {
  if (!State.settings.remoteOn) return;
  const requests = waiting();
  const muted = mutedNow();
  for (const id of told) {
    if (requests.some((r) => r.requestId === id)) continue;
    told.delete(id);
    void Bridge.remoteSettled(id);
  }
  for (const req of requests) {
    if (told.has(req.requestId)) continue;
    told.add(req.requestId);
    // It still waits on the page, for who opens it.
    if (muted((req.fromChat && req.chat) || req.pillId)) continue;
    const shown = remoteRequest(req, titleOf);
    const words = shown.questions.length ? TEXT.asksQuestion : shown.plan.length ? TEXT.asksPlan : TEXT.asksPermission;
    void Bridge.remoteNotify({
      tag: req.requestId,
      title: t(words, { name: shown.name }),
      body: shown.questions[0]?.question ?? (shown.plan.length ? shown.plan[0] : [shown.tool, shown.command].filter(Boolean).join(" · ")),
      to: `#/request/${encodeURIComponent(req.requestId)}`,
      waiting: requests.length,
      hereFirst: true,
    });
  }
  agents();
  if (!asked.size) return;
  for (const id of asked) {
    const now = standing(id);
    if (now?.busy) {
      answering.add(id);
      continue;
    }
    // Waiting for its turn: nothing of it is written yet.
    if (now?.waits || !answering.delete(id)) continue;
    asked.delete(id);
    if (now?.end == null || muted(id)) continue;
    void Bridge.remoteNotify({
      tag: `chat-${id}`,
      title: now.title,
      body: now.end || t(TEXT.answered),
      to: `#/chat/${encodeURIComponent(id)}`,
      waiting: requests.length,
      hereFirst: false,
    });
  }
  if (!needed()) kept = null;
}

/** Answers the devices from now on (main.ts, once the island is up). */
export function registerRemote(island: Pick<Island, "answered">) {
  void onEvent<{ id: number; what: string; body: Body }>("remote-ask", async ({ id, what, body }) => {
    try {
      await Bridge.remoteReply(id, await answerTo(island, what, body ?? {}));
    } catch (err) {
      await Bridge.remoteReply(id, null, String(err).replace(/^Error:\s*/, "") || t(TEXT.noChat));
    }
    if (!needed()) kept = null;
  });
  void onEvent<{ pages: number; chats: string[] }>("remote-watched", (now) => {
    if (now.pages > watched.pages) refreshPlansForDevices(true);
    watched = now;
    for (const id of sent.keys()) if (!now.chats.includes(id)) sent.delete(id);
    if (!now.pages) sentHome = "";
    if (!needed()) kept = null;
    keepProjects([...now.chats, ...asked]);
  });
  onChatsStored((list) => {
    kept = needed() ? [...list] : null;
    changed();
  });
  State.subscribe(changed);
  // The text of an answer in a chat that is not on screen changes nothing else here.
  void onEvent("chat-delta", changed);
  followProjects({
    changed,
    model: (provider, model, effort) => modelOf({ ...State.settings, chatProvider: provider as Settings["chatProvider"], chatModels: { ...State.settings.chatModels, [provider]: model }, chatEffort: effort, ...(provider === "anthropic" ? { model } : {}) }),
    made,
    sent: sentFiles,
    asks(tag, open, who, question, to) {
      if (!open) return void Bridge.remoteSettled(tag);
      if (mutedNow()(to)) return;
      void Bridge.remoteNotify({ tag, title: t(TEXT.asksQuestion, { name: who }), body: oneLine(question), to: `#/chat/${encodeURIComponent(to)}`, waiting: owed(), hereFirst: true });
    },
  });
  void Bridge.remoteReady();
}
