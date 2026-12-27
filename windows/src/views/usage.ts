// Plan usage in the island: the Claude, Codex and Antigravity CLI pills in the
// header and the card behind each (Antigravity CLI works as Codex does); the
// numbers and labels come from core/plan.ts.
//
// The pills sit in the header's right side, before the gear, on the overview
// only, Claude first. Clicking one puts its card in place of the overview's
// left card (clicking it again, or the other pill, closes or swaps it), and
// Lumo wears the plan's colour while it is open. It closes when the view, the
// mode or the focused pill changes.

import { Bridge } from "../core/bridge";
import { agyHeadless, askAnthropicOn, claudeToken } from "../core/terms";
import {
  agentPlanOn, mergeWindow, parseClaudePlan, PLAN_AGENT, PLAN_TEXT, claudeSubtitle, codexIsStale, codexResetsLabel, codexSubtitle, dominantPct,
  effectivePct, isOutdated, parseCodexPlan, pillLabel, planColor, resetLabel, parseAntigravityPlan, antigravityGroupName,
  antigravitySubtitle, claudeUsageOfText, antigravityPlanOfStatusLine,
  type AntigravityPlanUsage, type CodexPlanUsage, type PlanKind, type PlanUsage, type PlanWindow,
} from "../core/plan";
import { byEffort } from "../core/energy";
import type { RemoteUsage } from "../core/remote";
import { State, type Settings } from "../core/state";
import { USAGE_TEXT } from "../core/chat-usage";
import { clear, dot, h, svg } from "./dom";
import { ICONS } from "./icons";
import { language, t, tl } from "../i18n/i18n";

/** Where the pills are: the overview, and the home beside the services (views/home.ts). */
function pillView(): boolean {
  return State.view === "overview" || State.view === "home";
}

/** The Claude pill is in the header: overview, turned on, relay in. */
export function claudePillVisible(): boolean {
  return pillView() && planOn("claude");
}

/** Codex or agy has its pill: turned on, or the agent was added and the pill not turned off. */
export function agentPlanWanted(kind: "codex" | "antigravity"): boolean {
  return agentPlanOn(kind, State.settings, State.integrations[PLAN_AGENT[kind]]?.configured ?? false);
}

/** `kind`'s use is shown where there is a place for it: the header, the home, and the user's other devices. */
function planOn(kind: PlanKind): boolean {
  const s = State.settings;
  return kind === "claude" ? s.showPlanInNotch && s.planRelayInstalled : (kind === "codex" || agyQuotaSource() !== null) && agentPlanWanted(kind);
}

/** The Codex pill is in the header: overview, wanted (nothing to install). */
export function codexPillVisible(): boolean {
  return pillView() && planOn("codex");
}

/** The Antigravity CLI pill is in the header: overview, wanted, and a way to its quotas. */
export function antigravityPillVisible(): boolean {
  return pillView() && planOn("antigravity");
}

/**
 * Where agy's quotas come from: asked of agy headless (antigravity_plan.rs,
 * only while Google's terms allow it), or agy's own status line through
 * Lumo's relay (agy_status_line.rs); null: neither, no pill.
 */
export function agyQuotaSource(s: Settings = State.settings): "headless" | "status-line" | null {
  return agyHeadless() ? "headless" : s.agyPlanRelayInstalled ? "status-line" : null;
}

/** Whether `kind`'s pill is in the header. */
export function planPillVisible(kind: PlanKind): boolean {
  return kind === "codex" ? codexPillVisible() : kind === "antigravity" ? antigravityPillVisible() : claudePillVisible();
}

/** A plan card is open and its pill is still there. */
export function planCardOpen(): boolean {
  return State.showingPlanDetail && planPillVisible(State.planDetail);
}

/** The numbers behind `kind`'s pill. */
const usageOf = (kind: PlanKind): PlanUsage | null =>
  kind === "codex" ? State.codexPlanUsage : kind === "antigravity" ? State.antigravityPlanUsage : State.planUsage;

const colorOf = (kind: PlanKind, now = Date.now()) => planColor(dominantPct(usageOf(kind), now));

