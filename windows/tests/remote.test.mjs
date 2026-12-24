// Lumo on the user's other devices (Settings → Other devices), the island's
// side: what their page is told, what it may ask, and what they are notified
// of, through the real bridge and the real chat view.

import { beforeEach, mock, test } from "node:test";
import assert from "node:assert/strict";
import { installFakeDom } from "./fakedom.mjs";
import { calls, emit, internals, sent } from "./tauri.mjs";

installFakeDom();
const mem = new Map();
globalThis.localStorage = {
  getItem: (k) => (mem.has(k) ? mem.get(k) : null),
  setItem: (k, v) => mem.set(k, String(v)),
  removeItem: (k) => mem.delete(k),
};
let answers = {};
const plainInvoke = internals.invoke;
// The chat view and the devices both hear an answer's pieces.
const deltas = [];
internals.invoke = async (cmd, args) => {
  if (cmd === "plugin:event|listen" && args.event === "chat-delta") {
    deltas.push(args.handler);
    return plainInvoke(cmd, { ...args, handler: (e) => deltas.forEach((fn) => fn(e)) });
  }
  const result = await plainInvoke(cmd, args);
  if (cmd in answers) return typeof answers[cmd] === "function" ? answers[cmd](args) : answers[cmd];
  return result;
};

const { buildPrompt } = await import("../src/views/chat.ts");
const { DEFAULT_SETTINGS, State } = await import("../src/core/state.ts");
const { loadChats } = await import("../src/core/chats.ts");
const { afterStep, stepOf } = await import("../src/core/remote.ts");
const { pickedAnswers, registerRemote, remoteRequest } = await import("../src/island/remote.ts");

let answered = 0;
const view = buildPrompt(() => {});
registerRemote({ answered: () => answered++ });
const flush = () => new Promise((resolve) => setImmediate(resolve));

let asks = 0;
/** What a page asks, as remote.rs passes it on: resolves with what the island replies. */
async function ask(what, body = {}) {
  const id = ++asks;
  emit("remote-ask", { id, what, body });
  for (let i = 0; i < 20; i++) {
    const reply = sent("remote_reply").find((r) => r.id === id);
    if (reply) return reply;
    await flush();
  }
  throw new Error(`no reply to ${what}`);
}
const watch = (...chats) => emit("remote-watched", { pages: chats.length || 1, chats });
const told = (name) => sent("remote_publish").filter((p) => p.name === name).map((p) => p.value);

const request = (extra = {}) => ({
  requestId: "r1", pillId: "integration_claude", tool: "Bash", command: "Bash · npm test", ...extra,
});

beforeEach(() => {
  mem.clear();
  answers = {};
  answered = 0;
  State.settings = { ...DEFAULT_SETTINGS, chatModels: {}, chatProvider: "claude-code", remoteOn: true };
  State.chatHistory = [];
  State.chatSession = null;
  State.stateOverride = null;
  State.view = "prompt";
  State.tasks = [];
  State.pendingApproval = null;
  State.approvalQueue = [];
  State.startChat();
  view.sync();
  emit("remote-watched", { pages: 0, chats: [] });
  calls.length = 0;
});

// ── An answer, a piece at a time ──────────────────────────────────────────────

const live = (text, label = "") => ({ text, label, stopping: false });

test("an answer goes to the page a piece at a time and comes out whole", () => {
  const texts = ["", "So ", "So far", "So far **€6", "So far €636 🙂", "So far €636 🙃 done", "Again"];
  let page = live("");
  for (let i = 1; i < texts.length; i++) {
    const step = JSON.parse(JSON.stringify(stepOf("c", texts[i - 1], live(texts[i], `at ${i}`))));
    page = afterStep(page, step);
    assert.deepEqual(page, live(texts[i], `at ${i}`));
  }
  assert.equal(stepOf("c", "So far", live("So far so good")).add, " so good");
  // Half an emoji is never sent alone.
  assert.equal(stepOf("c", "a🙂", live("a🙃")).at, 1);
});

test("a page that missed a piece asks for the whole again", () => {
  assert.equal(afterStep(live("So"), { chat: "c", at: 6, add: "!", label: "", stopping: false }), null);
  assert.equal(afterStep(null, { chat: "c", at: 6, add: "!", label: "", stopping: false }), null);
});

// ── Requests ──────────────────────────────────────────────────────────────────

test("a request shows the whole command, its folder and what may be answered", () => {
  State.tasks = [{ id: "integration_claude", name: "lumo", color: "#fff", steps: [], sessionCwd: "C:\\dev\\lumo" }];
  const r = remoteRequest(request({ canSession: true }));
  assert.equal(r.tool, "Bash");
  assert.equal(r.command, "npm test");
  assert.equal(r.folder, "C:\\dev\\lumo");
  assert.equal(r.title, "Can I run this?");
  assert.equal(r.allow, true);
  assert.equal(r.onlyHere, false);
});

test("an email and a click on the screen are answered on the PC", async () => {
  const email = request({ tool: "Email", command: "", email: { to: ["a@b.c"], subject: "Hi", body: "" } });
  assert.equal(remoteRequest(email).onlyHere, true);
  State.pendingApproval = email;
  const said = await ask("decide", { request: "r1", decision: "allow" });
  assert.equal(said.error, "Answer this one on the PC.");
  assert.equal(sent("approval_decision").length, 0);
});

