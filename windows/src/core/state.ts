// App state: what the island shows and remembers.

import type { ComputerRecap, ComputerState } from "./computer-use";
import type { ReplyFile } from "./file-names";
import { pausedPlanWaits } from "./computer-plan";
import type { ListenWatch } from "./listen";
import type { HeardLine } from "./heard";
import { newChatId, type AnswerWarning, type AskQuote } from "./chats";
import type { BotEmoteName, BotStateName, IslandMode, IslandViewName } from "./layout";
import type { EyeShape } from "../character/engine";
import {
  DEFAULT_MAIN_PILL, availablePills, orderPills, pillDefinition, sanitizeDeclared,
  toggleDeclared, type PillDefinition,
} from "./pills";
import type { AntigravityPlanUsage, CodexPlanUsage, PlanKind, PlanUsage } from "./plan";
import type { ProviderId } from "./providers";
import type { FileDiff } from "./diff";
import type { Bindings } from "./shortcuts";
import type { ChatFix, SharedContext } from "./bridge";
import type { EdgeLight } from "./layout";
import type { BackgroundInfo } from "./background";
import type { SentAgain, SentItem } from "./sent";
import { DEFAULT_COMPUTER_CURSOR } from "../character/wardrobe";
import { pillColor } from "./pill-colors";
import { MAINS, effectiveEffort, type Effort, type Power } from "./energy";
import { WORKSHOP_PREFIX, type ToolInfo } from "./tools";

export type AgentSource = "claudeCode" | "n8n" | "agent";
export type PillBadge = "approval" | "finished" | "error";

export interface AgentTask {
  id: string;
  name: string;
  color: string;
  state: BotStateName;
  stepIndex: number;
  steps: string[];
  /**
   * Position of the newest step in the whole session. `steps` is capped, so
   * `stepIndex` stops moving once it is full; this keeps counting.
   */
  stepSeq?: number;
  /**
   * What each step can show once opened (views/steps.ts), aligned with
   * `steps`. Only trusted while both have the same length: a place that
   * resets `steps` on its own simply leaves no detail.
   */
  stepDetails?: (StepDetail | null)[];
  /** When each step came (epoch ms, 0 when not known), aligned with `steps` and trusted as `stepDetails`. */
  stepTimes?: number[];
  source: AgentSource;
  isIntegration: boolean;
  emote?: BotEmoteName | null;
  miniEye?: EyeShape | null;
  pillBadge?: PillBadge | null;
  sessionCwd?: string | null;
  /** Claude Code's session, so "Open terminal" can find the window it runs in. */
  sessionId?: string | null;
  /** Claude's final message after Stop, one line; cleared when a new turn starts. */
  finalLine?: string | null;
  /** Why the turn stopped on an error (StopFailure's `error`, e.g. `rate_limit`, and its `error_details`); cleared when a new turn starts. */
  failure?: { code: string; details: string } | null;
  /** The title of the session the pill shows (/rename, else Claude Code's own): its name, with the folder beside it. */
  sessionTitle?: string | null;
  /** A program's sessions in the background, grouped on this pill (core/background.ts): how many run, answered, failed. */
  background?: BackgroundInfo | null;
}

/**
 * The whole of what a step's one line cuts short: the command, the path, the
 * prompt, the error. Kept only when the event carried it.
 */
export interface StepDetail {
  /** Plain text: the tool's description, a whole prompt or answer, an error. */
  text?: string;
  /** Monospace: a command, a path, a URL, a pattern. */
  code?: string;
}

/** The detail of `task.steps[index]`, when one was kept. */
export function stepDetailAt(task: AgentTask, index: number): StepDetail | null {
  const details = task.stepDetails;
  if (!details || details.length !== task.steps.length) return null;
  return details[index] ?? null;
}

export interface ApprovalInfo {
  requestId: string;
  sessionId: string;
  /** The pill the request belongs to: VS Code's or Cursor's (Claude Code), or an agent's (Codex…). */
  pillId: string;
  tool: string;
  command: string;
  /** What the agent says the request is for, in its own words (core/approvals.ts requestReason). */
  reason?: string;
  /** What the request does, when the agent did not say (core/approvals.ts requestKind): English, through t(). */
  kind?: { text: string; vars?: Record<string, string> };
  /** Set when Claude Code is asking a question rather than for a permission. */
  questions?: AskedQuestion[];
  /** Asked by the island's own chat (Claude Code provider): no session pill, and the chat comes back after. */
  fromChat?: boolean;
  /** Asked by a session in the background (core/background.ts), which isn't behind the pill the card borrows. */
  background?: boolean;
  /** Asked from inside one of the chat's agents (Claude Code's `agent_id`): that agent's row says it waits (core/chat-agents.ts). */
  subagentId?: string;
  /** "Allow for this session" can be offered: the same request is then allowed without a card until the session ends (session_rules.rs). */
  sessionAllow?: boolean;
  /** Allow is kept for the rest of the chat (Copilot CLI and Cursor CLI in Auto): the new look's card says so under its buttons. */
  remembered?: boolean;
  /** The agent whose own window can take the request instead ("Reply in Antigravity"): no click there leaves it to the agent. */
  answerIn?: string;
  /** Simple (a read, a command that only looks): answered on the closed island (core/approvals.ts). */
  quick?: boolean;
  /** Simple enough for the closed island, for a request waiting in line: whether it goes there is decided when it comes up. */
  simple?: boolean;
  /** The project of the session asking, when the pill is named after one (two sessions can share a pill). */
  project?: string;
  /** An email the AI wants to send (mail.rs, `mail_send`): shown whole, sent only with a click on Send. */
  email?: OutgoingEmail;
  /** A change to an email, or a file Gemini Live wants to write: what it does is in the card's words (`reason`). */
  change?: boolean;
  /** The plan Claude Code asks to start (ExitPlanMode), as steps: the card draws them as a list. */
  plan?: import("./agent-plan").PlanStep[];
  /** A file tool's request: the lines it adds and removes, and a Write's size (core/approvals.ts editStat), under the file on the card. */
  edit?: import("./approvals").EditStat;
  /**
   * Too long for the relay to forward whole (lumo-hook's `lumo_input_cut`):
   * the card shows its beginning and its end and says so in amber; the
   * agent's own window can show it whole, and "Allow for this session" is not
   * offered.
   */
  cut?: boolean;
  /** With `cut`: the size of the string shown only in part (`lumo_input_bytes`), for the line that says so. */
  cutBytes?: number;
  /** With `cut`: how much of it the card doesn't show (`lumo_input_hidden`). */
  cutHidden?: number;
  /**
   * Arguments the relay couldn't read (lumo-hook's `lumo_input_unread`): the
   * agent reads them one way, Lumo another. Never allowed from the island
   * (pipe.rs refuses it too): only Deny, and the agent's own window.
   */
  unread?: boolean;
  /**
   * A computer use action of the chat (core/computer.ts): the point it acts on,
   * in the pixels of the agent's last screenshot, when it has one (a click, a
   * move, a scroll, a drag's end). The card shows the screen around it.
   */
  computerAt?: [number, number];
  /** The island chat that asks (lumo-hook's `lumo_chat`, its LUMO_CHAT_ID): a computer use card says the step of that chat's plan only. */
  chat?: string;
  /** A local model's command (terminal.rs): who asks, and how it will run, shown on the card. */
  terminal?: import("./terminal").TerminalAsk;
}