/** The plans' use for the user's other devices, the same numbers as the pills (island/remote.ts). */
export function plansForDevices(): RemoteUsage[] {
  // To the minute: each answer says the same reset a few seconds off.
  const limit = (w: PlanWindow, weekly: boolean, group = "") => ({ ...(group ? { group } : {}), weekly, usedPct: Math.round(w.usedPct), resetsAt: Math.round(w.resetsAt / 60_000) * 60_000, ...(w.low ? { low: true as const } : {}) });
  return PLAN_KINDS.filter(planOn).map((id) => {
    const u = usageOf(id);
    const buckets = id === "antigravity" ? State.antigravityPlanUsage?.buckets : undefined;
    return {
      id, name: PILL_NAME[id],
      limits: buckets?.map((b) => limit(b.w, b.window === "weekly", antigravityGroupName(b.group)))
        ?? [...(u?.fiveHour ? [limit(u.fiveHour, false)] : []), ...(u?.sevenDay ? [limit(u.sevenDay, true)] : [])],
      ...refreshOf(id),
    };
  });
}

/** Where `kind`'s Refresh stands, in its card's words. Claude Code's own may name a folder of this PC: not said. */
function refreshOf(kind: PlanKind): Pick<RemoteUsage, "refresh"> {
  if (kind === "claude" && !claudePlanAsked()) return {};
  const [busy, problem] = kind === "claude" ? [claudeRefresh.busy, claudeRefresh.error && !askAnthropicOn(State.settings) ? t("Claude Code did not answer") : claudeRefresh.error]
    : kind === "codex" ? [codexRefresh.busy, codexRefresh.failed && t("Codex did not answer")]
    : !agyHeadless() && !agyQuotaRefreshable() ? [false, AGY_QUOTA_TEXT.whenOpened]
    : [antigravityRefresh.busy, antigravityRefresh.failed && t("Antigravity CLI did not answer")];
  if (!asking(kind)) awaited.delete(kind);
  return { refresh: busy || awaited.has(kind) ? { busy: true } : problem ? { problem } : {} };
}

const asking = (kind: PlanKind) => (kind === "claude" ? onlineInFlight : kind === "codex" ? codexInFlight : antigravityInFlight);
/** Already being asked when Refresh was tapped on a device, which waits for it. */
const awaited = new Set<PlanKind>();

/** A device asks: Lumo paused on the PC doesn't keep the answer from it. */
let fromDevice = false;
const resting = () => State.paused && !fromDevice;

/** Refresh on a device: every plan shown there is asked at once, as with Refresh on its card. */
export function refreshPlansNow(): void {
  fromDevice = true;
  try {
    for (const kind of PLAN_KINDS.filter(planOn)) {
      if (asking(kind)) awaited.add(kind);
      else if (kind === "claude") refreshClaudePlanOnline(true);
      else refreshPlanUsage(kind, true);
    }
  } finally {
    fromDevice = false;
  }
}

/** A device's page is open: the plans it shows are asked again as with the island open, Codex's and agy's only as it opens (`opens`). */
export function refreshPlansForDevices(opens: boolean): void {
  if (planOn("claude")) refreshClaudePlanOnline();
  if (opens) for (const kind of ["codex", "antigravity"] as const) if (planOn(kind)) refreshPlanUsage(kind);
}

/** The colour of the open card's plan, which Lumo wears while it is open. */
export function openPlanColor(): string {
  return colorOf(State.planDetail);
}

/** Closes the plan card (view, mode or focus changed). */
export function closePlanCard(): void {
  State.showingPlanDetail = false;
}

// ── Claude numbers ────────────────────────────────────────────────────────────

const STORE_KEY = "lumo.claudePlanUsage";

/** New numbers from the status line; kept so they survive a restart. */
export function setClaudePlanUsage(usage: PlanUsage): void {
  const prev = State.planUsage;
  const same = JSON.stringify([prev?.fiveHour, prev?.sevenDay]) === JSON.stringify([usage.fiveHour, usage.sevenDay]);
  State.planUsage = usage;
  if (!same) {
    try {
      window.localStorage?.setItem(STORE_KEY, JSON.stringify(usage));
    } catch {
      // Storage off or full: the numbers just will not outlive this run.
    }
  }
  // The relay calls in with every Claude Code update: a hidden island is only
  // woken when the numbers actually moved.
  if (!same || State.mode === "expanded") State.notify();
}

