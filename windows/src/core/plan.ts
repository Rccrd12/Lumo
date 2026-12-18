// Plan usage gauges for Claude and Codex, with no DOM so it can be tested on
// its own. The pills and cards
// that show it are in views/usage.ts.
//
// Claude: the numbers come from Claude Code's own status line (`rate_limits` in
// what it hands its status line command), through the relay. Pro and Max only.
// Codex: the numbers come from the Codex CLI itself (`codex app-server`,
// `account/rateLimits/read`, the source of Codex's /status), asked by the app
// when the pill shows. Nothing is read from any credentials, nothing is fetched
// by Lumo itself.
// Antigravity CLI: the numbers come from agy itself (`agy -p /usage`, its own
// /usage panel printed once), asked by the app when the pill shows, the same way.

export interface PlanWindow {
  /** 0–100, clamped. */
  usedPct: number;
  /** Epoch milliseconds. */
  resetsAt: number;
  /**
   * Far from its limit, without a figure: Claude Code's chat answers give the
   * window's reset time but leave its usage out while it is low. `usedPct` is 0.
   */
  low?: boolean;
}

export interface PlanUsage {
  fiveHour?: PlanWindow;
  sevenDay?: PlanWindow;
  /** When the numbers arrived (epoch ms). */
  updatedAt: number;
}

/** The plans with a pill in the header. */
export type PlanKind = "claude" | "codex" | "antigravity";

export interface CodexPlanUsage extends PlanUsage {
  /** Free full resets available. */
  resetCredits?: number;
  /** Soonest expiry among the available ones (epoch ms). */
  resetCreditExpiresAt?: number;
  planType?: string;
}

/** One of agy's quota buckets: a group's 5-hour or weekly limit. */
export interface AntigravityBucket {
  /** The group's name, as agy gives it ("Gemini Models"). */
  group: string;
  /** agy's window: "5h", "weekly", or another it may add. */
  window: string;
  w: PlanWindow;
}

export interface AntigravityPlanUsage extends PlanUsage {
  /** Every bucket, the Gemini group first, the short windows before the week. */
  buckets: AntigravityBucket[];
}

import { dayMonth, t, weekdayShort } from "../i18n/i18n";

const DAY_MS = 86_400_000;

/** Every user-visible string of the gauges, in the current language (src/i18n). */
export const PLAN_TEXT = {
  get claudeTitle() { return t("Claude plan"); },
  get codexTitle() { return t("Codex plan"); },
  get claudePillTitle() { return t("Claude plan usage"); },
  get waiting() { return t("Waiting for a response from Claude Code"); },
  get askingCodex() { return t("Asking Codex…"); },
  get antigravityTitle() { return "Antigravity CLI"; },
  get askingAntigravity() { return t("Asking Antigravity CLI…"); },
  get justNow() { return t("just now"); },
  minAgo: (n: number) => t("{n} min ago", { n }),
  hAgo: (n: number) => t("{n} h ago", { n }),
  get fiveHours() { return t("5 hours"); },
  get plentyLeft() { return t("plenty left"); },
  get onlyNearLimit() { return t("Claude Code reports it only near the limit"); },
  get week() { return t("Week"); },
  get resets() { return t("Resets"); },
  get resetting() { return t("Resetting…"); },
  inHM: (h: number, m: number) => t("in {h} h {m}", { h, m }),
  inM: (m: number) => t("in {m} min", { m }),
  available: (n: number) => t("{n} available", { n }),
  until: (date: string) => t(" · until {date}", { date }),
  none: "—",
};

const isNum = (v: unknown): v is number => typeof v === "number" && Number.isFinite(v);
const asObj = (v: unknown): Record<string, unknown> | null =>
  v && typeof v === "object" && !Array.isArray(v) ? (v as Record<string, unknown>) : null;

// ── Claude ────────────────────────────────────────────────────────────────────