/**
 * A plan the island's own chat asks to start: it is asked in the chat, over
 * the field, rather than on the permission card.
 */
export function planAskInChat(req: ApprovalInfo | null | undefined): boolean {
  // A plan too long to show whole goes on the card, which says so in amber.
  return req?.fromChat === true && (req.plan?.length ?? 0) > 0 && req.cut !== true && req.unread !== true;
}

/**
 * A request whose one line doesn't say what it allows: an email, a question's
 * options, a plan's steps, the point of a click, how a command will run, what
 * was cut or couldn't be read. It is answered on its card, never beside the line.
 */
export function needsItsCard(req: ApprovalInfo): boolean {
  return Boolean(req.email || req.questions || req.change || req.plan?.length || req.computerAt || req.terminal || req.cut || req.unread);
}

/** Asked by a session behind its pill: the pill waits with it, and is at work again once it is answered. */
export function holdsItsPill(req: ApprovalInfo): boolean {
  return !req.fromChat && !req.background;
}

/** An email on its card: from the Email pill's account, to whom, what. */
export interface OutgoingEmail {
  from: string;
  to: string[];
  cc: string[];
  subject: string;
  body: string;
  /** The files attached: each one's name, size in bytes and full path. */
  attachments: { name: string; size: number; path: string }[];
  /** The accounts a new email may go from, when there is more than one: the card's From picks one. */
  accounts?: string[];
  /** What the card checks the fields against (mail_send.rs card_mail). */
  limits?: import("./mail-edit").MailLimits;
}

/** One question of an AskUserQuestion call. */
export interface AskedQuestion {
  question: string;
  options: { label: string; description: string }[];
  multiSelect: boolean;
}

/** The tokens a local model made for an answer, and the seconds from its first token to its last (lumo-local `Seen::Made`). */
export interface TokenSpeed {
  tokens: number;
  secs: number;
  /** Of `tokens`, the reasoning (the model's own, and its text before the answer showed). */
  reasoning?: number;
  /** The tokens of the question it read, when the server said; and how long reading took. */
  promptTokens?: number;
  promptSecs?: number;
  /** The whole turn, its tools included. */
  totalSecs?: number;
}

export interface ChatMessage {
  id: number;
  role: "user" | "assistant";
  content: string;
  /** When it was sent or answered (epoch ms), shown under it as "2 min ago"; none in chats saved before. */
  at?: number;
  /** An answer cut short by the Stop button. */
  stopped?: boolean;
  /** No answer: what went wrong, said in the chat where it was asked (never saved). */
  failed?: boolean;
  /** The answer came, but the CLI ended its turn with an error: said under it (ChatReply.warning). */
  warning?: AnswerWarning;
  /** What puts the CLI right, as a card in its place (failed) or under it (views/chat-fix.ts): in memory only. */
  fix?: ChatFix;
  /** Its place in Rust's conversation (chat.rs), once recorded there; editing cuts it there. */
  turn?: number;
  /** What Rust's conversation holds for it, when not `content` (an agent that answered nothing, a question asked of an agent). */
  kept?: string;
  /** A question's: the agent it was asked of (Ask), shown as a quote over it. */
  ask?: AskQuote;
  /** A user message delivered mid-turn at the next step while the assistant worked. */
  midTurn?: boolean;
  /** The commands a local model ran in its terminal while answering (terminal.rs), shown above the answer; saved with the chat. */
  commands?: import("./terminal").RanCommand[];
  /** The files the answer made or changed (`chat-file` events), on the computer or, a local model's, in its folder of copies (workspace.rs): cards under it (views/file-links.ts); saved with the chat. */
  files?: ReplyFile[];
  /** The answer's turn used the computer: its plan as it ended, shown under it (computer.rs, saved with the chat). */
  computer?: ComputerRecap;
  /** A local model's answer: the tokens it made and in how many seconds (`chat-tokens`), the line under it; saved with the chat. */
  speed?: TokenSpeed;
  /** A question: what went with it (core/sent.ts), shown on its bubble; saved with the chat. */
  sent?: SentItem[];
  /** The same, as it went, to send again on Edit: kept in memory only. */
  again?: SentAgain;
}

/** A chat currently answering, thinking, calling tools, compacting, or just finished, for the home's list. */
export interface ActiveChatRun {
  chatId: string;
  /** Who answers ("Claude Code", "Unsloth Studio", "Sonnet 4.5"…). */
  who: string;
  color: string;
  /** The chat's title (first question, shortened). */
  title: string;
  /** What the chat is doing right now ("Writes…", "Thinking…", "Done"…). */
  line: string;
  /** True for a few seconds right after the chat finished answering. */
  done?: boolean;
  /** True for a few seconds right after the chat failed with an error. */
  failed?: boolean;
}

export type PromptContext =
  | { kind: "window"; appName: string; title: string; url?: string }
  | { kind: "file"; name: string; path?: string };

/** A fresh, idle task for a catalog pill, in the colour the user gave it if any. */
function taskFor(def: PillDefinition, colors: unknown, name = def.name): AgentTask {
  return {
    id: def.id, name, color: pillColor(def.id, def.color, colors), state: "idle", stepIndex: 0, steps: [],
    source: def.source, isIntegration: true,
  };
}

/**
 * A pill whose sessions arrive as hook events: an agent's, or a workspace
 * tool's (VS Code, Cursor…), which is a catalog pill too. Not a service's.
 */
export function isSessionTask(task: AgentTask): boolean {
  return task.source === "claudeCode" || task.source === "agent";
}

/** What an integration poller last reported. */
export interface IntegrationInfo {
  data: Record<string, unknown>;
  error: string | null;
  loaded: boolean;
  configured: boolean;
}

/**
 * When the open island closes on its own: some seconds after the mouse
 * leaves ("timer"), as soon as it leaves, on a click
 * elsewhere, or never (Esc, a shortcut or the tray).
 */
export type IslandCloseMode = "timer" | "leave" | "click" | "never";

export function parseCloseMode(v: unknown): IslandCloseMode {
  return v === "timer" || v === "leave" || v === "click" || v === "never" ? v : "leave";
}

/**
 * How much Lumo moves on his own: "still" (only when something happens, as
 * before 0.3.1), "calm" (he hovers, breathes and looks around) or "lively".
 */
export type LumoMotion = "still" | "calm" | "lively";

export function parseMotion(v: unknown): LumoMotion {
  return v === "still" || v === "lively" ? v : "calm";
}

/** The engine's ambient amount for a motion setting. */
/** Settings → Security lets the AI read the email or the calendar: anything but "none". */
export function aiReads(v: unknown): boolean {
  return v !== "none";
}

/** Settings → Security → Email lets the AI send email: "Read and send", or "Read, send and manage". */
export function aiSends(v: unknown): boolean {
  return v === "send" || v === "manage";
}

export function motionAmount(v: unknown): number {
  const m = parseMotion(v);
  return m === "still" ? 0 : m === "lively" ? 1.8 : 1;
}

/** Who plays a role of the orchestra (orchestra.rs Pick): "" in a field = the chat's own provider, model or effort. */
export interface OrchestraPick {
  provider: string;
  model: string;
  effort: string;
}