/**
 * New plan numbers: from the status line relay, a chat answer, or Anthropic.
 * Any of them may report one window only (Claude Code leaves the 5-hour one
 * out while it is far from its limit): the window left out is kept from
 * before, never dropped.
 */
export function keepPlanUsage(rateLimits: unknown) {
  const usage = parseClaudePlan(rateLimits);
  if (!usage) return;
  const prev = State.planUsage;
  const merged: PlanUsage = { updatedAt: usage.updatedAt };
  const fiveHour = mergeWindow(usage.fiveHour, prev?.fiveHour);
  const sevenDay = mergeWindow(usage.sevenDay, prev?.sevenDay);
  if (fiveHour) merged.fiveHour = fiveHour;
  if (sevenDay) merged.sevenDay = sevenDay;
  setClaudePlanUsage(merged);
}

// ── From Anthropic (Settings → Agents → Claude Code → Ask Anthropic) ────────

/** How often the numbers are asked again while the island is open: Settings → General → Energy sets it. */
const onlineEvery = () => byEffort(State.effort, 60_000, 3 * 60_000, 6 * 60_000);
let onlineAt = 0;
let onlineInFlight = false;
/** The Claude card's Refresh: at work, or why the last ask failed. */
let claudeRefresh: { busy: boolean; error: string | null } = { busy: false, error: null };

/**
 * Whether the Claude plan is asked for while the island is open: of Anthropic
 * when Ask Anthropic is on (while its terms allow Lumo to read Claude Code's
 * sign-in), else of Claude Code's own /usage (claude_usage.rs, no model turn)
 * while the plan shows, in the header or in a Claude Code chat's usage.
 */
export function claudePlanAsked(s: Settings = State.settings): boolean {
  if (askAnthropicOn(s)) return true;
  return !claudeToken() && (s.showPlanInNotch || (s.chatShowUsage && s.chatProvider === "claude-code"));
}

/** The plan's numbers, from Anthropic (Ask Anthropic) or from Claude Code's /usage. */
function askClaudePlan(): Promise<unknown> {
  if (askAnthropicOn(State.settings)) return Bridge.planUsageFetch();
  return Bridge.claudeUsageText().then((text) => {
    if (typeof text !== "string") throw new Error(t("Claude Code did not answer"));
    // It answered, in words Lumo doesn't know (a new version of /usage).
    const limits = claudeUsageOfText(text);
    if (!limits) throw new Error(t("Lumo couldn't read Claude Code's answer"));
    return limits;
  });
}

/**
 * Asks for the plan's usage (claudePlanAsked): never while paused, at most
 * every 3 minutes unless `force` (the card's Refresh).
 */
export function refreshClaudePlanOnline(force = false): void {
  if (!claudePlanAsked() || resting() || onlineInFlight) return;
  if (!force && Date.now() - onlineAt < onlineEvery()) return;
  onlineInFlight = true;
  onlineAt = Date.now();
  const started = Date.now();
  if (force) {
    claudeRefresh = { busy: true, error: null };
    State.notify();
  }
  let error: string | null = null;
  void askClaudePlan()
    .then((limits) => keepPlanUsage(limits))
    .catch((err) => {
      error = String(err).replace(/^Error:\s*/, "");
    })
    .finally(() => {
      window.setTimeout(() => {
        onlineInFlight = false;
        claudeRefresh = { busy: false, error };
        State.notify();
      }, force ? Math.max(0, 500 - (Date.now() - started)) : 0);
    });
}

let pollTimer: number | null = null;
let pollEvery = 0;