function parseClaudeWindow(raw: unknown, now: number): PlanWindow | undefined {
  const w = asObj(raw);
  const pct = w?.used_percentage;
  const epoch = w?.resets_at;
  if (w?.low === true && isNum(epoch) && epoch > 0 && epoch * 1000 <= now + 400 * DAY_MS) {
    return { usedPct: 0, resetsAt: epoch * 1000, low: true };
  }
  if (!isNum(pct) || !isNum(epoch)) return undefined;
  // Anything outside 0–200 is not a percentage; 100–200 is a plan over its limit, shown full.
  if (pct < 0 || pct > 200) return undefined;
  // resets_at is epoch seconds. A date more than 400 days away is milliseconds in disguise.
  if (epoch <= 0 || epoch * 1000 > now + 400 * DAY_MS) return undefined;
  return { usedPct: Math.min(100, pct), resetsAt: epoch * 1000 };
}

/** ClaudePlanGauge.parse: `rate_limits` of a status line call, or null when it holds neither window. */
export function parseClaudePlan(rateLimits: unknown, now = Date.now()): PlanUsage | null {
  const rl = asObj(rateLimits);
  const fiveHour = parseClaudeWindow(rl?.five_hour, now);
  const sevenDay = parseClaudeWindow(rl?.seven_day, now);
  if (!fiveHour && !sevenDay) return null;
  const usage: PlanUsage = { updatedAt: now };
  if (fiveHour) usage.fiveHour = fiveHour;
  if (sevenDay) usage.sevenDay = sevenDay;
  return usage;
}

/**
 * Claude Code's own /usage, as `claude -p /usage` prints it (claude_usage.rs),
 * in the shape of a status line's `rate_limits` (parseClaudePlan): "Current
 * session" is the 5 hours, "Current week (all models)" the week, each "17%
 * used · resets Nov 30, 12:29am (Europe/Rome)". Claude Code 2.1.351 put how
 * far the window has gone between the two ("42% used · 4h 34m of 5h · resets
 * …", "24% used · day 1 of 7 · resets …"): whatever stands between them is
 * skipped. Null when it says neither (an API key's cost, a sign-in error).
 */
export function claudeUsageOfText(text: string, now = Date.now()): Record<string, { used_percentage: number; resets_at: number }> | null {
  const out: Record<string, { used_percentage: number; resets_at: number }> = {};
  for (const raw of text.split(/\r?\n/)) {
    const [first, ...rest] = raw.trim().split(/\s*·\s*/);
    const m = /^Current (session|week \(all models\)):\s*(\d{1,3}(?:\.\d+)?)% used$/i.exec(first);
    if (!m) continue;
    const at = rest.map((part) => /^resets\s+(.+)$/i.exec(part)?.[1]).find((x) => x != null);
    const resets = at ? resetOfText(at, now) : null;
    if (resets == null) continue;
    out[/^session$/i.test(m[1]) ? "five_hour" : "seven_day"] = { used_percentage: Number(m[2]), resets_at: Math.round(resets / 1000) };
  }
  return Object.keys(out).length ? out : null;
}

const MONTHS = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];

/**
 * "Nov 30, 12:29am (Europe/Rome)", "Dec 2, 10pm", "3:59pm": the time in ms, in
 * the time zone named (the computer's when none or unknown). Without a date,
 * the next time it is that hour; with one, this year's, or next year's when it
 * has passed by more than a day. Null for anything else.
 */
export function resetOfText(text: string, now = Date.now()): number | null {
  const m = /^(?:([a-z]{3})[a-z]*\.?\s+(\d{1,2}),?\s+)?(\d{1,2})(?::(\d{2}))?\s*(am|pm)\s*(?:\(([^()]+)\))?$/i.exec(text.trim());
  if (!m) return null;
  const hour12 = Number(m[3]);
  const minute = m[4] ? Number(m[4]) : 0;
  if (hour12 < 1 || hour12 > 12 || minute > 59) return null;
  const hour = (hour12 % 12) + (m[5].toLowerCase() === "pm" ? 12 : 0);
  const zone = m[6]?.trim();
  const today = wallParts(now, zone);
  const at = (year: number, month: number, day: number) => fromWall(year, month, day, hour, minute, zone);
  if (m[1]) {
    const month = MONTHS.indexOf(m[1].toLowerCase());
    const day = Number(m[2]);
    if (month < 0 || day < 1 || day > 31) return null;
    const t = at(today.year, month, day);
    return t < now - DAY_MS ? at(today.year + 1, month, day) : t;
  }
  const t = at(today.year, today.month, today.day);
  return t < now ? t + DAY_MS : t;
}

