// Antigravity CLI's usage while Lumo talks to it over ACP (src/core/chat-usage.ts
// agyContextLine): agy's quotas are its /usage, which only runs headless, so
// the ring is how full the chat is and its pill stays out of the header.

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
  assert.equal(agyContextLine({ ...DEFAULT_SETTINGS, chatProvider: "antigravity-cli" }, seen("c1", 10), "c1", 1_000_000), null);
  // A model whose window the island doesn't know: none, unless agy said it.
  assert.equal(agyContextLine(on(), seen("c1", 10), "c1", null), null);
  assert.equal(agyContextLine(on(), seen("c1", 50, 100), "c1", null).pct, 50);
});

test("Antigravity CLI's pill is in the header only while Lumo may ask agy headless", async () => {
  const { antigravityPillVisible } = await import("../src/views/usage.ts");
  const { State } = await import("../src/core/state.ts");
  State.settings = { ...State.settings, showAntigravityPlanInNotch: true, hiddenPlanPills: [] };
  setAgyHeadless(false);
  assert.equal(antigravityPillVisible(), false);
});
