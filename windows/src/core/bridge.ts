import type { CopyDiff } from "./copy-diff";
import type { PlanStep } from "./agent-plan";
import type { ChatCompact } from "./chats";
import type { MailRevision } from "./mail-edit";
// Thin wrapper over the Tauri commands/events. Every call is a no-op when the
// page is opened in a plain browser, so the island can be iterated on with
// `npm run dev` alone.

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import type { Settings } from "./state";
import type { MailPeek, MediaActivity, MusicApp } from "./compact";
import type { ChatUsage } from "./chat-usage";
import type { ListenPast, ListenWatch } from "./listen";
import { readMailHtml } from "./mail-html";
import type { RecapHistory, RecapPrefs } from "../recap/summary";
import type { ToolDraft, ToolInfo, ToolRun } from "./tools";
import type { LocalCaps } from "./providers";
import type { ComputerPeek, ComputerRecap } from "./computer-use";

/** An answer to a permission card: `always` allows it for the rest of the session. */
/** `edits`: a plan approved with "let it edit files without asking" (Claude Code's acceptEdits, for the session). */
export type Decision = "allow" | "deny" | "always" | "edits";

/**
 * Settings open inside the island (an iframe of settings.html, see
 * views/settings-frame.ts) talk to Rust through the island page: Rust's
 * events never reach a frame.
 */
export interface TauriHost {
  invoke: typeof invoke;
  listen: typeof listen;
}

const HOST: TauriHost | null = (() => {
  if (typeof window === "undefined" || window.parent === window) return null;
  try {
    return (window.parent as unknown as { __LUMO_HOST__?: TauriHost }).__LUMO_HOST__ ?? null;
  } catch {
    return null;
  }
})();

/** This page is the Settings inside the island, not the Settings window. */
export const EMBEDDED = HOST != null;

/**
 * The writes that Settings inside the island confirm in Windows' own box
 * (confirmed.rs by_hand): while it is up, a click on it is no click elsewhere.
 */
const ASKS_WINDOWS = new Set(["hooks_apply", "agent_hooks_apply", "status_line_apply"]);

/** The island page lends its connection to Rust to the Settings inside it. */
export function lendTauri() {
  const lent: typeof invoke = async (cmd, args, options) => {
    if (!ASKS_WINDOWS.has(cmd)) return invoke(cmd, args, options);
    return withDialog(() => invoke(cmd, args, options));
  };
  (window as unknown as { __LUMO_HOST__?: TauriHost }).__LUMO_HOST__ = { invoke: lent, listen };
}

export const IS_TAURI =
  typeof window !== "undefined" && ("__TAURI_INTERNALS__" in window || HOST != null);

const tauriInvoke: typeof invoke = (cmd, args, options) => (HOST?.invoke ?? invoke)(cmd, args, options);
const tauriListen: typeof listen = (event, handler, options) => (HOST?.listen ?? listen)(event, handler, options);

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T | null> {
  if (!IS_TAURI) return null;
  try {
    return await tauriInvoke<T>(cmd, args);
  } catch (err) {
    console.error(`[lumo] ${cmd} failed`, err);
    return null;
  }
}

/** Claude Code or the Antigravity CLI as Settings → Agents shows it (cli_setup.rs). */
export interface CliInfo {
  installed: boolean;
  path: string | null;
  /** "2.1.3"; null when `--version` didn't say. */
  version: string | null;
}

/** Settings → Pills → Email: the classic Outlook on this PC (outlook.rs). */
/** One IMAP account of the Email pill as Settings lists it (mail.rs): never its password. */
export interface MailAccount {
  slot: number;
  address: string;
  /** The server it reads, typed or found from the address. */
  host: string;
  state: "ok" | "error" | "paused" | "connecting";
  error?: string;
}

export interface OutlookStatus {
  installed: boolean;
  running: boolean;
  /** Its accounts' addresses. */
  accounts: string[];
}

/** Settings → Updates: what a check found (updater.rs). */
export interface UpdateInfo {
  current: string;
  latest: string;
  newer: boolean;
  notes: string;
  /** Lumo-Windows-<latest>-setup.exe of that release, when it has one. */
  assetUrl: string | null;
  /** This build is a beta (its version has a pre-release part, 0.18.1-312). */
  currentBeta?: boolean;
  /** The beta channel's build, when it was asked for and one is published. */
  beta?: BetaInfo | null;
}

/** The beta channel's build: main with every open pull request (updater.rs BetaInfo). */
export interface BetaInfo {
  version: string;
  newer: boolean;
  publishedAt: string;
  assetUrl: string | null;
  included: BetaPull[];
  excluded: BetaPull[];
}

/** A pull request in the beta, or left out of it: why, and what it conflicts with ("main" or a number). */
export interface BetaPull {
  number: number;
  title: string;
  updatedAt: string;
  with?: string;
  /** "conflict", "checks" (its Windows CI failed) or "pending" (still running). */
  reason?: string;
}

/** Page pixels the island is drawn off its usual place: a floating island kept on its display. */
export interface IslandShift {
  x: number;
  y: number;
  /** The edge of the screen the island hides into (island.rs hide_edge). */
  edge?: string;
}

export interface BootInfo {
  settings: Settings;
  version: string;
  /** Where the island is drawn in its window, off its usual place (island.rs shift). */
  shift: IslandShift;
  /** The power source (energy.rs): on battery, Windows' energy saver on. */
  power?: unknown;
}

/** System dialogs of ours open right now (the file picker): a click in them is not "elsewhere". */
let dialogs = 0;
export const isDialogOpen = () => dialogs > 0;
/** Told when one of those dialogs opens or closes (the island's leave countdown waits on it). */
let dialogsChanged: (() => void) | null = null;
export function onDialogsChanged(fn: () => void) {
  dialogsChanged = fn;
}

/**
 * Runs `ask`, which puts up one of those dialogs, and says so as it opens and
 * as it closes: the island's leave countdown holds meanwhile and starts again
 * once the dialog is gone, wherever the mouse went.
 */
async function withDialog<T>(ask: () => Promise<T>): Promise<T> {
  dialogs++;
  dialogsChanged?.();
  try {
    return await ask();
  } finally {
    dialogs--;
    dialogsChanged?.();
  }
}

/** What hold_clicks was last asked (null: not since the island took the keyboard). */
let clicksHeld: boolean | null = null;