/** The date `ms` is in `zone` (the computer's when none or unknown). */
function wallParts(ms: number, zone?: string): { year: number; month: number; day: number } {
  const parts = zoneParts(ms, zone);
  if (parts) return { year: parts.year, month: parts.month, day: parts.day };
  const d = new Date(ms);
  return { year: d.getFullYear(), month: d.getMonth(), day: d.getDate() };
}

/** A wall time in `zone` as ms (the computer's zone when none or unknown). */
function fromWall(year: number, month: number, day: number, hour: number, minute: number, zone?: string): number {
  const guess = Date.UTC(year, month, day, hour, minute);
  const p = zoneParts(guess, zone);
  if (!p) return new Date(year, month, day, hour, minute).getTime();
  // The zone's offset at that moment, then once more across a change of hour.
  let t = guess - (Date.UTC(p.year, p.month, p.day, p.hour, p.minute) - guess);
  const q = zoneParts(t, zone)!;
  t += guess - Date.UTC(q.year, q.month, q.day, q.hour, q.minute);
  return t;
}

function zoneParts(ms: number, zone?: string): { year: number; month: number; day: number; hour: number; minute: number } | null {
  if (!zone) return null;
  try {
    const f = new Intl.DateTimeFormat("en-US", { timeZone: zone, hourCycle: "h23", year: "numeric", month: "numeric", day: "numeric", hour: "numeric", minute: "numeric" });
    const get = (type: string) => Number(f.formatToParts(new Date(ms)).find((x) => x.type === type)?.value);
    const out = { year: get("year"), month: get("month") - 1, day: get("day"), hour: get("hour") % 24, minute: get("minute") };
    return Object.values(out).every(Number.isFinite) ? out : null;
  } catch {
    return null;
  }
}

// ── Codex ─────────────────────────────────────────────────────────────────────

/**
 * CodexPlanGauge.parse: the result of `account/rateLimits/read`. `primary` and
 * `secondary` are not tied to a window, so they are sorted by duration: a day or
 * less is the 5-hour window, anything else (or no duration) the week.
 */
export function parseCodexPlan(result: unknown, now = Date.now()): CodexPlanUsage | null {
  const r = asObj(result);
  const limits = asObj(r?.rateLimits);
  if (!limits) return null;
  const usage: CodexPlanUsage = { updatedAt: now };
  if (typeof limits.planType === "string" && limits.planType) usage.planType = limits.planType;
  for (const key of ["primary", "secondary"]) {
    const w = asObj(limits[key]);
    if (!w || !isNum(w.usedPercent) || !isNum(w.resetsAt)) continue;
    const window: PlanWindow = {
      usedPct: Math.min(100, Math.max(0, w.usedPercent)),
      resetsAt: w.resetsAt * 1000,
    };
    if (Number.isInteger(w.windowDurationMins) && (w.windowDurationMins as number) <= 24 * 60) {
      usage.fiveHour = window;
    } else {
      usage.sevenDay = window;
    }
  }
  const credits = asObj(r?.rateLimitResetCredits);
  if (credits) {
    if (Number.isInteger(credits.availableCount)) usage.resetCredits = credits.availableCount as number;
    const expiries = (Array.isArray(credits.credits) ? credits.credits : [])
      .map(asObj)
      .filter((c) => c?.status === "available" && isNum(c.expiresAt))
      .map((c) => (c!.expiresAt as number) * 1000);
    if (expiries.length) usage.resetCreditExpiresAt = Math.min(...expiries);
  }
  return usage.fiveHour || usage.sevenDay ? usage : null;
}

// ── Antigravity CLI ───────────────────────────────────────────────────────────

/** A weekly window by agy's name for it or its bucket's id. */
const isWeekly = (window: string, id: string): boolean => /week|7d/i.test(window || id);

/**
 * The groups antigravity_plan.rs passes on: `remainingFraction` (0–1) becomes
 * the percentage used. The pill's 5-hour and weekly figures are the most used
 * bucket of each window, whatever its group.
 */
