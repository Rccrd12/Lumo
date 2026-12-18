// What the chat's provider has left (src/core/chat-usage.ts, and its line in
// src/views/chat.ts): Claude Code's plan from the relay, the rate limits
// Anthropic and OpenAI answer with, OpenRouter's key credits, nothing for the
// others, and nothing at all while the option is off.

import { beforeEach, test } from "node:test";
import assert from "node:assert/strict";
import { installFakeDom } from "./fakedom.mjs";
import { calls, emit, internals, sent } from "./tauri.mjs";

installFakeDom();
const { compact, dollars, usageLine } = await import("../src/core/chat-usage.ts");
const { buildPrompt } = await import("../src/views/chat.ts");
const { DEFAULT_SETTINGS, State } = await import("../src/core/state.ts");

const NOW = Date.UTC(2026, 9, 8, 12, 0, 0);
const on = (extra = {}) => ({ ...DEFAULT_SETTINGS, chatModels: {}, chatShowUsage: true, ...extra });
const plan = {
  fiveHour: { usedPct: 38, resetsAt: NOW + 80 * 60_000 },
  sevenDay: { usedPct: 20, resetsAt: NOW + 3 * 86_400_000 },
  updatedAt: NOW - 30_000,
};

// ── The line ──────────────────────────────────────────────────────────────────

test("the option is off by default, and off shows nothing for any provider", () => {
  assert.equal(DEFAULT_SETTINGS.chatShowUsage, false);
  const s = { ...DEFAULT_SETTINGS, planRelayInstalled: true };
  for (const chatProvider of ["claude-code", "anthropic", "openai", "openrouter"]) {
    const seen = { provider: chatProvider, tokens: { remaining: 1, limit: 2 }, credits: { used: 1 }, at: NOW };
    assert.equal(usageLine({ ...s, chatProvider }, plan, seen, NOW), null, chatProvider);
  }
});

test("Claude Code: what is left of the plan, with the resets, in the plan's colours", () => {
  const line = usageLine(on({ chatProvider: "claude-code", planRelayInstalled: true }), plan, undefined, NOW);
  assert.ok(line.text.startsWith("5 hours: 62% left (in 1 h 20) · Week: 80% left ("), line.text);
  assert.equal(line.color, "#22C55E");
  assert.equal(line.setup, undefined);
  assert.equal(line.title, "Claude plan · just now");
  // Over the orange line: the dot says so. A window past its reset is full again.
  const busy = { ...plan, fiveHour: { usedPct: 92, resetsAt: NOW + 60_000 }, sevenDay: { usedPct: 50, resetsAt: NOW - 1 } };
  const l2 = usageLine(on({ chatProvider: "claude-code", planRelayInstalled: true }), busy, undefined, NOW);
  assert.match(l2.text, /^5 hours: 8% left \(in 1 min\) · Week: 100% left \(Resetting…\)$/);
  assert.equal(l2.color, "#F4505E");
});

test("Claude Code: a 5-hour window reported without a figure reads as plenty left", () => {
  const low = { ...plan, fiveHour: { usedPct: 0, resetsAt: NOW + 80 * 60_000, low: true } };
  const line = usageLine(on({ chatProvider: "claude-code", planRelayInstalled: true }), low, undefined, NOW);
  assert.ok(line.text.startsWith("5 hours: plenty left (in 1 h 20) · Week: 80% left ("), line.text);
});