export const Bridge = {
  boot: () => call<BootInfo>("boot"),
  /** The system's languages as the webview sees them, for Rust's own texts (i18n.rs). */
  setSystemLanguages: (languages: string[]) => call<void>("set_system_languages", { languages }),

  saveSettings: (settings: Settings) => call<void>("save_settings", { settings }),

  /** Shrink the window down to the invisible wake strip (hidden) or back to full. */
  setCollapsed: (collapsed: boolean) => call<void>("set_collapsed", { collapsed }),

  /**
   * Pushes the island shape in window coordinates. Rust flips click-through from
   * its own cursor poll, so the flag is never a frame behind a click.
   */
  setIslandRect: (x: number, y: number, width: number, height: number) =>
    call<void>("set_island_rect", { x, y, width, height }),

  /** A picture of an agent's browser tab, for Watch (browser.rs frame): throws why when there is none. */
  browserFrame: (chatId: string, agentId: string) => callOrThrow<BrowserFrame>("chat_browser_frame", { chatId, agentId }),

  /** Give the window keyboard focus (chat field) and take it away again. */
  focusWindow: (focused: boolean) => {
    // Given the keyboard, the island's clicks are its own again (lib.rs).
    if (focused) clicksHeld = null;
    return call<void>("focus_window", { focused });
  },

  /**
   * While the computer is in use, a click on the island leaves the front to
   * the window the agent works in (click_hold.rs). Asked when it changes.
   */
  holdClicks: async (hold: boolean) => {
    if (clicksHeld === hold) return;
    clicksHeld = hold;
    await call<void>("hold_clicks", { hold });
  },

  /** Computer use paused with Esc goes on (computer.rs resume): the agent's next action runs. */
  computerResume: () => call<void>("computer_resume"),
  /** Computer use stops for good in this turn (computer.rs stop): the plan's Stop. */
  computerStop: () => call<void>("computer_stop"),
  /** While paused: the user's question, given to the agent as the answer of its waiting action. */
  computerAsk: (text: string) => call<void>("computer_ask", { text }),
  /** The point `[x, y]` of the agent's last screenshot an action is about: a crop around it and what Windows says is there. */
  computerPeek: (x: number, y: number) => call<ComputerPeek | null>("computer_peek", { x, y }),


  reposition: () => call<void>("reposition"),

  /** Displays the island can be pinned to: `key` is what `settings.screen` stores. */
  listMonitors: () => call<{ key: string; label: string }[]>("list_monitors"),

  /** In a plain browser (the page of another device, src/remote/): a tab of its own. */
  openUrl: (url: string) => {
    if (IS_TAURI) return call<void>("open_url", { url });
    window.open(url, "_blank", "noopener");
    return Promise.resolve(null);
  },

  /**
   * An image of a chat answer, downloaded by Rust unless Settings → Security
   * → Images from the web is off (web_image.rs: https and public addresses
   * only, PNG, JPEG, GIF, WebP or AVIF, 8 MB at most): its bytes as they
   * came; it throws what went wrong when it could not be.
   */
  /** `asked`: the user clicked Load image for it (any other site than web_image.rs AUTO_HOSTS needs that). */
  webImage: (url: string, asked = false) => callOrThrow<ArrayBuffer>("web_image", asked ? { url, asked } : { url }),

  /** "Open terminal" → opens the folder in VS Code when `code` is on PATH. */
  openInVSCode: (path: string | null) => call<boolean>("open_in_vscode", { path }),

  /**
   * "Open terminal": the window the session runs in when Rust found it
   * (Windows), else the folder in VS Code.
   */
  openSession: (sessionId: string | null, path: string | null) =>
    call<boolean>("open_session", { sessionId, path }),

  /** The Claude desktop app, for the Claude Desktop pill (Windows only). */
  openClaudeDesktop: () => call<boolean>("open_claude_desktop"),

  /** Settings → Agents: whether Claude Code or agy is installed, where, which version. */
  cliInfo: (provider: string) => call<CliInfo>("cli_info", { provider }),

  /** Opens Claude Code or agy in a window of its own, where it asks the user to sign in. */
  cliSignIn: (provider: string) => callOrThrow<void>("cli_sign_in", { provider }),

  /** The diff card's ↗: an existing file, in VS Code; never launched by its type. */
  openFileInVSCode: (path: string) => call<boolean>("open_file_in_vscode", { path }),

  quit: () => call<void>("quit_app"),

  openSettingsWindow: () => call<void>("open_settings_window"),

  /** Writes to %LOCALAPPDATA%\com.rccrd12.lumo\lumo.log, next to the Rust lines. */
  log: (message: string) => call<void>("log_line", { message }),

  // ── Claude Code hooks ─────────────────────────────────────────────────────
  hooksStatus: () => call<HookStatus>("hooks_status"),
  /** Pill ID → whether that agent's hooks reach Lumo (read-only). */
  agentHooksStatus: () => call<Record<string, boolean>>("agent_hooks_status"),
  /** Diff to show before anything is written. `install: false` previews removal. */
  hooksPreview: (install: boolean) => callOrThrow<HookPreview>("hooks_preview", { install }),
  /**
   * Writes ~/.claude/settings.json — only ever after an explicit click, and only
   * when the file still matches the preview the user looked at.
   */
  hooksApply: (install: boolean, fingerprint: string) =>
    callOrThrow<string>("hooks_apply", { install, fingerprint }),

  // ── Other agents (Gemini CLI, Codex, Cursor…) ─────────────────────────────
  agentHooksList: () => call<AgentHookStatus[]>("agent_hooks_list"),
  /** Diff to show before anything is written. `install: false` previews removal. */
  agentHooksPreview: (agent: string, install: boolean) =>
    callOrThrow<AgentHookPlan>("agent_hooks_preview", { agent, install }),
  /**
   * Writes the agent's config — only ever after an explicit click, and only when
   * it still matches the preview the user looked at. Returns the backups taken.
   */
  agentHooksApply: (agent: string, install: boolean, fingerprint: string) =>
    callOrThrow<string>("agent_hooks_apply", { agent, install, fingerprint }),
  // ── Plan usage: the status line relay, installed apart from the hooks ──────
  /** Diff of the status line change. `install: false` previews taking the relay out. */
  statusLinePreview: (install: boolean) => callOrThrow<HookPreview>("status_line_preview", { install }),
  /** Same rules as hooksApply: an explicit click, and only for the diff that was shown. */
  statusLineApply: (install: boolean, fingerprint: string) =>
    callOrThrow<string>("status_line_apply", { install, fingerprint }),
  /** The same for agy's status line, which brings its quotas (agy_status_line.rs). */
  agyStatusLinePreview: (install: boolean) => callOrThrow<HookPreview>("agy_status_line_preview", { install }),
  agyStatusLineApply: (install: boolean, fingerprint: string) =>
    callOrThrow<string>("agy_status_line_apply", { install, fingerprint }),
  /** Opens agy in a hidden console for its quotas, only with Refresh by opening agy in the background on: true when they came. */
  agyQuotaOpen: () => call<boolean>("agy_quota_open"),
  /**
   * Asks the Codex CLI (`codex app-server`) for its plan limits, as Codex's
   * /status does. The raw `account/rateLimits/read` result, or null when Codex
   * is missing, not signed in or slow (15 s).
   */
  codexPlanUsage: () => call<unknown>("codex_plan_usage"),
  /**
   * Asks Antigravity CLI (`agy -p /usage`) for its quotas, as its /usage does.
   * Its groups and buckets (antigravity_plan.rs), or null when agy is missing,
   * not signed in or slow (20 s).
   */
  antigravityPlanUsage: () => call<unknown>("antigravity_plan_usage"),
  /** Lumo runs agy headless with the user's Google sign-in (antigravity_cli.rs HEADLESS_WITH_ACCOUNT). */
  antigravityHeadless: () => call<boolean>("antigravity_headless"),
  /** The chat's name Antigravity CLI gave with the answer just come (over ACP), once. */
  chatGivenTitle: (chat: string) => call<string | null>("chat_given_title", { chat }),
  /** Lumo may read Claude Code's sign-in to ask Anthropic for the plan's usage (plan_usage.rs READ_CLAUDE_TOKEN). */
  claudeTokenAllowed: () => call<boolean>("claude_token_allowed"),
  /** The Claude plan's usage from Anthropic, as the status line's `rate_limits` (plan_usage.rs). Throws why it could not. */
  planUsageFetch: () => callOrThrow<unknown>("plan_usage_fetch"),
  /** Claude Code's own /usage, as text (claude_usage.rs): null when it didn't answer. */
  claudeUsageText: () => call<string | null>("claude_usage_text"),

  /** `always`: allowed, and allowed again without a card for the rest of the session (session_rules.rs). */
  approvalDecision: (requestId: string, decision: Decision) =>
    call<void>("approval_decision", { requestId, decision }),
  /** "The card is up" — until this lands the relay only waits a moment. */
  approvalAck: (requestId: string) => call<void>("approval_ack", { requestId }),
  /** The chat's Antigravity CLI run in Auto lets a command that only looks through, with no card. */
  approvalAutoAllow: (requestId: string) => call<void>("approval_auto_allow", { requestId }),
  /** Answers a question Claude Code asked: question text → chosen label. */
  approvalAnswer: (requestId: string, answers: Record<string, string | string[]>) =>
    call<void>("approval_answer", { requestId, answers }),

  /** Send on an email's card the user changed: the email as it is on the card (pipe.rs answer_mail). */
  approvalMailSend: (requestId: string, revised: MailRevision) =>
    call<void>("approval_mail_send", { requestId, revised }),
  /** Attach on an email's card: the system's picker; each file picked, by name, size and path (mail.rs). */
  pickAttachments: async (): Promise<{ name: string; size: number; path: string }[]> => {
    const picked = await withDialog(() => call<unknown>("pick_attachments"));
    if (!Array.isArray(picked)) return [];
    return picked
      .filter((f): f is Record<string, unknown> => !!f && typeof f === "object")
      .map((f) => ({ name: typeof f.name === "string" ? f.name : "", size: typeof f.size === "number" ? f.size : 0, path: typeof f.path === "string" ? f.path : "" }))
      .filter((f) => f.name && f.path);
  },

  /** "Nobody can act on this" — Claude Code asks in the terminal right away. */
  approvalDecline: (requestId: string) => call<void>("approval_decline", { requestId }),

  // ── Other devices (remote.rs) ─────────────────────────────────────────────
  /** The island listens to what the devices ask from now on. */
  remoteReady: () => call<void>("remote_ready"),
  /** What a device asked, answered: a value, or why not in words. */
  remoteReply: (id: number, value: unknown, error?: string) =>
    call<void>("remote_reply", { id, value: value ?? null, error: error ?? null }),
  /** What changed, for the open pages; with `chat`, for those that look at it. */
  remotePublish: (name: "home" | "chat" | "live" | "agent", value: unknown, chat?: string) =>
    call<void>("remote_publish", { name, value, chat: chat ?? null }),
  /** A notification for the devices whose page isn't open. */
  remoteNotify: (notice: RemoteNotice) => call<void>("remote_notify", { notice }),
  /** What `tag` was about is settled: its notification, if it still waits, doesn't go. */
  remoteSettled: (tag: string) => call<void>("remote_settled", { tag }),
  remoteStatus: () => call<RemoteStatus>("remote_status"),
  /** The number a new device types; `fresh` makes another one. */
  remoteNumber: (fresh: boolean) => call<RemoteNumber>("remote_number", { fresh }),
  /** The models the key made for the devices opens at `provider`; says no with the provider's own words. */
  remoteModels: (provider: string) => callOrThrow<ModelInfo[]>("remote_models", { provider }),
  remoteDisconnect: (id: string) => call<void>("remote_disconnect", { id }),
  remoteTailscale: () => call<RemoteTailscale>("remote_tailscale"),
  /** The page's address outside home, given or taken back by Tailscale on this PC. */
  remoteTailscaleSet: (on: boolean) => call<RemoteTailscale>("remote_tailscale_set", { on }),

  // ── Chat, files, secrets ──────────────────────────────────────────────────
  /**
   * One chat turn. The API key and any file bytes never leave Rust. `screen`
   * is what the user added from the screen button, sent with this turn only.
   * `pick`: the provider, model and effort the chat is on (chats.ts chatModelOf),
   * which answer it in place of the ones in the settings; `permissions`, what
   * it may do without asking (chats.ts permissionsFor), the same.
   */
  chatSend: (
    chatId: string, query: string, context: ChatContext | null, screen?: ScreenContext | null, pick?: { provider: string; model: string; effort?: string },
    permissions?: { chatPermissionMode: string; chatPermissionModeAgy: string }, fromDevice = false,
  ) =>
    callOrThrow<ChatReply>("chat_send", {
      chatId, query, context, ...(screen ? { screen } : {}), ...(pick ? { provider: pick.provider, model: pick.model, ...(pick.effort !== undefined ? { effort: pick.effort } : {}) } : {}),
      ...(permissions ? { permissionMode: permissions.chatPermissionMode, permissionModeAgy: permissions.chatPermissionModeAgy } : {}),
      ...(fromDevice ? { fromDevice } : {}),
    }),
  /** The shield picked another mode in chat `chatId`: a turn of it still at work goes by it too (computer use). */
  chatPermissions: (chatId: string, permissions: { chatPermissionMode: string; chatPermissionModeAgy: string }) =>
    call<void>("chat_permissions", { chatId, permissionMode: permissions.chatPermissionMode, permissionModeAgy: permissions.chatPermissionModeAgy }),
  /** A new chat on screen; an answer still written in another one goes on. */
  chatReset: (chatId: string) => call<void>("chat_reset", { chatId }),
  /** The chat `chatId` was deleted: its CLI (and the agents it started) ends. */
  chatClose: (chatId: string) => call<void>("chat_close", { chatId }),
  /** Listens to a pull request for the chat `chatId` (listen.rs); `mode` "every": once for each new commit. */
  /** `replace`: the watch this one changes, which keeps its id (a webhook its address). */
  listenAdd: (repo: string, number: number, until: string, task: string, chatId: string, mode = "once", replace: number | null = null) =>
    call<ListenWatch>("listen_add", { repo, number, until, mode, task, chatId, replace }),
  /** Stops listening to a pull request (`until` null: to everything on it). */
  listenCancel: (repo: string, number: number, until: string | null = null) =>
    call<number>("listen_cancel", { repo, number, until }),
  /** Listens on this PC (listen_local.rs): a file or a folder, a program or a port, a web page; or to what Lumo hears. */
  listenAddLocal: async (source: string, target: string, until: string, text: string, task: string, chatId: string, mode = "once", amount = 0) =>
    (await Bridge.listenTryLocal(source, target, until, text, task, chatId, mode, amount)).watch ?? null,
  /** The same, with why it could not: `needs:…` names what to turn on first (listen_events.rs available). */
  listenTryLocal: async (source: string, target: string, until: string, text: string, task: string, chatId: string, mode = "once", amount = 0, replace: number | null = null): Promise<{ watch?: ListenWatch; error?: string }> => {
    if (!IS_TAURI) return {};
    try {
      return { watch: await tauriInvoke<ListenWatch>("listen_add_local", { source, target, until, mode, text, amount, task, chatId, replace }) };
    } catch (err) {
      console.error("[lumo] listen_add_local failed", err);
      return { error: String(err) };
    }
  },
  /**
   * An event on the calendar coming up, for a watch on it (`at`: its start;
   * `key`: its name, so two events starting at the same time are both told).
   */
  listenFire: (id: number, summary: string, at: number, key: string) => call<boolean>("listen_fire", { id, summary, at, key }),
  /** A webhook's address, on this PC. */
  listenWebhookUrl: (id: number) => call<string | null>("listen_webhook_url", { id }),
  /** Stops listening to a target on this PC, for every event. */
  listenCancelLocal: (source: string, target: string) => call<number>("listen_cancel_local", { source, target }),
  listenList: () => call<ListenWatch[]>("listen_list"),
  /** Stops one watch, by its id. */
  listenStop: (id: number) => call<boolean>("listen_stop", { id }),
  /** The chat a watch answers to was deleted: its events go to `chatId` from now on. */
  listenMove: (id: number, chatId: string) => call<boolean>("listen_move", { id, chatId }),
  /** Pauses or resumes one watch (`id` null: every one). */
  listenPause: (id: number | null, paused: boolean) => call<number>("listen_pause", { id, paused }),
  /** What fired, oldest first. */
  listenHistory: () => call<ListenPast[]>("listen_history"),
  /** The names a repository has for a watch's text: its workflows, environments, labels, discussion categories (listen_github.rs). */
  listenGitHubNames: (source: string, repo: string) => call<string[]>("listen_github_names", { source, repo }),
  listenHistoryClear: () => call<void>("listen_history_clear"),
  // The user's own tools (the Tools tab, tools.rs).
  toolsList: () => call<ToolInfo[]>("tools_list"),
  /** The user's click on Save in the workshop: the draft becomes a tool, on. */
  toolsSave: (draft: ToolDraft) => callOrThrow<ToolInfo>("tools_save", { draft }),
  toolsSetEnabled: (id: string, enabled: boolean) => callOrThrow<void>("tools_set_enabled", { id, enabled }),
  toolsDelete: (id: string) => callOrThrow<void>("tools_delete", { id }),
  /** The user's click on Try in the workshop: runs the draft once with `input`. */
  toolsTry: (draft: ToolDraft, input: Record<string, unknown>) => callOrThrow<ToolRun>("tools_try", { draft, input }),
  /** A tool's files and what they hold, for the workshop to change it. */
  toolsFiles: (id: string) => call<[string, string][]>("tools_files", { id }),
  /** Opens a tool's folder in File Explorer, or the folder of them all. */
  toolsReveal: (id: string | null) => call<void>("tools_reveal", { id }),
  /** "Always ask" or "Trust" for one tool; refused for one Lumo can't hold to what it declared. */
  toolsSetTrust: (id: string, trust: boolean) => callOrThrow<void>("tools_set_trust", { id, trust }),
  /** A tool's command in the chat's "/" menu ("" takes it away): the name as saved, or why not. */
  toolsSetCommand: (id: string, command: string) => callOrThrow<string>("tools_set_command", { id, command }),
  /** Has the supervisor review a tool again (tool_review.rs); the answer comes as `tool-review`. */
  toolsReview: (id: string) => call<void>("tools_review", { id }),
  /** The tools being reviewed now. */
  toolsReviewing: () => call<string[]>("tools_reviewing"),
  /** Whether Claude Code in the terminal has the tools' MCP server. */
  toolsTerminalHas: () => call<boolean>("tools_terminal_has"),
  /** Adds the tools' server to Claude Code in the terminal (`claude mcp add`), or takes it away. */
  toolsTerminalSet: (on: boolean) => callOrThrow<boolean>("tools_terminal_set", { on }),
  /** The Stop button of one chat: its `chatSend` then returns what was written so far, `stopped`. */
  chatStop: (chatId: string) => call<void>("chat_stop", { chatId }),
  /** Queues a message typed while `chatId` is answering so it enters at the next step (chat.rs). */
  chatQueueAdd: (chatId: string, id: string, text: string) => call<boolean>("chat_queue_add", { chatId, id, text }),
  /** Removes a queued mid-turn message (Edit / Cancel) if not yet delivered; false once already read. */
  chatQueueTake: (chatId: string, id: string) => call<boolean>("chat_queue_take", { chatId, id }),
  /** The commands Claude Code's last chat turn said it has (claude_code.rs); null before one. */
  chatCommands: () => call<string[] | null>("chat_commands"),
  /** The chat's /context, asked of its Claude Code with no line in the chat (claude_code.rs `context_report`); null when it can't be now. */
  chatContextReport: (chat: string) => call<string | null>("chat_context_report", { chat }),
  /** An edited message: the conversation goes back to its first `keep` turns (`ChatReply.turns`). */
  chatRewind: (chatId: string, keep: number) => call<void>("chat_rewind", { chatId, keep }),
  /** One of the chat's files taken out of its context (its ×): the AI is told with the next question. */
  chatForgetFile: (chatId: string, name: string, path: string) => call<void>("chat_forget_file", { chatId, name, path }),
  /** Alt + drag: Rust moves the island with the mouse until the button is let go. */
  /** `island`: the island as drawn (x, y, width, height, page pixels), without what sits beside it. */
  islandDrag: (island?: [number, number, number, number]) => call<void>("island_drag", { island: island ?? null }),
  /** Puts the island back at the top centre of its display. */
  islandRecenter: () => call<void>("island_recenter"),
  /** Drag on a grip of the island (see layout.gripFactors); Rust follows the mouse until it is let go. */
  /** `minWidth`: a view that goes narrower than the others (the new look's home), else none. */
  /** `view`: the slot of the view being resized (layout.ts sizeSlot), whose size alone changes. */
  islandResize: (fx: number, fy: number, height: number, minWidth: number | null = null, view: string | null = null) =>
    call<void>("island_resize", { fx, fy, height, minWidth, view }),
  /** Double click on a grip: the usual width, height, or both, for that view's slot. */
  islandResetSize: (width: boolean, height: boolean, view: string | null = null) =>
    call<void>("island_reset_size", { width, height, view }),
  /**
   * Reopens a chat from the history, and the Claude Code session that answered it.
   * `cli`: its CLI sessions and what each saw (ChatReply.cli), null for a chat saved before.
   */
  chatRestore: (chatId: string, turns: { role: string; content: string }[], session: string | null, compact: ChatCompact | null = null, cli: string | null = null) =>
    call<void>("chat_restore", { chatId, turns, session, cli, compact }),
  /**
   * The same for a chat that is not on screen (a watch's task answered in its
   * own chat): Rust keeps the conversation on screen too, which chat_restore
   * would let go.
   */
  chatLoad: (chatId: string, turns: { role: string; content: string }[], session: string | null, compact: ChatCompact | null = null, cli: string | null = null) =>
    call<void>("chat_load", { chatId, turns, session, cli, compact }),
  /** /compact with a provider called by its API: the summary that now stands for the chat's turns; null with nothing new. */
  /** The summary, and the history sent to the model before and after it (characters). */
  /**
   * A chat's name, from its first exchanges (question, answer), given by its
   * own provider (chat_title.rs): with the provider's lightest model when
   * `light`, else the chat's `model`. Null when none came.
   */
  chatTitle: (provider: string, model: string, exchanges: [string, string][], light: boolean) =>
    call<string | null>("chat_title", { provider, model, exchanges, light }),
  chatCompact: (chatId: string) => callOrThrow<(ChatCompact & { before: number; after: number; next?: number }) | null>("chat_compact", { chatId }),
  /** The system's file picker; the picked file is copied into the inbox like a drop. */
  pickFile: () => withDialog(() => callOrThrow<DroppedFile | null>("pick_file")),
  /** The system's folder picker, for the Listening panel: the path, or null. */
  pickFolder: () => withDialog(() => call<string | null>("pick_folder")),
  // The chat's screen button (screen.rs). Each runs on the user's click only.
  /** The displays, for the menu. Captures nothing. */
  screenDisplays: () => callOrThrow<ScreenDisplay[]>("screen_displays"),
  /** Titles and app names of the open windows, front to back. */
  screenWindows: () => callOrThrow<OpenWindow[]>("screen_windows"),
  /** The listed windows picked by id (all of them for `[]`), with what each one shows (share.rs). */
  screenWindowShare: (ids: number[]) => callOrThrow<SharedWindow[]>("screen_window_share", { ids }),
  /** A screenshot of one listed window, saved in the inbox, with a preview. */
  screenWindowShot: (id: number) => callOrThrow<ScreenShot>("screen_window_shot", { id }),
  /** The tabs open in Edge and Chrome: titles (and addresses, where known) only. */
  screenTabs: () => callOrThrow<BrowserTab[]>("screen_tabs"),
  /** The listed tabs picked by id (all of them for `[]`), with their pages' text. */
  screenTabShare: (ids: string[]) => callOrThrow<BrowserTab[]>("screen_tab_share", { ids }),
  /** Screenshots of one display (from 0) or all (null), saved in the inbox, with a preview. */
  screenCapture: (display: number | null) => callOrThrow<ScreenShot[]>("screen_capture", { display }),
  /** Deletes screenshots the user did not keep. */
  screenDiscard: (paths: string[]) => call<void>("screen_discard", { paths }),
  /** The folder open in File Explorer and what is in it, shared with the chat (explorer.rs). */
  screenExplorer: () => callOrThrow<ExplorerFolder | null>("screen_explorer"),
  /** Every folder open in File Explorer, names only, the front window's first. Lists nothing. */
  screenExplorerPeekAll: () => callOrThrow<ExplorerFolder[]>("screen_explorer_peek_all"),
  /** The open folders picked by path (every open one for `[]`), with what is in them, shared with the chat. */
  screenExplorerShare: (paths: string[]) => callOrThrow<ExplorerFolder[]>("screen_explorer_share", { paths }),
  /**
   * The file of a shared folder that `query` names, copied into the inbox
   * like a picked one; null when it names none.
   */
  explorerAttach: (folder: string, query: string) =>
    callOrThrow<DroppedFile | null>("explorer_attach", { folder, query }),
  /**
   * The models a provider offers, for the picker in the chat view. Rust asks
   * the provider only when it has a key (or a server address).
   */
  chatModels: (provider: string) => callOrThrow<ModelInfo[]>("chat_models", { provider }),
  /**
   * The OpenRouter key's credits, for the chat's usage line. Rust asks
   * OpenRouter only while the option is on, OpenRouter is the chat's provider
   * and it has a key; null otherwise or on any failure.
   */
  chatUsage: () => call<ChatUsage | null>("chat_usage"),
  /** Settings → Local models → Connect: does the server answer, and with which models? */
  /** The custom server's key, bound to the address it is entered for. */
  localSetKey: (url: string, key: string, provider: "custom" | "unsloth" = "custom") => callOrThrow<void>("local_set_key", { url, key, provider }),

  localConnect: (provider: "ollama" | "lmstudio" | "unsloth" | "mantissa" | "custom", url: string) =>
    callOrThrow<LocalServer>("local_connect", { provider, url }),
  /** Settings → Local models: the models Ollama, LM Studio or Unsloth Studio holds in memory now. */
  localLoaded: (provider: "ollama" | "lmstudio" | "unsloth") => callOrThrow<LocalLoaded[]>("local_loaded", { provider }),
  /** What a local model can do (pictures, tools, reasoning, its context), as its server says. */
  localCaps: (provider: string, model: string) => callOrThrow<LocalCaps>("local_caps", { provider, model }),
  /** The chat picker: which of `models` the server holds in memory now. */
  localLoadedOf: (provider: string, models: string[]) => callOrThrow<string[]>("local_loaded_of", { provider, models }),
  /** The chat picker's +: resolves once the model is in memory (progress: `local-load` events). */
  localLoad: (provider: string, model: string) => callOrThrow<void>("local_load", { provider, model }),
  /** The chat picker's −: the model leaves the server's memory. */
  localUnloadModel: (provider: string, model: string) => callOrThrow<void>("local_unload_model", { provider, model }),
  /** Settings → Local models → Free memory: unloads every model the server holds; how many were. */
  localUnload: (provider: "ollama" | "lmstudio" | "unsloth") => callOrThrow<number>("local_unload", { provider }),
  /** Settings → Local models → Unsloth Studio: installed, off, starting or on, and whether Lumo started it. */
  unslothStudioStatus: () => call<UnslothStudio>("unsloth_studio_status"),
  /** Settings → Local models → Start now: resolves once Unsloth Studio answers (progress: `unsloth-studio` events). */
  unslothStudioStart: () => callOrThrow<void>("unsloth_studio_start"),
  /** Settings → Local models → Stop now: the Unsloth Studio Lumo started stops; whether there was one. */
  unslothStudioStop: () => callOrThrow<boolean>("unsloth_studio_stop"),
  /** Settings → Local models → Mantissa: what its folder holds (the connected one for ""). */
  mantissaInstall: (dir: string) => call<MantissaInstall>("mantissa_install", { dir }),
  /** Settings → Local models → Mantissa, before a folder is named: one in the usual places, or null. */
  mantissaFind: () => call<string | null>("mantissa_find"),
  /** Mantissa: off, starting or on, whether Lumo started it, and whether it runs `model` (the one picked when none). */
  mantissaStatus: (model?: string) => call<MantissaServer>("mantissa_status", { model: model ?? null }),
  /** Start now, or Start Mantissa under `model` in the picker: resolves once it answers (progress: `mantissa-server` events). */
  mantissaStart: (model?: string) => callOrThrow<void>("mantissa_start", { model: model ?? null }),
  /** Stop now: the Mantissa Lumo started stops; whether there was one. */
  mantissaStop: () => callOrThrow<boolean>("mantissa_stop"),
  /** Set up (Qwen4, with its files and context) or Download (Inkling): Mantissa's own tools in a window of their own. */
  mantissaSetup: (model: string, quant?: string, context?: number) =>
    callOrThrow<void>("mantissa_setup", { model, quant: quant ?? null, context: context ?? null }),
  /** Qwen4's Drafting, written into Mantissa's own config (mantissa.rs set_drafting). */
  mantissaDrafting: (draft: MantissaDraft) => callOrThrow<void>("mantissa_drafting", { draft }),
  /** Drafting → Download: DFlash 2, in a window of its own that asks first. */
  mantissaDflash2Download: () => callOrThrow<void>("mantissa_dflash2_download"),
  /** Qwen4's context now (the running one's, else its config's), and whether a change reloads it. */
  mantissaQwenContext: () => call<MantissaQwenContext>("mantissa_qwen_context"),
  /** Qwen4's context changed: true when it reloads now (progress: `mantissa-server` events), false when its next start takes it. */
  mantissaSetQwenContext: (context: number) => callOrThrow<boolean>("mantissa_set_qwen_context", { context }),
  /**
   * The pictures waiting in the chat's attachments, for Mantissa to read before
   * they are sent; `sent`: the ones said before go with their question
   * (photos_ahead.rs, core/photos-ahead.ts).
   */
  mantissaPictures: (paths: string[], sent: boolean) => call<void>("mantissa_pictures", { paths, sent }),
  /** Settings → Local models → Download: resolves once the model is there (progress: `local-pull` events). */
  localPull: (provider: "ollama" | "lmstudio", model: string) => callOrThrow<void>("local_pull", { provider, model }),
  /** Copies a dropped file into the inbox. */
  /** Copies a dropped file into the inbox; resolves once it landed (progress: `ingest-progress` events). */
  ingestFile: (path: string) => callOrThrow<DroppedFile>("ingest_file", { path }),
  /** An attached picture in the inbox as a data URL, for the chat's preview; null for any other file. */
  filePreview: (path: string) => call<string | null>("file_preview", { path }),
  /**
   * A chat's file (core/chat-files.ts) opened by its type, or shown in File
   * Explorer when it would run something: "opened", "shown", "missing" or
   * "refused" (chat_files.rs).
   */
  chatFileOpen: (path: string) => call<string>("chat_file_open", { path }),
  /** The chat's folder of copies (workspace.rs): a copy and its original, line by line; null for a file the AI made there. */
  workspaceDiff: (chat: string, path: string) => callOrThrow<CopyDiff | null>("workspace_diff", { chat, path }),
  /** The copy written over its original, after a click on the differences marked `seen`: refused if either changed since. */
  workspacePutBack: (chat: string, path: string, seen: string) => callOrThrow<void>("workspace_put_back", { chat, path, seen }),
  /**
   * The chat is deleted (`reason` "deleted"), or left Past chats ("left"):
   * its files saved in its backup a last time, its folders to the Recycle Bin.
   */
  workspaceDelete: (chat: string, reason: "deleted" | "left" = "deleted") => call<void>("workspace_delete", { chat, reason }),
  /** A chat's conversation into its backup, with its files (backup.rs; core/chat-backup.ts). */
  backupChat: (chat: string, data: string) => callOrThrow<void>("backup_chat", { chat, data }),
  /** Settings → Chat: where the backups are and what each holds. */
  backupList: () => call<ChatBackups>("backup_list"),
  /** What the backups take on the disk that the chats' own files don't: every file is opened, it can take many seconds. */
  backupOnDisk: () => call<number>("backup_on_disk"),
  /** The files of a chat's backup that its folder lost go back in it; the conversation, for Past chats. */
  backupRestore: (folder: string) => callOrThrow<BackupRestored>("backup_restore", { folder }),
  /** File Explorer on the backups' folder, or on one chat's. */
  backupReveal: (folder: string | null = null) => call<void>("backup_reveal", { folder }),
  /** The backups moved into a folder of their own in `to`: its path, to save as the setting. */
  backupMove: (to: string) => callOrThrow<string>("backup_move", { to }),
  /**
   * The files and folders an answer named, among the chat's `known` files,
   * the inbox and beside them (chat_files.rs chat_file_find): each one's path
   * and whether it is a folder, or null. What is found may be opened.
   */
  chatFileFind: (names: string[], known: string[]) => call<(FoundFile | null)[]>("chat_file_find", { names, known }),
  /** Windows' Open with on a chat's file: "opened", "shown" (one that runs), "missing" or "refused". */
  chatFileOpenWith: (path: string) => call<string>("chat_file_open_with", { path }),
  /** A chat's file on the clipboard as File Explorer copies one: "copied", "failed", "missing" or "refused". */
  chatFileCopy: (path: string) => call<string>("chat_file_copy", { path }),
  /** File Explorer on a chat's file, selected: "shown", "missing" or "refused". */
  chatFileReveal: (path: string) => call<string>("chat_file_reveal", { path }),
  /** A chat's picture as a data URL, for its preview; null for any other file. */
  chatFilePreview: (path: string) => call<string | null>("chat_file_preview", { path }),
  /** Files waiting in the inbox (their ×, or an old chat's copies) go, but for those `keep` names; how many went. */
  inboxRelease: (paths: string[], keep: string[]) => call<number>("inbox_release", { paths, keep }),
  /** When Lumo starts: the inbox's files no field and no chat names in `keep` go; how many went. */
  inboxTidy: (keep: string[]) => call<number>("inbox_tidy", { keep }),
  /** The files a question takes leave the inbox for their chat's folder (files.rs adopt): each one's path from then on, in order. */
  chatFilesAdopt: (items: { chat: string; path: string; name?: string }[]) => call<string[]>("chat_files_adopt", { items }),
  /** Files taken out of a chat (an edit that no longer sends them) leave its folder; how many went. */
  chatFilesForget: (chat: string, paths: string[]) => call<number>("chat_files_forget", { chat, paths }),
  /** Which of a chat's files are still where they were. */
  chatFilesPresent: (paths: string[]) => call<boolean[]>("chat_files_present", { paths }),
  /** How big each of a chat's files is, in bytes; null for one no longer there. */
  chatFileSizes: (paths: string[]) => call<(number | null)[]>("chat_file_sizes", { paths }),
  /**
   * Ctrl+V in the chat: what the page got from the clipboard (an image, a
   * file), sent raw and written into the inbox like a drop.
   */
  pasteFile: (name: string, bytes: Uint8Array) => {
    if (!IS_TAURI) return Promise.reject(new Error("not running inside Lumo"));
    return tauriInvoke<DroppedFile>("paste_file", bytes, { headers: { "x-lumo-name": encodeURIComponent(name) } });
  },
  /** Ctrl+V in the chat with no text and no image: the file copied in File Explorer, copied into the inbox. */
  pasteCopiedFile: () => callOrThrow<DroppedFile | null>("paste_copied_file"),
  /** The text on the clipboard (the right-click menu's Paste), read by Lumo. */
  clipboardText: () => call<string | null>("clipboard_text"),
  /** Whether Outlook runs and its accounts: asked only if it runs, never started (outlook.rs). */
  outlookStatus: () => call<OutlookStatus>("outlook_status"),
  /** The Email pill's IMAP accounts, the first (the default) first (mail.rs). */
  mailAccounts: () => call<MailAccount[]>("mail_accounts"),
  /** The island's Email view: each account and its newest emails, only the unread ones or all the recent ones (mail.rs mail_view). */
  mailView: (unreadOnly: boolean) => call<unknown>("mail_view", { unreadOnly }),
  /** The HTML of an email of the Email view: "" when it has none, null when it couldn't be asked (asked again next time). */
  mailHtml: async (id: string): Promise<string | null> => {
    const got = await call<unknown>("mail_html", { id });
    return got == null ? null : readMailHtml(got);
  },
  /** The IMAP server an address is read from when none is typed. */
  mailServerFor: (address: string) => call<string>("mail_server_for", { address }),
  /** Signs in with what was typed and stores the account only if the server took it: the server read, or why not. */
  mailAccountAdd: (address: string, password: string, server: string) => callOrThrow<string>("mail_account_add", { address, password, server }),
  mailAccountRemove: (address: string) => callOrThrow<void>("mail_account_remove", { address }),
  /** Only ever tells you whether a key exists — never its value. */
  secretPresent: (key: string) => call<boolean>("secret_present", { key }),
  /** The chat providers that are set up: a key stored, or the CLI installed with Lumo's hooks (lib.rs). */
  chatProviders: () => call<string[]>("chat_providers"),
  secretSet: (key: string, value: string) => callOrThrow<void>("secret_set", { key, value }),
  secretClear: (key: string) => callOrThrow<void>("secret_clear", { key }),

  // ── Integrations ──────────────────────────────────────────────────────────
  refreshIntegration: (id: string) => call<void>("refresh_integration", { id }),
  /** The GitHub card is on screen: refetch that part if it is stale. */
  githubRefresh: (section: "pulse" | "activity") => call<void>("github_refresh", { section }),
  /** Opens the configured n8n instance in the browser. */
  openN8n: () => call<void>("open_n8n"),

  /** Tray → Pause. Stops the integration pollers, not just the island. */
  setPaused: (paused: boolean) => call<void>("set_paused", { paused }),

  // ── Global shortcuts ──────────────────────────────────────────────────────
  /** How each global shortcut went when Rust last registered them. */
  shortcutsStatus: () => call<ShortcutsReport>("shortcuts_status"),
  /** Lets go of every global shortcut while Settings records a new one. */
  shortcutsSuspend: (suspended: boolean) => call<void>("shortcuts_suspend", { suspended }),

  // ── Weekly recap ──────────────────────────────────────────────────────────
  /** Turns and decisions from `since` (Unix seconds) on, plus the recap prefs. */
  recapHistory: (since: number) => call<RecapHistory>("recap_history", { since: Math.floor(since) }),
  recapPrefs: () => call<RecapPrefs>("recap_prefs"),
  recapSetEnabled: (enabled: boolean) => call<void>("recap_set_enabled", { enabled }),
  recapSetHideProjects: (hide: boolean) => call<void>("recap_set_hide_projects", { hide }),
  /** `week` is the Monday (YYYY-MM-DD) the recap opened on its own for. */
  recapMarkShown: (week: string) => call<void>("recap_mark_shown", { week }),
  recapClear: () => call<void>("recap_clear"),
  /** Writes the PNG (a data URL) into Pictures or Downloads; returns its path. */
  recapSavePng: (data: string, week: string) => callOrThrow<string>("recap_save_png", { data, week }),
  /** Opens the folder of the image saved last. */
  recapRevealSaved: () => call<void>("recap_reveal_saved"),

  // ── Gemini Live (src-tauri/src/live.rs, src/live) ─────────────────────────
  /** A short-lived token that opens one connection: the Google AI key stays in Rust. */
  liveToken: () => callOrThrow<LiveToken>("live_token"),
  /** Settings → Voice: the Live models newer than Gemini 3.8 that Google lists for the key. */
  liveModels: () => callOrThrow<{ id: string; name: string }[]>("live_models"),
  /** A file's text, an image, a folder's listing, or what kind of document it is. */
  liveRead: (path: string) => callOrThrow<LiveReading>("live_read", { path }),
  /** Files and folders whose names match, in the user's folders or `within`. */
  liveFind: (query: string, within: string | null) => callOrThrow<LiveFound[]>("live_find", { query, within }),
  /** A PDF, an Office file or an image read by Gemini, with the answer to `question`. */
  liveDocument: (path: string, question: string) => callOrThrow<string>("live_document", { path, question }),
  /** Opens a document, a folder or a web page; never a program. Returns what was opened. */
  liveOpen: (target: string) => callOrThrow<string>("live_open", { target }),
  /** Starts an app the Start menu (or the app menu) lists. Returns its name. */
  liveOpenApp: (name: string) => callOrThrow<string>("live_open_app", { name }),
  /** Hands a task to the helper of Settings → Voice; its answer. Cards ask for what it may not do alone. */
  liveHelp: (task: string, folder: string | null) => callOrThrow<string>("live_help", { task, folder }),
  liveHelpStop: () => call<void>("live_help_stop"),
  /** Something to do on the screen, for Claude Code with Lumo's computer tools (live.rs use_computer). */
  liveComputer: (task: string) => callOrThrow<string>("live_computer", { task }),
  /** Computer use is on and Claude Code is set up for Lumo: Gemini may hand screen work over. */
  liveComputerReady: () => call<boolean>("live_computer_ready"),
  /** Types `text` into the window in front, as the keyboard would; never Enter. */
  liveType: (text: string) => callOrThrow<LiveTyped>("live_type", { text }),
  // ── Gemini Live's tools for the computer itself (src/live/pc-tools.ts) ────
  /** Volume, brightness, power plan or lock (system_control.rs); the state after. */
  pcControl: (action: string, value: number | null, plan: string | null) =>
    callOrThrow<Record<string, unknown>>("pc_control", { action, value, plan }),
  /** Front, left/right half, maximise, minimise, restore or close a window (window_control.rs). */
  pcWindow: (window: string, action: string) => callOrThrow<{ title: string; app: string }>("pc_window", { window, action }),
  /** Processor, memory, disks, battery and the busiest programs (pc_status.rs). */
  pcStatus: () => callOrThrow<PcStatus>("pc_status"),
  /** A plan of moves, checked, nothing done (file_moves.rs). */
  pcFilesPlan: (moves: { from: string; to: string }[], folders: string[]) => callOrThrow<PcFilePlan>("pc_files_plan", { moves, folders }),
  /** The plan the user agreed to. */
  pcFilesApply: (id: number) => callOrThrow<PcFilesDone>("pc_files_apply", { id }),
  /** The last plan applied, put back. */
  pcFilesUndo: () => callOrThrow<PcFilesDone>("pc_files_undo"),
  /** Windows' notification centre (notifications.rs). */
  pcNotifications: () => callOrThrow<{ app: string; text: string; at: number }[]>("pc_notifications"),
  /** Reminders at a time, kept across restarts (reminders.rs); `reminder-due` when one rings. */
  remindersAdd: (at: number, text: string) => callOrThrow<Reminder>("reminders_add", { at, text }),
  remindersList: () => call<Reminder[]>("reminders_list"),
  remindersCancel: (id: number) => call<boolean>("reminders_cancel", { id }),
  /** The page asks for the microphone now (true), or has its answer (false). */
  liveMicrophone: (on: boolean) => call<void>("live_microphone", { on }),

  // ── The closed island's music line (src-tauri/src/media.rs) ──────────────
  /** What the system's media controls say is playing; null when nothing is. */
  mediaNow: () => call<MediaActivity | null>("media_now"),
  /** Play/pause, next or previous on that player. */
  mediaControl: (action: "toggle" | "next" | "previous") => call<boolean>("media_control", { action }),
  /** The music apps installed (Spotify, Apple Music, Media Player…), for the home's Music tile. */
  musicApps: () => call<MusicApp[]>("music_apps"),
  /** Starts one of them, by its id from musicApps. */
  musicOpen: (id: string) => call<boolean>("music_open", { id }),
  /** The live activities' calendar file (calendar.rs), or null when no address is set. */
  calendarFetch: () => callOrThrow<string | null>("calendar_fetch"),
  /** The Google calendar the iCal address reads, when it is one of Google Calendar's (never the address). */
  calendarGoogleId: () => call<string | null>("calendar_google_id"),
  /** Google Calendar with the user's account (google_calendar.rs): what is stored, and whether a sign-in waits. */
  googleCalendarStatus: () => call<GoogleCalendarStatus>("google_calendar_status"),
  /** Opens Google's sign-in in the browser; resolves once Google gave its permission. */
  googleCalendarSignIn: () => callOrThrow<void>("google_calendar_sign_in"),
  /** Ends a sign-in still waiting for the browser. */
  googleCalendarCancel: () => call<void>("google_calendar_cancel"),
  /** Forgets the account: Google is told, the permission leaves the credential store (the client stays). False when Google could not be reached. */
  googleCalendarSignOut: () => callOrThrow<boolean>("google_calendar_sign_out"),
  /** A GET to the Calendar API (the calendar list or a calendar's events); null when not signed in; throws "paused" while Lumo is paused. */
  googleCalendarGet: (path: string, query: [string, string][] = []) =>
    callOrThrow<{ status: number; body: unknown } | null>("google_calendar_get", { path, query }),

  // ── Updates (src-tauri/src/updater.rs), only ever on a click in Settings ──
  /** Asks GitHub for the newest Windows release (and, with `beta`, the beta build) and compares it with this build. */
  updateCheck: (beta = false) => callOrThrow<UpdateInfo>("update_check", { beta }),
  /** Downloads that release's installer, starts it and quits Lumo. */
  updateInstall: (url: string) => callOrThrow<void>("update_install", { url }),
};