export interface Settings {
  soundEnabled: boolean;
  soundVolume: number;
  autoCloseInterval: number;
  /** Declared pills next to the main one (at most 4), in the order they were added. */
  activeIntegrations: string[];
  /** The always-on workspace pill: VS Code, Cursor, Codex or Antigravity. */
  mainPill: string;
  /** "primary", "cursor", or `at:<x>,<y>` for one display (logical origin). */
  screen: string;
  /** How big the island is drawn (1 = its usual size). */
  islandZoom: number;
  /** How far the island sits from its edge of the screen: "none", "light", "medium" or "wide". */
  islandEdgeGap: string;
  /** How wide the closed island is: "normal", "narrower", "narrow" or "lumo" (layout.ts compactWidth). */
  islandCompactWidth: string;
  /** The edge the island hangs from, and how far from its middle (owned by Rust). */
  islandDock: string;
  islandOffset: number;
  /** Floating: how far from the top or bottom edge it grows from (island.rs owns it). */
  islandFloat: number;
  /** Width of the open island and its height (0 = each view's own); owned by Rust. */
  islandWidth: number;
  islandHeight: number;
  /** The size each view was dragged to, by its slot (layout.ts sizeSlot); a view with none takes the two above. Owned by Rust. */
  islandSizes?: Partial<Record<string, { width: number; height: number }>>;
  /** How big the icons are drawn (1 = their usual size). */
  iconScale: number;
  /** When the open island closes on its own (settings.rs island_close). */
  islandClose: IslandCloseMode;
  /** The closed island opens when the mouse rests on it. */
  islandHoverOpen: boolean;
  /** The closed island goes away a minute after the mouse left it. */
  islandAutoHide: boolean;
  /** The closed island says what the AI is doing and what just happened (core/compact.ts). */
  compactActivity: boolean;
  /** The closed island shows the music playing (media.rs). */
  compactMedia: boolean;
  autostart: boolean;
  hooksInstalled: boolean;
  /** Claude model used by the chat. */
  model: string;
  /** Show the Claude plan pill (5 h and weekly limits) in the island's header. */
  showPlanInNotch: boolean;
  /** Lumo's status line relay is installed in Claude Code's settings. */
  planRelayInstalled: boolean;
  /** Show the Codex plan pill in the island's header. */
  showCodexPlanInNotch: boolean;
  /** Show the Antigravity CLI pill in the island's header. */
  showAntigravityPlanInNotch: boolean;
  /** Lumo's relay is agy's status line, which brings its quotas (agy_status_line.rs). */
  agyPlanRelayInstalled: boolean;
  /** Lumo opens agy in a hidden console now and then for its quotas. Off by default. */
  agyQuotaBackground: boolean;
  /**
   * The plan pills turned off in Settings ("codex", "antigravity"): an added
   * agent's pill shows on its own otherwise.
   */
  hiddenPlanPills: string[];
  /** Ask Anthropic for the Claude plan's usage with Claude Code's sign-in (plan_usage.rs). */
  planUsageOnline: boolean;
  /** Simple permission requests are answered on the closed island (core/approvals.ts). */
  quickApprovals: boolean;
  /** The Email pill leaves out the promotional emails (mail.rs). */
  mailHidePromotions: boolean;
  /** The Email pill's sources: the server over IMAP (mail.rs), the classic Outlook on this PC (outlook.rs). */
  mailImap: boolean;
  mailOutlook: boolean;
  /** Settings → Security: Lumo starts Outlook in the background once, when it starts (outlook.rs). */
  outlookStart: boolean;
  /** Settings → Pills → Email → IMAP: the accounts paused with their switch, by address (mail.rs). */
  mailPaused: string[];
  /** Settings → Chat: the CLIs taken out of the chat's provider list ("Show in the chat"). */
  hiddenChatProviders: string[];
  /** Settings → General → Energy (core/energy.ts): "none", "light", "auto" or "saver". */
  energyMode: string;
  /** With "auto" on mains power: "none" or "light". */
  energyOnPower: string;
  /** The right-click menu's own items, in order (core/context-menu.ts). */
  contextMenu: string[];
  /** Who the chat talks to (see core/providers.ts); picked in the chat view. */
  chatProvider: ProviderId;
  /** The model picked for each provider other than Anthropic, by provider id. */
  chatModels: Record<string, string>;
  /** Claude Code's effort for the chat ("low" … "max"); "" = Claude Code's default. */
  chatEffort: string;
  /** The chat shows the projects (views/orchestra.ts): their list, or one open with its coordinator and threads. */
  orchestraMode: boolean;
  /** The coordinator of the last project made: New project starts from it ("" = the chat's own). */
  orchestraCoordinator: OrchestraPick;
  /** The threads of the last project made: one provider, model and effort for all of them ("" = the chat's own). */
  orchestraThread: OrchestraPick;
  /** The projects in the order dragged to in their list, by id; one not in it (new since) comes first. */
  orchestraOrder: string[];
  /** What the chat's CLIs may do without asking (core/providers.ts PERMISSION_MODES). */
  chatPermissionMode: string;
  /** Antigravity CLI's own mode, apart from the others' (its Auto lets every command run); "" until picked (core/providers.ts storedPermissionMode). */
  chatPermissionModeAgy: string;
  /** How far a model server's tools are kept from the computer: "high" or "low" (core/providers.ts parseSandboxLevel). */
  localSandbox: "high" | "low";
  /** A quiet line next to the chat's model picker with what the provider has left (core/chat-usage.ts). */
  chatShowUsage: boolean;
  /**
   * Every chat message carries the folder open in File Explorer, as if picked
   * from the screen button. Off until the user turns it on in Settings → Security.
   */
  chatShareExplorer: boolean;
  /** Every message carries the open windows and their documents (desk.rs). Off by default. */
  chatShareOpen: boolean;
  /** Every message carries the browsers' open tabs (core/screen.ts autoShare). Off by default. */
  chatShareTabs: boolean;
  /** The CLIs a chat runs may read the files given to the other chats too, the whole inbox (files.rs). Off by default: each chat's own folder only. */
  chatOtherFiles: boolean;
  /** The chat's Claude Code may see the screen, click and type (Windows; computer.rs). Off by default. */
  chatComputerUse: boolean;
  /** The models the chat's Claude Code hands the work on the screen to: the
   *  one that plans it and the one that does its steps (an empty model: the
   *  chat's own). Settings → Security, under computer use. */
  computerPlanner: OrchestraPick;
  computerExecutor: OrchestraPick;
  /** The chat's Claude Code and its agents may open websites in hidden tabs of their own (browser.rs). Off by default. */
  chatBrowser: boolean;
  /** Lumo's own web search for the providers without one (web_search.rs). Off until turned on. */
  chatWebSearch: boolean;
  /** The search service with the user's own key that the web search always asks first: "tavily", "brave", "exa", or "" for the free search alone (web_search.rs Service). */
  webSearchService: string;
  /** Settings → Security: a local model may run commands in its chat's folder, in the Windows sandbox (terminal.rs). Off by default. */
  localTerminal: boolean;
  /** Whether one of those commands may ask for the internet on its card: "ask" or "never". */
  localTerminalNetwork: "ask" | "never";
  /** The most a command may take, in seconds: 30, 120 or 600. */
  localTerminalTimeout: number;
  /** Settings → Other devices: their page is served by this PC (remote.rs). Off until the user turns it on. */
  remoteOn: boolean;
  /** The port that page is on. */
  remotePort: number;
  /** The devices may answer permission requests and questions. */
  remoteAnswer: boolean;
  /** Allow from a device only after its Face ID, fingerprint or Windows Hello. */
  remoteConfirm: boolean;
  /** A message sent from a device may use the computer. */
  remoteComputer: boolean;
  /** While the devices may come in, this PC on mains stays awake. */
  remoteAwake: boolean;
  /** The devices keep the chats and ask Claude or Google by themselves while this PC is off. Off until the user turns it on. */
  remoteAlone: boolean;
  /** The providers they ask with this PC's own key, picked in Settings, instead of one made for them (providers.ts awayKey). */
  remoteAlonePcKeys: string[];
  /** The keys for that open on a device only after its Face ID, fingerprint or Windows Hello. */
  remoteAloneConfirm: boolean;
  /** A local model's chat compacts itself before a question once its context is over 80 % (settings.rs). */
  chatAutoCompact: boolean;
  /** A local model's answer shows the tokens it made and how many a second, on a line under it (settings.rs). */
  chatTokenSpeed: boolean;
  /** The rounds of tools one answer of a local model may take: 25, 50, 100, 200 or 500 (local_chat.rs tool_rounds). */
  localToolRounds: number;
  /** Once its first answer is in, the chat's own provider names the chat (chat_title.rs). Off: the start of the first question. */
  chatAiTitles: boolean;
  /** The model that names the chats: "light", the provider's lightest, or "chat", the chat's own. */
  chatTitleModel: "light" | "chat";
  /** Settings → Chat → Chat files: each chat, its conversation and its files, saved as it goes (backup.rs). On by default. */
  chatBackup: boolean;
  /** Where the backups go; empty, `backup` in Lumo's own folder. */
  chatBackupDir: string;
  /** Days a deleted chat's backup is kept before it goes to the Recycle Bin: 7, 30 or 90, or 0 for always. */
  chatBackupKeepDays: number;
  /** A deleted chat's folder goes to the Recycle Bin rather than being deleted for good (files.rs). On by default. */
  chatTrashFolders: boolean;
  /**
   * Whether an image line in the chat's answers is downloaded and shown at once
   * (views/rich/image.ts, web_image.rs). Off: the card shows only its site and a
   * way to open it in the browser. From Settings → Security, off at the first start.
   */
  webImages: boolean;
  /** An email's images shown at once in the Email view, with no click on Load images (its tracking pixels never). Settings → Security, off by default, only with webImages. */
  mailImagesAlways: boolean;
  /** What the AI may do with the email, from Settings → Security: "manage" (the first start), "send" (read, and send with a click on each email's card), "read" or "none" (mail.rs access). */
  aiMailAccess: string;
  /** The same for the calendar's events. */
  aiCalendarAccess: string;
  /** Whether the chat's AI may read the GitHub account set in Lumo: "read" (the first start) or "none" (github_tools.rs). */
  aiGithubAccess: string;
  /** Model server addresses once connected; empty means not connected. */
  ollamaUrl: string;
  lmstudioUrl: string;
  customUrl: string;
  /** Unsloth Studio's address once connected, "" before. */
  unslothUrl: string;
  /** Lumo starts Unsloth Studio when the chat needs it, and stops it again (unsloth_studio.rs). */
  unslothAutoStart: boolean;
  /** When the Unsloth Studio Lumo started stops: minutes with no question ("5", "15", "60"), "exit" or "never". */
  unslothStopAfter: string;
  /** Mantissa's folder once connected, "" before (mantissa.rs); the model it runs is chatModels.mantissa. */
  mantissaDir: string;
  /** The address Lumo's Mantissa answers at once connected, "" before. */
  mantissaUrl: string;
  /** Lumo starts Mantissa when the chat needs it, and stops it again. */
  mantissaAutoStart: boolean;
  /** When the Mantissa Lumo started stops, as unslothStopAfter. */
  mantissaStopAfter: string;
  /** The graphics card's memory in GB, which picks Inkling's longest context and its drafter: "" (Automatic: this PC's card), "24" (or more), "16", "12" or "8". */
  mantissaVram: string;
  /** The context Inkling starts with, in tokens; 0 for the most the card takes (Qwen4's is its setup's). */
  mantissaContext: number;
  /** Inkling reads pictures (its image encoder, when it is built). */
  mantissaVision: boolean;
  /** Inkling drafts with its drafter (mtp.safetensors, when it is there). */
  mantissaDrafter: boolean;
  /** Mantissa keeps Chinese, Japanese and Korean characters out of its answers (settings.rs mantissa_block_cjk). */
  mantissaBlockCjk: boolean;
  /** Sessions another program starts on its own: "grouped" (one pill per program), "single" or "hidden" (core/background.ts). */
  backgroundSessions: string;
  /** Global shortcuts the user changed, by action id (see core/shortcuts.ts). */
  shortcuts: Bindings;
  /** How much Lumo moves on his own; read it through parseMotion. */
  lumoMotion: string;
  /**
   * The mouse Claude wears while it uses the computer, picked in the wardrobe:
   * "direct" (a dark arrow) or "lucciola" (a butter one). Read it through
   * parseComputerCursor (character/wardrobe.ts).
   */
  computerCursor: string;
  /** Corners close in on where Claude is about to click (the wardrobe's Aim). */
  computerAim: boolean;
  /**
   * A colour of the user's own for a pill's Lumo, by pill ID ("#RRGGBB").
   * Empty means the catalog's colours; read it through core/pill-colors.ts.
   */
  pillColors: Record<string, string>;
  /**
   * Interface language: "" follows the system (when Lumo has its language,
   * else English), or one of src/i18n's ten codes ("fr", "pt-BR", "zh-Hans"…).
   */
  language: string;
  /** When Lumo opens, one look at GitHub for a newer release (Settings → Updates). */
  updateCheckOnOpen: boolean;
  /** Settings → Updates → Beta versions: the check looks at the beta build too. Off unless turned on. */
  updateBeta: boolean;
  /** The new look's light along the island's edge, picked in the wardrobe:
   * "full", "soft", "line" or "glow" (look-new.css, parseEdgeLight). */
  islandEdgeLight: string;
  /** The home shows the live activities (its "⋯" menu puts them away). */
  homeActivities: boolean;
  /** Settings → Island → Google Calendar: each calendar of the account on (true) or off (false) for the island, by ID; one not here follows Google Calendar's own choice. */
  googleCalendars: Record<string, boolean>;
  /** Settings → Agents → Progress summaries: the chat's Claude Code agents say
   * now and then what they are doing (a few tokens more). On unless turned off. */
  agentProgressSummaries: boolean;
  /**
   * Gemini Live (Settings → Voice): "gemini-3.8-live", its Extended Thinking,
   * or a newer Live model of liveModels.
   */
  liveModel: string;
  /**
   * The Live models newer than Gemini 3.8 that Google lists for the user's
   * key, by id and name, as last asked when Settings → Voice opened.
   */
  liveModels: { id: string; name: string }[];
  /** Extended Thinking's level: "low", "medium" or "high". */
  liveThinking: string;
  /** One of Google's voices; "" lets Gemini pick. */
  liveVoice: string;
  /** Who takes what Gemini can't do: "claude-code" or "antigravity-cli". */
  liveHelper: string;
  /** The helper's model: "default" (its own choice), else one the chat's picker offers for it. */
  liveHelperModel: string;
  /** Claude Code's effort for the helper ("low" … "max"); "" = its own default. */
  liveHelperEffort: string;
  /** Gemini may take a screenshot when it decides it needs one, during a call. */
  liveScreen: boolean;
}

