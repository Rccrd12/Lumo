// The page on another device (src/remote/): its link with the PC, the
// messages that wait for it, what it keeps, its addresses, and the QR code
// Settings shows for it.

import { after, beforeEach, mock, test } from "node:test";
import assert from "node:assert/strict";
import { installFakeDom } from "./fakedom.mjs";

installFakeDom();
const mem = new Map();
globalThis.localStorage = new Proxy({
  getItem: (k) => (mem.has(k) ? mem.get(k) : null),
  setItem: (k, v) => mem.set(k, String(v)),
  removeItem: (k) => mem.delete(k),
}, { ownKeys: () => [...mem.keys()], getOwnPropertyDescriptor: () => ({ enumerable: true, configurable: true }) });
globalThis.window ??= globalThis;
globalThis.matchMedia ??= () => ({ matches: false, addEventListener() {} });
window.addEventListener ??= () => {};
window.removeEventListener ??= () => {};
document.addEventListener ??= () => {};
Object.defineProperty(document, "hidden", { value: false, configurable: true });

/** What the PC answers, by path; missing: it doesn't answer at all. */
let pc = {};
const asked = [];
globalThis.fetch = async (path, init = {}) => {
  const name = path.replace("/api/", "");
  const body = init.body ? JSON.parse(init.body) : undefined;
  asked.push([name, body]);
  if (name.startsWith("screen")) return screens(new URL(name, "http://pc").searchParams, init.signal);
  const says = pc[name.split("?")[0]];
  if (!says) throw new TypeError("Failed to fetch");
  const [status, value] = typeof says === "function" ? says(body) : says;
  return { status, text: async () => JSON.stringify(value) };
};
/** The PC's pictures of its screen: each ask waits in `looks` for the test to answer it. */
const looks = [];
const screens = (query, signal) => new Promise((resolve, reject) => {
  const say = (about, bytes = 1) => resolve({ ok: true, status: 200, headers: { get: () => JSON.stringify(about) }, blob: async () => ({ size: bytes, about }) });
  signal.addEventListener("abort", () => reject(new Error("aborted")));
  looks.push({ chat: query.get("chat"), after: Number(query.get("after")), view: query.get("view"), signal, say, lose: () => reject(new Error("lost")) });
});
globalThis.createImageBitmap = async (blob) => ({ of: blob.about.n, close() {} });
const streams = [];
globalThis.EventSource = class {
  constructor(url) {
    this.url = url;
    this.on = {};
    streams.push(this);
  }
  addEventListener(name, fn) {
    this.on[name] = fn;
  }
  close() {
    this.closed = true;
  }
  say(name, data) {
    this.on[name]({ data: JSON.stringify(data) });
  }
};

const { Keep } = await import("../src/remote/keep.ts");
const { disconnected, look, newDraft, Now, onOpened, removeChat, send, start, takeBack } = await import("../src/remote/link.ts");
const { heights } = await import("../src/remote/fit.ts");
const { barLeft } = await import("../src/remote/bar.ts");
const { isRow, modelAt } = await import("../src/remote/models.ts");
const { routeOf } = await import("../src/remote/route.ts");
const { frames, pace, taken } = await import("../src/remote/frames.ts");
const { buildScreen, filling, followed, inside, isTap, placed } = await import("../src/remote/screen.ts");
const { qrModules } = await import("../src/core/qr.ts");
const { atWork } = await import("../src/remote/home.ts");
const { field, onTap, planRing } = await import("../src/remote/ui.ts");
const { usageCard } = await import("../src/remote/usage.ts");
const { followEnd } = await import("../src/remote/follow.ts");
const { cellsOf, fileAt, shownAs } = await import("../src/remote/made.ts");
const { places } = await import("../src/remote/press.ts");
const { around, held } = await import("../src/remote/zoom.ts");
const { drawTimes, drawTurn } = await import("../src/remote/turns.ts");
const { buildAsk } = await import("../src/remote/request.ts");
const { modeOf, pickMode } = await import("../src/remote/permissions.ts");
const { renew } = await import("../src/remote/renew.ts");
const { h } = await import("../src/views/dom.ts");

const flush = async () => {
  for (let i = 0; i < 10; i++) await new Promise((resolve) => setImmediate(resolve));
};
const model = { provider: "claude", model: "m", name: "M", color: "#fff" };
const home = (extra = {}) => ({ requests: [], working: [], ended: [], projects: [], chats: [], model, ...extra });
const chat = (extra = {}) => ({ id: "c1", title: "Bills", model, turns: [], live: null, queued: [], ...extra });
const hello = (extra = {}) => [200, { paired: true, secure: true, lang: "en", user: "Ada", pc: "PC", answers: true, ...extra }];
const open = () => streams.findLast((s) => !s.closed);
const messages = () => asked.filter(([name]) => name === "send").map(([, body]) => body);

const opened = [];
onOpened((m, id) => opened.push([m.text, id]));

// The link it leaves open would be waited for.
after(disconnected);

beforeEach(async () => {
  mem.clear();
  pc = { hello: hello() };
  look(null);
  Object.assign(Now, { phase: "opening", home: null, chat: null, outbox: [], draft: "" });
  await start();
  open().say("whole", { home: home(), chat: null });
  asked.length = 0;
  opened.length = 0;
});

test("the page opens on the home, then on a chat", async () => {
  assert.equal(Now.phase, "open");
  look("c1");
  assert.equal(open().url, "/api/events?chat=c1");
  open().say("whole", { home: home(), chat: chat() });
  assert.equal(Now.chat.title, "Bills");
  assert.equal(streams.filter((s) => !s.closed).length, 1);
});

