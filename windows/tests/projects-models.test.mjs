// The models in a project's menu (src/views/projects.ts): a key added while
// Lumo runs brings its provider's models the next time the menu opens.

import { test } from "node:test";
import assert from "node:assert/strict";
import { installFakeDom } from "./fakedom.mjs";
import { internals, sent } from "./tauri.mjs";

installFakeDom();
const { DEFAULT_SETTINGS, State } = await import("../src/core/state.ts");
const { buildModelMenu } = await import("../src/views/projects.ts");

test("a provider without its key yet lists its models once it has it", async () => {
  State.settings = { ...DEFAULT_SETTINGS };
  let key = false;
  const plain = internals.invoke;
  internals.invoke = async (cmd, args) => {
    const result = await plain(cmd, args);
    if (cmd === "secret_present") return key;
    if (cmd === "chat_models") return args.provider === "openai" ? [{ id: "gpt-5", label: "GPT-5" }] : [];
    return result;
  };
  const asked = () => sent("chat_models").filter((a) => a.provider === "openai").length;
  const open = async () => {
    buildModelMenu({ role: "coordinator", get: () => ({ provider: "openai", model: "", effort: "" }), set: () => {}, placed: () => {}, open: () => true });
    for (let i = 0; i < 6; i++) await new Promise((r) => setTimeout(r, 0));
  };
  try {
    await open();
    assert.equal(asked(), 0, "nothing is asked of a provider with no key");
    key = true;
    await open();
    assert.equal(asked(), 1);
    await open();
    assert.equal(asked(), 1, "its list is kept for the next menus");
  } finally {
    internals.invoke = plain;
  }
});
