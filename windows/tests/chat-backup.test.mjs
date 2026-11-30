// Chat backups: each chat's conversation goes to its backup as it changes
// (src/core/chat-backup.ts, chats.ts onChatsStored), a chat comes back from
// its backup (chats.ts restoreChat), and Settings → Chat lists only the
// backups with something to restore (src/settings/sections/chat.ts).

import { beforeEach, test } from "node:test";
import assert from "node:assert/strict";
import { installFakeDom } from "./fakedom.mjs";

installFakeDom();
const mem = new Map();
globalThis.localStorage = {
  getItem: (k) => (mem.has(k) ? mem.get(k) : null),
  setItem: (k, v) => mem.set(k, String(v)),
  removeItem: (k) => mem.delete(k),
};

const { backupOf, chatBackups } = await import("../src/core/chat-backup.ts");
const { cliOf, compactOf, loadChats, onChatsStored, restoreChat, saveChat, setChatCli, setCompact } = await import("../src/core/chats.ts");
const { folderOf, restorable } = await import("../src/settings/sections/chat.ts");

const chat = (id, title = id) => ({ id, title, updatedAt: 1, provider: "claude-code", session: null, turns: [{ role: "user", content: title }] });
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

beforeEach(() => mem.clear());

test("each write of the history is heard, and a chat is sent once a moment after its last change", async () => {
  const sent = [];
  const backUp = chatBackups(async (id, data) => sent.push([id, JSON.parse(data)]), 10);
  const stop = onChatsStored(backUp);
  saveChat(chat("a", "one"));
  saveChat(chat("a", "one two"));
  saveChat(chat("b"));
  await wait(40);
  assert.deepEqual(sent.map(([id, d]) => [id, d.chat.title]), [["a", "one two"], ["b", "b"]]);
  // Nothing changed: nothing sent again.
  saveChat(chat("b"));
  await wait(40);
  assert.equal(sent.length, 2);
  stop();
});

test("a send that failed goes again with the chat's next write", async () => {
  let fail = true;
  const sent = [];
  const backUp = chatBackups(async (id) => {
    if (fail) throw new Error("disk full");
    sent.push(id);
  }, 5);
  backUp([chat("a")]);
  await wait(20);
  fail = false;
  backUp([chat("a")]);
  await wait(20);
  assert.deepEqual(sent, ["a"]);
});

test("a chat comes back from its backup with its summary and CLI sessions, at the top", () => {
  saveChat(chat("gone"));
  setCompact("gone", { upto: 2, summary: "so far" });
  setChatCli("gone", "cli-state");
  const saved = backupOf(loadChats()[0]);
  mem.clear();
  saveChat(chat("other"));
  assert.equal(restoreChat(saved), true);
  assert.deepEqual(loadChats().map((c) => c.id), ["gone", "other"]);
  assert.deepEqual(compactOf("gone"), { upto: 2, summary: "so far" });
  assert.equal(cliOf("gone"), "cli-state");
  // Already there, or not a chat: nothing changes.
  assert.equal(restoreChat(saved), false);
  assert.equal(restoreChat("{\"chat\":{\"id\":1}}"), false);
  assert.equal(restoreChat("not json"), false);
  assert.equal(loadChats().length, 2);
});

test("only a backup with something to give back is listed", () => {
  const b = (over) => ({ folder: "c1", chat: "{}", savedAt: 1, files: 3, bytes: 10, missing: 0, deletedAt: null, ...over });
  const inHistory = new Set(["c1"]);
  assert.equal(restorable(b({}), inHistory), false, "its chat and every file are there");
  assert.equal(restorable(b({ missing: 2 }), inHistory), true, "its folder lost files");
  assert.equal(restorable(b({ deletedAt: 5 }), new Set()), true, "a deleted chat");
  assert.equal(restorable(b({ chat: null }), new Set()), false, "files only, all still there");
  assert.equal(folderOf("mwuxdk6g-eexiqq"), "mwuxdk6g-eexiqq");
  assert.equal(folderOf("a/b c"), "a_b_c");
});