test("an answer is written on, and a missed piece asks for the whole again", () => {
  look("c1");
  open().say("whole", { home: home(), chat: chat({ live: { text: "So", label: "", stopping: false } }) });
  open().say("live", { chat: "c1", at: 2, add: " far", label: "", stopping: false });
  assert.equal(Now.chat.live.text, "So far");
  const before = open();
  before.say("live", { chat: "c1", at: 40, add: "!", label: "", stopping: false });
  assert.equal(before.closed, true);
  assert.notEqual(open(), before);
});

test("a message waits for the PC and goes once, with the same key", async () => {
  send("c1", "How much?");
  await flush();
  assert.equal(messages().length, 1);
  assert.deepEqual(Keep.outbox().map((m) => m.text), ["How much?"]);

  pc.send = [200, { chat: "c1" }];
  open().say("whole", { home: home(), chat: null });
  await flush();
  assert.equal(messages().length, 2);
  assert.equal(messages()[0].key, messages()[1].key);
  assert.deepEqual(Keep.outbox(), []);
});

test("what is written in a new chat before the PC has it stays together", async () => {
  Now.phase = "away";
  const draft = newDraft();
  send(null, "First", draft, model);
  send(null, "Second", draft);
  Now.draft = "";
  send(null, "Another chat", newDraft());
  let next = 0;
  pc.send = (body) => [200, { chat: body.chat ?? `new${++next}` }];
  open().say("whole", { home: home(), chat: null });
  await flush();
  assert.deepEqual(messages().map((m) => [m.text, m.chat ?? null, m.model ?? null]), [["First", null, "m"], ["Second", "new1", null], ["Another chat", null, null]]);
  assert.deepEqual(opened, [["First", "new1"], ["Another chat", "new2"]]);
});

test("a message the PC refuses says why, and can be taken back", async () => {
  pc.send = [409, { error: "said", text: "This chat is no longer there." }];
  send("c1", "Hello?");
  await flush();
  assert.equal(Now.outbox[0].why, "This chat is no longer there.");
  takeBack(Now.outbox[0].key);
  assert.deepEqual([Now.outbox, Keep.outbox()], [[], []]);
});

test("a message takes its files along, and gives them up when it is taken back", async () => {
  const photo = { file: "f1", name: "cat.jpg" };
  pc.send = [409, { error: "said", text: "The PC no longer has this file. Attach it again." }];
  pc.discard = [200, {}];
  send("c1", "", undefined, undefined, [photo]);
  await flush();
  assert.deepEqual(messages().map((m) => [m.text, m.files]), [["", ["f1"]]]);
  assert.deepEqual(Keep.outbox()[0].files, [photo]);
  takeBack(Now.outbox[0].key);
  await flush();
  assert.deepEqual(asked.filter(([name]) => name === "discard").map(([, body]) => body), [{ file: "f1" }]);
});

test("a sent message shows until its chat has it", async () => {
  look("c1");
  open().say("whole", { home: home(), chat: chat() });
  pc.send = [200, { chat: "c1" }];
  send("c1", "How much?");
  await flush();
  assert.equal(Now.outbox.length, 1);
  open().say("chat", chat({ turns: [{ role: "user", text: "How much?" }] }));
  assert.equal(Now.outbox.length, 0);
});

test("a chat opened over HTTPS is kept to read with the PC off, over the home Wi-Fi none is", async () => {
  look("c1");
  open().say("whole", { home: home(), chat: chat({ turns: [{ role: "user", text: "Hi" }] }) });
  assert.deepEqual(Keep.chats().map((c) => c.id), ["c1"]);
  open().say("chat", null);
  assert.deepEqual(Keep.chats(), []);

  mem.clear();
  look(null);
  pc.hello = hello({ secure: false });
  await start();
  look("c1");
  open().say("whole", { home: home(), chat: chat() });
  assert.deepEqual([Keep.chats(), Keep.home()], [[], null]);
});

test("a chat deleted from here goes with what is kept of it and what was still to send in it", async () => {
  const row = (id) => ({ id, title: id, at: 1, color: "#fff", line: "", dot: null });
  look("c1");
  open().say("whole", { home: home({ chats: [row("c1"), row("c2")] }), chat: chat() });
  pc = {};
  send("c1", "Later", undefined, undefined, [{ file: "f1", name: "a.png" }]);
  send("c2", "Later too");
  await flush();
  // The PC says no, or nothing: it stays.
  await assert.rejects(removeChat("c1"));
  assert.equal(Now.home.chats.length, 2);
  pc.delete = pc.discard = [200, {}];
  await removeChat("c1");
  assert.deepEqual([Now.home.chats.map((c) => c.id), Now.outbox.map((m) => m.chat), Keep.chats()], [["c2"], ["c2"], []]);
  assert.deepEqual(asked.filter(([name]) => name === "discard").map(([, body]) => body), [{ file: "f1" }]);
});

test("a new chat goes with the effort picked for it", async () => {
  pc.send = [200, { chat: "c9" }];
  send(null, "Hi", newDraft(), { provider: "claude", model: "opus", effort: "max" });
  await flush();
  assert.deepEqual(messages().map((m) => [m.provider, m.model, m.effort]), [["claude", "opus", "max"]]);
});

test("another model keeps the effort where it has it, and Antigravity's efforts are models", () => {
  const p = { id: "p", name: "P", color: "#fff" };
  const level = (id, model) => ({ id, name: id || "Auto", ...(model ? { model } : {}) });
  const opus = { id: "opus", name: "Opus", levels: [level(""), level("high")] };
  assert.deepEqual(modelAt(p, opus, "high"), { provider: "p", model: "opus", name: "Opus", color: "#fff", effort: "high", effortName: "high" });
  assert.equal(modelAt(p, opus, "max").effort, "");
  const argon = { id: "argon-medium", name: "Argon", levels: [level("low", "argon-low"), level("medium", "argon-medium")] };
  assert.equal(modelAt(p, argon, "low").model, "argon-low");
  assert.deepEqual([modelAt(p, argon, "").model, modelAt(p, argon, "").effort], ["argon-medium", "medium"]);
  assert.ok(isRow(argon, "argon-low") && !isRow(argon, "argon"));
});