export const DEFAULT_SETTINGS: Settings = {
  soundEnabled: true,
  soundVolume: 0.12,
  autoCloseInterval: 15,
  activeIntegrations: [
    "integration_resend", "integration_n8n", "integration_vercel", "integration_github",
  ],
  mainPill: DEFAULT_MAIN_PILL,
  screen: "primary",
  islandZoom: 1.15,
  islandEdgeGap: "light",
  islandCompactWidth: "narrower",
  islandDock: "top",
  islandOffset: 0,
  islandFloat: 0,
  islandWidth: 640,
  islandHeight: 0,
  islandSizes: {},
  iconScale: 1.25,
  islandClose: "leave",
  islandHoverOpen: true,
  islandAutoHide: false,
  compactActivity: true,
  compactMedia: true,
  autostart: false,
  hooksInstalled: false,
  model: "claude-opus-5-5",
  showPlanInNotch: false,
  planRelayInstalled: false,
  showCodexPlanInNotch: false,
  showAntigravityPlanInNotch: false,
  agyPlanRelayInstalled: false,
  agyQuotaBackground: false,
  hiddenPlanPills: [],
  planUsageOnline: false,
  quickApprovals: true,
  mailHidePromotions: false,
  mailImap: true,
  mailOutlook: false,
  outlookStart: true,
  mailPaused: [],
  hiddenChatProviders: [],
  energyMode: "auto",
  energyOnPower: "light",
  contextMenu: ["newChat", "pin", "sound", "activities", "center", "settings"],
  chatProvider: "anthropic",
  chatModels: {},
  chatEffort: "",
  orchestraMode: false,
  orchestraCoordinator: { provider: "", model: "", effort: "" },
  orchestraThread: { provider: "", model: "", effort: "" },
  orchestraOrder: [],
  chatPermissionMode: "default",
  chatPermissionModeAgy: "",
  localSandbox: "high",
  chatShowUsage: false,
  chatShareExplorer: false,
  chatShareOpen: false,
  chatShareTabs: false,
  chatOtherFiles: false,
  chatComputerUse: false,
  computerPlanner: { provider: "", model: "", effort: "" },
  computerExecutor: { provider: "", model: "", effort: "" },
  chatBrowser: false,
  chatWebSearch: false,
  webSearchService: "",
  localTerminal: false,
  localTerminalNetwork: "ask",
  localTerminalTimeout: 120,
  remoteOn: false,
  remotePort: 4870,
  remoteAnswer: true,
  remoteConfirm: false,
  remoteComputer: false,
  remoteAwake: true,
  remoteAlone: false,
  remoteAlonePcKeys: [],
  remoteAloneConfirm: false,
  chatAutoCompact: true,
  chatTokenSpeed: true,
  localToolRounds: 100,
  chatAiTitles: true,
  chatTitleModel: "light",
  chatBackup: true,
  chatBackupDir: "",
  chatBackupKeepDays: 30,
  chatTrashFolders: true,
  webImages: false,
  mailImagesAlways: false,
  aiMailAccess: "manage",
  aiCalendarAccess: "read",
  aiGithubAccess: "read",
  ollamaUrl: "",
  lmstudioUrl: "",
  customUrl: "",
  unslothUrl: "",
  unslothAutoStart: true,
  unslothStopAfter: "15",
  mantissaDir: "",
  mantissaUrl: "",
  mantissaAutoStart: true,
  mantissaStopAfter: "15",
  mantissaVram: "",
  mantissaContext: 0,
  mantissaVision: true,
  mantissaDrafter: true,
  mantissaBlockCjk: false,
  backgroundSessions: "grouped",
  shortcuts: {},
  lumoMotion: "calm",
  computerCursor: DEFAULT_COMPUTER_CURSOR,
  computerAim: true,
  pillColors: {},
  language: "",
  updateCheckOnOpen: true,
  updateBeta: false,
  islandEdgeLight: "glow",
  homeActivities: true,
  googleCalendars: {},
  agentProgressSummaries: true,
  liveModel: "gemini-3.8-live",
  liveModels: [],
  liveThinking: "medium",
  liveVoice: "",
  liveHelper: "claude-code",
  liveHelperModel: "default",
  liveHelperEffort: "",
  liveScreen: true,
};