test("Antigravity CLI: what is left of each of agy's quotas, Gemini first", async () => {
  const { parseAntigravityPlan } = await import("../src/core/plan.ts");
  const agy = parseAntigravityPlan({ groups: [
    { name: "Gemini Models", buckets: [{ id: "gemini-weekly", window: "weekly", remainingFraction: 0.19, resetsAt: NOW / 1000 + 3 * 86_400 }] },
    { name: "Claude and GPT models", buckets: [{ id: "3p-weekly", window: "weekly", remainingFraction: 1, resetsAt: NOW / 1000 + 3 * 86_400 }] },
  ] }, NOW - 30_000);
  const line = usageLine(on({ chatProvider: "antigravity-cli" }), plan, undefined, NOW, agy);
  assert.ok(line.text.startsWith("Gemini · Week: 19% left ("), line.text);
  assert.ok(line.text.includes(" · Claude and GPT · Week: 100% left ("), line.text);
  assert.deepEqual(line.rows.map((r) => [r.label, r.value]), [["Gemini · Week", "81% used"], ["Claude and GPT · Week", "0% used"]]);
  assert.equal(line.pct, 81);
  assert.equal(line.color, "#F59E0B");
  assert.equal(line.title, "Antigravity CLI · just now");
  // Before agy has answered: it says it is asking. Off: nothing.
  const asking = usageLine(on({ chatProvider: "antigravity-cli" }), plan, undefined, NOW, null);
  assert.equal(asking.text, "Asking Antigravity CLI…");
  assert.equal(asking.rows.length, 0);
  assert.equal(usageLine({ ...DEFAULT_SETTINGS, chatProvider: "antigravity-cli" }, plan, undefined, NOW, agy), null);
});

test("Claude Code without the relay points to Settings rather than showing numbers", () => {
  const line = usageLine(on({ chatProvider: "claude-code", planRelayInstalled: false }), plan, undefined, NOW);
  assert.equal(line.text, "Plan usage: install the relay in Settings → Agents → Claude Code");
  assert.equal(line.setup, true);
  assert.equal(line.color, null);
  // Relay in, no numbers yet: it says it is waiting.
  const waiting = usageLine(on({ chatProvider: "claude-code", planRelayInstalled: true }), null, undefined, NOW);
  assert.equal(waiting.text, "Plan usage: not reported yet");
  assert.match(waiting.title, /terminal sessions/, "says where the numbers come from");
});

test("Anthropic and OpenAI: the rate limits of the last answer", () => {
  const seen = {
    provider: "anthropic",
    tokens: { remaining: 27_500, limit: 30_000, resetsAt: NOW + 20_000 },
    requests: { remaining: 49, limit: 50, resetsAt: NOW + 1_000 },
    at: NOW - 5_000,
  };
  const line = usageLine(on(), seen, seen, NOW);
  assert.equal(line.text, "Tokens left: 27.5K / 30K · Requests left: 49 / 50");
  assert.equal(line.color, "#22C55E");
  assert.match(line.title, /^Tokens left: 27\.5K \/ 30K — Resets at .+\nRequests left: 49 \/ 50 — Resets at .+\njust now$/);
  const low = { provider: "openai", tokens: { remaining: 1_000, limit: 10_000 }, at: NOW };
  const l2 = usageLine(on({ chatProvider: "openai" }), null, low, NOW);
  assert.equal(l2.text, "Tokens left: 1K / 10K");
  assert.equal(l2.color, "#F4505E");
  const noLimit = { provider: "openai", requests: { remaining: 12 }, at: NOW };
  const l3 = usageLine(on({ chatProvider: "openai" }), null, noLimit, NOW);
  assert.equal(l3.text, "Requests left: 12");
  assert.equal(l3.color, null);
  // Nothing back yet, or numbers that belong to another provider: no line.
  assert.equal(usageLine(on(), null, undefined, NOW), null);
  assert.equal(usageLine(on({ chatProvider: "openai" }), null, seen, NOW), null);
});

test("OpenRouter: the key's credits, or what was spent when the key has no cap", () => {
  const s = on({ chatProvider: "openrouter" });
  const capped = { provider: "openrouter", credits: { remaining: 8.5, limit: 10, used: 1.5 }, at: NOW };
  assert.equal(usageLine(s, null, capped, NOW).text, "Credits left: $8.50 / $10.00");
  assert.equal(usageLine(s, null, capped, NOW).color, "#22C55E");
  const open = { provider: "openrouter", credits: { remaining: null, limit: null, used: 4.2 }, at: NOW };
  assert.equal(usageLine(s, null, open, NOW).text, "Credits used: $4.20");
  assert.equal(usageLine(s, null, { provider: "openrouter", at: NOW }, NOW), null);
});