/** What opens one Gemini Live connection (live.rs Token). */
export interface LiveToken {
  token: string;
  url: string;
}

/** live.rs Reading. */
export type LiveReading =
  | { kind: "text"; name: string; text: string; cut: boolean }
  | { kind: "image"; name: string; mime: string; data: string }
  | { kind: "folder"; path: string; entries: FolderEntry[]; omitted: number }
  | { kind: "document"; name: string; size: number };

/** live.rs Found. */
export interface LiveFound {
  path: string;
  dir: boolean;
  size: number;
  modified: string;
}

/** What live_type typed, and where (live.rs Typed). */
export interface PcStatus {
  cpuPercent: number;
  memoryUsedGb: number;
  memoryTotalGb: number;
  disks: { drive: string; freeGb: number; totalGb: number }[];
  battery?: { percent: number; charging: boolean; minutesLeft?: number };
  uptimeHours: number;
  busiest: { name: string; cpuPercent: number; memoryMb: number }[];
  biggest: { name: string; cpuPercent: number; memoryMb: number }[];
}

export interface PcFilePlan {
  id: number;
  moves: { from: string; to: string }[];
  newFolders: string[];
  skipped: string[];
}

export interface PcFilesDone {
  moved: number;
  newFolders: number;
  failed: string[];
}

