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
// The chat view and the devices both hear an answer's pieces, and what it does.
const both = { "chat-delta": [], "chat-activity": [] };
internals.invoke = async (cmd, args) => {
  if (cmd === "plugin:event|listen" && both[args.event]) {
    const heard = both[args.event];
    heard.push(args.handler);
    return plainInvoke(cmd, { ...args, handler: (e) => heard.forEach((fn) => fn(e)) });
  }
  const result = await plainInvoke(cmd, args);
  if (cmd in answers) return typeof answers[cmd] === "function" ? answers[cmd](args) : answers[cmd];
  return result;
};

const { buildPrompt } = await import("../src/views/chat.ts");
const { DEFAULT_SETTINGS, State } = await import("../src/core/state.ts");
const { chatPermissionsOf, loadChats, saveChat, setCompact } = await import("../src/core/chats.ts");
const { alreadyIn, joinChat } = await import("../src/core/chat-merge.ts");
const { afterStep, madeId, stepOf } = await import("../src/core/remote.ts");
const { planKey } = await import("../src/core/agent-plan.ts");
const { pickedAnswers, registerRemote, remoteRequest } = await import("../src/island/remote.ts");
const { forgetProjects } = await import("../src/island/remote-projects.ts");

/** The AI at work on the PC's screen (`computer-state`). */
const computer = { engaged: true, paused: false, stopped: false, agent: "Claude", color: "#d97757", steps: [], since: 0 };

let answered = 0;
const view = buildPrompt(() => {});
registerRemote({ answered: () => answered++ });
const flush = () => new Promise((resolve) => setImmediate(resolve));

/** An answer that ended is written down, and what waited for it goes. */
const rest = () => new Promise((resolve) => setTimeout(resolve, 60));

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
  State.computer = null;
  State.plans = [];
  State.sessionDiffs.clear();
  forgetProjects();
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

test("an email is shown whole, and goes with a tap on Send as it is", async () => {
  State.pendingApproval = request({
    tool: "Email", command: "", sessionAllow: true,
    email: { from: "me@b.c", to: ["a@b.c"], cc: ["d@b.c"], subject: "Hi", body: "Every\n\nword", attachments: [{ name: "a.pdf", size: 2048, path: "C:\\private\\a.pdf" }] },
  });
  const { value } = await ask("snapshot");
  const [shown] = value.home.requests;
  assert.deepEqual(shown.email, { from: "me@b.c", to: ["a@b.c"], cc: ["d@b.c"], subject: "Hi", body: "Every\n\nword", files: [{ name: "a.pdf", size: "2.0 KB" }] });
  assert.deepEqual([shown.allow, shown.always, shown.onlyHere], [true, "", false]);
  assert.ok((await ask("decide", { request: "r1", decision: "always" })).error);
  assert.equal(sent("approval_decision").length, 0);
  assert.equal((await ask("decide", { request: "r1", decision: "allow" })).error, null);
  assert.deepEqual(sent("approval_decision").map((d) => [d.requestId, d.decision]), [["r1", "allow"]]);
});