test("Google, the model servers and the custom one show nothing", () => {
  for (const chatProvider of ["google", "ollama", "lmstudio", "custom"]) {
    const seen = { provider: chatProvider, tokens: { remaining: 5, limit: 10 }, at: NOW };
    assert.equal(usageLine(on({ chatProvider }), plan, seen, NOW), null, chatProvider);
  }
});

test("an API provider: how full the chat's context is, alone or next to its limits", () => {
  const ctx = (provider, used, total, chat = "c1") => ({ provider, context: { chat, used, total }, at: NOW });
  // Google says only its tokens: the line is the context, and its menu a local model's.
  const google = usageLine(on({ chatProvider: "google" }), null, ctx("google", 262_144, 1_048_576), NOW, null, "c1", ctx("google", 262_144, 1_048_576));
  assert.equal(google.text, "Context: 262.1K of 1M");
  assert.equal(google.pct, 25);
  assert.equal(google.context, true);
  // Another chat's context is not this one's.
  assert.equal(usageLine(on({ chatProvider: "google" }), null, undefined, NOW, null, "c2", ctx("google", 10, 100)), null);
  // Anthropic: its rate limits and the context; the ring shows the fuller.
  const both = { ...ctx("anthropic", 900_000, 1_000_000), tokens: { remaining: 27_500, limit: 30_000 } };
  const line = usageLine(on(), null, both, NOW, null, "c1", both);
  assert.equal(line.text, "Context: 900K of 1M · Tokens left: 27.5K / 30K");
  assert.equal(line.pct, 90);
  assert.equal(line.rows.length, 1, "the context has its own bar above the limits");
  assert.ok(!line.context);
});

test("numbers read short in the interface language", () => {
  assert.equal(compact(27_500), "27.5K");
  assert.equal(compact(2_000_000), "2M");
  assert.equal(compact(49), "49");
  assert.equal(dollars(8.5), "$8.50");
});

// ── In the chat view ──────────────────────────────────────────────────────────

let answers;
const plainInvoke = internals.invoke;
internals.invoke = async (cmd, args) => {
  const result = await plainInvoke(cmd, args);
  if (cmd in answers) return typeof answers[cmd] === "function" ? answers[cmd](args) : answers[cmd];
  return result;
};
const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

let view;
let settingsOpened;
beforeEach(() => {
  calls.length = 0;
  answers = {};
  settingsOpened = 0;
  State.settings = { ...DEFAULT_SETTINGS, chatModels: {} };
  State.chatHistory = [];
  State.stateOverride = null;
  State.planUsage = null;
  State.view = "prompt";
  State.mode = "expanded";
  State.paused = false;
  view = buildPrompt(() => {}, () => settingsOpened++);
  view.sync();
});

const line = () => view.el.querySelector(".chat-usage");

test("off: the line is not there, whatever comes back", () => {
  assert.equal(line().style.display, "none");
  emit("chat-usage", { provider: "anthropic", tokens: { remaining: 10, limit: 20 } });
  view.sync();
  assert.equal(line().style.display, "none");
  assert.deepEqual(sent("chat_usage"), [], "nothing is asked");
});

test("on: Anthropic's numbers show next to the model button once an answer brings them", () => {
  State.settings = { ...State.settings, chatShowUsage: true };
  view.sync();
  assert.equal(line().style.display, "none", "nothing known yet");
  emit("chat-usage", { provider: "anthropic", tokens: { remaining: 27_500, limit: 30_000 } });
  view.sync();
  assert.equal(line().style.display, "");
  assert.equal(line().getAttribute("aria-label"), "Tokens left: 27.5K / 30K");
  // Another provider's numbers are not shown for this one.
  State.settings = { ...State.settings, chatProvider: "google" };
  view.sync();
  assert.equal(line().style.display, "none");
  assert.deepEqual(sent("chat_usage"), [], "Anthropic and OpenAI need no call");
});