/** A reminder at a time (reminders.rs); `at` is Unix ms. */
export interface Reminder {
  id: number;
  at: number;
  text: string;
}

/** The `reminder-due` event. */
export interface ReminderDue {
  reminder: Reminder;
  /** It came due while Lumo wasn't running. */
  missed: boolean;
}

export interface LiveTyped {
  chars: number;
  app: string;
  title: string;
  /** Line breaks went as spaces: the window in front is a terminal. */
  flattened: boolean;
}

/** The `live-helper-activity` event: what the helper is doing (claude_code.rs Activity). */
export interface LiveHelperActivity {
  helper: string;
  kind: string;
  detail: string;
}

export type ShortcutStatus =
  | "active" | "off" | "inUse" | "duplicate" | "invalid"
  | "typesCharacter" | "unsupported";

export interface ShortcutsReport {
  actions: { id: string; status: ShortcutStatus; typed?: string }[];
}

export interface IntegrationUpdate {
  id: string;
  data: Record<string, unknown>;
  error: string | null;
  event: { success: boolean; label: string; detail: string | null } | null;
}

export type ChatContext =
  | { kind: "file"; name: string; path: string }
  | { kind: "window"; appName: string; title: string; url?: string };

/** A file or folder an answer named, found (chat_files.rs FoundFile). */
export interface FoundFile {
  path: string;
  folder: boolean;
}