test("the page is as tall as the screen in an iPhone's app, and leaves room to the keyboard only while one writes", () => {
  const phone = { iosApp: true, window: { width: 402, height: 812 }, screen: { width: 402, height: 874 }, sight: 812, writing: false, rest: 812, stays: false, old: 0, early: false };
  assert.deepEqual(heights(phone), { whole: 874, page: 874, keyboard: false, bare: false, unsure: false });
  // Back from another app, whose keyboard iOS still counts.
  assert.equal(heights({ ...phone, sight: 546 }).page, 874);
  assert.deepEqual(heights({ ...phone, sight: 478, writing: true }), { whole: 874, page: 478, keyboard: true, bare: false, unsure: false });
  // The cursor in the field, the keyboard not up yet.
  assert.equal(heights({ ...phone, writing: true }).page, 874);
  // Only the bar with the arrows is left over the field: nothing to write with.
  assert.equal(heights({ ...phone, writing: true }).bare, true);
  assert.equal(heights({ ...phone, sight: 764, writing: true }).bare, true);
  // The field takes the cursor with another app's keyboard still counted: the page waits for its own
  // before it moves, then goes by what iOS says, and a tap asks for the keyboard again meanwhile.
  const back = { ...phone, sight: 520, writing: true, old: 520 };
  assert.deepEqual(heights({ ...back, early: true }), { whole: 874, page: 874, keyboard: false, bare: false, unsure: true });
  assert.deepEqual(heights(back), { whole: 874, page: 520, keyboard: true, bare: false, unsure: true });
  assert.deepEqual(heights({ ...back, sight: 478, early: true }), { whole: 874, page: 478, keyboard: true, bare: false, unsure: false });
  assert.deepEqual(heights({ ...back, sight: 812 }), { whole: 874, page: 874, keyboard: false, bare: true, unsure: false });
  // The bar over the page with no cursor in it: once it didn't go when asked, the page ends over it.
  assert.equal(heights({ ...phone, sight: 754 }).page, 874);
  assert.equal(heights({ ...phone, sight: 754, stays: true }).page, 754);
  assert.equal(heights({ ...phone, stays: true }).page, 874);
  assert.equal(heights({ ...phone, sight: 546, stays: true }).page, 874);
  // Lying down iOS says the same screen; beside another app only its window counts.
  assert.equal(heights({ ...phone, window: { width: 874, height: 402 }, sight: 402 }).page, 402);
  assert.equal(heights({ ...phone, window: { width: 320, height: 700 }, sight: 700 }).page, 700);
  // In a browser, its window.
  assert.equal(heights({ ...phone, iosApp: false, window: { width: 402, height: 700 }, sight: 700 }).page, 700);
});

test("back from another app iOS's bar is sent away, but never from under who writes", (c) => {
  c.mock.timers.enable({ apis: ["setTimeout"] });
  const told = [];
  const make = document.createElement;
  const body = document.body;
  document.body = make("body");
  document.createElement = (tag) => {
    const el = make(tag);
    el.focus = () => told.push(`focus ${tag}`);
    el.blur = () => told.push("blur");
    return el;
  };
  try {
    let writing = false;
    let over = 0;
    const bar = barLeft(() => writing, () => (over += 1));
    bar.back();
    // Its focus event right after the page's own: one time back, not two.
    bar.back();
    c.mock.timers.tick(300);
    assert.deepEqual(told, ["focus input", "blur"]);
    assert.equal(document.body.children.length, 0, "nothing stays on the page");
    writing = true;
    c.mock.timers.tick(700);
    assert.equal(told.length, 2, "someone writes: the bar is theirs");
    writing = false;
    c.mock.timers.tick(1500);
    assert.deepEqual([told.length, over], [4, 1]);
    // Gone again before the looks: none is left waiting.
    bar.back();
    bar.away();
    c.mock.timers.tick(5000);
    assert.deepEqual([told.length, over], [4, 1]);
  } finally {
    document.createElement = make;
    document.body = body;
  }
});

test("the menu of what is held is never on it: under it, over it with no room there, and a long one is cut for it", () => {
  const page = { top: 60, bottom: 800 };
  const clear = ({ y, tall, menuAt, under }) => (under ? menuAt - (y + tall) : y - (menuAt + 150));
  const near = places({ top: 200, height: 68 }, 150, page);
  assert.ok(near.under && near.y === 200 && clear(near) > 8);
  const low = places({ top: 700, height: 68 }, 150, page);
  assert.ok(!low.under && low.y === 700 && clear(low) > 8);
  // Room neither under nor over: it goes up as much as the menu needs.
  const big = places({ top: 150, height: 560 }, 150, page);
  assert.ok(big.under && big.tall === 560 && big.y < 150 && big.y >= 60 && clear(big) > 8 && big.menuAt + 150 <= 800);
  const long = places({ top: -900, height: 2500 }, 150, page);
  assert.ok(long.y === 60 && long.tall < 600 && clear(long) > 8 && long.menuAt + 150 <= 800.01);
});

test("a device disconnected on the PC keeps nothing", async () => {
  look("c1");
  open().say("whole", { home: home(), chat: chat() });
  pc.send = [401, { error: "device" }];
  send("c1", "How much?");
  await flush();
  assert.equal(Now.phase, "connect");
  assert.deepEqual([...mem.keys()], []);
  assert.equal(open(), undefined);
});