/** While the island is open, the numbers are asked again every 3 minutes (as Energy says); never while it is shut. */
export function startPlanUsagePolling(): void {
  State.subscribe(() => {
    const want = State.mode === "expanded" && claudePlanAsked() && !State.paused;
    const every = onlineEvery();
    if (want && (pollTimer == null || every !== pollEvery)) {
      if (pollTimer == null) refreshClaudePlanOnline();
      else window.clearInterval(pollTimer);
      pollEvery = every;
      pollTimer = window.setInterval(() => refreshClaudePlanOnline(), every);
    } else if (!want && pollTimer != null) {
      window.clearInterval(pollTimer);
      pollTimer = null;
    }
  });
}

/** The last numbers seen, if any were kept. */
export function storedClaudePlanUsage(): string | null {
  try {
    return window.localStorage?.getItem(STORE_KEY) ?? null;
  } catch {
    return null;
  }
}

// ── Codex numbers ─────────────────────────────────────────────────────────────

let codexInFlight = false;
/** The Codex card's Refresh: whether it is at work, and whether its last answer brought nothing. */
let codexRefresh: { busy: boolean; failed: boolean } = { busy: false, failed: false };

/**
 * Asks Codex again when the numbers are missing or older than a minute (or
 * at once: the card's Refresh). Only from the pill (shown or clicked) and its
 * card, never on a timer, and never while paused: `codex app-server` talks to
 * Codex's own service.
 */
export function refreshCodexPlanUsage(force = false): void {
  if (codexInFlight || resting() || (!force && !codexIsStale(State.codexPlanUsage))) return;
  codexInFlight = true;
  const started = Date.now();
  if (force) {
    codexRefresh = { busy: true, failed: false };
    State.notify();
  }
  void Bridge.codexPlanUsage()
    .then((result) => {
      const usage = parseCodexPlan(result);
      if (usage) State.codexPlanUsage = usage;
      if (force) codexRefresh = { busy: true, failed: !usage };
    })
    .finally(() => {
      // The turning stays long enough to be seen.
      window.setTimeout(() => {
        codexInFlight = false;
        if (force) codexRefresh = { ...codexRefresh, busy: false };
        State.notify();
      }, Math.max(0, 500 - (Date.now() - started)));
    });
}

// ── Antigravity CLI numbers ───────────────────────────────────────────────────

const AGY_STORE_KEY = "lumo.agyPlanUsage";
/** The least time between two openings of a hidden agy, whatever asks for it. */
const AGY_OPEN_EVERY_MS = 10 * 60_000;
/** When agy last answered in Lumo's chat, which its status line doesn't see (over ACP). */
let agyUsedAt = 0;
/** When a hidden agy was last opened for the quotas. */
let agyOpenedAt = 0;

/**
 * agy answered in Lumo's chat: some of its quota went, which only a new look
 * at agy's status line shows (openAgyForQuota).
 */
export function agyQuotaUsed(now = Date.now()): void {
  agyUsedAt = now;
}

/**
 * agy's quotas from its status line (lumo-hook --statusline agy): kept, so
 * they survive a restart, since they only come when agy is opened.
 */
export function keepAgyQuota(quota: unknown): void {
  if (agyHeadless()) return;
  const usage = antigravityPlanOfStatusLine(quota);
  if (!usage) return;
  const prev = State.antigravityPlanUsage;
  const same = JSON.stringify(prev?.buckets) === JSON.stringify(usage.buckets);
  State.antigravityPlanUsage = usage;
  try {
    window.localStorage?.setItem(AGY_STORE_KEY, JSON.stringify(usage));
  } catch {
    // Storage off or full: the numbers just will not outlive this run.
  }
  // agy draws its status line often: a hidden island is only woken when they moved.
  if (!same || State.mode === "expanded") State.notify();
}

/** The last quotas agy's status line brought, if any were kept (not while agy is asked headless). */
export function restoreAgyQuota(): void {
  if (agyHeadless() || State.antigravityPlanUsage) return;
  try {
    const raw = window.localStorage?.getItem(AGY_STORE_KEY);
    const u = raw ? (JSON.parse(raw) as AntigravityPlanUsage) : null;
    if (u && typeof u.updatedAt === "number" && Array.isArray(u.buckets)) State.antigravityPlanUsage = u;
  } catch {
    // Nothing kept, or unreadable: they come with agy's next status line.
  }
}