/** A file an answer read, edited or created (`chat-file`, claude_code.rs FileTouch). */
export interface ChatFileEvent {
  chat: string;
  kind: "read" | "edited" | "created";
  path: string;
}

/**
 * The `chat-activity` event: what an answer is doing while no text shows
 * (claude_code.rs Activity). `kind`: thinking, read, search, command, edit,
 * web, subtask, plan, screen or tool; `detail`: a file name, a host, a search
 * pattern or a tool's name, maybe empty.
 */
export interface ChatActivity {
  kind: string;
  detail: string;
}

/** Where an agent a chat's CLI started stands (chat_agents.rs AgentState); the last three are final. */
export type ChatAgentState = "working" | "waiting" | "done" | "failed" | "stopped";

/**
 * One agent a chat's answer started (chat_agents.rs AgentRow), always whole:
 * the payload of the `chat-agent` event, `{ chat, agent }`.
 */
export interface ChatAgent {
  /** Its id in its CLI, unique in the chat (Claude Code's task id, Codex's thread id…). */
  id: string;
  /** The provider that runs it (a providers.ts id). */
  source: string;
  /** Its task, as the CLI described it. */
  title: string;
  state: ChatAgentState;
  /** With "waiting": what it waits for ("paused": its CLI holds it, nothing asked of the user; "schedule": a task on a timer, its next time). */
  waitingFor?: "permission" | "rate_limit" | "queue" | "paused" | "retry" | "schedule";
  /** Waiting for "queue": its place in line (a local model's agents run as many at once as its server's slots). */
  queue?: number;
  /** What it is doing now, worded as the typing line is (activityLabel). */
  now?: ChatActivity;
  /** The CLI's own one-line account of its progress. */
  summary?: string;
  /** Tool calls so far. */
  steps: number;
  tokens?: number;
  /** Epoch ms. */
  startedAt: number;
  lastSignalAt: number;
  endedAt?: number;
  error?: string;
  /** It goes on after the turn that started it. */
  background: boolean;
  /** `chat_stop_agent` can stop it alone. */
  canStop: boolean;
  /** Its CLI can pass it a message from the chat (Claude Code's SendMessage): Ask. */
  canAsk?: boolean;
  /** Ask sends the user's text to this agent itself (`chat_write_agent`), not through the chat: agy's subagents over ACP. */
  askDirect?: boolean;
  /** How many times a message took it up again after it ended: a higher round replaces an ended row. */
  round?: number;
  /** The last message its CLI sent it, and its answer once it came. */
  talk?: ChatAgentTalk;
  /**
   * What ended it while it was still at work: "cli", its CLI ended under it
   * (Rust says so); "lumo", Lumo closed under it (a saved chat, core/chat-agents.ts).
   * The Agents card offers Resume for those.
   */
  endedBy?: "cli" | "lumo";
  /** A task its CLI runs on a timer (Antigravity CLI's `schedule`), not an agent: its cron expression, said in words (scheduleText). */
  schedule?: string;
  /** A task on a timer that runs once (Claude Code's one-time CronCreate, /loop's ScheduleWakeup): when, epoch ms. */
  nextAt?: number;
  /** The agent that started this one (an Antigravity CLI subagent's own): its row shows under that one's. */
  parent?: string;
  /** Its own plan, when it wrote one (its TodoWrite, its update_plan): its row shows how far along it is. */
  plan?: PlanStep[];
  /** The user stopped it and its CLI was asked to: stopping until the CLI says it stopped. */
  stopping?: boolean;
  /** Done, but its last words were no report of its own (Claude Code's summary_is_report false): `summary` holds them. */
  noReport?: boolean;
  /** The commands it left running in the background (Claude Code's), while they run: its opened row lists them. */
  commands?: ChatAgentCommand[];
  /** The command it waits on now (in the foreground), while it runs: its silence is that command at work. */
  running?: ChatAgentCommand;
  /** Waiting for "retry": its CLI tries its request again after an API error. */
  retry?: ChatAgentRetry;
  /** Whether a tool call of its waits for its result, when its CLI tells (Claude Code): silent with none, it is writing. */
  inCall?: boolean;
  /** Its CLI says it is alive apart from its agents (Claude Code): with no word from it for long, it no longer answers. */
  heartbeat?: boolean;
}