test("the address says the view, whatever its id holds", () => {
  assert.deepEqual(routeOf(""), { name: "home" });
  assert.deepEqual(routeOf("#/new"), { name: "new" });
  assert.deepEqual(routeOf(`#/chat/${encodeURIComponent("a/b?c")}`), { name: "chat", id: "a/b?c" });
  assert.deepEqual(routeOf("#/screen/c1"), { name: "screen", id: "c1" });
  assert.deepEqual(routeOf("#/request/r1"), { name: "request", id: "r1" });
  assert.deepEqual(routeOf(`#/agent/${encodeURIComponent("integration_claude:s/1")}`), { name: "agent", id: "integration_claude:s/1" });
  assert.deepEqual(routeOf(fileAt("orch-o1-m-t1", "ab12")), { name: "file", id: "orch-o1-m-t1", file: "ab12" });
  assert.deepEqual(routeOf("#/file/c1"), { name: "home" });
  assert.deepEqual(routeOf("#/chat/%E0%A4%A"), { name: "home" });
  assert.deepEqual(routeOf("#/chat/"), { name: "home" });
});

// ── The home, the files, the messages ─────────────────────────────────────────

test("who is at work is the agents, the projects and the chats being answered, each with where a tap goes", () => {
  const work = (id) => ({ id, name: id, aside: "", color: "#fff", line: "", count: "" });
  const row = (id, dot) => ({ id, title: id, color: "#fff", line: "", count: "1/2", dot, at: 0 });
  assert.deepEqual(atWork(null), []);
  const now = atWork(home({ working: [work("a/1")], ended: [work("a2")], projects: [row("orch-1-m-coordinator", "working"), row("orch-2-m-coordinator", "waiting")], chats: [row("c1", "working"), row("c2", "unread")] }));
  assert.deepEqual(now.map((w) => [w.name, w.to]), [["a/1", "#/agent/a%2F1"], ["orch-1-m-coordinator", "#/chat/orch-1-m-coordinator"], ["c1", "#/chat/c1"]]);
});

test("a file opens as what it is, or only to be saved", () => {
  assert.deepEqual(["a.PNG", "notes.md", "bills.csv", "script.py", "Makefile", "report.pdf", "x.exe"].map((name) => shownAs(name, 1000)), ["picture", "markdown", "table", "text", "text", "", ""]);
  // Too big to be read here.
  assert.equal(shownAs("log.txt", 50 * 1024 * 1024), "");
  assert.equal(shownAs("photo.jpg", 5 * 1024 * 1024), "picture");
});

test("a table reads as its program wrote it", () => {
  assert.deepEqual(cellsOf('a,b\r\n"1,5","say ""hi""\nthere"\r\n'), [["a", "b"], ["1,5", 'say "hi"\nthere']]);
  assert.deepEqual(cellsOf("a;b\n1,5;2"), [["a", "b"], ["1,5", "2"]]);
  assert.deepEqual(cellsOf("a\tb\n1\t"), [["a", "b"], ["1", ""]]);
  assert.deepEqual(cellsOf("a\nb\nc", 2), [["a"], ["b"]]);
  assert.deepEqual(cellsOf(""), []);
});

test("a picture made bigger stays under the fingers and never past its sides", () => {
  const room = { width: 400, height: 800 };
  assert.deepEqual(held({ x: 900, y: -900 }, 2, room), { x: 200, y: -400 });
  const [x, y] = [held({ x: 50, y: 50 }, 1, room).x, held({ x: 50, y: 50 }, 1, room).y].map(Math.abs);
  assert.deepEqual([x, y], [0, 0]);
  // The middle stays the middle; a point at the side comes to it.
  assert.deepEqual(around({ x: 0, y: 0 }, { x: 0, y: 0 }, 1, 3), { x: 0, y: 0 });
  assert.deepEqual(around({ x: 0, y: 0 }, { x: 100, y: 0 }, 1, 2), { x: -100, y: 0 });
});

test("an answer says how long ago it came, and says it again as time goes by", () => {
  const does = { go() {}, async again() {}, edit() {} };
  const el = h("div");
  const at = Date.now() - 5 * 60_000;
  drawTurn(el, { chat: "c1", turn: { role: "assistant", text: "€636.", at }, last: false, bare: false }, does);
  const when = el.querySelector(".rm-when");
  assert.equal(when.textContent, "5 min ago");
  when.textContent = "now";
  when.dateTime = when.getAttribute("datetime");
  drawTimes(el);
  assert.equal(when.textContent, "5 min ago");
  // One of before the times were kept.
  drawTurn(el, { chat: "c1", turn: { role: "assistant", text: "€636." }, last: false, bare: false }, does);
  assert.equal(el.querySelector(".rm-when"), null);
});

// ── The PC's screen ───────────────────────────────────────────────────────────

/** Follows the screen, with what it drew and the words it got. */
function following(chat = "c1") {
  looks.length = 0;
  const [drawn, dark] = [[], []];
  const live = frames({ shot: (shot, picture) => drawn.push([shot.n, picture?.of ?? null]), dark: (why) => dark.push(why) });
  live.follow(chat);
  return { live, drawn, dark };
}
/** The PC's answer to the ask `look`. */
const says = async (look, about, bytes) => {
  look.say({ t: Date.now(), ...about }, bytes);
  await flush();
};