export function parseAntigravityPlan(result: unknown, now = Date.now()): AntigravityPlanUsage | null {
  const groups = asObj(result)?.groups;
  if (!Array.isArray(groups)) return null;
  const buckets: AntigravityBucket[] = [];
  for (const g of groups.map(asObj)) {
    if (!g || !Array.isArray(g.buckets)) continue;
    const group = typeof g.name === "string" ? g.name : "";
    for (const b of g.buckets.map(asObj)) {
      if (!b || !isNum(b.remainingFraction) || !isNum(b.resetsAt) || b.resetsAt <= 0) continue;
      const window = typeof b.window === "string" ? b.window : "";
      const id = typeof b.id === "string" ? b.id : "";
      const used = Math.min(100, Math.max(0, (1 - b.remainingFraction) * 100));
      buckets.push({ group, window: isWeekly(window, id) ? "weekly" : window || "5h", w: { usedPct: used, resetsAt: b.resetsAt * 1000 } });
    }
  }
  if (!buckets.length) return null;
  const gemini = (b: AntigravityBucket) => (/gemini/i.test(b.group) ? 0 : 1);
  const weekly = (b: AntigravityBucket) => (b.window === "weekly" ? 1 : 0);
  // A stable sort: agy's own order within the same rank.
  buckets.sort((a, b) => gemini(a) - gemini(b) || weekly(a) - weekly(b));
  const usage: AntigravityPlanUsage = { updatedAt: now, buckets };
  const most = (list: AntigravityBucket[]) =>
    list.reduce<PlanWindow | undefined>((m, b) => (!m || b.w.usedPct > m.usedPct ? b.w : m), undefined);
  const fiveHour = most(buckets.filter((b) => b.window !== "weekly"));
  const sevenDay = most(buckets.filter((b) => b.window === "weekly"));
  if (fiveHour) usage.fiveHour = fiveHour;
  if (sevenDay) usage.sevenDay = sevenDay;
  return usage;
}

/**
 * The limits in the chat's answer to /usage with Antigravity CLI
 * (antigravity_cli.rs writes agy's table a row a line: "- **Gemini Models** ·
 * Weekly Limit Remaining · 96% · 2026-10-28T22:06:14Z"); null for any other text.
 */
export function antigravityUsageOfText(text: string, now = Date.now()): AntigravityPlanUsage | null {
  const lines = text.trim().split(/\r?\n/);
  const groups: { name: string; buckets: object[] }[] = [];
  for (const line of lines) {
    const m = /^- \*\*(.+?)\*\* · (.+?) · (\d{1,3})% · (\d{4}-\d\d-\d\dT[\d:.]+Z)$/.exec(line.trim());
    if (!m) return null;
    const resetsAt = Date.parse(m[4]) / 1000;
    if (!Number.isFinite(resetsAt)) return null;
    const window = /week/i.test(m[2]) ? "weekly" : /five|5\s*h/i.test(m[2]) ? "5h" : m[2];
    let group = groups.find((g) => g.name === m[1]);
    if (!group) groups.push((group = { name: m[1], buckets: [] }));
    group.buckets.push({ id: "", window, remainingFraction: Number(m[3]) / 100, resetsAt });
  }
  return groups.length ? parseAntigravityPlan({ groups }, now) : null;
}

/**
 * agy's quotas as its status line hands them over (lumo-hook --statusline
 * agy, agy_status_line.rs): `{ "gemini-5h": { remaining_fraction, reset_time },
 * "3p-weekly": … }`. "gemini-*" are the Gemini models', "3p-*" the other
 * makers' (Claude and GPT). A bucket agy turned off, or one that never reset
 * (a 1970 time: never used), is left out; an exhausted one, which agy may send
 * without its fraction, counts as all used. null when nothing is left.
 */