test("a click on the screen is answered on the PC, unless Settings lets the devices", async () => {
  State.pendingApproval = request({ tool: "mcp__lumo__left_click", command: "click" });
  assert.equal((await ask("decide", { request: "r1", decision: "allow" })).error, "Answer this one on the PC.");
  assert.equal(sent("approval_decision").length, 0);
  State.settings.remoteComputer = true;
  assert.equal((await ask("decide", { request: "r1", decision: "allow" })).error, null);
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

test("the pieces of an answer go out as they come, even when the browser holds the page's timers", async () => {
  answers.chat_send = () => new Promise(() => {});
  const { chat } = (await ask("send", { text: "How much electricity?" })).value;
  await flush();
  watch(chat);
  await ask("snapshot", { chat });
  calls.length = 0;
  // The island hidden, or the PC locked: a timer goes off late, if ever.
  let now = performance.now() + 1000;
  mock.method(performance, "now", () => now);
  mock.method(globalThis, "setTimeout", () => 1);
  try {
    let text = "";
    for (const word of "So far €636 over five bills , the highest in July".split(" ")) {
      text += `${word} `;
      now += 66;
      emit("chat-delta", { chat, text });
    }
    const pieces = [...told("chat"), ...told("live")];
    assert.ok(pieces.length >= 5, `${pieces.length} pieces`);
    assert.ok(told("live").map((s) => s.add).join("").length > text.length / 2);
  } finally {
    mock.restoreAll();
  }
});

test("what an answer is doing shows again after its text, even when the page got the chat whole in between", async () => {
  answers.chat_send = () => new Promise(() => {});
  const { chat } = (await ask("send", { text: "Why is it slow to start?" })).value;
  await flush();
  watch(chat);
  // The page, as src/remote/link.ts keeps it.
  let page;
  const open = async () => {
    calls.length = 0;
    page = (await ask("snapshot", { chat })).value.chat.live;
    calls.length = 0;
  };
  const hears = async () => {
    await new Promise((resolve) => setTimeout(resolve, 150));
    for (const { name, value } of sent("remote_publish")) {
      if (name === "chat") page = value.live;
      else if (name === "live") page = afterStep(page, value);
    }
    calls.length = 0;
  };
  const command = { chat, activity: { kind: "command", detail: "" } };
  const step = "Running a command";
  await open();
  emit("chat-activity", command);
  await hears();
  assert.equal(page.label, step);

  // Another app and back while it writes: the page opens again with no words, then the same command runs.
  emit("chat-delta", { chat, text: "I read the logs." });
  await open();
  assert.equal(page.label, "");
  emit("chat-activity", command);
  await hears();
  assert.deepEqual(page, { text: "I read the logs.", label: step, stopping: false });

  // The same when its plan changes with its text, which sends the chat whole.
  emit("chat-delta", { chat, text: "I read the logs. The memory is a lead." });
  State.plans = [{ key: planKey("chat", chat), pillId: "chat", agent: "Claude Code", color: "#fff", project: "Chat", steps: [{ text: "Read the logs", status: "done" }, { text: "Read the code", status: "active" }], createdAt: 1, updatedAt: 1 }];
  State.notify();
  await hears();
  assert.equal(page.label, "");
  emit("chat-activity", command);
  await hears();
  assert.equal(page.label, step);

  // And the words go when it writes again.
  emit("chat-delta", { chat, text: "I read the logs. The memory is a lead. Done." });
  await hears();
  assert.equal(page.label, "");
});

test("what is written while an answer asked from a device goes on is read at its next step", async () => {
  let finish;
  answers.chat_send = () => new Promise((resolve) => (finish = resolve));
  const { chat } = (await ask("send", { text: "Fill in the sheet" })).value;
  await flush();
  await ask("send", { chat, text: "Add the average too" });
  await ask("send", { chat, text: "And save it" });
  const waiting = async () => (await ask("snapshot", { chat })).value.chat.queued;
  assert.deepEqual(await waiting(), [{ text: "Add the average too", next: true }, { text: "And save it", next: true }]);
  const [first, second] = sent("chat_queue_add");
  assert.deepEqual([first.chatId, first.text, second.text], [chat, "Add the average too", "And save it"]);

  // The answer read the first one.
  emit("chat-mid-turn", { chat, items: [{ id: first.id, text: first.text }] });
  assert.deepEqual(await waiting(), [{ text: "And save it", next: true }]);
  const { turns } = (await ask("snapshot", { chat })).value.chat;
  assert.ok(turns.some((x) => x.role === "user" && x.text === "Add the average too"));

  // It ended without reading the other, which is asked now, once.
  finish({ text: "Done." });
  await rest();
  assert.deepEqual(sent("chat_queue_take").map((q) => q.id), [second.id]);
  assert.deepEqual(sent("chat_send").map((q) => q.query), ["Fill in the sheet", "And save it"]);
  finish({ text: "Saved." });
  await rest();
});

test("a message from a device waits for the end of an answer that may do more than the devices may", async () => {
  let finish;
  answers.chat_send = () => new Promise((resolve) => (finish = resolve));
  // Asked on the PC, it may use the computer.
  const field = view.el.querySelector(".chat-input");
  field.value = "Fill in the sheet";
  field.fire("keydown", { key: "Enter" });
  await flush();
  const chat = State.chatId;
  assert.equal(sent("chat_send").length, 1);
  await ask("send", { chat, text: "Open the browser too" });
  assert.equal(sent("chat_queue_add").length, 0);
  assert.deepEqual((await ask("snapshot", { chat })).value.chat.queued, [{ text: "Open the browser too" }]);
  finish({ text: "Done." });
  await rest();
  assert.equal(sent("chat_send").at(-1).query, "Open the browser too");
  finish({ text: "Opened." });
  await rest();
});

test("the work on the PC's screen shows on the device that asked for it, and Stop lets go of the mouse", async () => {
  let finish;
  answers.chat_send = () => new Promise((resolve) => (finish = resolve));
  State.settings.remoteComputer = true;
  const { chat } = (await ask("send", { text: "Fill in the sheet" })).value;
  await flush();
  const seen = async () => (await ask("snapshot", { chat })).value.chat.computer;
  assert.equal(await seen(), undefined);
  const steps = [{ text: "Open the sheet", status: "done" }, { text: "Write the amounts", status: "active" }];
  // The one that carries out the plan has a chat of its own, which nobody sees.
  State.computer = { ...computer, chat: `${chat}#carries-out`, steps, explanation: "One row a bill." };
  assert.deepEqual(await seen(), { agent: "Claude", color: "#d97757", paused: false, steps, says: "One row a bill." });
  // Paused from the device, it isn't the PC's pause: the screen stays on there. Then with Esc at the PC.
  const now = State.computer;
  // With the mouse picked in the wardrobe.
  State.settings.computerCursor = "lucciola";
  assert.equal((await seen()).cursor, "lucciola");
  delete State.settings.computerCursor;
  State.computer = { ...now, paused: true, afar: true };
  assert.deepEqual([(await seen()).paused, (await seen()).held], [false, true]);
  State.computer = { ...now, paused: true };
  assert.deepEqual([(await seen()).paused, (await seen()).held], [true, undefined]);
  State.computer = now;
  State.settings.remoteComputer = false;
  assert.equal(await seen(), undefined);
  State.settings.remoteComputer = true;
  State.computer = { ...computer, chat: "another" };
  assert.equal(await seen(), undefined);
  State.computer = { ...computer, chat };

  await ask("stop", { chat });
  assert.equal(sent("computer_stop").length, 1);
  assert.equal(sent("chat_stop").length, 1);
  finish({ text: "", stopped: true });
  await rest();
});

test("a device's files go with its message, and what waits in the PC's field stays there", async () => {
  answers.chat_files_adopt = ({ items }) => items.map((x) => x.path.replace("inbox", `inbox\\chats\\${x.chat}`));
  answers.chat_send = async () => ({ text: "A cat." });
  State.droppedFile = { name: "mine.pdf", path: "C:\\inbox\\mine.pdf" };
  const photo = (await ask("file", { name: "cat.jpg", path: "C:\\inbox\\cat.jpg" })).value;
  const notes = (await ask("file", { name: "notes.txt", path: "C:\\inbox\\notes.txt" })).value;
  // The device never hears where they are.
  assert.deepEqual(Object.keys(photo), ["file", "name"]);
  assert.ok(!photo.file.includes("inbox"));

  const { value, error } = await ask("send", { text: "", files: [photo.file, notes.file] });
  assert.equal(error, null);
  for (let i = 0; i < 10; i++) await flush();
  const [went] = sent("chat_send");
  const at = (name) => `C:\\inbox\\chats\\${value.chat}\\${name}`;
  assert.deepEqual([went.query, went.context, went.screen.files], ["", { kind: "file", name: "cat.jpg", path: at("cat.jpg") }, [{ name: "notes.txt", path: at("notes.txt") }]]);
  assert.deepEqual([State.droppedFile.name, State.droppedFile.sent], ["mine.pdf", undefined]);
  State.droppedFile = null;

  const { chat } = (await ask("snapshot", { chat: value.chat })).value;
  assert.deepEqual(chat.turns[0].files, [{ name: "cat.jpg" }, { name: "notes.txt" }]);
  // Each goes once.
  assert.equal((await ask("send", { text: "Again", files: [photo.file] })).error, "The PC no longer has this file. Attach it again.");
});

test("a file taken off the message leaves the PC, and a made-up name brings nothing", async () => {
  const { file } = (await ask("file", { name: "cat.jpg", path: "C:\\inbox\\cat.jpg" })).value;
  assert.ok((await ask("send", { text: "Hi", files: ["C:\\Users\\me\\secret.txt"] })).error);
  await ask("discard", { file });
  await ask("discard", { file: "C:\\inbox\\other.jpg" });
  assert.deepEqual(sent("inbox_release").map((r) => r.paths), [["C:\\inbox\\cat.jpg"]]);
  assert.ok((await ask("send", { text: "Hi", files: [file] })).error);
  assert.equal(sent("chat_send").length, 0);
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

test("a chat's effort is picked on a device, and said beside its model", async () => {
  answers.chat_send = async () => ({ text: "Hello." });
  const { value } = await ask("send", { text: "Hi", provider: "claude-code", model: "claude-opus-5-6", effort: "max" });
  const model = async () => (await ask("snapshot", { chat: value.chat })).value.chat.model;
  assert.deepEqual([(await model()).name, (await model()).effort, (await model()).effortName], ["Opus 5.6", "max", "Max"]);
  await ask("model", { chat: value.chat, provider: "claude-code", model: "claude-opus-5-6", effort: "low" });
  assert.equal((await model()).effortName, "Low");
  // Its own, and nothing made up.
  await ask("model", { chat: value.chat, provider: "claude-code", model: "claude-opus-5-6", effort: "" });
  assert.deepEqual([(await model()).effort, (await model()).effortName], ["", undefined]);
  await ask("model", { chat: value.chat, provider: "claude-code", model: "claude-opus-5-6", effort: "--danger" });
  assert.equal((await model()).effort, "");
});

test("what a chat may do without asking is picked on a device, and it is the shield of that chat alone", async () => {
  answers.chat_send = async () => ({ text: "Hello." });
  const { chat } = (await ask("send", { text: "Hi" })).value;
  const shown = async () => (await ask("snapshot", { chat })).value;
  assert.equal((await shown()).chat.permissions.chatPermissionMode, "default");
  assert.deepEqual((await ask("mode", { chat, mode: "auto" })).value, { chat });
  assert.equal((await shown()).chat.permissions.chatPermissionMode, "auto");
  assert.deepEqual([(await shown()).home.permissions.chatPermissionMode, State.settings.chatPermissionMode], ["default", "default"]);
  assert.deepEqual(sent("chat_permissions").at(-1), { chatId: chat, permissionMode: "auto", permissionModeAgy: "" });
  await ask("send", { chat, text: "Again" });
  assert.equal(sent("chat_send").at(-1).permissionMode, "auto");
  // Only what the PC offers for who answers it, and only in a chat that is there.
  assert.ok((await ask("mode", { chat, mode: "off" })).error, "a CLI has no such mode");
  assert.ok((await ask("mode", { chat, mode: "bypassPermissions" })).error);
  assert.equal((await ask("mode", { chat: "nope", mode: "plan" })).error, "This chat is no longer there.");
  assert.equal((await shown()).chat.permissions.chatPermissionMode, "auto");
});

test("why a phone's keyboard didn't come goes in the log, on one line and in plain letters", async () => {
  await ask("keys", { text: "never: 0 down textarea,\n1 cursor \u202e" });
  assert.deepEqual(sent("log_line").at(-1), { message: "keyboard late on another device, never: 0 down textarea,1 cursor " });
});

test("a new chat goes from its first message by the permissions picked before it", async () => {
  answers.chat_send = async () => ({ text: "Hello." });
  const { chat } = (await ask("mode", { chat: "", provider: "claude-code", mode: "auto" })).value;
  assert.equal((await ask("mode", { chat, provider: "claude-code", mode: "plan" })).value.chat, chat);
  assert.equal((await ask("send", { text: "Hi", as: chat, mode: "plan" })).value.chat, chat);
  assert.equal(sent("chat_send").at(-1).permissionMode, "plan");
  // Its name is good once: another new chat is another.
  const other = (await ask("send", { text: "Hi", as: chat, mode: "plan" })).value.chat;
  assert.notEqual(other, chat);
  // Lumo opened again meanwhile: asking for more stays, asking less doesn't come from the message alone.
  assert.equal(chatPermissionsOf(other).chatPermissionMode, "plan");
  const third = (await ask("send", { text: "Hi", as: "made-up", mode: "auto" })).value.chat;
  assert.equal(chatPermissionsOf(third).chatPermissionMode, "default");
});

test("each provider's models come with the efforts they take", async () => {
  const listed = async (provider) => (await ask("models", { provider })).value.models;
  answers.chat_models = [{ id: "claude-opus-5-6", label: "Opus 5.6" }];
  assert.deepEqual((await listed("claude-code"))[0].levels.map((l) => l.name), ["Auto", "Low", "Medium", "High", "Extra high", "Max"]);

  // An API's model has its name and its efforts in the list alone; a request lost on the way is made once more.
  let tries = 0;
  answers.chat_models = () => {
    if (!tries++) throw new Error("error sending request");
    return [{ id: "claude-opus-5-6", label: "Claude Opus 5.6", reasoning: ["low", "high"] }, { id: "old", label: "Old" }];
  };
  const [opus, old] = await listed("anthropic");
  assert.deepEqual([opus.name, opus.levels.map((l) => l.id), old.levels], ["Claude Opus 5.6", ["", "low", "high"], undefined]);

  // Antigravity CLI: a model for each effort, on one row, and its Orchestrators on one.
  answers.chat_models = ["gemini-4-argon-low", "gemini-4-argon-high", "gemini-4-hydrogen"].map((id) => ({ id, label: id }));
  assert.deepEqual((await listed("antigravity-cli")).map((m) => [m.name, m.levels?.map((l) => l.model)]), [["Gemini 4 Argon", ["gemini-4-argon-low", "gemini-4-argon-high"]], ["Gemini 4 Hydrogen", undefined]]);

  // A local server says them model by model.
  answers.chat_models = [{ id: "qwen4", label: "Qwen4" }];
  answers.local_caps = { vision: null, tools: null, reasoning: ["off", "on"], maxContext: 0, loadedContext: 0 };
  assert.equal((await listed("mantissa"))[0].levels, undefined);
  assert.deepEqual((await ask("models", { provider: "mantissa", model: "qwen4" })).value.levels.map((l) => l.id), ["", "off", "on"]);
});

test("a chat is renamed and deleted from a device as from Past chats", async () => {
  answers.chat_send = async () => ({ text: "Hello." });
  const { value: first } = await ask("send", { text: "One" });
  const { value: second } = await ask("send", { text: "Two" });
  for (let i = 0; i < 10; i++) await flush();
  assert.equal((await ask("rename", { chat: first.chat, title: "  Bills \n 2026 " })).error, null);
  assert.deepEqual([loadChats().find((c) => c.id === first.chat).title, loadChats().find((c) => c.id === first.chat).named], ["Bills 2026", "user"]);
  assert.equal((await ask("rename", { chat: first.chat, title: "\n" })).error, "Write a name first.");
  // The devices see the new name at once, and it stays with the next answer.
  const seen = async () => { const { home, chat } = (await ask("snapshot", { chat: first.chat })).value; return [home.chats.find((c) => c.id === first.chat).title, chat.title]; };
  assert.deepEqual(await seen(), ["Bills 2026", "Bills 2026"]);
  await ask("send", { chat: first.chat, text: "Three" });
  assert.deepEqual(await seen(), ["Bills 2026", "Bills 2026"]);
  for (let i = 0; i < 10; i++) await flush();
  assert.deepEqual(await seen(), ["Bills 2026", "Bills 2026"]);

  assert.equal((await ask("delete", { chat: first.chat })).error, null);
  assert.deepEqual(loadChats().map((c) => c.id), [second.chat]);
  assert.deepEqual([sent("chat_close").some((c) => c.chatId === first.chat), (await ask("snapshot", { chat: first.chat })).value.chat], [true, null]);
  for (const what of ["rename", "delete"]) {
    assert.equal((await ask(what, { chat: first.chat, title: "Back" })).error, "This chat is no longer there.");
    assert.ok((await ask(what, { chat: "forge-1", title: "Tool" })).error);
  }
});

test("the chat on the PC's screen, deleted from a device, gives way to a new one", async () => {
  State.chatHistory = [{ role: "user", content: "Hi" }, { role: "assistant", content: "Hello." }];
  view.sync();
  const was = State.chatId;
  assert.equal((await ask("delete", { chat: was })).error, null);
  assert.notEqual(State.chatId, was);
  assert.deepEqual([State.chatHistory, loadChats()], [[], []]);
});

// ── Its files, its plan, and asking again ─────────────────────────────────────

/** A chat put in Past chats as it is. */
const keep = (id, turns) => {
  saveChat({ id, title: "Bills", updatedAt: 5, turns, provider: "claude-code", model: "" });
  State.notify();
};
const sentFile = (label, path) => ({ kind: "file", label, detail: "", title: path ?? label, key: path ?? label, ...(path ? { path } : {}) });

test("the files of an answer and of a question reach the page by a name that says nothing of where they are", async () => {
  answers.chat_file_sizes = ({ paths }) => paths.map((p) => (p.endsWith("gone.txt") ? null : 2048));
  keep("c1", [
    { role: "user", content: "Add these up", at: 1000, sent: [sentFile("bills.csv", "C:\\in\\bills.csv"), sentFile("old.csv")] },
    { role: "assistant", content: "Done.", at: 2000, files: [{ path: "C:\\work\\report.md", kind: "created" }, { path: "C:\\work\\gone.txt", kind: "edited" }] },
  ]);
  const { chat } = (await ask("snapshot", { chat: "c1" })).value;
  assert.deepEqual(chat.turns[1].made, [
    { id: madeId("C:\\work\\report.md"), name: "report.md", kind: "created", size: 2048 },
    { id: madeId("C:\\work\\gone.txt"), name: "gone.txt", kind: "edited", size: null },
  ]);
  assert.deepEqual(chat.turns[0].files, [{ name: "bills.csv", id: madeId("C:\\in\\bills.csv"), size: 2048 }, { name: "old.csv" }]);
  assert.deepEqual(chat.turns.map((x) => x.at), [1000, 2000]);
  assert.ok(!JSON.stringify(chat).includes("work"), "no path leaves the PC");

  // Only remote.rs hears the path, and only of a file of that chat.
  assert.deepEqual((await ask("made", { chat: "c1", file: madeId("C:\\work\\report.md") })).value, { path: "C:\\work\\report.md" });
  assert.deepEqual((await ask("made", { chat: "c1", file: madeId("C:\\in\\bills.csv") })).value, { path: "C:\\in\\bills.csv" });
  assert.equal((await ask("made", { chat: "c1", file: madeId("C:\\Windows\\win.ini") })).error, "This file is no longer on the PC.");
  assert.ok((await ask("made", { chat: "other", file: madeId("C:\\work\\report.md") })).error);
});

test("a file's name for the devices is the same however its path is written", () => {
  assert.equal(madeId("C:/Work/Report.md"), madeId("c:\\work\\report.md"));
  assert.notEqual(madeId("C:\\work\\a.md"), madeId("C:\\work\\b.md"));
  assert.match(madeId("C:\\work\\a.md"), /^[a-z0-9]+$/);
});

test("a chat shows the plan its AI follows, and not another's", async () => {
  keep("c1", [{ role: "user", content: "Add these up" }, { role: "assistant", content: "Done." }]);
  keep("c2", [{ role: "user", content: "Hi" }, { role: "assistant", content: "Hello." }]);
  const plan = (key, steps) => ({ key, pillId: "chat", agent: "Claude Code", color: "#fff", project: "Chat", steps, createdAt: 1, updatedAt: 1 });
  State.plans = [
    plan(planKey("integration_claude", "s1"), [{ text: "A terminal's", status: "active" }]),
    plan(planKey("chat", "c1"), [{ text: "Read", status: "done" }, { text: "Skip", status: "skipped" }, { text: "Add", status: "active" }]),
  ];
  assert.deepEqual((await ask("snapshot", { chat: "c1" })).value.chat.plan, [{ text: "Read", status: "done" }, { text: "Skip", status: "done" }, { text: "Add", status: "active" }]);
  assert.equal("plan" in (await ask("snapshot", { chat: "c2" })).value.chat, false);

  // A step done is told to the page that has the chat.
  watch("c1");
  await ask("snapshot", { chat: "c1" });
  await rest();
  State.plans = [plan(planKey("chat", "c1"), [{ text: "Read", status: "done" }, { text: "Add", status: "done" }])];
  State.notify();
  await new Promise((resolve) => setTimeout(resolve, 150));
  assert.deepEqual(told("chat").at(-1).plan.map((x) => x.status), ["done", "done"]);
});

test("a question is asked again as it was or in new words, and what followed it goes", async () => {
  answers.chat_send = { text: "Now with the fees." };
  keep("c1", [
    { role: "user", content: "How much?" }, { role: "assistant", content: "€636." },
    { role: "user", content: "And the fees?" }, { role: "assistant", content: "€40." },
  ]);
  const { chat } = (await ask("snapshot", { chat: "c1" })).value;
  assert.deepEqual(chat.turns.map((x) => x.id), ["0", undefined, "2", "2"]);

  // The chat is no longer as the page shows it: nothing goes.
  assert.equal((await ask("again", { chat: "c1", turn: "2", was: "Something else", text: "x" })).error, "This chat went on meanwhile. Look at it again.");
  assert.ok((await ask("again", { chat: "c1", turn: "9", was: "How much?" })).error);
  assert.ok((await ask("again", { chat: "c1", turn: "0", was: "How much?", text: "  " })).error);
  assert.equal(sent("chat_send").length, 0);

  assert.equal((await ask("again", { chat: "c1", turn: "2", was: "And the fees?" })).error, null);
  await rest();
  assert.equal(sent("chat_send").at(-1).query, "And the fees?");
  assert.deepEqual(loadChats().find((c) => c.id === "c1").turns.map((x) => x.content), ["How much?", "€636.", "And the fees?", "Now with the fees."]);

  assert.equal((await ask("again", { chat: "c1", turn: "0", was: "How much?", text: "How much in 2025?" })).error, null);
  await rest();
  assert.deepEqual(loadChats().find((c) => c.id === "c1").turns.map((x) => x.content), ["How much in 2025?", "Now with the fees."]);
});

test("a search says where the words are, in the chats only", async () => {
  keep("c1", [{ role: "user", content: "How much?" }, { role: "assistant", content: "The electricity was €636." }]);
  keep("c2", [{ role: "user", content: "Hi" }, { role: "assistant", content: "Hello." }]);
  const { hits } = (await ask("search", { text: "ELECTRICITY" })).value;
  assert.deepEqual(hits.map((x) => [x.id, x.line.slice(...x.match).toLowerCase()]), [["c1", "electricity"]]);
  assert.deepEqual((await ask("search", { text: "forge" })).value.hits, []);
});

// ── The agents ────────────────────────────────────────────────────────────────

const session = (extra = {}) => ({ id: "integration_claude", name: "Claude Desktop", color: "#d97757", state: "working", steps: ["Reading the notes", "Editing"], sessionId: "s1", sessionCwd: "C:\\dev\\notes", source: "claudeCode", ...extra });

test("an agent started outside Lumo opens with what it did, and tells when it ends", async () => {
  State.tasks = [session()];
  State.sessionDiffs.set("integration_claude", [{ id: "d1", path: "C:\\dev\\notes\\a.md", added: 3, removed: 1, isNewFile: true }, { id: "d2", path: "C:\\dev\\notes\\a.md", added: 2, removed: 0 }]);
  State.notify();
  const { home, agent } = (await ask("snapshot", { chat: "agent:integration_claude" })).value;
  assert.deepEqual(home.working.map((w) => w.id), ["integration_claude"]);
  assert.equal(agent.state, "working");
  assert.deepEqual(agent.steps.map((x) => x.text), ["Reading the notes", "Editing"]);
  assert.deepEqual(agent.changes, [{ name: "a.md", added: 5, removed: 1, created: true }]);

  assert.equal(agent.before, 0);

  // Each step says when it came, and past the last twenty how many there were before.
  for (let i = 0; i < 30; i++) State.appendStep("integration_claude", `Step ${i}`);
  const long = (await ask("snapshot", { chat: "agent:integration_claude" })).value.agent;
  assert.deepEqual([long.steps.length, long.before, long.steps[0].text, long.steps[19].text], [20, 12, "Step 10", "Step 29"]);
  assert.ok(long.steps.every((x) => Math.abs(Date.now() - x.at) < 5000));

  State.tasks = [session({ state: "finished", steps: ["Reading the notes", "Editing", "The notes are in order."], finalLine: "The notes are in order." })];
  State.notify();
  await new Promise((resolve) => setTimeout(resolve, 150));
  const [{ notice }] = sent("remote_notify");
  assert.deepEqual([notice.to, notice.body, notice.awayOnly], ["#/agent/integration_claude", "The notes are in order.", true]);
  // The island lets go of it: the page still opens it.
  State.tasks = [];
  State.notify();
  const after = (await ask("snapshot", { chat: "agent:integration_claude" })).value;
  assert.deepEqual([after.home.working.length, after.home.ended.map((w) => w.id), after.agent.state, after.agent.says], [0, ["integration_claude"], "done", "The notes are in order."]);
  assert.equal((await ask("snapshot", { chat: "agent:other" })).value.agent, null);
});

// ── The projects ──────────────────────────────────────────────────────────────

const CLAUDE = { provider: "claude-code", model: "claude-opus-5-6", effort: "high" };
const member = (id, title, state, messages, extra = {}) => ({ id, chat: `orch-o1-m-${id}`, title, task: "", pick: CLAUDE, state, activity: null, plan: [], queued: 0, messages, ...extra });
const project = () => ({
  id: "o1", title: "Leases", created: 1, updated: 2, icon: "", color: "", goal: "", folder: "", resume: true, threadPick: CLAUDE, locks: [],
  plan: [{ step: "Read them", status: "completed" }, { step: "Compare them", status: "in_progress" }],
  coordinator: member("coordinator", "Coordinator", "idle", [
    { id: "m1", at: 1000, kind: "user", from: "user", text: "Compare the leases" },
    { id: "m2", at: 2000, kind: "assistant", from: "coordinator", text: "Here is the plan.", answer: { files: [{ path: "C:\\p\\plan.md", kind: "created" }] } },
    { id: "m3", at: 3000, kind: "note", from: "t1", text: "Main St", note: "started" },
    { id: "k1", at: 4000, kind: "card", from: "coordinator", text: "", card: { question: "Which one?", options: [{ label: "Main St", consequence: "Cheaper." }, { label: "Elm St", consequence: "Closer." }], recommended: 0 } },
  ]),
  threads: [member("t1", "Main St", "working", [{ id: "a1", at: 1, kind: "relay", from: "coordinator", text: "Read main-st.pdf." }])],
});

test("a project opens on the page with its chats, its plan and its question, which a tap answers", async () => {
  answers.orchestra_list = [{ id: "o1", title: "Leases", icon: "", color: "", goal: "", updated: 2, state: "waiting", working: 1, asking: "coordinator", planDone: 1, planTotal: 2, coordinator: CLAUDE, thread: CLAUDE }];
  answers.orchestra_open = project();
  answers.chat_file_sizes = ({ paths }) => paths.map(() => 100);
  const id = "orch-o1-m-coordinator";
  const { home, chat } = (await ask("snapshot", { chat: id })).value;
  assert.deepEqual(home.projects.map((p) => [p.id, p.title, p.count, p.dot]), [[id, "Leases", "1/2", "waiting"]]);
  assert.deepEqual(chat.project.members.map((m) => [m.chat, m.state]), [[id, "waiting"], ["orch-o1-m-t1", "working"]]);
  assert.deepEqual(chat.project.plan, [{ text: "Read them", status: "done" }, { text: "Compare them", status: "active" }]);
  assert.deepEqual(chat.turns.map((x) => x.role), ["user", "assistant", "note", "card"]);
  assert.equal(chat.turns[1].made[0].name, "plan.md");
  assert.equal(chat.turns[1].at, 2000);
  assert.deepEqual((await ask("made", { chat: id, file: chat.turns[1].made[0].id })).value, { path: "C:\\p\\plan.md" });

  assert.equal((await ask("choose", { chat: id, turn: "k1", choice: 1 })).error, null);
  assert.deepEqual(sent("orchestra_answer"), [{ id: "o1", member: "coordinator", message: "k1", choice: 1, fromDevice: true }]);
  assert.ok((await ask("choose", { chat: id, turn: "k1", choice: 7 })).error);
  assert.ok((await ask("choose", { chat: id, turn: "nope", choice: 0 })).error);
  // What is written there goes to that member, as asked from a device.
  assert.equal((await ask("send", { chat: "orch-o1-m-t1", text: "And the deposit?", key: "p1" })).error, null);
  assert.deepEqual(sent("orchestra_send").map((x) => [x.to, x.text, x.fromDevice]), [["t1", "And the deposit?", true]]);
  // A project is deleted only on the PC.
  assert.equal((await ask("delete", { chat: id })).error, "Answer this one on the PC.");
  assert.equal(sent("orchestra_delete").length, 0);
});

test("a project is made from a device: its name, its goal, its repositories and who works on it", async () => {
  answers.orchestra_list = [];
  answers.secret_present = true;
  answers.github_repo_names = [{ name: "ada/site", private: true, description: "The site" }, { name: "ada/notes", private: false, description: "" }];
  answers.orchestra_create = ({ project: made }) => ({ ...project(), id: "o2", title: made.title, coordinator: { ...member("coordinator", "Coordinator", "idle", []), chat: "orch-o2-m-coordinator" }, threads: [], plan: [] });
  State.settings = { ...State.settings, orchestraCoordinator: CLAUDE, orchestraThread: { ...CLAUDE, model: "claude-sonnet-5-6" } };

  const start = (await ask("project")).value;
  assert.deepEqual([start.coordinator.model, start.thread.model, start.github], ["claude-opus-5-6", "claude-sonnet-5-6", true]);
  assert.deepEqual((await ask("repos")).value, { repos: [{ name: "ada/site", private: true }, { name: "ada/notes" }] });

  assert.equal((await ask("create", { title: "  " })).error, "Write a name first.");
  assert.equal(sent("orchestra_create").length, 0);
  watch();
  // A folder is never said by a device; what isn't a repository's name goes nowhere.
  const made = await ask("create", { title: " Site ", goal: "New photos", folder: "C:\\Users", repos: ["ada/site", "../x y", 3], coordinator: null, thread: { ...CLAUDE, effort: "low" } });
  assert.deepEqual(made.value, { chat: "orch-o2-m-coordinator" });
  assert.deepEqual(sent("orchestra_create").map((x) => x.project), [
    { title: "Site", icon: "", color: "", goal: "New photos", folder: "", repos: ["ada/site"], coordinator: CLAUDE, thread: { ...CLAUDE, effort: "low" }, resume: true },
  ]);
  // The next one starts from its models, and it is in the list at once.
  assert.equal(State.settings.orchestraThread.effort, "low");
  await rest();
  assert.deepEqual(told("home").at(-1).projects.map((p) => [p.id, p.title]), [["orch-o2-m-coordinator", "Site"]]);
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

test("a chat, a project and an agent muted from a device send no notifications, and say so", async () => {
  answers.orchestra_list = [{ id: "o1", title: "Leases", icon: "", color: "", goal: "", updated: 2, state: "idle", working: 0, asking: "", planDone: 0, planTotal: 0, coordinator: CLAUDE, thread: CLAUDE }];
  answers.orchestra_open = project();
  State.chatHistory = [{ role: "user", content: "Hi" }, { role: "assistant", content: "Hello" }];
  State.tasks = [{ id: "integration_claude", name: "Claude Code", color: "#fff", state: "working", steps: [], sessionCwd: "C:\\dev" }];
  const chat = State.chatId;
  await ask("snapshot", { chat: "orch-o1-m-coordinator" });
  // One of its chats is the whole project.
  for (const of of [chat, "orch-o1-m-t1", "integration_claude"]) assert.equal((await ask("mute", { of, on: true })).error, null, of);
  assert.ok((await ask("mute", { of: "nobody", on: true })).error);
  const { home } = (await ask("snapshot", {})).value;
  assert.deepEqual(home.projects.map((p) => p.muted), [true]);

  let n = 0;
  const wants = (extra) => {
    State.pendingApproval = request({ requestId: `m${++n}`, ...extra });
    State.notify();
    return sent("remote_notify").filter((x) => x.notice.tag === `m${n}`).length;
  };
  assert.equal(wants({}), 0);
  assert.equal(wants({ fromChat: true, chat }), 0);
  assert.equal(wants({ fromChat: true, chat: "orch-o1-m-coordinator" }), 0);
  assert.equal(wants({ fromChat: true, chat: "another" }), 1);
  await ask("mute", { of: "integration_claude", on: false });
  assert.equal(wants({}), 1);
});

test("nothing leaves the island while it is off or no page is open", () => {
  State.settings.remoteOn = false;
  State.pendingApproval = request();
  State.notify();
  assert.equal(sent("remote_notify").length, 0);
  assert.equal(sent("remote_publish").length, 0);
});

test("the home of the devices has the use of the plans shown on the PC, asked again as a page opens", async () => {
  const usage = async () => (await ask("snapshot", {})).value.home.usage;
  const minute = 60_000;
  const plan = (five, week) => ({ fiveHour: { usedPct: five, resetsAt: 100 * minute + 400 }, sevenDay: { usedPct: week, resetsAt: 900 * minute - 300 }, updatedAt: 1 });
  State.planUsage = plan(41.6, 12);
  State.codexPlanUsage = plan(5, 6);
  try {
    assert.equal(await usage(), undefined, "none turned on");
    Object.assign(State.settings, { showPlanInNotch: true, planRelayInstalled: true });
    // Whole figures, and the minute of the reset: the page isn't told again of what looks the same.
    assert.deepEqual(await usage(), [{ id: "claude", name: "Claude", limits: [{ weekly: false, usedPct: 42, resetsAt: 100 * minute }, { weekly: true, usedPct: 12, resetsAt: 900 * minute }], refresh: {} }]);
    assert.equal(sent("codex_plan_usage").length, 0);

    State.settings.showCodexPlanInNotch = true;
    assert.deepEqual((await usage()).map((u) => u.id), ["claude", "codex"]);
    assert.equal(sent("codex_plan_usage").length, 0, "with no page open nothing is asked");
    watch();
    assert.equal(sent("codex_plan_usage").length, 1);
    watch("c1");
    assert.equal(sent("codex_plan_usage").length, 1, "the same page, on a chat");
  } finally {
    State.planUsage = State.codexPlanUsage = null;
  }
});

test("Refresh on a device asks every plan shown there at once, and says what brought nothing", async () => {
  const usage = async () => (await ask("snapshot", {})).value.home.usage.map(({ id, refresh }) => [id, refresh]);
  Object.assign(State.settings, { showPlanInNotch: true, planRelayInstalled: true, showCodexPlanInNotch: true });
  State.codexPlanUsage = { sevenDay: { usedPct: 6, resetsAt: Date.now() + 9_000_000 }, updatedAt: Date.now() };
  // The test before asked Codex: its answer is over.
  await new Promise((resolve) => setTimeout(resolve, 520));
  // Put away from the tray: a tap on the device is asked for all the same.
  State.paused = true;
  answers.claude_usage_text = () => Promise.reject("C:\\Users\\me\\claude.exe is gone");
  answers.codex_plan_usage = null;
  try {
    assert.equal((await ask("usage")).error, null);
    assert.equal(sent("claude_usage_text").length, 1);
    assert.equal(sent("codex_plan_usage").length, 1);
    assert.deepEqual(await usage(), [["claude", { busy: true }], ["codex", { busy: true }]]);
    // A second tap, while they are asked.
    await ask("usage");
    assert.equal(sent("codex_plan_usage").length, 1);
    await new Promise((resolve) => setTimeout(resolve, 650));
    assert.deepEqual(await usage(), [["claude", { problem: "Claude Code did not answer" }], ["codex", { problem: "Codex did not answer" }]]);
  } finally {
    State.paused = false;
    State.codexPlanUsage = null;
  }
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

// ── With the PC off ───────────────────────────────────────────────────────────

const past = (extra = {}) => ({
  id: "c1", title: "Bills", updatedAt: 100, provider: "mantissa", model: "qwen", session: null,
  turns: [{ role: "user", content: "How much?", at: 50, kept: "File: C:\\bills.csv\n\nHow much?", sent: [{ kind: "file", label: "bills.csv", detail: "CSV", title: "C:\\bills.csv", key: "C:\\bills.csv", path: "C:\\bills.csv" }] },
    { role: "assistant", content: "€636.", at: 100 }], ...extra,
});
const away = (extra = {}) => ({
  chat: "c1", as: "c9", from: { turns: 2, at: 100 }, turns: [{ role: "user", text: "And then?", at: 200 }, { role: "assistant", text: "Sixty.", at: 210 }],
  on: { provider: "anthropic", model: "claude-opus-5-6", picked: false }, device: "iPhone", ...extra,
});
const texts = (id) => loadChats().find((c) => c.id === id)?.turns.map((x) => x.content);

test("a device is told which chats to keep, then each one whole, and never where its files are", async () => {
  answers.secret_present = ({ key }) => key === "remote-anthropic-key";
  answers.remote_models = [{ id: "claude-opus-5-6", label: "Claude Opus 5.6", reasoning: ["high"] }];
  answers.chat_file_sizes = ({ paths }) => paths.map((p) => ({ "C:\\bills.csv": 20, "C:\\chart.png": 9 })[p] ?? null);
  const [asked, said] = past().turns;
  saveChat(past({ id: "k1", turns: [asked, { ...said, files: [{ path: "C:\\chart.png", kind: "created" }, { path: "C:\\gone.txt", kind: "edited" }] }] }));
  setCompact("k1", { upto: 2, summary: "Bills." });
  const { value } = await ask("keep");
  assert.deepEqual(value.chats.map((c) => c.id), ["k1"]);
  assert.deepEqual(value.providers.map((p) => [p.id, p.models.map((m) => m.id)]), [["anthropic", ["claude-opus-5-6"]]]);
  const { was } = value.chats[0];
  const whole = (await ask("keep", { chat: "k1" })).value;
  assert.deepEqual([whole.at, whole.turns.length, whole.turns[0].files, whole.compact], [100, 2, [{ name: "bills.csv", id: madeId("C:\\bills.csv"), size: 20 }], { upto: 2, summary: "Bills." }]);
  assert.deepEqual(whole.turns[1].made.map((f) => [f.name, f.size]), [["chart.png", 9], ["gone.txt", null]]);
  assert.equal(whole.turns[0].kept, "File: bills.csv\n\nHow much?");
  assert.ok(!JSON.stringify(whole).includes("C:"));
  assert.equal((await ask("made", { chat: "k1", file: madeId("C:\\bills.csv") })).value.path, "C:\\bills.csv");
  await ask("rename", { chat: "k1", title: "Light" });
  assert.notEqual((await ask("keep")).value.chats[0].was, was);
});

test("a device asks with this PC's own key only where it was picked", async () => {
  answers.secret_present = ({ key }) => key === "anthropic-api-key";
  answers.remote_models = [{ id: "claude-opus-5-6", label: "Claude Opus 5.6", reasoning: ["high"] }];
  assert.deepEqual((await ask("keep")).value.providers, []);
  State.settings.remoteAlonePcKeys = ["anthropic"];
  try {
    assert.deepEqual((await ask("keep")).value.providers.map((p) => p.id), ["anthropic"]);
  } finally {
    State.settings.remoteAlonePcKeys = [];
  }
});

test("what was said on the device goes on in its chat, once, and the chat keeps its model", async () => {
  answers.chat_files_adopt = ({ items }) => items.map((x) => x.path.replace("inbox", `inbox\\chats\\${x.chat}`));
  saveChat(past());
  const { file } = (await ask("file", { name: "cat.jpg", path: "C:\\inbox\\cat.jpg" })).value;
  const body = away();
  body.turns[0].files = [{ file, thumb: "data:image/jpeg;base64,AAAA" }];
  assert.deepEqual((await ask("merge", body)).value, { chat: "c1" });
  assert.deepEqual(texts("c1"), ["How much?", "€636.", "And then?", "Sixty."]);
  const [chat] = loadChats();
  assert.deepEqual([chat.provider, chat.updatedAt], ["mantissa", 210]);
  assert.deepEqual([chat.turns[2].kept, chat.turns[2].sent[0].thumb], ["File: C:\\inbox\\chats\\c1\\cat.jpg\n\nAnd then?", "data:image/jpeg;base64,AAAA"]);
  // Its answer got lost on the way: the same again changes nothing.
  assert.deepEqual((await ask("merge", away())).value, { chat: "c1" });
  assert.equal(texts("c1").length, 4);
});

test("the files Claude made on the device are the chat's here, and the device still hears no path", async () => {
  answers.chat_files_adopt = ({ items }) => items.map((x) => x.path.replace("inbox", `inbox\\chats\\${x.chat}`));
  answers.chat_file_sizes = ({ paths }) => paths.map(() => 7);
  saveChat(past());
  const one = (await ask("file", { name: "bills.xlsx", path: "C:\\inbox\\bills.xlsx" })).value.file;
  const two = (await ask("file", { name: "note.txt", path: "C:\\inbox\\note.txt" })).value.file;
  const body = away();
  body.turns[0].files = [{ file: two }];
  body.turns[1].made = [{ file: one, kind: "created" }];
  await ask("merge", body);
  const [chat] = loadChats();
  assert.equal(chat.turns[2].sent[0].path, "C:\\inbox\\chats\\c1\\note.txt");
  assert.deepEqual(chat.turns[3].files, [{ path: "C:\\inbox\\chats\\c1\\bills.xlsx", kind: "created" }]);
  assert.equal(chat.turns[3].kept, "Sixty.\n\nFiles made: C:\\inbox\\chats\\c1\\bills.xlsx");
  const whole = (await ask("keep", { chat: "c1" })).value;
  assert.deepEqual([whole.turns[3].made[0].name, whole.turns[3].kept], ["bills.xlsx", "Sixty.\n\nFiles made: bills.xlsx"]);
  assert.ok(!JSON.stringify(whole).includes("C:"));
});

test("a chat that went on here too becomes two, one deleted here comes back with what is new, a new one is itself", async () => {
  saveChat(past({ updatedAt: 150, turns: [...past().turns, { role: "user", content: "Here", at: 140 }, { role: "assistant", content: "Yes", at: 150 }] }));
  assert.deepEqual((await ask("merge", away())).value, { chat: "c9" });
  assert.deepEqual([texts("c1").at(-1), texts("c9")], ["Yes", ["How much?", "€636.", "And then?", "Sixty."]]);
  const { chat } = (await ask("snapshot", { chat: "c9" })).value;
  assert.deepEqual([chat.title, chat.model.provider], ["Bills · iPhone", "anthropic"]);
  await ask("merge", away({ chat: "gone", as: "c8" }));
  assert.deepEqual(texts("c8"), ["And then?", "Sixty."]);
  await ask("merge", away({ chat: "n1", as: "n2", from: null }));
  assert.deepEqual([texts("n1"), texts("n2")], [["And then?", "Sixty."], undefined]);
  // Nothing made up becomes a chat's id.
  assert.ok((await ask("merge", away({ chat: "../x", from: null }))).error);
});

test("the chat on the PC's screen shows what was said elsewhere", async () => {
  answers.chat_send = async () => ({ text: "Hello." });
  const id = (await ask("send", { text: "Hi" })).value.chat;
  for (let i = 0; i < 10; i++) await flush();
  // On the PC's screen.
  State.chatId = id;
  const saved = loadChats().find((c) => c.id === id);
  State.chatHistory = saved.turns.map((x, i) => ({ id: i + 1, role: x.role, content: x.content, turn: i }));
  await ask("merge", away({ chat: id, from: { turns: saved.turns.length, at: saved.updatedAt } }));
  assert.deepEqual(State.chatHistory.map((m) => m.content), ["Hi", "Hello.", "And then?", "Sixty."]);
  assert.equal(sent("chat_restore").at(-1).turns.length, 4);
});

test("joining: a chat being answered isn't touched, and one that is in already is found", () => {
  const x = { ...away(), turns: [{ role: "user", content: "a", at: 1 }, { role: "assistant", content: "b", at: 2 }] };
  assert.equal(joinChat([past()], x, true).chat.id, "c9");
  assert.equal(joinChat([past()], x, false).chat.id, "c1");
  assert.equal(joinChat([past()], { ...x, on: { ...x.on, picked: true } }, false).chat.provider, "anthropic");
  assert.equal(alreadyIn([past()], x), null);
  assert.equal(alreadyIn([past({ id: "c9", turns: x.turns })], x), "c9");
});