test("many pictures are on their way at the same time, and each is drawn once and in order", async () => {
  const { live, drawn, dark } = following();
  // The first is the whole screen, alone.
  assert.deepEqual(looks.map((l) => [l.chat, l.after]), [["c1", 0]]);
  assert.ok(looks[0].view.length > 4 && looks[0].view.length <= 40);
  await says(looks[0], { n: 100, after: 0 });
  assert.equal(looks.length, 4);
  assert.ok(looks.every((l) => l.view === looks[0].view), "the PC knows by it what it sent here");
  // The later one comes first: it is made over a picture the page hasn't.
  await says(looks[2], { n: 107, after: 103 });
  assert.deepEqual(drawn, [[100, 100]]);
  await says(looks[1], { n: 103, after: 100 });
  assert.deepEqual(drawn, [[100, 100], [103, 103], [107, 107]]);
  // Only the mouse moved: no picture. Then nothing at all, for a while.
  await says(looks[3], { n: 108, after: 107 }, 0);
  await says(looks[4], {}, 0);
  assert.deepEqual(drawn.slice(3), [[108, null]]);
  assert.equal(looks.length, 8, "as many as before are on their way");
  // Too far behind, it gets the whole screen again.
  await says(looks[5], { n: 300, after: 0 });
  assert.deepEqual(drawn.at(-1), [300, 300]);

  // Paused at the PC: a word, and nothing is drawn.
  await says(looks[6], { state: "paused", t: undefined }, 0);
  assert.deepEqual(dark, ["paused"]);
  const [asks, going] = [looks.length, looks.slice(7)];
  live.follow(null);
  assert.ok(going.length > 0 && going.every((l) => l.signal.aborted));
  await flush();
  assert.equal(looks.length, asks, "followed no more, nothing is asked");
});

test("a picture lost on the way: what comes after it is asked for again, from what the page has", async () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    const { live, drawn, dark } = following();
    await says(looks[0], { n: 10, after: 0 });
    looks[1].lose();
    await flush();
    assert.deepEqual(dark, [null], "once, it may be a moment");
    assert.ok(looks.slice(2).every((l) => l.signal.aborted), "they would be made over the lost one");
    const asks = looks.length;
    mock.timers.tick(700);
    assert.equal(looks.length, asks + 1);
    assert.equal(looks.at(-1).after, 10);
    assert.notEqual(looks.at(-1).view, looks[0].view, "the PC begins again from there");
    looks.at(-1).lose();
    await flush();
    assert.deepEqual(dark, [null, "lost"]);
    mock.timers.tick(700);
    await says(looks.at(-1), { n: 14, after: 10 });
    assert.deepEqual(drawn, [[10, 10], [14, 14]]);

    // One that never comes isn't waited for forever.
    const [first, second] = looks.slice(-3);
    await says(second, { n: 18, after: 16 });
    mock.timers.tick(2500);
    await flush();
    assert.ok(first.signal.aborted);
    assert.equal(looks.at(-1).after, 14);
    live.follow(null);
  } finally {
    mock.timers.reset();
  }
});

test("a picture waits only for the ones before it", () => {
  const late = { shot: { after: 9 } };
  assert.equal(taken([late], 8), undefined);
  assert.equal(taken([late], 9), late);
  assert.equal(taken([late], 12), late, "too old by now, it is let go");
  const whole = { shot: { after: 0 } };
  assert.equal(taken([late, whole], 8), whole, "the whole screen needs none");
});

test("more pictures are asked for while they come in time, and fewer when they queue on the way", () => {
  const rate = pace(8);
  assert.equal(rate.asks, 3);
  // The two clocks differ by an hour: only what is later than the quickest counts.
  for (let i = 0; i < 10; i++) rate.came(3_600_000 + (i % 3) * 20);
  assert.equal(rate.asks, 8);
  rate.came(3_600_000 + 200);
  assert.equal(rate.asks, 8, "a little late is nothing");
  for (let i = 0; i < 20; i++) rate.came(3_600_000 + 900);
  assert.equal(rate.asks, 2);
  // Another network, slower: after a while that is its quickest.
  for (let i = 0; i < 400; i++) rate.came(3_600_000 + 900);
  assert.equal(rate.asks, 8);
  assert.equal(pace(2).asks, 2);
});

test("a tap may slide, not last, and is of one finger", () => {
  const finger = (to, more = {}) => ({ from: [100, 100], at: to, since: 1000, paired: false, drags: false, ...more });
  assert.ok(isTap(finger([118, 108]), 1200, false), "a thumb slides");
  assert.ok(!isTap(finger([130, 100]), 1200, false));
  assert.ok(isTap(finger([108, 104]), 1200, true));
  assert.ok(!isTap(finger([118, 108]), 1200, true), "near, it moved the picture");
  assert.ok(!isTap(finger([100, 100]), 3000, false), "a hand that holds the phone");
  assert.ok(!isTap(finger([100, 100], { paired: true }), 1200, false), "two fingers make it bigger");
});

