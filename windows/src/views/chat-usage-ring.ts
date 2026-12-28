// The chat's usage ring and its menu (views/chat.ts). With Settings → Chat →
// "Show remaining usage in the chat" on, a small ring just left of the model
// button fills with what the provider has used — the most used of its limits,
// in the plan's colours — and opens a menu with each limit, its bar and when
// it resets (core/chat-usage.ts, views/usage-panel.ts). A local model's ring is
// how full the chat's context is. In a project, both are of its member on screen.

import { Bridge, onEvent } from "../core/bridge";
import { OPENROUTER_STALE_MS, USAGE_TEXT, agyContextLine, usageLine, type ChatUsage, type SeenUsage, type UsageLine } from "../core/chat-usage";
import { CONTEXT_STRINGS } from "../core/context-usage";
import { activeModel, isApiProvider, localCapsOf, providerDef } from "../core/providers";
import { SLASH_STRINGS } from "../core/slash";
import { State, type Settings } from "../core/state";
import { agyHeadless } from "../core/terms";
import { t, tl } from "../i18n/i18n";
import { AGY } from "./chat-attach";
import { COMPACT_ICON, COMPACT_STRINGS } from "./chat-strings";
import { clear, h, svg } from "./dom";
import { ICONS } from "./icons";
import { agyQuotaRefreshable, agyQuotaUsed, refreshAgyQuotaNow, refreshAntigravityPlanUsage, refreshClaudePlanOnline } from "./usage";
import { agyContextWindow, drawNewUsage, lastContextReport } from "./usage-panel";

type ContextUse = NonNullable<ChatUsage["context"]>;
type Messages = readonly { role: string; content: string }[];

/** What the ring needs of the chat it is in. */
export interface UsageHost {
  /** In a project, its member on screen: its chat, the model playing it and how full it last was; null outside projects. */
  member(): { chat: string; provider: string; model: string; effort: string; context: { used: number; total: number } | null } | null;
  /** The messages on screen: the chat's, or the member's. */
  messages(): Messages;
  /** An answer is being written there. */
  answering(): boolean;
  /** Sends `command` there. */
  ask(command: string): void;
  /** /compact, for the chat on screen. */
  compact(): void;
  /** An answer of `context.chat` said how full it is. */
  contextSeen(context: ContextUse): void;
  openSettings(): void;
  /** Before the menu opens: the chat's other panels go. */
  closeOthers(): void;
  /** The menu opened, or closed: it takes the conversation's place, or gives it back. */
  toggled(open: boolean): void;
  /** Drawn again while open: it may want more or less room. */
  resized(): void;
}

export interface UsageRing {
  readonly button: HTMLElement;
  /** The menu. */
  readonly el: HTMLElement;
  readonly isOpen: boolean;
  /** It holds the context and the limits: it wants as much room as Listening. */
  readonly isTall: boolean;
  /** Whose usage it is now: the chat's provider, or the member's. */
  provider(): Settings["chatProvider"];
  close(): void;
  /** The ring as it is now, with its menu if open. */
  draw(): void;
  /** The chat is on screen: asks what is only asked then, and draws. */
  sync(): void;
  /** `provider` answered: what is left is asked again. */
  answered(provider: string): void;
  /** The answer of `chat` ended, with its count or without. */
  settle(chat: string): void;
  /** How full `chat` is, as its last answer said. */
  context(chat: string): ContextUse | undefined;
  /** `chat` was compacted, from `before` characters to `after`; `next`: what its next question starts from, when Rust says. */
  compacted(chat: string, before: number, after: number, next?: number): void;
}

/**
 * A ring that fills clockwise from the top as a limit is used, in its colour,
 * like a spinner standing still. It moves to a new value in a short ease.
 */
