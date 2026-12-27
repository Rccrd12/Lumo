// A photo waiting in the attachments is said to Mantissa, which reads it while
// its question is typed (src/core/photos-ahead.ts, photos_ahead.rs): once each
// time what waits changes, taken back with its ×, and left to its question when
// it goes. No other provider is told of anything.

import { beforeEach, test } from "node:test";
import assert from "node:assert/strict";
import { installFakeDom } from "./fakedom.mjs";
import { calls, internals, sent } from "./tauri.mjs";

const mem = new Map();
globalThis.localStorage = {
  getItem: (k) => (mem.has(k) ? mem.get(k) : null),
  setItem: (k, v) => mem.set(k, String(v)),
  removeItem: (k) => mem.delete(k),
};

installFakeDom();
const { buildPrompt } = await import("../src/views/chat.ts");
const { DEFAULT_SETTINGS, State } = await import("../src/core/state.ts");
const { picturesFor, picturesWaiting } = await import("../src/core/photos-ahead.ts");

const PHOTO = { name: "cat.JPG", path: "C:\\Lumo\\inbox\\cat.JPG" };
const PLAN = { name: "plan.png", path: "C:\\Lumo\\inbox\\plan.png" };
const PDF = { name: "lease.pdf", path: "C:\\Lumo\\inbox\\lease.pdf" };
const SHOT = { display: 0, name: "s.png", path: "C:\\Lumo\\inbox\\screenshot-1.png", width: 10, height: 10, preview: "data:image/png;base64,iVBORw0KGgo=" };
const inChat = (path) => path.replace("inbox", "chats\\one");

let answers;
const plainInvoke = internals.invoke;
internals.invoke = async (cmd, args) => {
  const result = await plainInvoke(cmd, args);
  if (cmd in answers) return typeof answers[cmd] === "function" ? answers[cmd](args) : answers[cmd];
  return result;
};
const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

let view;
let n = 0;
beforeEach(() => {
  mem.clear();
  picturesWaiting([]);
  answers = {
    chat_send: { text: "a cat", turns: 2 },
    chat_files_adopt: ({ items }) => items.map((i) => inChat(i.path)),
    chat_files_present: (args) => args.paths.map(() => true),
  };
  State.settings = { ...DEFAULT_SETTINGS, chatProvider: "mantissa", mantissaUrl: "http://127.0.0.1:18000", chatModels: { mantissa: "qwen4-35b-a3b" } };
  State.chatId = `photo-${++n}`;
  State.chatHistory = [];
  State.stateOverride = null;
  State.view = "prompt";
  State.droppedFile = null;
  State.moreFiles = [];
  State.promptContext = null;
  State.chatSession = null;
  State.chatSlot = "chat";
  view = buildPrompt(() => {});
  view.sync();
  calls.length = 0;
});

const said = () => sent("mantissa_pictures");
const removeRow = (name) => view.el.find(".files-list")[0].find(".attach-row").find((r) => r.find(".attach-name")[0].textContent === name)
  .find(".attach-remove")[0].fire("click");

test("only the pictures a chat sends as they are, and only for Mantissa", () => {
  const bmp = { path: "C:\\a.bmp" };
  assert.deepEqual(picturesFor("mantissa", [PHOTO, PDF, bmp], [SHOT]), [PHOTO.path, SHOT.path]);
  assert.deepEqual(picturesFor("ollama", [PHOTO], [SHOT]), []);
});

test("said when a picture joins the attachments, once, and again when one is taken out", () => {
  State.droppedFile = { ...PHOTO };
  State.moreFiles = [{ ...PDF }, { ...PLAN }];
  view.sync();
  view.sync();
  assert.deepEqual(said(), [{ paths: [PHOTO.path, PLAN.path], sent: false }]);
  State.incomingShare = { kind: "screen", shots: [SHOT] };
  view.sync();
  assert.deepEqual(said().at(-1), { paths: [PHOTO.path, PLAN.path, SHOT.path], sent: false });

  removeRow("cat.JPG");
  view.sync();
  removeRow("plan.png");
  view.sync();
  assert.deepEqual(said().at(-1), { paths: [SHOT.path], sent: false });
  assert.equal(said().length, 4);
});

test("a question takes its photo along: its reading goes on, though its file moves", async () => {
  State.droppedFile = { ...PHOTO };
  view.sync();
  view.el.querySelector(".chat-input").value = "what is it?";
  view.el.querySelector(".send-btn").fire("click");
  for (let i = 0; i < 6; i++) {
    await flush();
    view.sync();
  }
  assert.equal(sent("chat_send")[0].context.path, inChat(PHOTO.path));
  assert.deepEqual(said(), [{ paths: [PHOTO.path], sent: false }, { paths: [], sent: true }], "never taken back");
  const names = calls.map(([name]) => name);
  assert.ok(names.lastIndexOf("mantissa_pictures") < names.indexOf("chat_files_adopt"), "before its file moves");
});

test("another provider is told nothing, and picking one takes back what waited", () => {
  State.settings = { ...State.settings, chatProvider: "claude-code" };
  State.droppedFile = { ...PHOTO };
  view.sync();
  assert.deepEqual(said(), []);
  State.settings = { ...State.settings, chatProvider: "mantissa" };
  view.sync();
  State.settings = { ...State.settings, chatProvider: "claude-code" };
  view.sync();
  assert.deepEqual(said(), [{ paths: [PHOTO.path], sent: false }, { paths: [], sent: false }]);
});