test("full screen, with the buttons hidden, whatever a finger does brings them back", (c) => {
  c.mock.timers.enable({ apis: ["setTimeout"] });
  let clock = 10_000;
  const [now, heard, had] = [performance.now, {}, Object.getOwnPropertyDescriptor(globalThis, "location")];
  const [listens, byId] = [document.addEventListener, document.getElementById];
  performance.now = () => clock;
  const pass = (ms) => {
    clock += ms;
    c.mock.timers.tick(ms);
  };
  Object.defineProperty(globalThis, "location", { value: { hash: "#/screen/c1" }, configurable: true });
  globalThis.ResizeObserver ??= class { observe() {} };
  document.addEventListener = (name, fn) => (heard[name] = fn);
  document.getElementById = () => document.createElement("div");
  const phase = Now.phase;
  Object.getPrototypeOf(document.createElement("canvas")).getContext ??= () => null;
  try {
    const screen = buildScreen(() => {});
    const page = document.createElement("div");
    page.append(screen.el);
    // Paused at the PC no picture is asked for, here.
    Object.assign(Now, { phase: "open", heard: true });
    const work = (paused) => screen.sync({ id: "c1", title: "", turns: [], queued: [], live: { text: "", steps: [] }, computer: { agent: "Claude", color: "#fff", paused, steps: [], says: "" } });
    work(true);
    const room = screen.el.querySelector(".rm-window");
    room.setPointerCapture = () => {};
    const finger = (type, more = {}) => room.fire(type, { pointerId: 1, isPrimary: true, clientX: 100, clientY: 100, timeStamp: clock, ...more });
    const tap = (more = {}, long = 60) => {
      finger("pointerdown", { ...more, clientX: 100 });
      finger("pointermove", more);
      pass(long);
      finger("pointerup", more);
    };
    const bare = () => page.classList.contains("bare");
    const hide = () => {
      pass(2000);
      tap();
      pass(300);
      assert.ok(bare(), "one tap hides them");
      pass(2000);
    };
    assert.ok(page.classList.contains("full"));
    for (const [what, does] of [
      ["a tap", () => tap()],
      ["a tap that slides", () => tap({ clientX: 160 })],
      ["a finger that stays", () => tap({}, 3000)],
      ["a tap after one whose end never came", () => {
        finger("pointerdown", { pointerId: 7 });
        pass(500);
        tap();
      }],
      ["a tap with the hand there", () => {
        finger("pointerdown", { pointerId: 7 });
        pass(500);
        tap({ isPrimary: false });
      }],
      ["the page seen again", () => heard.visibilitychange()],
    ]) {
      hide();
      does();
      assert.ok(!bare(), what);
      pass(2000);
      assert.ok(!bare(), `${what}, and they stay`);
      finger("pointercancel", { pointerId: 7 });
    }
    // In a hurry, again and again: they come back with the first, and stay.
    hide();
    for (let i = 0; i < 5; i++) {
      tap();
      assert.ok(!bare(), `tap ${i + 1}`);
      pass(150);
    }
    pass(400);
    assert.ok(!bare());
  } finally {
    performance.now = now;
    Now.phase = phase;
    [document.addEventListener, document.getElementById] = [listens, byId];
    if (had) Object.defineProperty(globalThis, "location", had);
    else delete globalThis.location;
  }
});

test("a button of the live screen presses as the finger lifts, once", () => {
  const btn = document.createElement("button");
  let pressed = 0;
  onTap(btn, () => pressed++);
  const say = (type, more = {}) => btn.fire(type, { pointerType: "touch", pointerId: 4, clientX: 50, clientY: 50, ...more });
  say("pointerdown");
  say("pointerup", { clientX: 66, clientY: 58 });
  assert.equal(pressed, 1, "though it slid a little");
  say("click");
  assert.equal(pressed, 1, "the click of the same tap");
  say("pointerdown");
  say("pointerup", { clientX: 90 });
  assert.equal(pressed, 1, "the finger went away from it");
  say("pointerdown");
  say("pointercancel");
  say("pointerup");
  assert.equal(pressed, 1);
});

test("the screen shows whole, or nearer with the mouse in sight", () => {
  const [size, phone] = [[1600, 900], [400, 700]];
  assert.deepEqual(placed(size, phone, 1, [0, 0]), { scale: 0.25, x: 0, y: 237.5 });
  const full = filling(size, phone);
  const near = placed(size, phone, full, [800, 450]);
  assert.ok(Math.abs(near.scale * 900 - 700) < 1e-9, "as tall as the page");
  assert.ok(Math.abs(near.x - (200 - 800 * near.scale)) < 1e-9, "its middle in the middle");
  // Never past its sides.
  assert.equal(placed(size, phone, full, [0, 0]).x, 0);
  assert.deepEqual(inside([0, 0], size, phone, near.scale), [200 / near.scale, 450]);
  assert.deepEqual(inside([0, 0], size, phone, 0.25), [800, 450], "whole, only its middle");
  assert.equal(filling(size, [1600, 900]), 1.9, "a room of its shape: nearer all the same");
  assert.ok(Math.abs(placed(size, phone, full, [1600, 900]).x - (400 - 1600 * near.scale)) < 1e-9);
  // It stays where it is until the mouse goes far.
  assert.deepEqual(followed([800, 450], [850, 450], phone, near.scale), [800, 450]);
  const [x] = followed([800, 450], [1400, 450], phone, near.scale);
  assert.ok(x > 1200 && x < 1400);
});

// ── The QR code ───────────────────────────────────────────────────────────────

/** Reads a small code back (one block of data: versions 1 to 3), as a camera's program does. */
function readQr(m) {
  const n = m.length;
  const version = (n - 17) / 4;
  let format = 0;
  for (let i = 0; i < 15; i++) format |= (i < 6 ? m[i][8] : i === 6 ? m[7][8] : i === 7 ? m[8][8] : i === 8 ? m[8][7] : m[8][14 - i]) << i;
  const mask = ((format ^ 0x5412) >> 10) & 7;
  const flips = [(x, y) => (x + y) % 2, (_, y) => y % 2, (x) => x % 3, (x, y) => (x + y) % 3, (x, y) => (Math.floor(y / 2) + Math.floor(x / 3)) % 2,
    (x, y) => ((x * y) % 2) + ((x * y) % 3), (x, y) => (((x * y) % 2) + ((x * y) % 3)) % 2, (x, y) => (((x + y) % 2) + ((x * y) % 3)) % 2][mask];
  const taken = (x, y) => (x < 9 && y < 9) || (x >= n - 8 && y < 9) || (x < 9 && y >= n - 8) || x === 6 || y === 6
    || (version > 1 && x >= n - 9 && x <= n - 5 && y >= n - 9 && y <= n - 5);
  const bits = [];
  for (let right = n - 1, up = true; right > 0; right -= 2, up = !up) {
    if (right === 6) right--;
    for (let k = 0; k < n; k++) {
      const y = up ? n - 1 - k : k;
      for (const x of [right, right - 1]) if (!taken(x, y)) bits.push(m[y][x] ^ (flips(x, y) === 0 ? 1 : 0));
    }
  }
  const number = (at, len) => bits.slice(at, at + len).reduce((a, b) => a * 2 + b, 0);
  assert.equal(number(0, 4), 4);
  return new TextDecoder().decode(Uint8Array.from({ length: number(4, 8) }, (_, i) => number(12 + i * 8, 8)));
}