function ringSvg(): { el: SVGSVGElement; set(pct: number | null, color: string | null): void } {
  const NS = "http://www.w3.org/2000/svg";
  const R = 5.25;
  const LEN = 2 * Math.PI * R;
  const el = document.createElementNS(NS, "svg");
  el.setAttribute("viewBox", "0 0 14 14");
  el.setAttribute("width", "14");
  el.setAttribute("height", "14");
  el.setAttribute("aria-hidden", "true");
  el.classList.add("usage-ring");
  const circle = (cls: string) => {
    const c = document.createElementNS(NS, "circle");
    c.setAttribute("cx", "7");
    c.setAttribute("cy", "7");
    c.setAttribute("r", String(R));
    c.classList.add(cls);
    return c;
  };
  const track = circle("usage-ring-track");
  const arc = circle("usage-ring-arc");
  arc.setAttribute("stroke-dasharray", `${LEN} ${LEN}`);
  arc.setAttribute("stroke-dashoffset", String(LEN));
  el.append(track, arc);
  return {
    el,
    set(pct, color) {
      const used = pct == null ? 0 : Math.max(0, Math.min(100, pct));
      // A sliver even at 0 %, so a known plan never looks like an empty ring.
      const shown = pct == null ? 0 : Math.max(used, 4);
      arc.setAttribute("stroke-dashoffset", String(LEN * (1 - shown / 100)));
      arc.style.stroke = color ?? "";
      el.classList.toggle("unknown", pct == null);
    },
  };
}

/** The menu's /compact, under the context's bar. */
function compactRow(compact: () => void): HTMLElement {
  return h("div", { class: "usage-compact-row" },
    h("button", { class: "usage-compact", title: t(SLASH_STRINGS.compact), onclick: compact },
      svg(COMPACT_ICON, 12, { stroke: 1.8 }), h("span", { text: t(COMPACT_STRINGS.action) })));
}

/** The menu's Refresh for Antigravity CLI's quotas: opens a hidden agy for them at once (views/usage.ts). */
function refreshRow(): HTMLElement {
  const label = h("span", { text: tl("Refresh") });
  const refresh = h("button", { class: "usage-compact", type: "button" }, svg(ICONS.arrowClockwise, 12, { stroke: 1.8 }), label);
  refresh.addEventListener("click", () => {
    const asked = refreshAgyQuotaNow();
    if (!asked) return;
    refresh.toggleAttribute("disabled", true);
    label.textContent = tl("Refreshing…").toString();
    void asked.then((came) => {
      // Came: the menu is drawn again with them. Not: said a moment, then Refresh again.
      refresh.toggleAttribute("disabled", false);
      label.textContent = came ? tl("Refresh").toString() : t("Antigravity CLI did not answer");
      if (!came) window.setTimeout(() => (label.textContent = tl("Refresh").toString()), 3000);
    });
  });
  return h("div", { class: "usage-compact-row" }, refresh);
}

const isLocal = (settings: Settings) => providerDef(settings.chatProvider).urlField !== null;
const answersIn = (messages: Messages) => messages.filter((m) => m.role === "assistant").length;

