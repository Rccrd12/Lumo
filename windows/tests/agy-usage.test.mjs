// Antigravity CLI's usage while Lumo talks to it over ACP (src/core/chat-usage.ts
// agyContextLine): agy's quotas are its /usage, which only runs headless, so
// the ring is how full the chat is and its pill stays out of the header,
// unless Lumo's relay is agy's status line, which brings the quotas when agy
// is opened in a terminal (core/plan.ts antigravityPlanOfStatusLine).

import { test } from "node:test";
import assert from "node:assert/strict";
import { installFakeDom } from "./fakedom.mjs";

installFakeDom();
const { agyContextLine } = await import("../src/core/chat-usage.ts");
const { DEFAULT_SETTINGS } = await import("../src/core/state.ts");
const { setAgyHeadless } = await import("../src/core/terms.ts");

const on = (extra = {}) => ({ ...DEFAULT_SETTINGS, chatModels: {}, chatShowUsage: true, chatProvider: "antigravity-cli", ...extra });
const seen = (chat, used, total = 0) => ({ provider: "antigravity-cli", context: { chat, used, total }, at: 0 });

test("Antigravity CLI over ACP: the ring is the chat's context, about, never Asking Antigravity CLI…", () => {
  const line = agyContextLine(on(), seen("c1", 250_000), "c1", 1_000_000);
  assert.equal(line.pct, 25);
  assert.equal(line.rows.length, 0);
  assert.equal(line.contextBar, true);
  assert.ok(!line.text.includes("Asking"), line.text);
  // Before agy answered in this chat, another chat's, or the option off: no ring.
  assert.equal(agyContextLine(on(), undefined, "c1", 1_000_000), null);
  assert.equal(agyContextLine(on(), seen("c2", 10), "c1", 1_000_000), null);
  // A chat that moved to agy from a local model: that model's count and window aren't agy's.
  assert.equal(agyContextLine(on(), { ...seen("c1", 49_400, 262_100), provider: "mantissa" }, "c1", 1_000_000), null);
  assert.equal(agyContextLine({ ...DEFAULT_SETTINGS, chatProvider: "antigravity-cli" }, seen("c1", 10), "c1", 1_000_000), null);
  // A model whose window the island doesn't know: none, unless agy said it.
  assert.equal(agyContextLine(on(), seen("c1", 10), "c1", null), null);
  assert.equal(agyContextLine(on(), seen("c1", 50, 100), "c1", null).pct, 50);
});

test("Antigravity CLI's pill is in the header only while Lumo may ask agy headless, or with the relay as agy's status line", async () => {
  const { antigravityPillVisible } = await import("../src/views/usage.ts");
  const { State } = await import("../src/core/state.ts");
  State.settings = { ...State.settings, showAntigravityPlanInNotch: true, hiddenPlanPills: [] };
  setAgyHeadless(false);
  assert.equal(antigravityPillVisible(), false);
  State.settings = { ...State.settings, agyPlanRelayInstalled: true };
  assert.equal(antigravityPillVisible(), true);
  State.settings = { ...State.settings, agyPlanRelayInstalled: false };
});

// As agy 1.5.20 hands it to its status line (only the quota reaches the app).
const QUOTA = {
  "3p-5h": { remaining_fraction: 1, reset_time: "1970-01-01T00:00:00Z", reset_in_seconds: 0 },
  "3p-weekly": { remaining_fraction: 1, reset_time: "1970-01-01T00:00:00Z", reset_in_seconds: 0 },
  "gemini-5h": { remaining_fraction: 0.9934037, reset_time: "2026-11-29T23:40:49Z", reset_in_seconds: 6098 },
  "gemini-weekly": { remaining_fraction: 0.99675965, reset_time: "2026-12-03T20:30:31Z", reset_in_seconds: 340280 },
};
const NOW = Date.parse("2026-11-29T22:00:00Z");

test("agy's status line quotas: Gemini's 5 hours and week, never-used buckets left out", async () => {
  const { antigravityPlanOfStatusLine } = await import("../src/core/plan.ts");
  const u = antigravityPlanOfStatusLine(QUOTA, NOW);
  assert.equal(u.updatedAt, NOW);
  assert.deepEqual(u.buckets.map((b) => [b.group, b.window]), [["Gemini Models", "5h"], ["Gemini Models", "weekly"]]);
  assert.ok(Math.abs(u.buckets[0].w.usedPct - 0.66) < 0.01, String(u.buckets[0].w.usedPct));
  assert.equal(u.buckets[1].w.resetsAt, Date.parse("2026-12-03T20:30:31Z"));
  assert.ok(u.fiveHour && u.sevenDay);
  // Claude and GPT once used: their own group, after Gemini's.
  const used = antigravityPlanOfStatusLine({ ...QUOTA, "3p-weekly": { remaining_fraction: 0.4, reset_time: "2026-12-04T00:00:00Z" } }, NOW);
  assert.deepEqual(used.buckets.map((b) => b.group), ["Gemini Models", "Gemini Models", "Claude and GPT models"]);
  assert.equal(Math.round(used.buckets[2].w.usedPct), 60);
  // Exhausted (agy may leave the fraction out): all used. Turned off: left out.
  const out = antigravityPlanOfStatusLine({ "gemini-5h": { reset_time: "2026-11-29T23:40:49Z" }, "gemini-weekly": { remaining_fraction: 1, reset_time: "2026-12-03T20:30:31Z", disabled: true } }, NOW);
  assert.equal(out.buckets.length, 1);
  assert.equal(out.buckets[0].w.usedPct, 100);
  // Nothing usable: null.
  assert.equal(antigravityPlanOfStatusLine({ "3p-5h": QUOTA["3p-5h"] }, NOW), null);
  assert.equal(antigravityPlanOfStatusLine(null, NOW), null);
  assert.equal(antigravityPlanOfStatusLine("x", NOW), null);
});

