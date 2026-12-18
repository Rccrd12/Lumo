// A file the AI made in a chat's folder of copies, saved as edited (a CLI's
// edit, a command): no original to show it against (workspace.rs
// `workspace_diff` → null), so no line under its card, and its card says
// only where it is.

import { test } from "node:test";
import assert from "node:assert/strict";
import { installFakeDom } from "./fakedom.mjs";
import { sent } from "./tauri.mjs";

installFakeDom();

const { bubble } = await import("../src/views/chat-messages.ts");
const { setLanguage } = await import("../src/i18n/i18n.ts");

const ws = "C:\\Users\\me\\AppData\\Local\\com.rccrd12.lumo\\workspaces\\c1\\game\\src\\";

test("a file the AI made in the copies has no original line under its card", async () => {
  setLanguage("en");
  const files = ["map.js", "weapons.js"].map((n) => ({ path: ws + n, kind: "edited" }));
  const row = bubble({ id: 1, role: "assistant", content: "Done.", files }, { chat: "c1" });
  await new Promise((r) => setTimeout(r, 0));
  assert.equal(sent("workspace_diff").length, 2, "Rust is asked about each");
  assert.equal(row.querySelector(".reply-copy-note"), null);
  assert.equal(row.querySelector(".reply-copy-detail"), null);
  assert.deepEqual(row.find(".attach-path").map((p) => p.textContent), ["In Lumo's copies", "In Lumo's copies"]);
});