let antigravityInFlight = false;
/** The Antigravity card's Refresh: whether it is at work, and whether its last answer brought nothing. */
let antigravityRefresh: { busy: boolean; failed: boolean } = { busy: false, failed: false };

/**
 * Asks agy again when the numbers are missing or older than a minute (or at
 * once: the card's Refresh). As for Codex: only from the pill (shown or
 * clicked) and its card, never on a timer, never while paused.
 */
export function refreshAntigravityPlanUsage(force = false): void {
  // Asked of agy headless (`agy -p /usage`): never while Google's terms don't allow it.
  if (!agyHeadless()) {
    openAgyForQuota(force);
    return;
  }
  if (antigravityInFlight || resting() || (!force && !codexIsStale(State.antigravityPlanUsage))) return;
  antigravityInFlight = true;
  const started = Date.now();
  if (force) {
    antigravityRefresh = { busy: true, failed: false };
    State.notify();
  }
  void Bridge.antigravityPlanUsage()
    .then((result) => {
      const usage = parseAntigravityPlan(result);
      if (usage) State.antigravityPlanUsage = usage;
      if (force) antigravityRefresh = { busy: true, failed: !usage };
    })
    .finally(() => {
      window.setTimeout(() => {
        antigravityInFlight = false;
        if (force) antigravityRefresh = { ...antigravityRefresh, busy: false };
        State.notify();
      }, Math.max(0, 500 - (Date.now() - started)));
    });
}

/**
 * Whether a hidden agy is opened for the quotas now, without the card's
 * Refresh: only when none are known yet, or when agy answered in Lumo's chat
 * since they came (its status line doesn't see that), and never twice within
 * 10 minutes. Nothing else changes them: agy in a terminal brings its own,
 * and a window that resets is shown reset by itself (core/plan.ts effectivePct).
 */
export function agyOpenWanted(u: AntigravityPlanUsage | null, usedAt: number, openedAt: number, now = Date.now()): boolean {
  if (now - openedAt < AGY_OPEN_EVERY_MS) return false;
  return !u || usedAt > u.updatedAt;
}

/**
 * With the status line: agy opened in a hidden console for its quotas
 * (agy_status_line.rs), only with Refresh by opening agy in the background
 * on, when agyOpenWanted says so or at once (the card's Refresh).
 */
function openAgyForQuota(force: boolean): Promise<boolean> | null {
  const s = State.settings;
  if (!s.agyQuotaBackground || !s.agyPlanRelayInstalled || antigravityInFlight || resting()) return null;
  if (!force && !agyOpenWanted(State.antigravityPlanUsage, agyUsedAt, agyOpenedAt)) return null;
  agyOpenedAt = Date.now();
  antigravityInFlight = true;
  const started = Date.now();
  if (force) {
    antigravityRefresh = { busy: true, failed: false };
    State.notify();
  }
  let came = false;
  return Bridge.agyQuotaOpen()
    .then((ok) => {
      came = ok === true;
      if (force) antigravityRefresh = { busy: true, failed: !came };
    })
    .then(() => new Promise<boolean>((done) => {
      window.setTimeout(() => {
        antigravityInFlight = false;
        if (force) antigravityRefresh = { ...antigravityRefresh, busy: false };
        State.notify();
        done(came);
      }, Math.max(0, 500 - (Date.now() - started)));
    }));
}

/**
 * The agy chat's usage menu's Refresh: a hidden agy opened at once for the
 * quotas, as the card's Refresh. Null when it can't (the option off, already
 * at work, paused); else whether they came.
 */
export function refreshAgyQuotaNow(): Promise<boolean> | null {
  return agyHeadless() ? null : openAgyForQuota(true);
}

/** Whether the menu's Refresh is offered: quotas from agy's status line, refreshed in the background. */
export function agyQuotaRefreshable(s: Settings = State.settings): boolean {
  return !agyHeadless() && s.agyPlanRelayInstalled && s.agyQuotaBackground;
}