test("Claude Code without the relay: the hint opens Settings", () => {
  State.settings = { ...State.settings, chatShowUsage: true, chatProvider: "claude-code" };
  view.sync();
  assert.match(line().getAttribute("aria-label"), /install the relay/);
  line().fire("click");
  assert.equal(settingsOpened, 1);
  State.settings = { ...State.settings, planRelayInstalled: true };
  // The view reads the clock: figures of now, not of NOW's October.
  const at = Date.now() - NOW;
  State.planUsage = { fiveHour: { ...plan.fiveHour, resetsAt: plan.fiveHour.resetsAt + at }, sevenDay: { ...plan.sevenDay, resetsAt: plan.sevenDay.resetsAt + at }, updatedAt: plan.updatedAt + at };
  view.sync();
  assert.match(line().getAttribute("aria-label"), /^5 hours: \d+% left/);
  line().fire("click");
  assert.equal(settingsOpened, 1, "numbers are not a link");
});

test("OpenRouter is asked when the chat opens on it and after an answer, not on every sync", async () => {
  answers.chat_usage = { provider: "openrouter", credits: { remaining: 8.5, limit: 10, used: 1.5 } };
  State.settings = { ...State.settings, chatProvider: "openrouter" };
  view.sync();
  assert.deepEqual(sent("chat_usage"), [], "the option is off");
  State.settings = { ...State.settings, chatShowUsage: true };
  view.sync();
  await flush();
  view.sync();
  assert.equal(sent("chat_usage").length, 1);
  assert.equal(line().getAttribute("aria-label"), "Credits left: $8.50 / $10.00");
  view.sync();
  view.sync();
  assert.equal(sent("chat_usage").length, 1, "once per opening");
  // Closed and opened again within a minute: the numbers are still fresh.
  State.mode = "hidden";
  view.sync();
  State.mode = "expanded";
  view.sync();
  await flush();
  assert.equal(sent("chat_usage").length, 1);
  // Away to another view (the chat does not sync there) and back after a minute: asked again.
  State.view = "overview";
  State.notify();
  State.view = "prompt";
  const realNow = Date.now;
  Date.now = () => realNow() + 61_000;
  try {
    view.sync();
  } finally {
    Date.now = realNow;
  }
  await flush();
  assert.equal(sent("chat_usage").length, 2);
  // An answer asks again.
  answers.chat_send = { text: "Hi" };
  const input = view.el.querySelector(".chat-input");
  input.value = "hello";
  view.el.querySelector(".send-btn").fire("click");
  await flush();
  await flush();
  assert.equal(sent("chat_usage").length, 3);
});

test("the ring fills with the most used limit, and its menu shows each one", () => {
  State.settings = { ...State.settings, chatShowUsage: true, chatProvider: "claude-code", planRelayInstalled: true };
  // 80 % of the 5 hours, 20 % of the week: the ring shows the 5 hours.
  State.planUsage = { ...plan, fiveHour: { usedPct: 80, resetsAt: Date.now() + 80 * 60_000 }, sevenDay: { usedPct: 20, resetsAt: Date.now() + 86_400_000 } };
  view.sync();
  const arc = view.el.querySelector(".usage-ring-arc");
  const len = 2 * Math.PI * 5.25;
  assert.ok(Math.abs(Number(arc.getAttribute("stroke-dashoffset")) - len * 0.2) < 0.01);
  assert.equal(arc.style.stroke, "#F59E0B");
  line().fire("click");
  assert.ok(view.el.querySelector(".chat-body").classList.contains("metering"));
  const rows = view.el.find(".usage-limit").map((r) => r.textContent);
  assert.equal(rows.length, 2);
  assert.match(rows[0], /^5 hours80% used · Resets in 1 h (19|20)$/);
  assert.match(rows[1], /^Week20% used · Resets /);
  // And the other way round: the week shows when it is the more used.
  State.planUsage = { ...plan, fiveHour: { usedPct: 10, resetsAt: Date.now() + 80 * 60_000 }, sevenDay: { usedPct: 95, resetsAt: Date.now() + 86_400_000 } };
  view.sync();
  assert.ok(Math.abs(Number(arc.getAttribute("stroke-dashoffset")) - len * 0.05) < 0.01);
  assert.equal(arc.style.stroke, "#F4505E");
  line().fire("click");
  assert.ok(!view.el.querySelector(".chat-body").classList.contains("metering"));
});