/** An agent's request tried again after an API error, as its CLI says. */
export interface ChatAgentRetry {
  attempt: number;
  max: number;
  /** How long its CLI waits before it, from `at` (epoch ms). */
  delayMs: number;
  at: number;
  /** The API's HTTP status (529 overloaded, 429 rate limit…). */
  status?: number;
  category?: string;
}

/** A command an agent left running in the background. */
export interface ChatAgentCommand {
  id: string;
  /** The command, or what its CLI calls it. */
  text: string;
  /** Epoch ms: when Lumo first saw it running. */
  since: number;
}

/** A message the chat's CLI sent one of its agents, and the agent's answer (the "Talking to …" box). */
export interface ChatAgentTalk {
  /** The tool call that sent it: one box per call. */
  call: string;
  message: string;
  /** Epoch ms. */
  sentAt: number;
  reply?: string;
  repliedAt?: number;
  /** Why it did not reach the agent. */
  failed?: string;
  /** The agent was stopped before it answered. */
  stopped?: boolean;
}

/** The `chat-agent` event. */
export interface ChatAgentEvent {
  chat: string;
  agent: ChatAgent;
}

/**
 * The `chat-signal` event: the chat's answer moved at `at` (epoch ms), sent
 * once a second at most. With `waiting` present, the answer starts ("permission":
 * a card is up for the user) or stops (null) waiting for the user; those are always sent.
 */
export interface ChatSignalEvent {
  chat: string;
  at: number;
  waiting?: "permission" | null;
}

/**
 * One of the hidden browser tabs an agent of the chat's Claude Code opened
 * (browser.rs): whose it is (`agent`, the row's id or "main"), its number, the
 * site and title it is on, and whether the user is watching it (Watch).
 */
export interface AgentWebTab {
  chat: string;
  agent: string;
  tab: number;
  host: string;
  title: string;
  /** The number of what its agent last did in it: the tab it uses now is the one with the highest. */
  seq?: number;
}

/**
 * What an agent last did in its tab (browser.rs Act): "open", "click",
 * "type" or "scroll"; `what` is the site, the name of what was clicked, what
 * was typed ("•••" in a password field), or "down" / "up". `rect` is where on
 * the page, in the tab's CSS pixels when the page was scrolled to `scrollY`;
 * `ago` how long ago, in ms.
 */
export interface BrowserAct {
  /** Its number: a new action has a higher one, even when it is the same as the last. */
  seq?: number;
  /** "open", "click", "type", "scroll" or "read". */
  kind: string;
  what: string;
  rect: { x: number; y: number; w: number; h: number } | null;
  /** Where the mouse went, in the same CSS pixels. */
  point?: { x: number; y: number } | null;
  scrollY: number;
  ago: number;
}

/** A picture of an agent's tab for Watch (browser.rs frame): a JPEG, base64, of the tab's viewport. */
export interface BrowserFrame {
  tab: number;
  /** The tab's window is still being built: no picture yet, only its address (browser.rs frame). */
  opening?: boolean;
  image: string;
  /** The viewport the picture shows, in CSS pixels. */
  width: number;
  height: number;
  scrollY: number;
  title: string;
  url: string;
  host: string;
  /** A page is loading in the tab: the picture may still show the last one. */
  loading?: boolean;
  action: BrowserAct | null;
  /** What the agent did in its tab, oldest first: `action` is the last. */
  steps?: BrowserAct[];
}

/** The `browser-tabs` event: every agent's tab, sent whole when one changes. */
export interface AgentWebTabs {
  tabs: AgentWebTab[];
}

/**
 * Unsloth Studio as Lumo starts and stops it (unsloth_studio.rs Status), also
 * the payload of the `unsloth-studio` event.
 */
export interface UnslothStudio {
  /** Its own Python was found on this computer. */
  installed: boolean;
  state: "off" | "starting" | "on";
  /** Lumo started it, so Lumo stops it. */
  owned: boolean;
  /** How long the start has taken so far. */
  seconds: number;
}

/** The event that follows Unsloth Studio's state while Lumo starts or stops it. */
export const UNSLOTH_STUDIO_EVENT = "unsloth-studio";