type Listener = () => void;

/** Live diffs kept per pill (oldest dropped first). */
export const MAX_DIFFS_PER_PILL = 50;
/** A pill's diffs are forgotten after an hour without a new one. */
export const DIFF_TTL_MS = 3_600_000;

/** A chat put aside while the other slot is on screen (AppState.useSlot). */
interface ParkedChat {
  chatId: string;
  chatHistory: ChatMessage[];
  chatSession: string | null;
  droppedFile: AppState["droppedFile"];
  moreFiles: AppState["moreFiles"];
  promptContext: PromptContext | null;
}

class AppState {
  mode: IslandMode = "hidden";
  view: IslandViewName = "overview";

  tasks: AgentTask[] = [];
  focusId: string | null = null;

  stateOverride: BotStateName | null = null;
  /** How Lumo looks during a Gemini Live call (src/live/session.ts); null otherwise. */
  liveState: BotStateName | null = null;
  /** A Gemini Live call is on: the island opens on it, and the compact island stays. */
  liveActive = false;
  /** Claude is using the computer for the chat: the island stays compact and on screen. */
  computerActive = false;
  /**
   * The turn that uses the computer, as Rust last said (`computer-state`):
   * who, the plan, paused or not. Null when no computer use is under way.
   */
  computer: ComputerState | null = null;
  /**
   * The chat is answering: who answers (the model the answer was asked of, not
   * the one picked since), in its colour, and what it is doing, in words
   * ("Reading main.ts"), or null once the answer is being written. For the
   * closed island (core/compact.ts), with the chat it is for (its plan shows there too).
   */
  chatActivity: { who: string; color: string; label: string | null; chatId?: string } | null = null;
  /** Every chat currently answering, thinking, calling tools or compacting, for the home's list. */
  activeChats: ActiveChatRun[] = [];
  /** A question the chat asks as soon as it is on screen (an email's buttons). */
  chatAsk: string | null = null;
  /** The pull requests Lumo listens to for the chat (core/listen.ts, listen.rs). */
  listening: ListenWatch[] = [];
  /**
   * What a watch heard for a chat the user has not seen since, a line per
   * chat, newest last (core/heard.ts): the closed island, the waves and Past
   * chats say so until that chat is opened. Not kept across a restart.
   */
  listenPending: HeardLine[] = [];
  /** The plan icon shows in the chat: there are plans to look at (island/plan.ts). */
  planIcon = false;
  /** The plan is open, not folded into its icon (the icon looks pressed). */
  planOpen = false;
  /**
   * Every plan island/plan.ts holds, the newest first, those under way then
   * those done (island/plan.ts): the new look draws a chat's own in that chat
   * (views/plan-strip.ts) and the ones under way on the home.
   */
  plans: import("./agent-plan").AgentPlan[] = [];
  /** A chat the home asked the chat to open (a plan's row): the chat opens it and clears this. */
  chatToOpen: string | null = null;

