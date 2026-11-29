// The Claude plan from Claude Code's own /usage (claude_usage.rs, core/plan.ts
// claudeUsageOfText, views/usage.ts): while Lumo may not read Claude Code's
// sign-in to ask Anthropic, the island asks `claude -p /usage`, a command of
// Claude Code's own that runs no model turn.

import { test } from "node:test";
import assert from "node:assert/strict";
import { installFakeDom } from "./fakedom.mjs";
import { internals } from "./tauri.mjs";

installFakeDom();
const { claudeUsageOfText, resetOfText } = await import("../src/core/plan.ts");
const { DEFAULT_SETTINGS, State } = await import("../src/core/state.ts");
const { setClaudeToken } = await import("../src/core/terms.ts");
const { claudePlanAsked, refreshClaudePlanOnline } = await import("../src/views/usage.ts");

// 29 Nov 2026, 21:07 in Rome (20:07 UTC).
const NOW = Date.UTC(2026, 10, 29, 20, 7);
const PANEL = `You are currently using your subscription to power your Claude Code usage

Current session: 17% used · resets Nov 30, 12:29am (Europe/Rome)
Current week (all models): 59% used · resets Dec 2, 9:59pm (Europe/Rome)
Current week (Fable): 0% used · resets Dec 2, 10pm (Europe/Rome)

What's contributing to your usage?`;

test("/usage's panel gives the 5 hours and the week, at the times it says in its time zone", () => {
  const limits = claudeUsageOfText(PANEL, NOW);
  assert.deepEqual(limits, {
    five_hour: { used_percentage: 17, resets_at: Date.UTC(2026, 10, 29, 23, 29) / 1000 },
    seven_day: { used_percentage: 59, resets_at: Date.UTC(2026, 11, 2, 20, 59) / 1000 },
  });
  // An API key's answer (the session's cost), or nothing: no plan.
  assert.equal(claudeUsageOfText("Estimated cost: $0.0000\nUsage: 0 input, 0 output", NOW), null);
  assert.equal(claudeUsageOfText("", NOW), null);
});

test("a reset time: with a date or without, by the hour alone, across the new year", () => {
  assert.equal(resetOfText("Dec 2, 10pm (Europe/Rome)", NOW), Date.UTC(2026, 11, 2, 21, 0));
  // Summer time in Rome: two hours ahead.
  assert.equal(resetOfText("Jul 1, 9am (Europe/Rome)", Date.UTC(2026, 5, 30, 12)), Date.UTC(2026, 6, 1, 7, 0));
  // Without a date: the next time it is that hour (22:00 Rome is still ahead today; 9pm has passed).
  assert.equal(resetOfText("10pm (Europe/Rome)", NOW), Date.UTC(2026, 10, 29, 21, 0));
  assert.equal(resetOfText("9pm (Europe/Rome)", NOW), Date.UTC(2026, 10, 30, 20, 0));
  // January, asked in December: next year's.
  assert.equal(resetOfText("Jan 2, 1am (UTC)", Date.UTC(2026, 11, 30)), Date.UTC(2027, 0, 2, 1, 0));
  assert.equal(resetOfText("tomorrow", NOW), null);
  assert.equal(resetOfText("13pm (UTC)", NOW), null);
});

test("while Lumo may not read Claude Code's sign-in, the island asks Claude Code's /usage", async () => {
  setClaudeToken(false);
  const asked = [];
  const plainInvoke = internals.invoke;
  internals.invoke = async (cmd, args) => {
    asked.push(cmd);
    if (cmd === "claude_usage_text") return PANEL;
    return plainInvoke(cmd, args);
  };
  try {
    State.settings = { ...DEFAULT_SETTINGS, showPlanInNotch: false, chatShowUsage: true, chatProvider: "anthropic" };
    assert.equal(claudePlanAsked(), false, "the plan shown nowhere: not asked");
    State.settings = { ...State.settings, chatProvider: "claude-code" };
    assert.equal(claudePlanAsked(), true);
    State.paused = false;
    refreshClaudePlanOnline(true);
    for (let i = 0; i < 6; i++) await new Promise((r) => setTimeout(r, 0));
    assert.ok(asked.includes("claude_usage_text"));
    assert.ok(!asked.includes("plan_usage_fetch"), "Anthropic is never asked");
    assert.equal(State.planUsage?.fiveHour?.usedPct, 17);
    assert.equal(State.planUsage?.sevenDay?.usedPct, 59);
  } finally {
    internals.invoke = plainInvoke;
  }
});