/** Mantissa as Lumo starts and stops it (mantissa.rs Status), also the payload of the `mantissa-server` event. */
export interface MantissaServer extends Omit<UnslothStudio, "state"> {
  /** "reloading": Qwen4 loads again with another context (mantissa.rs set_qwen_context). */
  state: "off" | "starting" | "on" | "reloading";
  /** Started with other settings, or another model, than picked now: they apply once it starts again. */
  outdated: boolean;
  /** The model it runs (Lumo's own), else the one picked; "" in an event that doesn't say. */
  model: string;
  /** While reloading: the context it loads. */
  reloadTo?: number;
  /** Why the last reload of the context failed; "" when none did. */
  error?: string;
}

/** Qwen4's context as Settings shows it (mantissa.rs QwenContext). */
export interface MantissaQwenContext {
  /** A Qwen4 answers now, so a change reloads it. */
  running: boolean;
  /** Its context now, else its config's; 0 when not known. */
  context: number;
  /** How long its last load took, in seconds; 0 when not known. */
  loadSeconds: number;
}

/** The event that follows Mantissa's state while Lumo starts or stops it. */
export const MANTISSA_EVENT = "mantissa-server";

/** Inkling 2 Mini, and Qwen4-35B-A3B, as Mantissa serves them (mantissa.rs INKLING, QWEN4). */
export const MANTISSA_INKLING = "inkling-2-mini";
export const MANTISSA_QWEN4 = "qwen4-35b-a3b";

/** One of a Mantissa folder's models (mantissa.rs Model). */
export interface MantissaModel {
  id: string;
  /** "Inkling 2 Mini", "Qwen4-35B-A3B · UD-Q4_K_S". */
  label: string;
  ready: boolean;
  /** What is missing, in a sentence; "" when nothing is. */
  missing: string;
  /** Qwen4: unsloth's quant it was set up with; "" otherwise. */
  quant: string;
  /** Qwen4: the context its setup picked; 0 for Inkling. */
  context: number;
}

/** One of Qwen4's files the setup offers (mantissa.rs Quant). */
export interface MantissaQuant {
  /** The setup's --qwen-quant. */
  key: string;
  /** "UD-Q4_K_S". */
  quant: string;
  /** Its download, in GB. */
  gb: number;
  /** Its experts, held in the computer's memory, in GiB. */
  expertsGib: number;
}

/** What a Mantissa folder holds (mantissa.rs Install). */
export interface MantissaInstall {
  /** A Mantissa folder Lumo can start a model from. */
  ready: boolean;
  /** What is missing, in a sentence; "" when nothing is. */
  missing: string;
  /** Inkling 2 Mini, then Qwen4-35B-A3B. */
  models: MantissaModel[];
  /** Inkling's drafter weights are there. */
  drafter: boolean;
  /** Inkling's image encoder is built and its weights are there. */
  vision: boolean;
  /** Inkling's image encoder was built for the graphics card: it runs there when the card has room (mantissa.rs vision_on_card). */
  visionCard: boolean;
  /** This PC's graphics card's memory in GB, read with nvidia-smi (null without an NVIDIA card), for Automatic. */
  cardGb: number | null;
  /** Inkling's files are being looked for on every drive: Settings asks again soon. */
  searching: boolean;
  /** Qwen4's files the setup offers, smallest first. */
  quants: MantissaQuant[];
  /** Qwen4's setup can run from Lumo. */
  setup: boolean;
  /** Inkling's files can be downloaded from Lumo. */
  download: boolean;
  /** Qwen4's Drafting, once it is set up. */
  drafting: MantissaDrafting | null;
}

/** What Qwen4 drafts with, as Mantissa names it: DFlash 2, both taking turns, its MTP block, or none. */
export type MantissaDraft = "dflash2" | "auto" | "mtp" | "none";

/** Qwen4's Drafting (mantissa.rs Drafting). */
export interface MantissaDrafting {
  /** What it drafts with at its next start. */
  draft: MantissaDraft;
  /** What it can draft with on this PC. */
  choices: MantissaDraft[];
  /** DFlash 2 isn't on this PC and Lumo can download it. */
  download: boolean;
}

/** One answered chat turn (chat.rs ChatReply). */
export interface ChatReply {
  text: string;
  /** The Claude Code session that answered. */
  session?: string;
  /** The user pressed Stop: `text` is what was written until then, maybe nothing. */
  stopped?: boolean;
  /** How many turns Rust's conversation holds after this one (`chatRewind`). */
  turns?: number;
  /** What Rust's conversation kept for it, when not `text` ("(No answer.)"): given back as that by `chatRestore`. */
  kept?: string;
  /** The chat's CLI sessions and what each saw, kept with the chat (chats.ts `setChatCli`); none without one. */
  cli?: string;
  /** The turn used the computer: its plan as it ended, for the recap under the answer (computer.rs). */
  computer?: ComputerRecap;
  /** The answer came, but the CLI ended its turn with an error (antigravity_cli.rs): said under the answer. */
  warning?: ChatWarning;
  /** What would have let the CLI do more (chat.rs `fix`): a card under the answer (views/chat-fix.ts). */
  fix?: ChatFix;
  /** Ids of queued mid-turn messages delivered while this turn ran (chat.rs). */
  deliveredMidTurn?: string[];
}

/** What a card in the chat puts right (chat.rs FIX_*, views/chat-fix.ts). */
export type ChatFix = "claude-sign-in" | "claude-install" | "agy-sign-in" | "agy-install" | "agy-hooks";

/**
 * A problem under an answer (chat.rs ChatWarning): its kind ("malformed": the
 * model sent a tool call the CLI could not read; "error": any other) and the
 * CLI's own words. The island says it in its language (views/chat.ts warningWords).
 */
export interface ChatWarning {
  kind: "malformed" | "error";
  message: string;
}

/** A display the screen button can capture; `index` is its place in the menu. */
export interface ScreenDisplay {
  index: number;
  width: number;
  height: number;
  primary: boolean;
}

/** One open window: its title and the app it belongs to. */
export interface OpenWindow {
  /** Its handle, for picking it (share.rs); 0 when not known. */
  id?: number;
  title: string;
  app: string;
  /** The window the user was in. */
  active: boolean;
  minimized: boolean;
}

/** A window the user shared, with what it shows (share.rs SharedWindow). */
export interface SharedWindow {
  title: string;
  app: string;
  /** Its text, read from the screen; "" when it gives none. */
  text: string;
  /** The text was cut to fit. */
  cut: boolean;
  /** The document it shows, found on disk; "" if none. */
  document: string;
}

/** A tab open in Edge or Chrome (share.rs BrowserTab). */
export interface BrowserTab {
  id: string;
  browser: string;
  title: string;
  /** "" while not known: on Windows, a tab in the background gives its address once read. */
  url: string;
  /** The tab on screen in its window. */
  active: boolean;
  /** Its page's text, once shared; "" in the list. */
  text: string;
  cut: boolean;
  /** "page" (read in the browser), "web" (downloaded), "" (none). */
  source: string;
}

/** A screenshot in the inbox; `preview` is a data URL of it. */
export interface ScreenShot {
  display: number;
  name: string;
  path: string;
  width: number;
  height: number;
  preview: string;
}

/** Text selected in another app, read by the "Ask about the selected text" shortcut. */
export interface SelectedText {
  text: string;
  /** The app it was selected in, when known ("chrome"). */
  app: string;
  /** That app's window title, when known. */
  title: string;
}

/** One file or subfolder of the folder open in File Explorer. */
export interface FolderEntry {
  name: string;
  dir: boolean;
  size: number;
  /** Local time, "2026-10-08 09:05"; "" when unknown. */
  modified: string;
}

/** The folder open in File Explorer; `entries` stays empty until it is shared. */
export interface ExplorerFolder {
  path: string;
  name: string;
  entries: FolderEntry[];
  /** Entries left out of the listing. */
  omitted: number;
}

/** What the screen button or the shortcuts add to the next question. */
export interface ScreenContext {
  windows: OpenWindow[];
  shots: { name: string; path: string }[];
  selection?: SelectedText;
  /** More selected text, shared after `selection`. */
  selections?: SelectedText[];
  /** More files added after the first (the chat's file context), in the inbox. */
  files?: { name: string; path: string }[];
  folder?: ExplorerFolder;
  /** More folders, shared with `folder`. */
  folders?: ExplorerFolder[];
  /** Windows picked in the menu, with what they show. */
  sharedWindows?: SharedWindow[];
  /** Browser tabs picked in the menu, with their pages' text. */
  tabs?: BrowserTab[];
}

/**
 * The `ask-context` event: what "Ask about my screen", "Ask about the
 * selected text" or "Ask about the page in the browser" took on the key press, or why it couldn't (shortcuts.rs).
 */
/** A new email from the Email pill's poller (mail.rs Message). */
export interface MailMessage extends MailPeek {
  body: string;
  date: string;
}

export type SharedContext =
  | { kind: "screen"; shots: ScreenShot[] }
  | { kind: "selection"; selection: SelectedText }
  /** "Ask about the page in the browser": the tab on screen, with its page's text. */
  | { kind: "page"; tab: BrowserTab }
  /** The same, when the tab shows a file (a PDF): that file, already in the inbox. */
  | { kind: "file"; file: DroppedFile }
  | { kind: "problem"; message: string };

/** A notification for the other devices (remote.rs Notice). */
export interface RemoteNotice {
  /** What it is about: a newer one on the same thing takes its place. */
  tag: string;
  title: string;
  body: string;
  /** Where a tap on it leads in the page. */
  to: string;
  /** How many requests wait, for the number on the app's icon. */
  waiting: number;
  /** Whoever is at this PC sees it here first: the devices hear of it only if it still waits. */
  hereFirst: boolean;
  /** Whoever is at this PC has seen it: the devices hear of it only when nobody is. */
  awayOnly?: boolean;
}

/** The other devices, as Settings shows them (remote.rs). */
export interface RemoteStatus {
  running: boolean;
  /** Why it doesn't run although it is on, in words. */
  problem: string | null;
  /** The page's addresses at home, the likeliest first. */
  addresses: string[];
  devices: { id: string; name: string; open: boolean; used: number; secure: boolean }[];
}

export interface RemoteNumber {
  digits: string | null;
  seconds: number;
  /** Too many wrong ones were typed: only a new one opens again. */
  locked: boolean;
}

export interface RemoteTailscale {
  state: "missing" | "off" | "ready" | "on";
  address: string | null;
  /** A page Tailscale asks the user to visit first. */
  visit: string | null;
  problem: string | null;
}