export function antigravityPlanOfStatusLine(quota: unknown, now = Date.now()): AntigravityPlanUsage | null {
  const q = asObj(quota);
  if (!q) return null;
  const named = new Map<string, { name: string; buckets: object[] }>();
  for (const [id, raw] of Object.entries(q)) {
    const b = asObj(raw);
    if (!b || b.disabled === true || typeof b.reset_time !== "string") continue;
    const resetsAt = Date.parse(b.reset_time) / 1000;
    if (!Number.isFinite(resetsAt) || resetsAt <= 0) continue;
    const name = /^gemini/i.test(id) ? "Gemini Models" : /^3p/i.test(id) ? "Claude and GPT models" : id.replace(/[-_](5h|weekly|daily)$/i, "");
    const window = /week/i.test(id) ? "weekly" : /5h/i.test(id) ? "5h" : id;
    let group = named.get(name);
    if (!group) named.set(name, (group = { name, buckets: [] }));
    group.buckets.push({ id, window, remainingFraction: isNum(b.remaining_fraction) ? b.remaining_fraction : 0, resetsAt });
  }
  return named.size ? parseAntigravityPlan({ groups: [...named.values()] }, now) : null;
}

/** "Gemini Models" → "Gemini", "Claude and GPT models" → "Claude and GPT". */
export const antigravityGroupName = (group: string): string => group.replace(/\s+models?$/i, "").trim() || group;

/** The Antigravity card's subtitle: "3 min ago". */
export function antigravitySubtitle(u: AntigravityPlanUsage | null, now = Date.now()): string {
  return u ? ageLabel(u.updatedAt, now) : PLAN_TEXT.askingAntigravity;
}

// ── Shared ────────────────────────────────────────────────────────────────────

/** What to show for a window: 0 once its reset time has passed. */
export const effectivePct = (w: PlanWindow, now = Date.now()): number => (w.resetsAt <= now ? 0 : w.usedPct);

/** How long after its reset a window still reads 0 % ("Resetting…") while no newer figure comes. */
export const RESET_GRACE_MS = 15 * 60_000;

/**
 * Whether a window's figure says nothing any more: it reset a while ago and
 * no newer one came (Claude Code's /usage unreadable, the plan shown nowhere
 * that asks it). It reads "—", unknown, never 0 % for hours or days.
 */
export const isOutdated = (w: PlanWindow, now = Date.now()): boolean => w.resetsAt + RESET_GRACE_MS <= now;

/** The higher of the two effective percentages; null when there are no windows or none is up to date. A low window counts as 0. */
export function dominantPct(u: PlanUsage | null | undefined, now = Date.now()): number | null {
  const pcts = [u?.fiveHour, u?.sevenDay].filter((w): w is PlanWindow => !!w && !isOutdated(w, now)).map((w) => effectivePct(w, now));
  return pcts.length ? Math.max(...pcts) : null;
}

/**
 * The window to keep when a chat answer brings `next` and `prev` was there:
 * a low window (no figure) never replaces a real figure for the same period.
 */
export function mergeWindow(next: PlanWindow | undefined, prev: PlanWindow | undefined, now = Date.now()): PlanWindow | undefined {
  if (!next) return prev?.low && prev.resetsAt <= now ? undefined : prev;
  if (next.low && prev && !prev.low && Math.abs(prev.resetsAt - next.resetsAt) < 5 * 60_000) return prev;
  return next;
}

/**
 * Green below 75 %, orange up to 90 %, red above, grey without data: orange
 * only once the margin is getting short, red when the limit is close.
 */
export function planColor(pct: number | null): string {
  if (pct == null) return "#6B7079";
  if (pct < 75) return "#22C55E";
  if (pct < 90) return "#F59E0B";
  return "#F4505E";
}

/** "Claude 73%" / "Codex 12%" on the pill; "Claude —" while there are no numbers. */
export function pillLabel(name: string, u: PlanUsage | null | undefined, now = Date.now()): string {
  const pct = dominantPct(u, now);
  return pct == null ? `${name} ${PLAN_TEXT.none}` : `${name} ${Math.round(pct)}%`;
}

/** "just now", "12 min ago", "3 h ago". */
export function ageLabel(updatedAt: number, now = Date.now()): string {
  const secs = (now - updatedAt) / 1000;
  if (secs < 60) return PLAN_TEXT.justNow;
  const mins = Math.floor(secs / 60);
  return mins < 60 ? PLAN_TEXT.minAgo(mins) : PLAN_TEXT.hAgo(Math.floor(mins / 60));
}