test("the QR code reads back as the address", () => {
  for (const address of ["http://10.0.0.7:4870/", "http://192.168.1.20:4870/", "https://pc.tail1a2b.ts.net/", "http://192.168.100.120:4870/#è"]) {
    const m = qrModules(address);
    assert.equal(readQr(m), address);
    // The three corners a camera looks for.
    for (const [x, y] of [[0, 0], [m.length - 7, 0], [0, m.length - 7]]) assert.equal(m[y].slice(x, x + 7).join(""), "1111111");
  }
  assert.equal(qrModules("x".repeat(400)), null);
});

test("a plan's use is that of the limit nearest to its end, and none once it is out of date", () => {
  const card = usageCard();
  const now = Date.now();
  const limit = (usedPct, hours, weekly = false) => ({ weekly, usedPct, resetsAt: now + hours * 3_600_000 });
  card.sync(null);
  assert.equal(card.el.hidden, true);
  card.sync([
    { id: "claude", name: "Claude", limits: [limit(42, 2), limit(78, 70, true)] },
    // Its window reset an hour ago, and nothing newer came.
    { id: "codex", name: "Codex", limits: [limit(90, -1)] },
  ]);
  assert.equal(card.el.hidden, false);
  assert.equal(card.el.textContent, "UsageClaude78%Codex—");
});

test("the panel of the plans has one Refresh, which waits for the PC and says what brought nothing", async () => {
  const lumo = document.createElement("div");
  document.getElementById = () => lumo;
  const card = usageCard();
  const plan = (id, refresh) => ({ id, name: id, limits: [], ...(refresh ? { refresh } : {}) });
  card.sync([plan("claude"), plan("codex", { problem: "Codex did not answer" })]);
  card.el.querySelector(".rm-use").fire("click");
  const again = lumo.querySelector(".rm-refresh");
  lumo.querySelector(".rm-limits").isConnected = true;
  const said = () => lumo.querySelector(".rm-limits").textContent.includes("did not answer");
  assert.deepEqual([lumo.querySelectorAll(".rm-refresh").length, again.textContent, again.disabled, said()], [1, "Refresh", false, false]);
  pc.usage = [200, {}];
  again.fire("click");
  assert.deepEqual(asked.at(-1), ["usage", {}]);
  assert.deepEqual([again.textContent, again.disabled], ["Refreshing…", true]);
  card.sync([plan("claude", { busy: true }), plan("codex", { problem: "Codex did not answer" })]);
  await new Promise((resolve) => setTimeout(resolve, 650));
  assert.equal(again.disabled, true);
  card.sync([plan("claude", {}), plan("codex", { problem: "Codex did not answer" })]);
  assert.deepEqual([again.textContent, again.disabled, said()], ["Refresh", false, true]);
});

const wanted = (extra = {}) => ({
  id: "r1", agent: "", name: "Bills", aside: "Claude", color: "#fff", chat: "c1", title: "Can I run this?", folder: "", changes: [], tool: "Bash", command: "npm test", tail: "",
  about: "", warning: "", edit: null, plan: [], questions: [], allow: true, always: "", edits: false, onlyHere: false, ...extra,
});

test("a page from before an update opens again, once, and only with nothing being done on it", async (c) => {
  c.mock.timers.enable({ apis: ["setTimeout"] });
  const session = new Map();
  let opens = 0;
  const own = ["/assets/remote-1.js", "/assets/remote-1.css"].map((src) => ({ getAttribute: (name) => (name === "src" ? src : null) }));
  const area = document.createElement("textarea");
  const had = Object.getOwnPropertyDescriptor(globalThis, "location");
  globalThis.sessionStorage = { getItem: (k) => session.get(k) ?? null, setItem: (k, v) => session.set(k, v) };
  Object.defineProperty(globalThis, "location", { value: { hash: "", reload: () => (opens += 1) }, configurable: true });
  document.querySelectorAll = (what) => (what.startsWith("head") ? own : [area]);
  document.querySelector = () => null;
  const made = async (page) => {
    Now.hello = { ...Now.hello, page };
    const done = renew();
    await flush();
    return done;
  };
  try {
    await made(undefined);
    await made(["remote-1.js", "remote-1.css"]);
    assert.equal(opens, 0, "it is the PC's own");
    area.value = "Half a mess";
    const waits = made(["remote-1.js", "remote-2.css"]);
    await flush();
    c.mock.timers.tick(3000);
    await flush();
    assert.equal(opens, 0, "someone is writing");
    area.value = "";
    c.mock.timers.tick(3000);
    await waits;
    assert.equal(opens, 1);
    await made(["remote-1.js", "remote-2.css"]);
    assert.equal(opens, 1, "still the one before: it isn't tried for ever");
  } finally {
    delete globalThis.sessionStorage;
    delete document.querySelectorAll;
    delete document.querySelector;
    if (had) Object.defineProperty(globalThis, "location", had);
    else delete globalThis.location;
  }
});