test("the week alone: the 5 hours read as plenty left, since Claude Code reports them only near the limit", () => {
  const weekOnly = { sevenDay: { usedPct: 75, resetsAt: NOW + 86_400_000 }, updatedAt: NOW };
  const line = usageLine(on({ chatProvider: "claude-code", planRelayInstalled: true }), weekOnly, undefined, NOW);
  assert.equal(line.rows.length, 2);
  assert.equal(line.rows[0].label, "5 hours");
  assert.equal(line.rows[0].value, "plenty left");
  assert.match(line.rows[0].reset, /near the limit/);
  assert.equal(line.pct, 75, "the ring shows the week");
});

test("a local model's ring is how much of its context the chat on screen fills", () => {
  const s = on({ chatProvider: "lmstudio" });
  const seen = { provider: "lmstudio", context: { chat: "c1", used: 16384, total: 65536 }, at: NOW };
  const line = usageLine(s, null, seen, NOW, null, "c1");
  assert.equal(line.pct, 25);
  assert.equal(line.title, "Context");
  assert.match(line.text, /^Context: 16.*K of 65.*K$/);
  assert.equal(line.rows[0].value, "25% used");
  assert.equal(usageLine(s, null, seen, NOW, null, "c2"), null, "another chat's");
  assert.equal(usageLine(on({ chatProvider: "ollama" }), null, seen, NOW, null, "c1"), null, "another server's");
  const unknown = usageLine(s, null, { ...seen, context: { chat: "c1", used: 900, total: 0 } }, NOW, null, "c1");
  assert.equal(unknown.pct, null);
  assert.equal(unknown.text, "Context: 900 tokens");
  assert.equal(usageLine({ ...s, chatShowUsage: false }, null, seen, NOW, null, "c1"), null);
  // Just after a compaction: an estimate until the next answer says.
  const estimate = usageLine(s, null, { ...seen, context: { chat: "c1", used: 4500, total: 65536, estimate: true } }, NOW, null, "c1");
  assert.match(estimate.text, /^Context: about 4.*K of 65.*K$/);
});

test("a local model's ring live: how much of the message is read, nothing while the answer comes or once its count came", () => {
  const s = on({ chatProvider: "mantissa" });
  const at = (context) => usageLine(s, null, { provider: "mantissa", context: { chat: "c1", total: 32768, ...context }, at: NOW }, NOW, null, "c1");
  // Llama.cpp and Mantissa, reading the message: how much of it.
  const reading = at({ used: 14600, live: true, reading: [9400, 18200] });
  assert.match(reading.text, /^Context: 14.*K of 32.*K$/);
  assert.equal(reading.live, "Reading your message: 9.4K of 18.2K tokens");
  // A short read, as after each step of tools: no line flashing under the bar.
  assert.equal(at({ used: 14600, live: true, reading: [600, 1200] }).live, undefined);
  // Then as it writes: the bar rises, no line under it; about, from a server that said nothing while it read.
  assert.equal(at({ used: 24700, live: true }).live, undefined);
  const guessed = at({ used: 24500, live: true, estimate: true });
  assert.match(guessed.text, /^Context: about 24.*K of 32.*K$/);
  assert.equal(guessed.live, undefined);
  // The answer's own count: nothing live.
  assert.equal(at({ used: 26600 }).live, undefined);
  // A server that doesn't say its context: no line either.
  assert.equal(at({ used: 900, total: 0, live: true }).live, undefined);
});

test("a local model's ring live: its tooltip says what it counts until the answer's own count comes", () => {
  State.settings = { ...State.settings, chatShowUsage: true, chatProvider: "mantissa", mantissaUrl: "http://127.0.0.1:18000" };
  view.sync();
  emit("chat-usage", { provider: "mantissa", context: { chat: State.chatId, used: 14_600, total: 32_768, live: true, reading: [9_400, 18_200] } });
  view.sync();
  assert.equal(line().style.display, "");
  assert.equal(line().title, "Context: 14.6K of 32.8K\nReading your message: 9.4K of 18.2K tokens");
  emit("chat-usage", { provider: "mantissa", context: { chat: State.chatId, used: 26_600, total: 32_768 } });
  view.sync();
  assert.equal(line().title, "Context: 26.6K of 32.8K", "the answer's own count: nothing live");
});