/** Asks Codex or agy again, as `kind`'s pill does when it shows or is clicked. */
export function refreshPlanUsage(kind: PlanKind, force = false): void {
  if (kind === "codex") refreshCodexPlanUsage(force);
  else if (kind === "antigravity") refreshAntigravityPlanUsage(force);
}

/** The Antigravity card's words while its quotas come from agy's status line. */
export const AGY_QUOTA_TEXT = {
  get open() { return t("Open agy"); },
  get whenOpened() { return t("They update when you open agy in a terminal."); },
  get notYet() { return t("Open agy once to see them"); },
};

// ── Pill ──────────────────────────────────────────────────────────────────────

export interface PlanPill {
  el: HTMLElement;
  sync(): void;
}

const PLAN_KINDS = ["claude", "codex", "antigravity"] as const;
const PILL_NAME: Record<PlanKind, string> = { claude: "Claude", codex: "Codex", antigravity: "Antigravity" };

/** One pill: colour dot and label, lit while hovered or while its card is open. */
export function buildPlanPill(kind: PlanKind): PlanPill {
  const label = h("span", { class: "plan-pill-label" });
  const dotEl = h("i", { class: "plan-pill-dot" });
  const isOpen = () => State.showingPlanDetail && State.planDetail === kind;
  const el = h("button", {
    class: "plan-pill",
    title: kind === "codex" ? tl("Codex plan usage") : kind === "antigravity" ? tl("Antigravity CLI usage") : tl("Claude plan usage"),
    onclick: () => {
      const open = isOpen();
      State.planDetail = kind;
      State.showingPlanDetail = !open;
      refreshPlanUsage(kind);
      State.notify();
    },
  }, dotEl, label);
  return {
    el,
    sync() {
      const color = colorOf(kind);
      el.style.setProperty("--plan", color);
      el.classList.toggle("active", isOpen());
      dotEl.style.background = color;
      label.textContent = pillLabel(PILL_NAME[kind], usageOf(kind));
    },
  };
}

/** The pills shown now, Claude first (the new look's home lists them). */
export function visiblePlanKinds(): PlanKind[] {
  return PLAN_KINDS.filter((kind) => planPillVisible(kind));
}

/** What the new look's home writes for `kind`: its name, how much is used, the colour of that. */
export function planPillParts(kind: PlanKind): { name: string; value: string; color: string } {
  const pct = dominantPct(usageOf(kind), Date.now());
  return { name: PILL_NAME[kind], value: pct == null ? PLAN_TEXT.none : `${Math.round(pct)}%`, color: colorOf(kind) };
}

/** Opens `kind`'s card, as a click on its pill does (the island then shows the overview). */
export function openPlanCard(kind: PlanKind): void {
  State.planDetail = kind;
  State.showingPlanDetail = true;
  refreshPlanUsage(kind);
}

// ── Card ──────────────────────────────────────────────────────────────────────

/**
 * One limit, on three lines so nothing is cut: its name and how much is used,
 * a bar across the card, and when it resets, in words ("Resets in 3 h 31").
 */
function gaugeRow(label: string, w: PlanWindow | undefined, weekly: boolean, now: number, quietWhenMissing = false): HTMLElement {
  const top = h("div", { class: "plan-gauge-head" }, h("span", { class: "plan-label", text: label }));
  const block = h("div", { class: "plan-gauge" }, top);
  if (!w && quietWhenMissing) {
    // Claude Code leaves the 5-hour window out while it is far from its limit.
    top.append(h("span", { class: "plan-pct", text: PLAN_TEXT.plentyLeft }));
    block.append(
      h("span", { class: "plan-bar" }, h("i", { class: "plan-fill" })),
      h("span", { class: "plan-reset" }, svg(ICONS.clock, 10, { stroke: 2 }), h("span", { text: PLAN_TEXT.onlyNearLimit })),
    );
    return block;
  }
  if (!w || isOutdated(w, now)) {
    // None, or one that reset a while ago with nothing newer: unknown, not 0 %.
    top.append(h("span", { class: "plan-none", text: PLAN_TEXT.none }));
    return block;
  }
  const pct = effectivePct(w, now);
  const fill = h("i", { class: "plan-fill" });
  fill.style.width = `${pct}%`;
  fill.style.background = planColor(pct);
  const low = w.low && w.resetsAt > now;
  top.append(h("span", { class: "plan-pct", text: low ? PLAN_TEXT.plentyLeft : `${Math.round(pct)}%` }));
  block.append(
    h("span", { class: "plan-bar" }, fill),
    h("span", { class: "plan-reset" },
      svg(ICONS.clock, 10, { stroke: 2 }),
      h("span", { text: w.resetsAt > now ? USAGE_TEXT.resets(resetLabel(w, weekly, now)) : PLAN_TEXT.resetting })),
  );
  return block;
}