export function buildUsageRing(host: UsageHost): UsageRing {
  const ring = ringSvg();
  const button = h("button", { class: "tool-btn chat-usage" }, ring.el);
  button.style.display = "none";
  const title = h("div", { class: "picker-title" });
  const list = h("div", { class: "picker-list usage-list" });
  const el = h("div", { class: "picker usage-panel usage-new" }, title, list);
  let isOpen = false;

  /** The last numbers each provider came back with (Anthropic, OpenAI, OpenRouter). */
  const seenUsage = new Map<string, SeenUsage>();
  /** A local model's context, per chat: each chat shows its own, not the last one answered. */
  const seenContext = new Map<string, SeenUsage>();
  /** What the ring said of a chat before its answer's live count, by chat (null: nothing). */
  const liveFrom = new Map<string, SeenUsage | null>();

  /** What the ring says, and what it was drawn from. */
  let line: UsageLine | null = null;
  let drawnKey = "";

  /**
   * Whose usage the ring shows: the chat's, or in a project the member on
   * screen's (views/orchestra.ts), its own chat and the model playing it.
   */
  function scope(): { settings: Settings; chatId: string; member: boolean } {
    const member = host.member();
    if (!member) return { settings: State.settings, chatId: State.chatId, member: false };
    const settings: Settings = { ...State.settings, chatProvider: member.provider as Settings["chatProvider"], chatEffort: member.effort, chatModels: { ...State.settings.chatModels, [member.provider]: member.model } };
    if (member.provider === "anthropic") settings.model = member.model;
    // Lumo started again since its last answer: how full it was then, until its next one says.
    if (member.chat && member.context && !seenContext.has(member.chat)) {
      seenContext.set(member.chat, { provider: member.provider, context: { chat: member.chat, used: member.context.used, total: member.context.total }, at: 0 });
    }
    return { settings, chatId: member.chat, member: true };
  }

  // ── The ring ──────────────────────────────────────────────────────────────

  function lineNow(now: number): UsageLine | null {
    const { settings, chatId } = scope();
    // Antigravity CLI over ACP tells no quotas: the ring is how full the chat is.
    if (settings.chatProvider === AGY && !agyHeadless()) {
      return agyContextLine(settings, seenContext.get(chatId), chatId, agyContextWindow(activeModel(settings)),
        settings.agyPlanRelayInstalled ? State.antigravityPlanUsage : null, now);
    }
    const seen = isLocal(settings) ? seenContext.get(chatId) : seenUsage.get(settings.chatProvider);
    // A provider called by its API: this chat's context too, next to its limits.
    const context = isApiProvider(settings.chatProvider) ? seenContext.get(chatId) : undefined;
    return usageLine(settings, State.planUsage, seen, now, State.antigravityPlanUsage, chatId, context);
  }

  function draw() {
    const now = Date.now();
    const next = lineNow(now);
    // The countdowns move once a minute: the ring and its menu are redrawn when they do.
    const key = next ? `${JSON.stringify(next)}\t${Math.floor(now / 60_000)}` : "";
    if (key === drawnKey) return;
    drawnKey = key;
    line = next;
    button.style.display = line ? "" : "none";
    if (!line) close();
    button.classList.toggle("setup", Boolean(line?.setup));
    // A title the text already starts with ("Context: 11.7K of 64K", then "Context") is said once.
    button.title = line ? [line.text, line.live ?? "", line.title && !line.text.startsWith(line.title) ? line.title : ""].filter(Boolean).join("\n") : "";
    button.setAttribute("aria-label", line?.text ?? "");
    ring.set(line?.pct ?? null, line?.color ?? null);
    redrawMenu();
  }

  // ── Its menu ──────────────────────────────────────────────────────────────

  function redrawMenu() {
    if (isOpen) drawMenu();
  }

  /** The context as one split bar, then each limit with how much is used, its bar and when it resets. */
  function drawMenu() {
    title.textContent = USAGE_TEXT.title;
    clear(list);
    if (!line) return;
    const { settings, chatId, member } = scope();
    // A local model's ring is its context: the menu says only that. So does
    // an API provider's that tells no limits (Google's).
    const local = isLocal(settings) || Boolean(line.context);
    if (local) title.textContent = t(CONTEXT_STRINGS.title);
    // The /context answered in the chat; else the one Lumo asked by itself as
    // the menu opened, while no answer came since.
    const messages = host.messages();
    const report = lastContextReport(messages) ?? askedContext(chatId, messages);
    const canAsk = settings.chatProvider === "claude-code" && !report?.fresh && !askingContext.has(chatId)
      // A member at work would read it mid-turn as words: only between its turns.
      && !(member && host.answering());
    drawNewUsage(list, {
      line, local, report,
      fill: local ? null : filled(settings, chatId),
      askContext: canAsk ? () => {
        close();
        host.ask("/context");
      } : null,
    });
    // Taller while it holds the context (the menu may be open as /context lands).
    if (isOpen) host.resized();
    // A local model's context, or an API provider's: /compact from here, under its bar.
    // Not in a project: its members' chats are compacted by their own turns.
    if (!member && (local || isApiProvider(settings.chatProvider)) && State.chatHistory.length > 0) list.append(compactRow(host.compact));
    // Antigravity CLI's quotas, refreshed in the background.
    if (settings.chatProvider === AGY && line.rows.length > 0 && agyQuotaRefreshable(settings)) list.append(refreshRow());
  }

  /** How full the conversation is, as Claude Code's or an API provider's answers say (claude_code.rs, chat-usage). */
  function filled(settings: Settings, chatId: string): { used: number; total: number; estimate: boolean } | null {
    const context = seenContext.get(chatId)?.context;
    if (!context) return null;
    // Antigravity CLI says only the tokens: its model's window comes from its name, and the figure is about.
    const agy = settings.chatProvider === AGY;
    const total = context.total > 0 ? context.total : agy ? agyContextWindow(activeModel(settings)) ?? 0 : 0;
    return total > 0 ? { used: context.used, total, estimate: agy } : null;
  }

  function toggle(open: boolean) {
    isOpen = open;
    button.classList.toggle("open", open);
    host.toggled(open);
  }

  function open() {
    const { settings } = scope();
    // Asked of Anthropic when turned on (at most every 3 minutes).
    if (settings.chatProvider === "claude-code") refreshClaudePlanOnline();
    // agy is asked again when its numbers are more than a minute old.
    if (settings.chatProvider === AGY && settings.chatShowUsage) refreshAntigravityPlanUsage();
    host.closeOthers();
    askContextQuietly();
    drawMenu();
    toggle(true);
  }

  function close() {
    if (isOpen) toggle(false);
  }

  button.addEventListener("click", () => {
    // Without the relay there is nothing to show yet: the ring leads to Settings.
    if (line?.setup) host.openSettings();
    else if (isOpen) close();
    else open();
  });

  // ── What fills Claude Code's context ──────────────────────────────────────

  /** The /context Lumo asked by itself, by chat, with how many answers the chat had then. */
  const contextAsked = new Map<string, { text: string; answers: number }>();
  /** Chats whose /context is being asked now: the menu shows the total meanwhile. */
  const askingContext = new Set<string>();

  /** The /context asked by Lumo for `chatId`, while no answer came since. */
  function askedContext(chatId: string, messages: Messages) {
    const asked = contextAsked.get(chatId);
    if (!asked || asked.answers !== answersIn(messages)) return null;
    const report = lastContextReport([{ role: "assistant", content: asked.text }]);
    return report ? { report: report.report, fresh: true } : null;
  }

  /**
   * Claude Code says only how full the conversation is with each answer: what
   * fills it comes from its /context. Asked by Lumo as the menu opens, with no
   * line in the chat, when the chat's Claude Code waits between two turns.
   */
  function askContextQuietly() {
    const { settings, chatId } = scope();
    if (settings.chatProvider !== "claude-code" || !chatId || askingContext.has(chatId)) return;
    const messages = host.messages();
    if (messages.length === 0 || lastContextReport(messages)?.fresh || askedContext(chatId, messages)) return;
    if (host.answering()) return;
    const answers = answersIn(messages);
    askingContext.add(chatId);
    void Bridge.chatContextReport(chatId).then((text) => {
      if (text) contextAsked.set(chatId, { text, answers });
    }).finally(() => {
      askingContext.delete(chatId);
      redrawMenu();
    });
  }

  // ── What the answers say ──────────────────────────────────────────────────

  function keep(u: ChatUsage | null | undefined) {
    if (!u || typeof u.provider !== "string") return;
    // An API provider's model whose context Rust doesn't know: its list's, when the picker has it.
    if (u.context && !(u.context.total > 0) && isApiProvider(u.provider)) {
      const total = localCapsOf(u.provider)?.maxContext ?? 0;
      if (total > 0) u = { ...u, context: { ...u.context, total } };
    }
    seenUsage.set(u.provider, { ...u, at: Date.now() });
    if (u.context && typeof u.context.chat === "string") {
      const chat = u.context.chat;
      // Live while a local model's answer runs (local_chat.rs filling): what
      // the ring said before is kept, for an answer that ends without its count.
      const before = seenContext.get(chat);
      if (u.context.live && !before?.context?.live) liveFrom.set(chat, before ?? null);
      if (!u.context.live) liveFrom.delete(chat);
      seenContext.set(chat, { ...u, at: Date.now() });
      // Not a live count: its answer's count says.
      if (!u.context.live) host.contextSeen(u.context);
    }
    // The menu open on this chat shows how full it now is.
    redrawMenu();
    State.notify();
  }

  /**
   * A live count still on the ring (Stop, a failure: the server never said its
   * own) goes back to what it said before.
   */
  function settle(chat: string) {
    if (!seenContext.get(chat)?.context?.live) return;
    const before = liveFrom.get(chat);
    liveFrom.delete(chat);
    if (before) seenContext.set(chat, before);
    else seenContext.delete(chat);
    redrawMenu();
    State.notify();
  }

  /**
   * After a compaction the ring shows an estimate until the next answer says:
   * for a local model, what its next question starts from (`next`, chat.rs
   * compact); else what the chat filled, less the history the summary
   * replaced (about three characters a token, as local_chat.rs counts).
   */
  function compacted(chat: string, before: number, after: number, next?: number) {
    const seen = seenContext.get(chat);
    const c = seen?.context;
    if (!seen || !c || !(c.total > 0)) return;
    // The count before took in the last answer's own reasoning and whole tool
    // results, which never go again: taken from it, the summary left the ring nearly full.
    const used = next != null && next > 0 ? next : Math.max(Math.round(after / 3), Math.round(c.used - (before - after) / 3));
    seenContext.set(chat, { ...seen, context: { ...c, used, estimate: true }, at: Date.now() });
  }

  // Anthropic and OpenAI: read off each answer by Rust, only while the option is on.
  void onEvent<ChatUsage>("chat-usage", keep);

  // ── What is asked for ─────────────────────────────────────────────────────

  /** The chat was on screen with OpenRouter and the option on, at the last sync. */
  let openRouterShown = false;
  let openRouterAsking = false;
  /** The same for Antigravity CLI, whose quotas are asked of agy (antigravity_plan.rs). */
  let antigravityShown = false;
  const shows = (provider: string) => State.settings.chatShowUsage && State.settings.chatProvider === provider;
  const onScreen = () => State.mode === "expanded" && State.view === "prompt";

  /**
   * OpenRouter's key credits: asked when the chat opens on OpenRouter (unless
   * asked less than a minute ago) and after each of its answers. Never on a timer.
   */
  function askOpenRouter(force: boolean) {
    if (openRouterAsking || State.paused || !shows("openrouter")) return;
    const seen = seenUsage.get("openrouter");
    if (!force && seen && Date.now() - seen.at < OPENROUTER_STALE_MS) return;
    openRouterAsking = true;
    void Bridge.chatUsage()
      .then(keep)
      .finally(() => {
        openRouterAsking = false;
      });
  }

  function sync() {
    const openRouter = onScreen() && shows("openrouter");
    if (openRouter && !openRouterShown) askOpenRouter(false);
    openRouterShown = openRouter;
    // agy: asked when the chat opens on it (stale numbers only), as for OpenRouter.
    const antigravity = onScreen() && shows(AGY);
    if (antigravity && !antigravityShown) refreshAntigravityPlanUsage();
    antigravityShown = antigravity;
    draw();
  }

  function answered(provider: string) {
    askOpenRouter(true);
    // An answer from agy used some of its quota: asked again (at most once a minute).
    if (provider === AGY) agyQuotaUsed();
    if (shows(AGY)) refreshAntigravityPlanUsage();
  }

  // sync() only runs while the chat is on screen: leaving it is seen here, so
  // coming back counts as opening the chat again.
  State.subscribe(() => {
    if (onScreen()) return;
    openRouterShown = false;
    antigravityShown = false;
  });

  return {
    button,
    el,
    get isOpen() {
      return isOpen;
    },
    get isTall() {
      return isOpen && list.querySelector(".usage-ctx") != null;
    },
    provider: () => scope().settings.chatProvider,
    close,
    draw,
    sync,
    answered,
    settle,
    context: (chat) => seenContext.get(chat)?.context,
    compacted,
  };
}