test("a tap answers that one request, whichever comes first on the PC", async () => {
  State.pendingApproval = request();
  State.approvalQueue = [request({ requestId: "r2", command: "Bash · npm run build" })];
  assert.equal((await ask("decide", { request: "r2", decision: "allow" })).error, null);
  assert.deepEqual(sent("approval_decision").map((d) => [d.requestId ?? d.id, d.decision]), [["r2", "allow"]]);
  assert.equal(State.pendingApproval.requestId, "r1");
  assert.equal(answered, 0);

  assert.equal((await ask("decide", { request: "r1", decision: "deny" })).error, null);
  assert.equal(sent("approval_decision").length, 2);
  assert.equal(answered, 1);
});

test("a request that is gone, or a decision its card doesn't offer, does nothing", async () => {
  State.pendingApproval = request();
  assert.equal((await ask("decide", { request: "old", decision: "allow" })).error, "Already answered.");
  assert.ok((await ask("decide", { request: "r1", decision: "edits" })).error);
  assert.ok((await ask("decide", { request: "r1", decision: "answer", answers: { q: "a" } })).error);
  assert.equal(sent("approval_decision").length, 0);
});

test("a question takes only the options it has, and all its questions", () => {
  const req = {
    questions: [
      { question: "Look?", options: [{ label: "Photo" }, { label: "Grid" }] },
      { question: "Pages?", options: [{ label: "About" }, { label: "Contact" }], multiSelect: true },
    ],
  };
  const good = { "Look?": "Grid", "Pages?": ["About", "Contact"] };
  assert.deepEqual(pickedAnswers(req, good), good);
  for (const bad of [null, {}, { "Look?": "Grid" }, { ...good, "Look?": "Other" }, { ...good, "Look?": ["Grid"] }, { ...good, "Pages?": [] }, { ...good, "Pages?": ["Home"] }]) {
    assert.equal(pickedAnswers(req, bad), null, JSON.stringify(bad));
  }
});

// ── The chats ─────────────────────────────────────────────────────────────────

test("a message from a device is asked in its chat, and the page follows the answer", async () => {
  let finish;
  answers.chat_send = () => new Promise((resolve) => (finish = resolve));
  const { value, error } = await ask("send", { text: "How much electricity?", key: "k1" });
  assert.equal(error, null);
  await flush();
  assert.equal(sent("chat_send").length, 1);

  // Sent again because its first answer got lost on the way.
  assert.deepEqual((await ask("send", { text: "How much electricity?", key: "k1" })).value, value);
  await flush();
  assert.equal(sent("chat_send").length, 1);

  watch(value.chat);
  const whole = (await ask("snapshot", { chat: value.chat })).value;
  assert.equal(whole.chat.turns.at(-1).text, "How much electricity?");
  assert.notEqual(whole.chat.live, null);
  assert.equal(whole.home.chats.find((c) => c.id === value.chat).dot, "working");

  finish({ text: "€636 so far." });
  await flush();
  await flush();
  await new Promise((resolve) => setTimeout(resolve, 150));
  const last = told("chat").at(-1);
  assert.equal(last.live, null);
  assert.equal(last.turns.at(-1).text, "€636 so far.");
  // Its page was closed meanwhile or not: the devices are told once.
  assert.deepEqual(sent("remote_notify").map((n) => [n.notice.body, n.notice.hereFirst]), [["€636 so far.", false]]);
});

test("a chat that isn't there takes no message", async () => {
  assert.equal((await ask("send", { chat: "nope", text: "Hi" })).error, "This chat is no longer there.");
  assert.equal(sent("chat_send").length, 0);
});

test("a new chat starts on the model picked on the device", async () => {
  answers.chat_send = () => new Promise(() => {});
  const { value } = await ask("send", { text: "Hi", provider: "anthropic", model: "claude-opus-5-6" });
  const { chat } = (await ask("snapshot", { chat: value.chat })).value;
  assert.deepEqual([chat.model.provider, chat.model.model], ["anthropic", "claude-opus-5-6"]);
});

// ── What goes out ─────────────────────────────────────────────────────────────

test("a request is notified once, and taken back when it is answered", () => {
  State.pendingApproval = request();
  State.notify();
  State.notify();
  const notices = sent("remote_notify").map((n) => n.notice);
  assert.equal(notices.length, 1);
  assert.deepEqual([notices[0].body, notices[0].to, notices[0].waiting, notices[0].hereFirst], ["Bash · npm test", "#/request/r1", 1, true]);
  State.pendingApproval = null;
  State.notify();
  assert.deepEqual(sent("remote_settled"), [{ tag: "r1" }]);
});

test("nothing leaves the island while it is off or no page is open", () => {
  State.settings.remoteOn = false;
  State.pendingApproval = request();
  State.notify();
  assert.equal(sent("remote_notify").length, 0);
  assert.equal(sent("remote_publish").length, 0);
});

test("an open page hears of what changes, and only of that", () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    watch();
    State.notify();
    mock.timers.tick(200);
    const before = told("home").length;
    State.notify();
    mock.timers.tick(200);
    assert.equal(told("home").length, before);
    State.pendingApproval = request();
    State.notify();
    mock.timers.tick(200);
    assert.equal(told("home").length, before + 1);
    assert.equal(told("home").at(-1).requests[0].id, "r1");
  } finally {
    mock.timers.reset();
  }
});