function head(color: string, title: string, subtitle: string): HTMLElement {
  return h("div", { class: "plan-head" },
    dot(color, 7),
    h("span", { class: "plan-title", text: title }),
    h("span", { class: "plan-sub", text: subtitle }),
  );
}

/** The card that stands in for the overview's left card while a pill is open. */
export class PlanCard {
  readonly el = h("div", { class: "plan-card" });
  private key = "";

  /** Re-renders when the numbers change, or every 30 s for the countdowns. */
  sync(now = Date.now()) {
    const kind = State.planDetail;
    const u = usageOf(kind);
    const key = `${language()}|${kind}|${JSON.stringify(u)}|${JSON.stringify(codexRefresh)}|${JSON.stringify(antigravityRefresh)}|${JSON.stringify(claudeRefresh)}|${claudePlanAsked()}|${State.settings.agyQuotaBackground}|${Math.floor(now / 30_000)}`;
    if (key === this.key) return;
    // The redraw every 30 s keeps the limits where they were scrolled to.
    const kept = this.el.querySelector<HTMLElement>(".plan-rows")?.scrollTop ?? 0;
    this.key = key;
    clear(this.el);
    if (kind === "codex") this.drawCodex(State.codexPlanUsage, now);
    else if (kind === "antigravity") this.drawAntigravity(State.antigravityPlanUsage, now);
    else this.drawClaude(State.planUsage, now);
    // On an island too short for them all, the limits scroll and fade at
    // their foot until scrolled to the end.
    const rows = this.el.querySelector<HTMLElement>(".plan-rows");
    if (!rows) return;
    rows.scrollTop = kept;
    const more = () => rows.classList.toggle("more", rows.scrollTop + rows.clientHeight < rows.scrollHeight - 2);
    rows.addEventListener("scroll", more);
    if (typeof ResizeObserver !== "undefined") new ResizeObserver(more).observe(rows);
  }

  private drawClaude(u: PlanUsage | null, now: number) {
    this.el.append(
      head(colorOf("claude", now), PLAN_TEXT.claudeTitle, claudeSubtitle(u, now)),
      h("div", { class: "plan-rows" },
        gaugeRow(PLAN_TEXT.fiveHours, u?.fiveHour, false, now, u?.sevenDay != null),
        gaugeRow(PLAN_TEXT.week, u?.sevenDay, true, now),
      ),
    );
    // Asked of Anthropic or of Claude Code's /usage: Refresh asks at once.
    if (claudePlanAsked()) {
      const busy = claudeRefresh.busy;
      const refresh = h("button", {
        class: busy ? "tool-action busy" : "tool-action",
        onclick: () => refreshClaudePlanOnline(true),
      },
      busy ? h("i", { class: "tool-spin" }) : svg(ICONS.arrowClockwise, 10, { stroke: 2.4 }),
      h("span", { text: busy ? tl("Refreshing…") : tl("Refresh") }));
      refresh.toggleAttribute("disabled", busy);
      const foot = h("div", { class: "plan-foot" }, refresh);
      if (!busy && claudeRefresh.error) foot.append(h("span", { class: "tool-note bad", text: claudeRefresh.error, title: claudeRefresh.error }));
      this.el.append(foot);
    }
  }

