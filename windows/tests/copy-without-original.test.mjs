// A file the AI made in a chat's folder of copies, saved as edited (a CLI's
// edit, a command): no original to show it against (workspace.rs
// `workspace_diff` → null), so no line under its card, and its card says
// only where it is.

import { test } from "node:test";
import assert from "node:assert/strict";
import { installFakeDom } from "./fakedom.mjs";
import { internals, sent } from "./tauri.mjs";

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

// ── Written over the original ─────────────────────────────────────────────────

const DIFF = {
  original: "C:\\Users\\me\\notes.txt", lines: [" one", "-two", "+TWO"], numbers: [1, 2, 2], beforeLines: 2, afterLines: 2,
  text: "one\nTWO\n", before: "one\ntwo\n", seen: "a-1",
};

test("a copy goes over the original the user was shown; one changed since is shown again first", async () => {
  const flush = () => new Promise((r) => setTimeout(r, 0));
  let now = DIFF;
  const puts = [];
  const plain = internals.invoke;
  internals.invoke = async (cmd, args) => {
    if (cmd === "workspace_diff") return now;
    if (cmd === "workspace_put_back") {
      puts.push(args.seen);
      if (args.seen !== now.seen) throw "The file changed in the meantime.";
      return null;
    }
    return plain(cmd, args);
  };
  try {
    const row = bubble({ id: 2, role: "assistant", content: "Done.", files: [{ path: `${ws}notes.txt`, kind: "edited" }] }, { chat: "c1" });
    await flush();
    const write = () => row.find(".primary")[0];
    const counts = () => row.find(".reply-copy-count").map((c) => c.textContent);
    assert.deepEqual(counts(), ["+1 −1"]);

    // The user wrote a line in their file after the differences were drawn.
    now = { ...DIFF, lines: [" one", "-two", "-three", "+TWO"], numbers: [1, 2, 3, 2], beforeLines: 3, seen: "b-1" };
    write().fire("click");
    await flush();
    await flush();
    assert.deepEqual(puts, ["a-1"]);
    assert.ok(row.find(".reply-copy-note").some((n) => n.textContent === "The file changed in the meantime."), "why nothing was written");
    assert.deepEqual(counts(), ["+1 −2"], "the differences of now, once on the card");

    write().fire("click");
    await flush();
    assert.deepEqual(puts, ["a-1", "b-1"]);
    assert.equal(row.find(".primary").length, 0, "written: nothing left to click");
  } finally {
    internals.invoke = plain;
  }
});