  /** Cursor in logical screen pixels, origin top-left (like AppState.mousePosition). */
  mouse = { x: 0, y: 0 };
  /** Cursor relative to the island's top-left corner. */
  mouseInIsland = { x: 0, y: 0 };

  isPinned = false;
  paused = false;
  /** The power source (energy.rs), for Settings → General → Energy. */
  power: Power = MAINS;
  /** The session is locked (island.rs): the island draws nothing, the music is not asked. */
  screenLocked = false;

  /** How hard Lumo works now (core/energy.ts). */
  get effort(): Effort {
    return effectiveEffort(this.settings.energyMode, this.settings.energyOnPower, this.power);
  }

  /** The upload bar: how far the copy into the inbox is (upload/meter.ts). */
  uploadProgress = 0;
  /** The names of the files on the upload bar now: several when they were dropped together. */
  uploadNames: string[] = [];
  /** Each of `uploadNames`'s own bar, in the same order. */
  uploadParts: number[] = [];
  /** A dropped file just landed in the chat: it says so until `until` (Date.now()). */
  uploadedNote: { name: string; until: number } | null = null;
  fileDragOver = false;

  promptContext: PromptContext | null = null;
  /**
   * The file added to the chat; `sent` once it went with a question, and
   * `sentWith` that question's id, so editing it sends the file again (views/chat.ts).
   */
  droppedFile: { name: string; path: string; sent?: boolean; sentWith?: number } | null = null;
  /** More files added while `droppedFile` still waited: they go with the same question. */
  moreFiles: { name: string; path: string }[] = [];
  noteMessage: string | null = null;
  /** What a sharing shortcut just took, for the chat to pick up (island/shortcuts.ts). */
  incomingShare: SharedContext | null = null;
  chatHistory: ChatMessage[] = [];
  /** The model picker or the past chats are open: the chat takes its full height. */
  chatPanelOpen = false;
  /** The open list is the Listening panel, which wants more room (core/layout.ts CHAT_LISTENING). */
  /** A chat panel that wants the most room, the Listening one aside: the new look's usage menu. */
  chatPanelTall = false;
  listeningOpen = false;
  /**
   * A picture of the chat's previews, opened big: it fills the whole open
   * island, and Lumo steps out of its way (views/picture.ts, island.ts).
   */
  picture: { src: string; caption: string } | null = null;
  /** The id of the current chat in the history (chats.ts). */
  chatId = newChatId();
  /**
   * What the chat view shows: the chat, or the tool workshop (views/forge.ts),
   * a chat of its own with its own history, opened from the Tools tab.
   */
  chatSlot: "chat" | "forge" = "chat";
  /** The other slot's chat, put aside while this one is on screen (useSlot). */
  private parkedChats: Partial<Record<"chat" | "forge", ParkedChat>> = {};
  /** The user's tools (tools.rs), as the Tools tab lists them. */
  tools: ToolInfo[] = [];
  /**
   * The Tools tab opened the workshop: Add a tool (`edit` null), or Change
   * with Lumo on a tool. The chat view takes it on its next draw.
   */
  forgeAsk: { edit: ToolInfo | null } | null = null;
  /** The Claude Code session the current chat continues, if Claude Code answered it. */
  chatSession: string | null = null;
  pendingApproval: ApprovalInfo | null = null;
  /**
   * Requests that came while the card was up, oldest first: each comes up
   * in turn once the one before is answered.
   */
  approvalQueue: ApprovalInfo[] = [];
  /** The pill that was in front when the card came up; it comes back after. */
  focusBeforeApproval: string | null = null;
  /** Whether the island was pinned (Ctrl+P) when the card came up; it is again after. */
  pinnedBeforeApproval: boolean | null = null;

  integrations: Record<string, IntegrationInfo> = {};

  /** Claude's 5 h / weekly limits, from the status line (null until the first call). */
  planUsage: PlanUsage | null = null;
  /** Codex's limits, from `codex app-server` (null until it has answered). */
  codexPlanUsage: CodexPlanUsage | null = null;
  /** Antigravity CLI's quotas, from `agy -p /usage` (null until it has answered). */
  antigravityPlanUsage: AntigravityPlanUsage | null = null;
  /** A plan card is open in place of the overview's left card. */
  showingPlanDetail = false;
  /** Which one. */
  planDetail: PlanKind = "claude";
  /** Per-pill file diffs, in order of reception. Steps carry their ids. */
  sessionDiffs = new Map<string, FileDiff[]>();
  private sessionDiffTimers = new Map<string, number>();
  /** Never reset, so an id can never point at a newer diff than the one tapped. */
  private nextDiffId = 0;

  /** The new look's edge light tried on in the wardrobe; null = the chosen one. */
  edgePreview: EdgeLight | null = null;

  settings: Settings = { ...DEFAULT_SETTINGS };

  private listeners = new Set<Listener>();