  private drawCodex(u: CodexPlanUsage | null, now: number) {
    const rows = h("div", { class: "plan-rows" });
    // Codex plans without a 5-hour window show the week alone.
    if (u?.fiveHour) rows.append(gaugeRow(PLAN_TEXT.fiveHours, u.fiveHour, false, now));
    rows.append(
      gaugeRow(PLAN_TEXT.week, u?.sevenDay, true, now),
      h("div", { class: "plan-row" },
        h("span", { class: "plan-label", text: PLAN_TEXT.resets }),
        h("span", { class: "plan-credits", text: codexResetsLabel(u) }),
      ),
    );
    // Codex can be asked again at once (codex app-server): Refresh, which turns while it does.
    const busy = codexRefresh.busy;
    const refresh = h("button", {
      class: busy ? "tool-action busy" : "tool-action",
      onclick: () => refreshCodexPlanUsage(true),
    },
    busy ? h("i", { class: "tool-spin" }) : svg(ICONS.arrowClockwise, 10, { stroke: 2.4 }),
    h("span", { text: busy ? tl("Refreshing…") : tl("Refresh") }));
    refresh.toggleAttribute("disabled", busy);
    const foot = h("div", { class: "plan-foot" }, refresh);
    if (!busy && codexRefresh.failed) foot.append(h("span", { class: "tool-note bad", text: t("Codex did not answer") }));
    this.el.append(head(colorOf("codex", now), PLAN_TEXT.codexTitle, codexSubtitle(u, now)), rows, foot);
  }

  private drawAntigravity(u: AntigravityPlanUsage | null, now: number) {
    const rows = h("div", { class: "plan-rows" });
    const buckets = u?.buckets ?? [];
    // agy has a quota per group of models ("Gemini", "Claude and GPT"): the
    // group's name goes in front when there is more than one. Every limit is
    // shown, Gemini's first, in the order agy gives them; the rows scroll
    // when the island is too short for them all.
    const groups = new Set(buckets.map((b) => b.group));
    const named = (b: (typeof buckets)[number], window: string) =>
      groups.size > 1 ? `${antigravityGroupName(b.group)} · ${window}` : window;
    const windowName = (window: string) =>
      window === "weekly" ? PLAN_TEXT.week : window === "5h" ? PLAN_TEXT.fiveHours : window;
    if (!buckets.length) rows.append(gaugeRow(PLAN_TEXT.week, undefined, true, now));
    for (const b of buckets) rows.append(gaugeRow(named(b, windowName(b.window)), b.w, b.window === "weekly", now));
    const fromStatusLine = !agyHeadless();
    const subtitle = fromStatusLine && !u ? AGY_QUOTA_TEXT.notYet : antigravitySubtitle(u, now);
    // From agy's status line, without the background opening: they come when
    // agy is opened, which Open agy does in a window of its own.
    if (fromStatusLine && !State.settings.agyQuotaBackground) {
      const open = h("button", {
        class: "tool-action",
        onclick: () => {
          void Bridge.cliSignIn("antigravity-cli").catch(() => {});
        },
      }, svg(ICONS.arrowUpRight, 10), h("span", { text: AGY_QUOTA_TEXT.open }));
      const foot = h("div", { class: "plan-foot" }, open, h("span", { class: "tool-note", text: AGY_QUOTA_TEXT.whenOpened }));
      this.el.append(head(colorOf("antigravity", now), PLAN_TEXT.antigravityTitle, subtitle), rows, foot);
      return;
    }
    // agy can be asked again at once: Refresh, which turns while it does.
    const busy = antigravityRefresh.busy;
    const refresh = h("button", {
      class: busy ? "tool-action busy" : "tool-action",
      onclick: () => refreshAntigravityPlanUsage(true),
    },
    busy ? h("i", { class: "tool-spin" }) : svg(ICONS.arrowClockwise, 10, { stroke: 2.4 }),
    h("span", { text: busy ? tl("Refreshing…") : tl("Refresh") }));
    refresh.toggleAttribute("disabled", busy);
    const foot = h("div", { class: "plan-foot" }, refresh);
    if (!busy && antigravityRefresh.failed) foot.append(h("span", { class: "tool-note bad", text: t("Antigravity CLI did not answer") }));
    this.el.append(head(colorOf("antigravity", now), PLAN_TEXT.antigravityTitle, subtitle), rows, foot);
  }
}