export interface ModelInfo {
  id: string;
  label: string;
  /** A provider called by its API: the reasoning levels the model takes, where its list says. */
  reasoning?: string[];
  /** The same: its context, in tokens. */
  context?: number;
  /** An older version (Claude Code's list): kept under "More models" in the picker. */
  older?: boolean;
  /** Why it can't run yet (a Mantissa model not set up): greyed in the picker, with this under it. */
  missing?: string;
}

/** A model a local server holds in memory (local_models.rs). */
export interface LocalLoaded {
  name: string;
  /** Bytes, 0 when the server does not say. */
  size: number;
  /** Bytes in the graphics card's memory (Ollama), else 0. */
  vram: number;
}

/** How far a dropped file's copy into the inbox is (`ingest-progress`): bytes so far and in all. */
export interface IngestProgress {
  /** The path it was dropped from, as `ingestFile` was given it. */
  source: string;
  done: number;
  total: number;
}

/** How far loading a model from the chat picker is (`local-load`): LM Studio's percent. */
export interface LocalLoad {
  provider: string;
  model: string;
  percent: number;
}

/** How far a download to a local server is (`local-pull`): bytes so far and in all, 0 while unknown. */
export interface LocalPull {
  provider: string;
  model: string;
  completed: number;
  total: number;
}

export interface LocalServer {
  /** The address as it is stored. */
  url: string;
  models: string[];
  /** The address is this machine. */
  loopback: boolean;
}

export interface DroppedFile {
  name: string;
  path: string;
  size: number;
}

export interface HookStatus {
  installed: boolean;
  /** Installed as this version writes them; false when an older Lumo did (Settings offers to reinstall). */
  current: boolean;
  /** Lumo's status line relay (plan usage) is the status line in settings.json. */
  planRelayInstalled: boolean;
  settingsPath: string;
  hookPath: string;
  hookReady: boolean;
}

/** One agent other than Claude Code, as agents.rs reports it. */
export interface AgentHookStatus {
  /** The `--agent` name; its pill is `agent_<id>`. */
  id: string;
  name: string;
  installed: boolean;
  /** The file (or files, one per line) Lumo writes. */
  path: string;
  hookReady: boolean;
  /** The island can allow or deny this agent's permission requests. */
  approvals: boolean;
  /** What to do once it is written. */
  note: string;
  /** No longer offered (Gemini CLI): listed only to remove the hooks left behind. */
  retired?: boolean;
}

export interface AgentHookPlan {
  diff: string;
  /** Where each existing file is copied first, one per line; "" when none. */
  backup: string;
  path: string;
  fingerprint: string;
}

export interface HookPreview {
  diff: string;
  backup: string;
  settingsPath: string;
  /** Hand back to hooksApply so only the reviewed diff is ever written. */
  fingerprint: string;
}

/** Same as `call`, but surfaces the error so the UI can show what went wrong. */
async function callOrThrow<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!IS_TAURI) throw new Error("not running inside Lumo");
  return tauriInvoke<T>(cmd, args);
}

export interface GoogleCalendarStatus {
  /** The OAuth client's ID and secret are stored. */
  client: boolean;
  /** Google gave its lasting permission. */
  signedIn: boolean;
  /** Google refused that permission since: sign in again. */
  needsSignIn: boolean;
  /** A sign-in waits for the browser. */
  signingIn: boolean;
  /** The calendars Google no longer lets the account read (no longer shared, deleted), by ID, with why. */
  unreadable: Record<string, string>;
}

/** A chat's backup as Settings lists it (backup.rs ChatBackup). */
export interface ChatBackup {
  /** Its folder's name: the chat's id, as a folder may be named. */
  folder: string;
  /** The conversation saved (core/chat-backup.ts backupOf); null when only files were. */
  chat: string | null;
  savedAt: number;
  files: number;
  bytes: number;
  /** Saved files that are no longer in the chat's folder. */
  missing: number;
  deletedAt: number | null;
}

export interface ChatBackups {
  root: string;
  chatsDir: string;
  chats: ChatBackup[];
}

export interface BackupRestored {
  files: number;
  chat: string | null;
}

export interface DragDropPayload {
  /** `dropping`: the files were let go on the island; their paths follow as a `drop`. */
  type: "enter" | "over" | "dropping" | "drop" | "leave";
  paths?: string[];
  /** Where the cursor is, page pixels (WebView2 only: its drag events say so). */
  client?: { x: number; y: number };
}

/** A drop handed to Rust that never came back as paths (nothing it could read) ends the drag after this. */
const DROP_ANSWER_MS = 1500;

interface WebView2Bridge {
  postMessageWithAdditionalObjects(message: unknown, objects: ArrayLike<unknown>): void;
}

/**
 * Files dragged onto the island. Only reaches us when the window takes the mouse.
 *
 * On Windows WebView2 takes the drop itself, as in Edge — Tauri's drop handling
 * never sees drags from the classic Explorer folder view (see
 * src-tauri/src/webview_drop.rs). Enter/over/leave come straight from the page;
 * the drop hands the File objects to Rust, which answers with their real paths
 * as a `file-drag` event.
 *
 * During a drag the whole window takes the mouse (island.rs), not just the
 * island: `near` says whether a page point is close enough to the island for
 * the drag to open it (`enter`/`over`, and a `leave` once it is carried away),
 * and `accepts` whether it is on the island itself, the only place the file
 * is taken. Elsewhere the cursor shows "no drop".
 */
export async function onDragDrop(
  handler: (e: DragDropPayload) => void,
  accepts: (x: number, y: number) => boolean = () => true,
  near: (x: number, y: number) => boolean = accepts,
) {
  if (!IS_TAURI) return () => {};
  const webview = (window as unknown as { chrome?: { webview?: WebView2Bridge } }).chrome?.webview;
  if (!webview) {
    return getCurrentWebview().onDragDropEvent((event) => {
      handler(event.payload as DragDropPayload);
    });
  }
  const hasFiles = (e: DragEvent) => e.dataTransfer?.types.includes("Files") ?? false;
  const carriesLink = (e: DragEvent) => e.dataTransfer?.types.includes("text/uri-list") ?? false;
  const editable = (target: EventTarget | null) =>
    target instanceof HTMLElement && (target.isContentEditable || target.closest("input, textarea") != null);
  // dragenter/dragleave fire for every element crossed; only the outermost pair counts.
  let depth = 0;
  // The cursor is near the island (`near`), not just in the window.
  let over = false;
  // The cursor is on the island itself (`accepts`), where the file is taken.
  let onIsland = false;
  // A picture dragged from the island itself (a screenshot's preview) says it
  // carries a file too: it is not one coming in, so it never opens the drop.
  let inside = false;
  let answer: number | null = null;
  const at = (e: DragEvent) => ({ x: e.clientX, y: e.clientY });

  const onStart = () => {
    inside = true;
  };
  const onEnd = () => {
    inside = false;
    depth = 0;
    over = false;
    onIsland = false;
  };
  const onEnter = (e: DragEvent) => {
    if (inside || !hasFiles(e)) return;
    e.preventDefault();
    depth++;
    track(e);
  };
  /** Enter and leave follow the zone around the island, not the window's edge. */
  const track = (e: DragEvent) => {
    onIsland = accepts(e.clientX, e.clientY);
    const on = onIsland || near(e.clientX, e.clientY);
    if (on && !over) {
      over = true;
      handler({ type: "enter", client: at(e) });
    } else if (!on && over) {
      over = false;
      handler({ type: "leave" });
    }
    return on;
  };
  const onOver = (e: DragEvent) => {
    // A link (from a browser, or one of the island's own) let go on the
    // island: WebView2 would open it in place of the island. Refused, but
    // over a text field, which takes it as text.
    if (!hasFiles(e) && carriesLink(e) && !editable(e.target)) {
      e.preventDefault();
      if (e.dataTransfer) e.dataTransfer.dropEffect = "none";
      return;
    }
    if (inside || !hasFiles(e)) return;
    // Without this WebView2 refuses the drop — or navigates to the file.
    // Off the island it is refused: "none" shows the no-drop cursor.
    e.preventDefault();
    const on = track(e);
    if (e.dataTransfer) e.dataTransfer.dropEffect = onIsland ? "copy" : "none";
    if (on) handler({ type: "over", client: at(e) });
  };
  const onLeave = (e: DragEvent) => {
    if (inside || !hasFiles(e) || depth === 0) return;
    if (--depth === 0 && over) {
      over = false;
      onIsland = false;
      handler({ type: "leave" });
    }
  };
  const onDrop = (e: DragEvent) => {
    // Never a navigation to what was dropped, ours or not.
    e.preventDefault();
    if (inside) return;
    depth = 0;
    // Let go beside the island: not ours (the drop zone closes on the release).
    const on = onIsland || accepts(e.clientX, e.clientY);
    over = false;
    onIsland = false;
    if (!on) {
      handler({ type: "leave" });
      return;
    }
    const files = e.dataTransfer?.files;
    if (!files || files.length === 0) {
      handler({ type: "drop", paths: [] });
      return;
    }
    handler({ type: "dropping" });
    webview.postMessageWithAdditionalObjects("lumo-file-drop", files);
    // Files with no path on disk (a picture dragged out of a browser) give
    // Rust nothing to send back: the drag still has to end.
    if (answer != null) window.clearTimeout(answer);
    answer = window.setTimeout(() => {
      answer = null;
      handler({ type: "drop", paths: [] });
    }, DROP_ANSWER_MS);
  };

  window.addEventListener("dragstart", onStart);
  window.addEventListener("dragend", onEnd);
  window.addEventListener("dragenter", onEnter);
  window.addEventListener("dragover", onOver);
  window.addEventListener("dragleave", onLeave);
  window.addEventListener("drop", onDrop);
  const unlisten = await tauriListen<DragDropPayload>("file-drag", (e) => {
    if (answer != null) window.clearTimeout(answer);
    answer = null;
    handler(e.payload);
  });
  return () => {
    window.removeEventListener("dragstart", onStart);
    window.removeEventListener("dragend", onEnd);
    window.removeEventListener("dragenter", onEnter);
    window.removeEventListener("dragover", onOver);
    window.removeEventListener("dragleave", onLeave);
    window.removeEventListener("drop", onDrop);
    unlisten();
  };
}

export async function onEvent<T>(name: string, handler: (payload: T) => void) {
  if (!IS_TAURI) return () => {};
  return tauriListen<T>(name, (e) => handler(e.payload));
}