  subscribe(fn: Listener): () => void {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  /**
   * Marks the UI dirty; the island re-renders on the next frame. Every
   * listener hears it, even after one of them failed: the island's own comes
   * after the views', and missing a change of mode it left the closed island
   * as the open one had last measured it, wide and empty, until it was opened
   * and closed again. A failure is still written to the console.
   */
  notify() {
    for (const fn of this.listeners) {
      try {
        fn();
      } catch (err) {
        console.error("[lumo] a State listener failed", err);
      }
    }
  }

  get focusTask(): AgentTask | null {
    return this.tasks.find((t) => t.id === this.focusId) ?? this.tasks[0] ?? null;
  }

  get effectiveState(): BotStateName {
    // A card waiting for an answer shows over the call.
    const live = this.pendingApproval ? null : this.liveState;
    return this.stateOverride ?? live ?? this.focusTask?.state ?? "idle";
  }

  /** What Lumo looks like: the effective state, the chat's answer included. */
  get shownState(): BotStateName {
    return this.effectiveState;
  }

  get otherTasks(): AgentTask[] {
    return this.tasks.filter((t) => t.id !== this.focusId);
  }

  setFocus(id: string) {
    const t = this.tasks.find((x) => x.id === id);
    if (!t) return;
    this.focusId = id;
    this.showingPlanDetail = false;
    t.pillBadge = null;
    this.notify();
  }

  /**
   * A permission card or a question comes up: its pill comes to the front, and
   * the pill that was there is remembered (HookServer.focusBeforeApproval).
   */
  /**
   * The chat view shows `slot`: the chat or the tool workshop. Each keeps its
   * own chat, files and all, while the other is on screen; an answer still
   * being written goes on in its own chat.
   */
  useSlot(slot: "chat" | "forge") {
    if (slot === this.chatSlot) return;
    this.parkedChats[this.chatSlot] = {
      chatId: this.chatId,
      chatHistory: this.chatHistory,
      chatSession: this.chatSession,
      droppedFile: this.droppedFile,
      moreFiles: this.moreFiles,
      promptContext: this.promptContext,
    };
    this.chatSlot = slot;
    const back = this.parkedChats[slot];
    delete this.parkedChats[slot];
    if (back) {
      Object.assign(this, back);
      return;
    }
    this.startChat();
    this.droppedFile = null;
    this.promptContext = null;
  }

  /**
   * The chat put aside by the other slot (its chat on screen comes back as
   * it was left): what Lumo writes to it waits until it is back (chat.ts runHeard).
   */
  parkedChatId(): string | null {
    return this.parkedChat()?.chatId ?? null;
  }

  /** That chat, with its messages as they were left. */
  parkedChat(): { chatId: string; chatHistory: ChatMessage[] } | null {
    return this.parkedChats[this.chatSlot === "chat" ? "forge" : "chat"] ?? null;
  }

  /** That chat was deleted: its slot starts a new one when it is back. */
  dropParked(chatId: string) {
    if (this.parkedChatId() === chatId) delete this.parkedChats[this.chatSlot === "chat" ? "forge" : "chat"];
  }

  /** The workshop's chat, on screen or put aside; null before it was ever opened. */
  workshopChat(): { chatId: string; chatHistory: ChatMessage[] } | null {
    if (this.chatSlot === "forge") return { chatId: this.chatId, chatHistory: this.chatHistory };
    return this.parkedChats.forge ?? null;
  }

  /** A fresh chat: what was said goes, the history keeps the old one. */
  startChat() {
    this.moreFiles = [];
    this.chatHistory = [];
    this.chatId = this.chatSlot === "forge" ? `${WORKSHOP_PREFIX}${newChatId()}` : newChatId();
    this.chatSession = null;
  }

  beginApproval(info: ApprovalInfo) {
    this.pendingApproval = info;
    if (this.pinnedBeforeApproval == null) this.pinnedBeforeApproval = this.isPinned;
    this.isPinned = true;
    if (this.focusBeforeApproval == null) this.focusBeforeApproval = this.focusId;
    this.setFocus(info.pillId);
  }

  /**
   * The card has its answer, or is withdrawn: the session carries on, and the
   * pill you were on comes back — unless you moved to another one meanwhile.
   */
  endApproval() {
    const req = this.pendingApproval;
    if (!req) return;
    this.pendingApproval = null;
    // A pin the user had set stays, unless the island was closed meanwhile
    // (Island.setMode lets go of it then, as a close does with no card).
    this.isPinned = this.pinnedBeforeApproval === true;
    this.pinnedBeforeApproval = null;
    if (holdsItsPill(req)) this.updateTask(req.pillId, "working");
    this.setPillBadge(req.pillId, null);
    const previous = this.focusBeforeApproval;
    this.focusBeforeApproval = null;
    if (previous && this.focusId === req.pillId && this.tasks.some((t) => t.id === previous)) {
      this.focusId = previous;
    }
    // The next request in line takes the card; whoever ended this one shows it.
    const next = this.approvalQueue.shift();
    if (next) {
      this.beginApproval(next);
      if (holdsItsPill(next)) this.updateTask(next.pillId, next.questions ? "question" : "approval");
    }
    this.notify();
  }

  updateTask(id: string, state: BotStateName) {
    const t = this.tasks.find((x) => x.id === id);
    if (!t) return;
    t.state = state;
    this.notify();
  }

  appendStep(id: string, step: string, detail: StepDetail | null = null) {
    const t = this.tasks.find((x) => x.id === id);
    if (!t) return;
    const newest = t.stepSeq ?? t.steps.length - 1;
    const details = t.stepDetails?.length === t.steps.length ? t.stepDetails : t.steps.map(() => null);
    const times = t.stepTimes?.length === t.steps.length ? t.stepTimes : t.steps.map(() => 0);
    t.steps.push(step);
    details.push(detail);
    times.push(Date.now());
    if (t.steps.length > 20) {
      t.steps.shift();
      details.shift();
      times.shift();
    }
    t.stepDetails = details;
    t.stepTimes = times;
    t.stepIndex = t.steps.length - 1;
    t.stepSeq = newest + 1;
    this.notify();
  }

  setPillBadge(id: string, badge: PillBadge | null) {
    const t = this.tasks.find((x) => x.id === id);
    if (!t) return;
    t.pillBadge = badge;
    this.notify();
  }

  /** Stores a diff for a pill and returns its id (for the ticker step). */
  appendSessionDiff(pillId: string, diff: FileDiff): number {
    const id = this.nextDiffId++;
    const list = this.sessionDiffs.get(pillId) ?? [];
    list.push({ ...diff, id });
    while (list.length > MAX_DIFFS_PER_PILL) list.shift();
    this.sessionDiffs.set(pillId, list);
    // One timer per pill, re-armed on every diff — nothing polls.
    const prev = this.sessionDiffTimers.get(pillId);
    if (prev != null) window.clearTimeout(prev);
    this.sessionDiffTimers.set(
      pillId,
      window.setTimeout(() => this.clearSessionDiffs(pillId), DIFF_TTL_MS),
    );
    return id;
  }

  findDiff(pillId: string, id: number): FileDiff | null {
    return this.sessionDiffs.get(pillId)?.find((d) => d.id === id) ?? null;
  }

  clearSessionDiffs(pillId: string) {
    const timer = this.sessionDiffTimers.get(pillId);
    if (timer != null) window.clearTimeout(timer);
    this.sessionDiffTimers.delete(pillId);
    this.sessionDiffs.delete(pillId);
  }

  /** The always-on workspace pill, once the setting has been checked. */
  get mainPillId(): string {
    return sanitizeDeclared(this.settings).mainPill;
  }

  /**
   * True for a pill that stays when its session ends: the main pill and the
   * declared ones go back to idle instead of going away.
   */
  isKept(id: string): boolean {
    const d = sanitizeDeclared(this.settings);
    return id === d.mainPill || d.activeIntegrations.includes(id);
  }

  /**
   * Loads the catalog pills: the main pill always, the declared ones, and none
   * of the others — a pill that is mid-session stays until its session ends.
   * Safe to call any number of times.
   */
  loadIntegrationTasks() {
    const d = sanitizeDeclared(this.settings);
    this.settings.mainPill = d.mainPill;
    this.settings.activeIntegrations = d.activeIntegrations;
    for (const def of availablePills()) {
      const shouldLoad = def.id === d.mainPill || d.activeIntegrations.includes(def.id);
      const idx = this.tasks.findIndex((t) => t.id === def.id);
      if (shouldLoad && idx < 0) this.tasks.push(taskFor(def, this.settings.pillColors));
      const busy = idx >= 0 && (this.tasks[idx].state !== "idle" || this.tasks[idx].steps.length > 0);
      if (!shouldLoad && idx >= 0 && !busy) this.tasks.splice(idx, 1);
    }
    // A colour picked in Settings reaches the pills that are already up.
    for (const t of this.tasks) {
      const def = pillDefinition(t.id);
      if (def) t.color = pillColor(def.id, def.color, this.settings.pillColors);
    }
    this.tasks = orderPills(this.tasks, d.mainPill);
    if (!this.focusId || !this.tasks.some((t) => t.id === this.focusId)) this.focusId = d.mainPill;
    this.notify();
  }

  /**
   * A session is over. The main and declared pills are put back as they were;
   * any other pill goes away.
   */
  removeTask(id: string) {
    const idx = this.tasks.findIndex((t) => t.id === id);
    if (idx < 0) return;
    if (this.isKept(id)) {
      const t = this.tasks[idx];
      t.state = "idle";
      t.steps = [];
      t.stepIndex = 0;
      delete t.stepSeq;
      t.pillBadge = null;
      t.finalLine = null;
      t.failure = null;
      t.sessionTitle = null;
      const def = pillDefinition(id);
      if (def) t.name = def.name;
      this.clearSessionDiffs(id);
      this.notify();
      return;
    }
    this.tasks.splice(idx, 1);
    this.clearSessionDiffs(id);
    if (this.focusId === id) this.focusId = this.tasks[0]?.id ?? this.mainPillId;
    this.notify();
  }

  /**
   * Creates the pill of a tagged agent on its first event; no-op if it exists.
   * Inserted right after the main pill so it is in the visible slice(0,4). A
   * catalog agent wears its catalog colour.
   */
  upsertExternalAgent(id: string, name: string, color: string) {
    if (this.tasks.some((t) => t.id === id)) return;
    const def = pillDefinition(id);
    this.insertAfterMain({
      id, name, color: def ? pillColor(def.id, def.color, this.settings.pillColors) : color,
      state: "idle", stepIndex: 0, steps: [],
      source: "agent", isIntegration: false,
    });
  }

  /**
   * The pill a Claude Code session belongs to (VS Code or Cursor). It is made
   * for the session when it is neither the main pill nor declared.
   */
  upsertWorkspacePill(id: string, name: string, cwd: string): AgentTask | null {
    let t = this.tasks.find((x) => x.id === id);
    if (!t) {
      const def = pillDefinition(id);
      if (!def) return null;
      t = taskFor(def, this.settings.pillColors, name);
      this.insertAfterMain(t);
    }
    t.name = name;
    if (cwd) t.sessionCwd = cwd;
    return t;
  }

  private insertAfterMain(t: AgentTask) {
    const at = this.tasks.findIndex((x) => x.id === this.mainPillId) + 1;
    this.tasks.splice(at, 0, t);
    if (!this.focusId) this.focusId = t.id;
    this.notify();
  }

  /** Declares or undeclares a pill (max 4 next to the main one). */
  toggleIntegration(id: string) {
    const next = toggleDeclared(sanitizeDeclared(this.settings), id);
    if (!next) return;
    this.settings.activeIntegrations = next;
    if (!next.includes(id) && this.focusId === id) this.focusId = this.mainPillId;
    this.loadIntegrationTasks();
  }

  /**
   * The tab last open, Chat or Agents: closing and reopening the island
   * brings it back (island.ts records it as the view changes).
   */
  lastTab: "chat" | "agents" | "tools" = "chat";
  /**
   * On the Tools tab, whether the workshop was on screen rather than the list:
   * back to the list, the workshop's chat stays parked, but the island reopens
   * on the list.
   */
  private toolsInWorkshop = false;
  /** A tab's view was open since launch: the new look reopens there rather than on its list. */
  private tabNoted = false;
  /**
   * The island closed on its own (the mouse gone, a click elsewhere) on the
   * Email view: it opens there again, on the email or the list it showed
   * (views/mail-view.ts sets it; Escape, or another view, leaves it false).
   */
  mailLeftOpen = false;

  /** Remembers the tab `view` belongs to; any other view leaves it as it was. */
  noteTab(view: IslandViewName) {
    if (view === "tools" || view === "prompt" || view === "live" || view === "overview" || view === "home") this.tabNoted = true;
    if (view === "tools" || (view === "prompt" && this.chatSlot === "forge")) {
      this.lastTab = "tools";
      this.toolsInWorkshop = view === "prompt";
    }
    else if (view === "prompt" || view === "live") this.lastTab = "chat";
    else if (view === "overview" || view === "home") this.lastTab = "agents";
  }

  /**
   * The island closed on its own (the mouse gone, a click elsewhere) while
   * Settings were open: the next opening shows them again, where they were.
   * Escape in Settings is "done with them", and leaves it false.
   */
  settingsLeftOpen = false;

  /**
   * What the opening island shows: the Settings it closed on, unless a card
   * waits for an answer or computer use is paused (its plan, where Stop, Ask
   * and Resume are; the Settings wait for the next opening); otherwise
   * defaultView. Asked once per opening.
   */
  openingView(): IslandViewName {
    if (!this.pendingApproval && pausedPlanWaits(this.computerActive, this.computer)) return "computer";
    const back = this.settingsLeftOpen && !this.pendingApproval;
    this.settingsLeftOpen = false;
    return back ? "settings" : this.defaultView();
  }

  /**
   * What the island opens on. A card waiting for an answer comes first, so
   * reopening a folded island shows it again; otherwise the
   * tab it was left on, Chat or Agents.
   */
  defaultView(): IslandViewName {
    if (this.pendingApproval) return this.requestView(this.pendingApproval);
    // Computer use paused with Esc: the plan, else Stop and Ask could not be reached.
    if (pausedPlanWaits(this.computerActive, this.computer)) return "computer";
    // A file dropped and not yet asked about waits in the chat, so the island
    // opens there rather than on the home.
    if (this.droppedFile && !this.droppedFile.sent) return "prompt";
    if (this.mailLeftOpen && this.settings.activeIntegrations.includes("integration_mail")) return "mail";
    // There are no tabs: until a view of its own was open, the island opens on
    // the home (what waits for you, the sessions); then where it was left.
    if (!this.tabNoted) return this.liveActive ? "live" : this.agentsView();
    if (this.lastTab === "agents") return this.agentsView();
    if (this.lastTab === "tools") return this.toolsInWorkshop && this.chatSlot === "forge" ? "prompt" : "tools";
    return this.liveActive ? "live" : "prompt";
  }

  /**
   * The view a waiting request is answered on: its card (a permission or a
   * question), or the chat for a plan the chat asks to start. The tool
   * workshop never shows that plan (views/chat.ts planAsking), so the chat
   * comes back in front of it, the workshop kept as it was.
   */
  requestView(req: ApprovalInfo): IslandViewName {
    if (planAskInChat(req)) {
      this.useSlot("chat");
      return "prompt";
    }
    return req.questions ? "question" : "approval";
  }

  /** The home: it holds the sessions, the empty case and the rest. */
  agentsView(): IslandViewName {
    return "home";
  }

  /** What the Agents tab shows on its badge: a session waiting on you, or one at work. */
  get agentsActivity(): "waiting" | "working" | null {
    const sessions = this.tasks.filter(isSessionTask);
    if (this.pendingApproval || sessions.some((t) => t.state === "approval" || t.state === "question")) return "waiting";
    if (sessions.some((t) => t.state === "working" || t.state === "thinking" || t.state === "searching")) return "working";
    return null;
  }
}

export const State = new AppState();

/**
 * The pills beside the card, at most `max`, each kept where it already was:
 * the pill clicked goes to the card and the one that leaves the card takes
 * its place, so no other pill moves under the mouse. `before` is the ids shown
 * last time, in their order; a pill no longer there leaves a gap the next one
 * fills, and only gaps nothing fills close up.
 */
export function keepPillPlaces<T extends { id: string }>(before: string[], tasks: T[], max = 4): T[] {
  const byId = new Map(tasks.map((t) => [t.id, t]));
  const slots: (T | null)[] = before.slice(0, max).map((id) => byId.get(id) ?? null);
  const placed = new Set(slots.filter((t): t is T => t != null).map((t) => t.id));
  const waiting = tasks.filter((t) => !placed.has(t.id));
  for (let i = 0; i < slots.length && waiting.length; i++) if (!slots[i]) slots[i] = waiting.shift()!;
  while (slots.length < max && waiting.length) slots.push(waiting.shift()!);
  return slots.filter((t): t is T => t != null);
}