test("The agy chat's usage menu: the context, then the quotas agy's status line last brought", async () => {
  const { antigravityPlanOfStatusLine } = await import("../src/core/plan.ts");
  const plan = antigravityPlanOfStatusLine(QUOTA, NOW - 12 * 60_000);
  const line = agyContextLine(on(), seen("c1", 250_000), "c1", 1_000_000, plan, NOW);
  // The ring stays the chat's context.
  assert.equal(line.pct, 25);
  assert.equal(line.contextBar, true);
  assert.equal(line.rows.length, 2);
  assert.match(line.title, /^Antigravity CLI · 12 min ago$/);
  assert.ok(line.note.includes("terminal"), line.note);
  // Refreshed in the background: no note asking to open agy.
  assert.equal(agyContextLine(on({ agyQuotaBackground: true }), seen("c1", 250_000), "c1", 1_000_000, plan, NOW).note, undefined);
  // Without quotas, as before.
  assert.equal(agyContextLine(on(), seen("c1", 250_000), "c1", 1_000_000, null, NOW).rows.length, 0);
});

test("A new agy chat, before agy has answered in it: the ring is the quotas, so Refresh is there too", async () => {
  const { antigravityPlanOfStatusLine } = await import("../src/core/plan.ts");
  const plan = antigravityPlanOfStatusLine(QUOTA, NOW - 12 * 60_000);
  const line = agyContextLine(on({ agyQuotaBackground: true }), undefined, "c1", 1_000_000, plan, NOW);
  assert.equal(line.rows.length, 2);
  assert.ok(!line.contextBar);
  assert.equal(line.note, undefined);
  assert.ok(line.pct != null && line.pct < 5, String(line.pct));
  // Another chat's context, or no window known: the quotas still.
  assert.equal(agyContextLine(on(), seen("c2", 10), "c1", 1_000_000, plan, NOW).rows.length, 2);
  assert.ok(agyContextLine(on(), undefined, "c1", 1_000_000, plan, NOW).note.includes("terminal"));
  // No quotas, or the option off: no ring.
  assert.equal(agyContextLine(on(), undefined, "c1", 1_000_000, null, NOW), null);
  assert.equal(agyContextLine({ ...DEFAULT_SETTINGS, chatProvider: "antigravity-cli" }, undefined, "c1", 1_000_000, plan, NOW), null);
});

test("agy's quotas from its status line are kept, and come back after a restart", async () => {
  const { keepAgyQuota, restoreAgyQuota } = await import("../src/views/usage.ts");
  const { State } = await import("../src/core/state.ts");
  const kept = new Map();
  const before = window.localStorage;
  window.localStorage = { getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => kept.set(k, String(v)) };
  setAgyHeadless(false);
  State.antigravityPlanUsage = null;
  keepAgyQuota(QUOTA);
  assert.equal(State.antigravityPlanUsage.buckets.length, 2);
  State.antigravityPlanUsage = null;
  restoreAgyQuota();
  assert.equal(State.antigravityPlanUsage?.buckets.length, 2);
  // Asked of agy headless: the status line's are not taken.
  State.antigravityPlanUsage = null;
  setAgyHeadless(true);
  keepAgyQuota(QUOTA);
  assert.equal(State.antigravityPlanUsage, null);
  setAgyHeadless(false);
  window.localStorage = before;
});

test("A hidden agy is opened once, then only after agy answered in Lumo's chat, never twice in 10 minutes", async () => {
  const { agyOpenWanted } = await import("../src/views/usage.ts");
  const MIN = 60_000;
  const u = { updatedAt: NOW - 30 * MIN, buckets: [] };
  // Nothing known yet: once.
  assert.equal(agyOpenWanted(null, 0, 0, NOW), true);
  // Known, and agy not used since: not again, however old.
  assert.equal(agyOpenWanted(u, 0, NOW - 60 * MIN, NOW), false);
  // agy answered in the chat since: again…
  assert.equal(agyOpenWanted(u, NOW - 5 * MIN, NOW - 60 * MIN, NOW), true);
  // …but not within 10 minutes of the last opening.
  assert.equal(agyOpenWanted(u, NOW - 1 * MIN, NOW - 5 * MIN, NOW), false);
});

test("The agy chat's usage menu offers Refresh only with the quotas refreshed in the background", async () => {
  const { agyQuotaRefreshable } = await import("../src/views/usage.ts");
  setAgyHeadless(false);
  assert.equal(agyQuotaRefreshable(on({ agyPlanRelayInstalled: true, agyQuotaBackground: true })), true);
  assert.equal(agyQuotaRefreshable(on({ agyPlanRelayInstalled: true, agyQuotaBackground: false })), false);
  assert.equal(agyQuotaRefreshable(on({ agyPlanRelayInstalled: false, agyQuotaBackground: true })), false);
  setAgyHeadless(true);
  assert.equal(agyQuotaRefreshable(on({ agyPlanRelayInstalled: true, agyQuotaBackground: true })), false);
  setAgyHeadless(false);
});

test("A chat that moved from Mantissa to Claude Code: Mantissa's count and window stay Mantissa's", async () => {
  const { ownContext } = await import("../src/core/chat-usage.ts");
  const mantissa = { provider: "mantissa", context: { chat: "c1", used: 49_400, total: 262_100 }, at: 0 };
  assert.equal(ownContext(mantissa, "claude-code"), undefined);
  assert.deepEqual(ownContext(mantissa, "mantissa"), mantissa.context);
  assert.equal(ownContext(undefined, "claude-code"), undefined);
});