test("a request in its chat is answered by a tap on it, once, and the next one takes its place", async () => {
  let done = 0;
  const card = buildAsk("h2", () => done++, () => {});
  const buttons = () => card.answers.querySelectorAll(".rm-bt");
  card.sync(wanted());
  assert.deepEqual([card.title.textContent, card.body.textContent, buttons().map((b) => b.textContent)], ["Can I run this?", "Bash npm test", ["Deny", "Allow"]]);
  assert.deepEqual(asked, [], "showing it answers nothing");
  pc.decide = [200, {}];
  const [, yes] = buttons();
  yes.fire("click");
  yes.fire("click");
  await flush();
  assert.deepEqual(asked.map(([name, body]) => [name, body.request, body.decision]), [["decide", "r1", "allow"]]);
  assert.equal(done, 1);
  card.sync(wanted({ id: "r2", command: "npm run build" }));
  assert.equal(card.answers.classList.contains("busy"), false);
  buttons()[0].fire("click");
  await flush();
  assert.deepEqual([asked.at(-1)[1].request, asked.at(-1)[1].decision], ["r2", "deny"]);

  // Where a device may not answer, it is read here and answered on the PC.
  Now.hello = { ...Now.hello, answers: false };
  card.sync(wanted({ id: "r3" }));
  assert.deepEqual([buttons().length, card.answers.textContent], [0, "Answer this one on the PC."]);
});

test("a chat's permissions have the PC's modes, and those that ask less only where a device may answer", async () => {
  const lumo = document.createElement("div");
  document.getElementById = () => lumo;
  const modes = { chatPermissionMode: "auto", chatPermissionModeAgy: "" };
  assert.deepEqual([modeOf("anthropic", modes), modeOf("anthropic", undefined), modeOf(undefined, modes)], ["auto", null, null]);
  const options = () => lumo.querySelectorAll(".rm-option");
  const picked = [];
  pickMode("anthropic", "default", async (mode) => void picked.push(mode));
  assert.deepEqual(options().map((o) => o.querySelector ? o.childNodes[0].childNodes[0].textContent : ""), ["Ask for approval", "Approve for me", "Run automatically", "Plan only"]);
  options()[1].fire("click");
  await flush();
  assert.deepEqual(picked, ["auto"]);

  lumo.replaceChildren();
  Now.hello = { ...Now.hello, answers: false };
  pickMode("claude-code", "default", async () => {});
  assert.deepEqual(options().map((o) => o.disabled === true), [false, true, false]);
  assert.match(lumo.textContent, /Modes that ask less are picked on the PC\./);
});

test("a plan's circle fills with the steps done, and is whole at the end", () => {
  const ring = planRing();
  const looks = () => [ring.el.querySelector(".arc").getAttribute("style"), ring.el.className];
  ring.set(0, 4);
  assert.deepEqual(looks(), ["stroke-dasharray:0 100", "rm-ring-of none"]);
  ring.set(1, 4);
  assert.deepEqual(looks(), ["stroke-dasharray:25 100", "rm-ring-of"]);
  ring.set(4, 4);
  assert.deepEqual(looks(), ["stroke-dasharray:100 100", "rm-ring-of full"]);
});

test("the chat stays at its end while the answer grows, and the least pull lets go of it", async () => {
  const on = {};
  // As a browser keeps it: never past the end.
  const scroll = { at: 0, clientHeight: 600, scrollHeight: 1000, addEventListener: (name, fn) => (on[name] = fn) };
  Object.defineProperty(scroll, "scrollTop", { get: () => scroll.at, set: (to) => (scroll.at = Math.max(0, Math.min(to, scroll.scrollHeight - scroll.clientHeight))) });
  const seen = [];
  const end = followEnd(scroll, (away) => seen.push(away));
  const grow = (px) => ((scroll.scrollHeight += px), end.keep());
  const to = (top) => ((scroll.scrollTop = top), on.scroll());
  const touch = (x, y) => ({ touches: [{ clientX: x, clientY: y }] });
  const waits = () => new Promise((resolve) => setTimeout(resolve, 170));
  end.keep();
  assert.equal(scroll.at, 400);
  grow(50);
  assert.equal(scroll.at, 450);

  // The text grew by more than the pull before the page said it moved.
  to(446);
  grow(50);
  assert.equal(scroll.at, 446, "four pixels up, and it stays there");
  to(447);
  grow(10);
  assert.equal(scroll.at, 447, "the finger that settles isn't going back down");
  grow(100);
  assert.equal(seen.at(-1), true);
  to(scroll.scrollHeight);
  grow(30);
  assert.equal(scroll.scrollHeight - scroll.clientHeight - scroll.at, 0, "back at the end, it follows again");
  assert.equal(seen.at(-1), false);

  // The finger is heard before the page moves.
  on.touchstart(touch(100, 300));
  on.touchmove(touch(100, 302));
  grow(20);
  assert.equal(scroll.at, 660);
  on.touchmove(touch(100, 304));
  grow(20);
  assert.equal(scroll.at, 660, "let go of");
  to(630);
  on.touchend();
  await waits();
  grow(20);
  assert.equal(scroll.at, 630);

  // A table slid aside, and a tap that trembled: nothing moved, the end is kept.
  to(scroll.scrollHeight);
  const last = scroll.at;
  on.touchstart(touch(100, 300));
  on.touchmove(touch(140, 305));
  grow(20);
  assert.equal(scroll.at, last + 20);
  on.touchmove(touch(100, 305));
  on.touchend();
  grow(20);
  await waits();
  assert.equal(scroll.at, last + 40);
});

test("the field keeps its room while its words are measured, and the messages over it stay where they are", () => {
  const { el } = field({ send() {} });
  const box = el.querySelector(".rm-field");
  const area = el.querySelector(".rm-write").childNodes.find((one) => one.tagName === "TEXTAREA");
  box.offsetHeight = 90;
  let during;
  Object.defineProperty(area, "scrollHeight", { get: () => ((during = [area.style.height, box.style.height]), 72) });
  area.value = "Three lines of words";
  area.fire("input");
  assert.deepEqual(during, ["auto", "90px"]);
  assert.deepEqual([area.style.height, box.style.height], ["72px", ""]);
});