/** "in 1 h 20" / "in 5 min" for the 5-hour window, "Mon 9:00" for the week. */
export function resetLabel(w: PlanWindow, weekly: boolean, now = Date.now()): string {
  const secs = (w.resetsAt - now) / 1000;
  if (secs <= 0) return PLAN_TEXT.resetting;
  if (weekly) {
    const d = new Date(w.resetsAt);
    return `${weekdayShort(d.getDay())} ${d.getHours()}:${String(d.getMinutes()).padStart(2, "0")}`;
  }
  const hours = Math.floor(secs / 3600);
  const mins = Math.floor((secs % 3600) / 60);
  return hours > 0 ? PLAN_TEXT.inHM(hours, mins) : PLAN_TEXT.inM(mins);
}

/** The Claude card's subtitle. */
export function claudeSubtitle(u: PlanUsage | null, now = Date.now()): string {
  return u ? ageLabel(u.updatedAt, now) : PLAN_TEXT.waiting;
}

/** The Codex card's subtitle: "plus · 3 min ago". */
export function codexSubtitle(u: CodexPlanUsage | null, now = Date.now()): string {
  if (!u) return PLAN_TEXT.askingCodex;
  return (u.planType ? `${u.planType} · ` : "") + ageLabel(u.updatedAt, now);
}

/** "2 available · until Oct 9", or "—" when Codex said nothing about resets. */
export function codexResetsLabel(u: CodexPlanUsage | null): string {
  if (u?.resetCredits == null) return PLAN_TEXT.none;
  let text = PLAN_TEXT.available(u.resetCredits);
  if (u.resetCredits > 0 && u.resetCreditExpiresAt != null) {
    const d = new Date(u.resetCreditExpiresAt);
    text += PLAN_TEXT.until(dayMonth(d.getMonth(), d.getDate()));
  }
  return text;
}

/** The agent pill each plan belongs to (src/core/pills.ts). */
export const PLAN_AGENT: Record<"codex" | "antigravity", string> = { codex: "agent_codex", antigravity: "agent_antigravity" };

/**
 * Whether Codex's or agy's pill belongs in the header: its switch was turned
 * on, or the agent was added (its hooks are in) and the pill was not turned
 * off in Settings → Agents (Antigravity's card; Codex's under Plan usage).
 */
export function agentPlanOn(
  kind: "codex" | "antigravity",
  s: { showCodexPlanInNotch: boolean; showAntigravityPlanInNotch: boolean; hiddenPlanPills: string[] },
  hooked: boolean,
): boolean {
  if (Array.isArray(s.hiddenPlanPills) && s.hiddenPlanPills.includes(kind)) return false;
  return (kind === "codex" ? s.showCodexPlanInNotch : s.showAntigravityPlanInNotch) || hooked;
}

/** How long a Codex answer stays good before the pill asks again. */
export const CODEX_STALE_MS = 60_000;

/** True when the Codex (or Antigravity CLI) numbers are missing or older than a minute. */
export const codexIsStale = (u: PlanUsage | null, now = Date.now()): boolean =>
  !u || now - u.updatedAt >= CODEX_STALE_MS;

/** A stored Claude usage, if it still looks like one (the last numbers survive a restart). */
export function restorePlanUsage(raw: string | null): PlanUsage | null {
  if (!raw) return null;
  try {
    const v = asObj(JSON.parse(raw));
    if (!v || !isNum(v.updatedAt)) return null;
    const win = (w: unknown): PlanWindow | undefined => {
      const o = asObj(w);
      if (!o || !isNum(o.usedPct) || !isNum(o.resetsAt) || o.usedPct < 0 || o.usedPct > 100) return undefined;
      return o.low === true ? { usedPct: 0, resetsAt: o.resetsAt, low: true } : { usedPct: o.usedPct, resetsAt: o.resetsAt };
    };
    const usage: PlanUsage = { updatedAt: v.updatedAt };
    const fh = win(v.fiveHour);
    const sd = win(v.sevenDay);
    if (fh) usage.fiveHour = fh;
    if (sd) usage.sevenDay = sd;
    return fh || sd ? usage : null;
  } catch {
    return null;
  }
}
