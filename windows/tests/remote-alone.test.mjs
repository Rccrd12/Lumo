// The page on another device with the PC off (src/remote/alone.ts, sync.ts):
// the chats it keeps, the AIs it asks by itself, an answer that breaks half
// way, and the way back to the PC.

import { after, beforeEach, test } from "node:test";
import assert from "node:assert/strict";
import { installFakeDom } from "./fakedom.mjs";

installFakeDom();
const mem = new Map();
globalThis.localStorage = new Proxy({
  getItem: (k) => (mem.has(k) ? mem.get(k) : null),
  setItem: (k, v) => mem.set(k, String(v)),
  removeItem: (k) => mem.delete(k),
}, { ownKeys: () => [...mem.keys()], getOwnPropertyDescriptor: () => ({ enumerable: true, configurable: true }) });
globalThis.sessionStorage = { getItem: () => "1", setItem() {} };
globalThis.matchMedia ??= () => ({ matches: false, addEventListener() {} });
globalThis.location ??= { reload() {}, hash: "" };
window.addEventListener ??= () => {};
window.removeEventListener ??= () => {};
const heard = {};
document.addEventListener = (name, fn) => (heard[name] ??= new Set()).add(fn);
document.removeEventListener = (name, fn) => heard[name]?.delete(fn);
let hidden = false;
Object.defineProperty(document, "hidden", { get: () => hidden, configurable: true });

// The PC is given up after 2.5 s without a word: here at once.
const later = globalThis.setTimeout;
globalThis.setTimeout = (fn, ms, ...more) => later(fn, ms === 2500 ? 5 : ms, ...more);

const enc = new TextEncoder();
/** What a provider answers: events, then the end; `cut`: the connection breaks after them. */
const stream = (events, { cut = false, status = 200 } = {}) => {
  const parts = events.map((e) => enc.encode(`event: x\ndata: ${JSON.stringify(e)}\n\n`));
  return {
    ok: status < 300, status,
    body: { getReader: () => ({ read: async () => {
      if (parts.length) return { done: false, value: parts.shift() };
      if (cut) throw new TypeError("network error");
      return { done: true };
    } }) },
    text: async () => JSON.stringify(events), json: async () => events,
  };
};
/** The same, and then nothing more, until the page gives the connection up or `broke` breaks it. */
let broke;
const stuck = (text) => ({ signal }) => {
  const parts = claude(text, "").map((e) => enc.encode(`data: ${JSON.stringify(e)}\n\n`));
  return { ok: true, status: 200, body: { getReader: () => ({ read: () => (parts.length ? Promise.resolve({ done: false, value: parts.shift() }) : new Promise((_, no) => {
    broke = () => no(new TypeError("network error"));
    signal.addEventListener("abort", broke);
  })) }) } };
};
const says = (status, value) => ({ ok: status < 300, status, text: async () => JSON.stringify(value), json: async () => value, arrayBuffer: async () => value });
const claude = (text, stop = "end_turn") => [
  { type: "message_start" }, { type: "content_block_start", index: 0, content_block: { type: "text", text: "" } },
  ...text.match(/.{1,6}/gs).map((piece) => ({ type: "content_block_delta", index: 0, delta: { type: "text_delta", text: piece } })),
  { type: "content_block_stop", index: 0 }, ...(stop ? [{ type: "message_delta", delta: { stop_reason: stop } }] : []),
];

let pc = {};
/** What each AI answers, in turn. */
let ai = [];
const asked = [];
const toAi = [];
globalThis.fetch = async (url, init = {}) => {
  if (!url.startsWith("/api/")) {
    toAi.push({ url, method: init.method, headers: init.headers, body: init.body ? JSON.parse(init.body) : undefined });
    if (init.method === "DELETE") return says(200, {});
    const next = ai.shift();
    if (!next) throw new TypeError("Failed to fetch");
    return typeof next === "function" ? next(init) : next;
  }
  const name = url.replace("/api/", "");
  const body = typeof init.body === "string" ? JSON.parse(init.body) : init.body;
  asked.push([name, body]);
  const answer = pc[name] ?? pc[name.split("?")[0]];
  if (!answer) throw new TypeError("Failed to fetch");
  const [status, value] = typeof answer === "function" ? answer(body) : answer;
  return says(status, value);
};
const streams = [];
globalThis.EventSource = class {
  constructor(url) {
    Object.assign(this, { url, on: {} });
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
const { answerHere, look, newDraft, Now, onBecame, onOpened, send, start } = await import("../src/remote/link.ts");
const { again, fromHere, inPlaceOf, pick, stop, turnsOf, typeOf, writes } = await import("../src/remote/alone.ts");
const { beginAlone, settled } = await import("../src/remote/sync.ts");
const { Kept } = await import("../src/remote/kept.ts");
const { Vault } = await import("../src/remote/vault.ts");
const { Shelf } = await import("../src/remote/shelf.ts");
const { answer, Declined, Lost, unbroken } = await import("../src/remote/direct.ts");
const { plainName } = await import("../src/remote/container.ts");

const settle = async (ms = 0) => {
  for (let i = 0; i < 40; i++) await new Promise((resolve) => setImmediate(resolve));
  if (ms) await new Promise((resolve) => setTimeout(resolve, ms));
};
const until = async (is, what) => {
  for (let i = 0; i < 400; i++) {
    if (is()) return;
    await new Promise((resolve) => setTimeout(resolve, 5));
  }
  throw new Error(`never: ${what}`);
};

const opus = { provider: "anthropic", model: "claude-opus-5-6", name: "Claude Opus 5.6", color: "#E07950" };
const qwen = { provider: "mantissa", model: "qwen", name: "Qwen", color: "#FB7185" };
const chats = {
  c1: { id: "c1", title: "Bills", at: 100, model: opus, turns: [
    { role: "user", text: "How much?", kept: "File: bills.csv\n\nHow much?", at: 80, files: [{ name: "bills.csv", id: "f1", size: 17 }, { id: "f5", name: "notes.docx", size: 17 }, { name: "gone.pdf" }] },
    { role: "assistant", text: "€636.", at: 100, made: [{ id: "f2", name: "chart.png", kind: "created", size: 17 }, { id: "f3", name: "film.mp4", kind: "created", size: 90_000_000 }, { id: "f4", name: "lost.txt", kind: "edited", size: null }] }] },
  c2: { id: "c2", title: "Calculus", at: 90, model: qwen, turns: [{ role: "user", text: "Hi" }, { role: "assistant", text: "Hello" }] },
};
const rows = Object.values(chats).map((c) => ({ id: c.id, title: c.title, at: c.at, color: c.model.color, line: c.model.name, dot: null }));
const home = (extra = {}) => ({ requests: [], working: [], ended: [], projects: [], chats: rows, model: opus, ...extra });
const open = () => streams.findLast((s) => !s.closed);
const keep = () => ({
  chats: Object.values(chats).map((c) => ({ id: c.id, was: `${c.at}` })), keys: { anthropic: "sk-a", google: "g-a" }, system: "Be Lumo.", confirm: false,
  providers: [
    { id: "anthropic", name: "Claude", color: "#E07950", first: "claude-opus-5-6", models: [{ id: "claude-opus-5-6", name: "Claude Opus 5.6", levels: [{ id: "", name: "Auto" }, { id: "high", name: "High" }] }] },
    { id: "google", name: "Google", color: "#4285F4", first: "gemini-4", models: [{ id: "gemini-4", name: "Gemini 4" }] }],
});
const on = (extra = {}) => ({
  hello: [200, { paired: true, secure: true, alone: true, lang: "en", user: "Ada", pc: "PC", answers: true }],
  keep: [200, keep()], "keep?chat=c1": [200, chats.c1], "keep?chat=c2": [200, chats.c2],
  made: [200, enc.encode("Month;Cost\nJan;71").buffer], ...extra,
});
const posts = (name) => asked.filter(([n]) => n === name).map(([, body]) => body);
const lastAsk = () => toAi.findLast((a) => a.method === "POST");

const opened = [];
const became = [];
onOpened((m, id) => {
  opened.push([m.text, id]);
  look(id);
});
onBecame((id) => {
  became.push(id);
  look(id);
});
await beginAlone();

/** The PC is on: the page has met it, and keeps its chats. */
async function meet() {
  pc = on();
  await start();
  open().say("whole", { home: home(), chat: null });
  await until(() => Kept.lines.size === 2 && !asked.some(() => false), "the chats are here");
  await settle(5);
}
/** The PC goes off. */
async function off() {
  pc = {};
  open()?.onerror();
  await until(() => Now.phase === "away", "away");
}

// Off screen the page waits for nothing.
after(() => {
  hidden = true;
  for (const fn of [...heard.visibilitychange]) fn();
});

beforeEach(async () => {
  mem.clear();
  for (const id of [...Kept.owns.keys()]) {
    stop(id);
    await Kept.drop(id);
  }
  Kept.forget();
  await Vault.clear();
  await Shelf.clear();
  ai = [];
  hidden = false;
  look(null);
  Object.assign(Now, { phase: "opening", home: null, chat: null, outbox: [], draft: "", gone: false });
  asked.length = toAi.length = opened.length = became.length = 0;
});

test("the device keeps every chat, the files it can read and the keys, and asks again only for what changed", async () => {
  await meet();
  assert.deepEqual([...Kept.lines.values()].map((l) => [l.id, l.turns, l.files]), [["c1", 2, [
    { id: "f1", name: "bills.csv", size: 17, at: 80 }, { id: "f5", name: "notes.docx", size: 17, at: 80 }, { id: "f2", name: "chart.png", size: 17, at: 100 }, { id: "f3", name: "film.mp4", size: 90_000_000, at: 100 }]], ["c2", 2, []]]);
  await until(() => asked.filter(([n]) => n.startsWith("made")).length === 3, "the files");
  await settle(5);
  // Those the answers made too, but not one too big for a phone.
  assert.deepEqual(asked.filter(([n]) => n.startsWith("made")).map(([n]) => n), ["made?chat=c1&file=f1", "made?chat=c1&file=f5", "made?chat=c1&file=f2"]);
  assert.deepEqual((await Shelf.keys("files")).sort(), ["c1/f1/bills.csv", "c1/f2/chart.png", "c1/f5/notes.docx"]);
  assert.equal(Vault.state(), "open");
  // The keys aren't written as they are.
  assert.ok(!JSON.stringify([...mem]).includes("sk-a"));
  asked.length = 0;
  pc.keep = [200, { ...keep(), chats: [{ id: "c1", was: "" }, { id: "c2", was: "another" }] }];
  open().say("home", home({ chats: rows.slice(1) }));
  await until(() => asked.some(([n]) => n === "keep?chat=c2"), "the one that changed");
  await settle(5);
  // One being answered stays as it was.
  assert.deepEqual(asked.map(([n]) => n), ["keep", "keep?chat=c2"]);
  assert.ok(Kept.lines.has("c1"));
});

test("left before the chats settled, the page takes them when it is back", async () => {
  await meet();
  open().say("home", home({ chats: rows.slice(1) }));
  // Off screen when it is time to ask for them.
  hidden = true;
  await new Promise((resolve) => setTimeout(resolve, 1600));
  hidden = false;
  asked.length = 0;
  pc.keep = [200, { ...keep(), chats: [{ id: "c1", was: "" }, { id: "c2", was: "later" }] }];
  open().say("home", home());
  await until(() => asked.some(([n]) => n === "keep?chat=c2"), "the one that changed");
});

test("with the PC off a question goes to Claude, with the chat, its files and Lumo's instructions", async () => {
  await meet();
  await until(async () => (await Shelf.keys("files")).length, "the file");
  await off();
  assert.ok(fromHere());
  look("c1");
  await until(() => Now.chat?.turns.length === 2, "the chat as it is kept");
  ai = [stream(claude("About sixty euros."))];
  send("c1", "And with another plan?");
  assert.deepEqual(Now.outbox, []);
  await until(() => !writes("c1") && Now.chat.turns.length === 4, "the answer");
  const { url, headers, body } = lastAsk();
  assert.equal(url, "https://api.anthropic.com/v1/messages");
  assert.equal(headers["x-api-key"], "sk-a");
  assert.match(body.system[0].text, /^Be Lumo\. Today is .*open_file reads: chart\.png, notes\.docx, bills\.csv\.$/);
  assert.deepEqual(body.messages.map((m) => [m.role, m.content.map((c) => c.text)]), [
    ["user", ["File: bills.csv\n\nMonth;Cost\nJan;71", "File: bills.csv\n\nHow much?\n\n[Attached, for open_file: notes.docx]\n\n[Attached but not readable while the computer is off: gone.pdf]"]],
    ["assistant", ["€636."]], ["user", ["And with another plan?"]]]);
  assert.equal(Now.chat.turns[3].text, "About sixty euros.");
  assert.equal(asked.filter(([n]) => n === "send").length, 0);
  // It is written down: the page may be closed now.
  assert.equal((await Shelf.get("own", "c1")).turns.length, 2);
  assert.equal(Kept.rows(null)[0].id, "c1");
});

test("the PC back, what was said goes in its chat before anything new does", async () => {
  await meet();
  await off();
  look("c1");
  ai = [stream(claude("Sixty."))];
  send("c1", "And then?");
  await until(() => !writes("c1"), "the answer");
  asked.length = 0;
  const order = [];
  pc = on({ merge: () => (order.push("merge"), [200, { chat: "c1" }]), send: (b) => (order.push(b.text), [200, { chat: "c1" }]) });
  await start();
  open().say("whole", { home: home(), chat: { id: "c1", title: "Bills", model: opus, turns: chats.c1.turns, live: null, queued: [] } });
  send("c1", "Thanks");
  await until(() => order.length === 2, "both");
  assert.deepEqual(order, ["merge", "Thanks"]);
  const [body] = posts("merge");
  assert.deepEqual([body.chat, body.from, body.on], ["c1", { turns: 2, at: 100 }, { provider: "anthropic", model: "claude-opus-5-6", picked: false }]);
  assert.deepEqual(body.turns.map((x) => [x.role, x.text]), [["user", "And then?"], ["assistant", "Sixty."]]);
  assert.equal(Kept.owns.size, 0);
  // On screen it stays whole, with nothing twice.
  assert.deepEqual(Now.chat.turns.map((x) => x.text), ["How much?", "€636.", "And then?", "Sixty."]);
  open().say("chat", { ...Now.chat, turns: [...Now.chat.turns] });
  assert.equal(Now.chat.turns.length, 4);
});

test("a file Claude makes stays on the device, opens there, and goes in the chat on the PC", async () => {
  await meet();
  await until(async () => (await Shelf.keys("files")).length > 2, "the files");
  await off();
  look("c1");
  ai = [program("box", ["give_file", { name: "bills.xlsx", data: btoa("one") }], ["give_file", { name: "chart.png", data: btoa("new chart") }]), program("box", ["give_file", { name: "bills.xlsx", data: btoa("two") }]), stream(claude("Done."))];
  send("c1", "Make it an Excel file");
  await until(() => !writes("c1"), "the answer");
  const { text, made } = Now.chat.turns.at(-1);
  // Made twice in one answer, it is one; the chart was in the chat already.
  assert.deepEqual([text, made.map((f) => [f.name, f.kind, f.size])], ["Done.", [["chart.png", "edited", 9], ["bills.xlsx", "created", 3]]]);
  assert.equal(new TextDecoder().decode((await Kept.file("c1", made[1])).bytes), "two");
  assert.equal((await Shelf.keys("files")).filter((k) => k.startsWith("here:")).length, 2);
  // The next question finds the computer as it was left, and the files made on it.
  ai = [program("box", ["open_file", { name: "bills.xlsx" }]), () => (assert.deepEqual(results(), [btoa("two")]), stream(claude("Two.")))];
  send("c1", "What's in it?");
  await until(() => !writes("c1") && Now.chat.turns.at(-1).text === "Two.", "the next answer");
  assert.equal(toAi.at(-2).body.container, "box");
  assert.match(lastAsk().body.system[0].text, /reads: bills\.xlsx, chart\.png, /);
  let n = 0;
  pc = on({ merge: [200, { chat: "c1" }], file: () => [200, { file: `pc${++n}`, name: "x" }] });
  await start();
  open().say("whole", { home: home(), chat: null });
  await until(() => posts("merge").length && !Kept.owns.size, "the PC");
  assert.deepEqual(posts("merge")[0].turns.map((x) => x.made), [undefined, [{ file: "pc1", kind: "edited" }, { file: "pc2", kind: "created" }], undefined, undefined]);
  await settle();
  assert.equal((await Shelf.keys("files")).filter((k) => k.startsWith("here:")).length, 0);
});

test("a chat that went on in both places becomes two, and the page follows its own", async () => {
  await meet();
  await off();
  look("c1");
  ai = [stream(claude("Sixty."))];
  send("c1", "And then?");
  await until(() => !writes("c1"), "the answer");
  let as = "";
  pc = on({ merge: (b) => ((as = b.as), [200, { chat: b.as }]) });
  await start();
  open().say("whole", { home: home(), chat: null });
  await until(() => became.length, "the other id");
  assert.deepEqual(became, [as]);
  assert.notEqual(as, "c1");
  assert.equal(Now.chatId, as);
  assert.equal(Now.chat.turns.at(-1).text, "Sixty.");
});

test("a new chat begins here, and its question without an answer is the PC's when it is back", async () => {
  await meet();
  await off();
  ai = [() => says(401, { error: { message: "invalid x-api-key" } })];
  send(null, "Plan a trip", newDraft());
  await until(() => opened.length && Kept.owns.get(opened[0][1])?.failed, "the refusal");
  const id = opened[0][1];
  assert.equal(Kept.owns.get(id).failed, "Claude doesn't take the devices' key. Check it in Settings on the PC.");
  assert.equal(Now.chat.turns.at(-1).failed, true);
  pc = on({ send: [200, { chat: "new1" }] });
  await start();
  open().say("whole", { home: home(), chat: null });
  assert.equal(Now.gone, false);
  await until(() => posts("send").length, "the question");
  assert.deepEqual([posts("merge").length, posts("send")[0].text, posts("send")[0].provider], [0, "Plan a trip", "anthropic"]);
  await settle();
  assert.deepEqual(opened.at(-1), ["Plan a trip", "new1"]);
});

test("a model that runs on the PC asks who answers, and keeps the PC's for later", async () => {
  await meet();
  await off();
  look("c2");
  await until(() => Now.chat, "the chat");
  send("c2", "In two dimensions?");
  assert.equal(Now.outbox.length, 1);
  assert.equal(toAi.length, 0);
  const by = inPlaceOf(Kept.model("c2"));
  assert.equal(by.name, "Claude Opus 5.6");
  ai = [stream(claude("Pi."))];
  answerHere(Now.outbox[0], by);
  await until(() => !writes("c2"), "the answer");
  assert.deepEqual([Now.outbox.length, Kept.owns.get("c2").picked, Now.chat.model.name], [0, false, "Claude Opus 5.6"]);
  // The next one goes on with it.
  ai = [stream(claude("Four."))];
  send("c2", "And in four?");
  await until(() => !writes("c2") && Now.chat.turns.length === 6, "the next answer");
  pick("c2", { ...opus, effort: "high", effortName: "High" });
  assert.equal(Kept.owns.get("c2").picked, true);
});

test("a message the PC may have had isn't answered twice", async () => {
  await meet();
  look("c1");
  open().say("whole", { home: home(), chat: null });
  pc = {};
  send("c1", "Are you there?");
  await until(() => Now.outbox[0]?.tried, "no answer");
  await off();
  await settle();
  assert.equal(toAi.length, 0);
  assert.equal(Now.outbox.length, 1);
});

test("an answer cut by the connection goes on from there", async () => {
  await meet();
  await off();
  look("c1");
  ai = [stream(claude("The first half of it is he", ""), { cut: true }), stream(claude("here, and the second."))];
  send("c1", "Tell me");
  await until(() => !writes("c1"), "the answer");
  assert.equal(Now.chat.turns.at(-1).text, "The first half of it is here, and the second.");
  const { messages } = lastAsk().body;
  assert.deepEqual(messages.at(-2), { role: "assistant", content: [{ type: "text", text: "The first half of it is" }] });
  assert.match(messages.at(-1).content[0].text, /^Your answer was cut off/);
});

test("the page closed half way, the answer goes on when it opens again", async () => {
  await meet();
  await off();
  look("c1");
  broke = null;
  ai = [stuck("Half of")];
  send("c1", "Tell me");
  await until(() => broke, "half of it");
  hidden = true;
  broke();
  await settle(20);
  assert.equal(toAi.length, 1);
  hidden = false;
  ai = [stream(claude("of an answer."))];
  for (const fn of [...heard.visibilitychange]) fn();
  await until(() => !writes("c1") || toAi.length > 1, "asked again");
  await until(() => !writes("c1"), "the rest");
  assert.equal(Now.chat.turns.at(-1).text, "Half of an answer.");
});

test("Stop keeps what came, and Try again goes on from an answer given up", async () => {
  await meet();
  await off();
  look("c1");
  ai = [stuck("Something")];
  send("c1", "Tell me");
  await until(() => Now.chat.live?.text === "Something", "some of it");
  send("c1", "And this");
  assert.equal(Now.chat.queued.length, 1);
  ai = [() => says(400, { error: { message: "Your credit balance is too low" } })];
  stop("c1");
  assert.deepEqual([Now.chat.turns.at(-2).text, Now.chat.turns.at(-2).stopped], ["Something", true]);
  await until(() => Kept.owns.get("c1").failed, "the refusal");
  assert.equal(Now.chat.turns.at(-1).text, "Claude: Your credit balance is too low");
  ai = [stream(claude("Fine."))];
  again("c1");
  await until(() => !writes("c1"), "the answer");
  assert.equal(Now.chat.turns.at(-1).text, "Fine.");
});

// ── The AIs ───────────────────────────────────────────────────────────────────

/** The device's files, for the programs Claude runs. */
const desk = (has = {}) => {
  const gave = [];
  return { gave, names: Object.keys(has), open: async (name) => (has[name] ? enc.encode(has[name]).buffer : null), give: async (name, bytes) => void gave.push([name, new TextDecoder().decode(bytes)]), given: () => gave.map(([n]) => n) };
};
const question = (extra = {}) => ({ provider: "anthropic", model: "m", effort: "", key: "k", system: "s", said: [{ role: "user", text: "Hi", files: [] }], written: "", id: "", container: "", desk: desk(), ...extra });
const hears = () => {
  const all = { text: "", ids: [], doing: [] };
  return { all, text: (x) => (all.text = x), doing: (x) => all.doing.push(x), id: (x) => all.ids.push(x), container: (x) => (all.container = x), alive() {} };
};
const never = () => new AbortController().signal;

test("Claude: what a model refuses is left out, a pause goes on, a refusal is said", async () => {
  ai = [() => says(400, { error: { message: "output_config.effort: not supported" } }), () => says(400, { error: { message: "max_tokens: too large" } }),
    stream([{ type: "content_block_start", index: 0, content_block: { type: "text", text: "" } }, { type: "content_block_delta", index: 0, delta: { type: "text_delta", text: "I look." } },
      { type: "content_block_start", index: 1, content_block: { type: "server_tool_use", id: "t", name: "web_search", input: {} } },
      { type: "content_block_delta", index: 1, delta: { type: "input_json_delta", partial_json: "{\"query\":" } }, { type: "content_block_delta", index: 1, delta: { type: "input_json_delta", partial_json: "\"x\"}" } },
      { type: "content_block_stop", index: 1 }, { type: "message_delta", delta: { stop_reason: "pause_turn" } }]),
    stream(claude(" Found it."))];
  const h = hears();
  assert.equal(await answer(question({ effort: "high" }), h, never()), "I look. Found it.");
  assert.ok(h.all.doing.includes("Searching the web"));
  assert.deepEqual([lastAsk().body.output_config, lastAsk().body.max_tokens], [undefined, 8192]);
  assert.deepEqual(lastAsk().body.messages.at(-1).content[1], { type: "server_tool_use", id: "t", name: "web_search", input: { query: "x" } });
  ai = [stream([{ type: "message_delta", delta: { stop_reason: "refusal" } }])];
  await assert.rejects(answer(question(), hears(), never()), (e) => e instanceof Declined && e.message === "Claude declined this one.");
  ai = [stream([{ type: "message_start" }])];
  await assert.rejects(answer(question(), hears(), never()), Lost);
});

/** Claude runs a program that calls the page's tools, and waits for what they say. */
const program = (container, ...calls) => stream([
  { type: "message_start", message: { container: null } },
  { type: "content_block_start", index: 0, content_block: { type: "server_tool_use", id: "s1", name: "code_execution", input: {} } },
  { type: "content_block_delta", index: 0, delta: { type: "input_json_delta", partial_json: "{\"code\":\"…\"}" } }, { type: "content_block_stop", index: 0 },
  ...calls.flatMap(([name, input, caller = "code_execution_20260120"], i) => [
    { type: "content_block_start", index: i + 1, content_block: { type: "tool_use", id: `t${i}`, name, input, caller: { type: caller, tool_id: "s1" } } }, { type: "content_block_stop", index: i + 1 }]),
  { type: "message_delta", delta: { stop_reason: "tool_use", container: { id: container, expires_at: "2027" } } }]);
const results = () => lastAsk().body.messages.at(-1).content.map((c) => c.content);

test("Claude's programs open the chat's files and give new ones, without the model reading them", async () => {
  const d = desk({ "sales.xlsx": "sheet" });
  const h = hears();
  ai = [program("box1", ["open_file", { name: "sales.xlsx" }], ["open_file", { name: "no.txt" }], ["open_file", { name: "sales.xlsx" }, "direct"]),
    () => (assert.deepEqual(results(), [btoa("sheet"), "error: no file called no.txt. There are: sales.xlsx", "error: call open_file from Python, in code_execution"]),
      program("box1", ["give_file", { name: "../out/chart?.png", data: btoa("a picture") }], ["give_file", { name: "b.txt", data: "%%" }], ["rm", {}])),
    () => (assert.deepEqual(results(), ["ok", "error: data has to be the whole file in base64", "error: there is no such tool"]), stream(claude("Here it is.")))];
  toAi.length = 0;
  assert.equal(await answer(question({ desk: d }), h, never()), "Here it is.");
  assert.deepEqual(d.gave, [["chart_.png", "a picture"]]);
  assert.ok(h.all.doing.includes("Running a command"));
  assert.equal(h.all.container, "box1");
  // The first asks for a computer, the others go on in the same one; the code there wants nothing but the results.
  assert.deepEqual(toAi.map((a) => a.body.container), [undefined, "box1", "box1"]);
  const { messages, tools, system } = lastAsk().body;
  assert.deepEqual(messages.map((m) => [m.role, m.content.map((c) => c.type)]), [["user", ["text"]],
    ["assistant", ["server_tool_use", "tool_use", "tool_use", "tool_use"]], ["user", ["tool_result", "tool_result", "tool_result"]],
    ["assistant", ["server_tool_use", "tool_use", "tool_use", "tool_use"]], ["user", ["tool_result", "tool_result", "tool_result"]]]);
  // With the web search the computer costs nothing.
  assert.deepEqual(tools.map((x) => x.name), ["web_search", "code_execution", "give_file", "open_file"]);
  assert.equal(new Set(toAi.map((a) => a.body.system[0].text)).size, 1);
  assert.match(system[0].text, /sales\.xlsx/);
});

test("a file too big doesn't pass, nor too many of them, and a file alone is an answer", async () => {
  const big = btoa("x".repeat(9 * 1024 * 1024));
  const d = desk();
  ai = [program("b", ["give_file", { name: "a", data: btoa("x".repeat(11 * 1024 * 1024)) }], ["give_file", { name: "b", data: big }], ["give_file", { name: "c", data: big }], ["give_file", { name: "d", data: big }]),
    () => (assert.deepEqual(results(), ["error: 10 MB at most for one file", "ok", "ok", "error: 18 MB at most for all the files of one answer"]), stream([{ type: "message_delta", delta: { stop_reason: "end_turn" } }]))];
  assert.equal(await answer(question({ desk: d }), hears(), never()), "");
  assert.deepEqual(d.given(), ["b", "c"]);
  assert.deepEqual(["C:\\a\\b.txt", " .. ", "x/", undefined, `${"n".repeat(200)}.xlsx`].map((n) => plainName(n).length > 30 ? plainName(n).slice(-7) : plainName(n)), ["b.txt", "file", "file", "file", "nn.xlsx"]);
});

test("a computer that is gone, or that a model can't have, doesn't stop the answer", async () => {
  const q = { container: "old", said: [{ role: "user", text: "Hi", files: [], shut: ["a.xlsx"] }] };
  ai = [() => says(404, { error: { message: "Container old not found" } }), () => says(400, { error: { message: "tools.1: code_execution_20260120 is not supported" } }), stream(claude("Fine."))];
  const h = hears();
  toAi.length = 0;
  assert.equal(await answer(question(q), h, never()), "Fine.");
  assert.equal(h.all.container, "");
  const { container, tools, system, messages } = lastAsk().body;
  assert.deepEqual([container, tools.map((x) => x.name), system[0].text], [undefined, ["web_search"], "s"]);
  assert.match(toAi[0].body.messages[0].content[0].text, /for open_file: a\.xlsx/);
  assert.match(messages[0].content[0].text, /not readable while the computer is off: a\.xlsx/);
  // Half way, what it was doing there is lost: asked again from what is written.
  ai = [program("b", ["give_file", { name: "a", data: btoa("a") }]), () => says(400, { error: { message: "container expired" } })];
  await assert.rejects(answer(question(), hears(), never()), Lost);
});

test("Google goes on by itself: a broken answer is asked for by its name, then forgotten there", async () => {
  ai = [stream([{ event_type: "interaction.created", interaction: { id: "i1", status: "in_progress" } }, { event_type: "step.delta", delta: { type: "text", text: "Half" } }], { cut: true })];
  const h = hears();
  await assert.rejects(answer(question({ provider: "google", effort: "max" }), h, never()), Lost);
  assert.deepEqual(h.all.ids, ["i1"]);
  const { body } = lastAsk();
  assert.deepEqual([body.background, body.store, body.generation_config, body.input[0].type], [true, true, { thinking_level: "high" }, "user_input"]);
  toAi.length = 0;
  ai = [says(200, { id: "i1", status: "completed", steps: [{ type: "thought" }, { type: "model_output", content: [{ type: "text", text: "Half and half." }] }] })];
  assert.equal(await answer(question({ provider: "google", id: "i1", written: "Half" }), h, never()), "Half and half.");
  await settle();
  assert.deepEqual(toAi.map((a) => [a.method, a.url.split("/").pop()]), [["GET", "i1"], ["DELETE", "i1"]]);
});

test("a Google model that can't go on by itself is asked the plain way", async () => {
  ai = [() => says(400, { error: { message: "This model does not support background interactions." } }),
    stream([{ candidates: [{ content: { parts: [{ text: "Hmm", thought: true }, { text: "Yes" }] } }] }, { candidates: [{ content: { parts: [{ text: "." }] }, finishReason: "STOP" }] }])];
  assert.equal(await answer(question({ provider: "google", model: "gemini-4" }), hears(), never()), "Yes.");
  assert.match(lastAsk().url, /models\/gemini-4:streamGenerateContent\?alt=sse$/);
});

test("a cut answer goes back without its broken end", () => {
  assert.equal(unbroken("One two thr"), "One two ");
  assert.equal(unbroken("One two "), "One two ");
  assert.equal(unbroken("See:\n```js\nlet a = 1;\nlet b"), "See:\n```js\nlet a = 1;\n");
  assert.equal(unbroken("一".repeat(50)), "一".repeat(50));
});

test("the turns go one each, a summary in place of what it sums up", () => {
  const own = { from: { turns: 4, at: 1 }, turns: [{ role: "user", text: "a", at: 1 }, { role: "user", text: "b", at: 2 }] };
  const chat = { id: "c", title: "", at: 1, model: opus, compact: { upto: 2, summary: "Before." }, turns: ["1", "2", "3", "4", "5"].map((text, i) => ({ role: i % 2 ? "assistant" : "user", text })) };
  assert.deepEqual(turnsOf("c", chat, own).map((x) => x.text), ["Summary of our conversation so far, written when it was compacted:\n\nBefore.", "Understood. I'll continue from this summary.", "3", "4", "a\n\nb"]);
  const { said, asked } = settled([{ role: "user", text: "a", at: 1 }, { role: "user", text: "b", at: 2 }, { role: "assistant", text: "c", at: 3 }, { role: "user", text: "d", at: 4 }]);
  assert.deepEqual([said.map((x) => x.text), asked.text], [["a\n\nb", "c"], "d"]);
  assert.deepEqual(["a.JPG", "b.pdf", "c.py", "d.docx", "e"].map(typeOf), ["image/jpeg", "application/pdf", "text/plain", null, null]);
});

test("turned off on the PC, nothing of it stays here", async () => {
  await meet();
  pc = on({ hello: [200, { paired: true, secure: true, alone: false, lang: "en" }] });
  await start();
  open().say("whole", { home: home(), chat: null });
  await until(() => Vault.state() === "none", "forgotten");
  await settle();
  assert.deepEqual([Kept.lines.size, await Shelf.keys("chats"), await Shelf.keys("files"), await Shelf.keys("facts")], [0, [], [], []]);
  assert.equal(Keep.known().pc, "");
});

test("with Face ID on, the keys open only with the passkey, and new ones still come in", async () => {
  const prf = new Uint8Array(32).fill(7).buffer;
  let yes = true;
  const made = { rawId: new ArrayBuffer(4), getClientExtensionResults: () => ({ prf: { enabled: true } }) };
  Object.defineProperty(navigator, "credentials", { configurable: true, value: {
    create: async () => made,
    get: async () => {
      if (!yes) throw new DOMException("no", "NotAllowedError");
      return { getClientExtensionResults: () => ({ prf: { results: { first: prf } } }) };
    },
  } });
  await Vault.put({ keys: { anthropic: "one" }, system: "s" }, true);
  // Nothing is written until there is something to close it with.
  assert.deepEqual([Vault.state(), await Shelf.keys("facts")], ["unset", []]);
  await Vault.setUp();
  assert.equal(Vault.state(), "open");
  await Vault.load();
  assert.deepEqual([Vault.state(), Vault.secrets(), Vault.has("anthropic")], ["locked", null, true]);
  yes = false;
  await assert.rejects(Vault.unlock());
  assert.equal(Vault.state(), "locked");
  yes = true;
  await Vault.unlock();
  assert.equal(Vault.secrets().keys.anthropic, "one");
  // The page opened with the PC on: nobody is asked, and the new key is closed all the same.
  await Vault.load();
  await Vault.put({ keys: { anthropic: "two" }, system: "s" }, true);
  await Vault.load();
  assert.equal(Vault.state(), "locked");
  await Vault.unlock();
  assert.equal(Vault.secrets().keys.anthropic, "two");
  // Turned off again, the page opens them by itself.
  await Vault.put({ keys: { anthropic: "three" }, system: "s" }, false);
  await Vault.load();
  assert.equal(Vault.secrets().keys.anthropic, "three");
});

test("with the PC off its chats are looked through whole, and a file opens as it was kept", async () => {
  await meet();
  await until(async () => (await Shelf.keys("files")).length === 3, "the files");
  await off();
  look("c1");
  await until(() => Now.chat?.turns.length === 2, "the chat");
  // The same names as with the PC on, and nothing to ask again with.
  assert.deepEqual(Now.chat.turns[1].made.map((f) => f.id), ["f2", "f3", "f4"]);
  assert.ok(Now.chat.turns.every((turn) => turn.id === undefined));
  assert.equal(new TextDecoder().decode((await Kept.file("c1", { id: "f1", name: "bills.csv" })).bytes), "Month;Cost\nJan;71");
  assert.equal(await Kept.file("c1", { id: "f3", name: "film.mp4" }), undefined);
  ai = [stream(claude("Sixty euros."))];
  send("c1", "And gas?");
  await until(() => Kept.owns.get("c1")?.turns.length === 2, "the answer");
  assert.deepEqual((await Kept.said()).find((c) => c.id === "c1").turns.map((turn) => turn.text), ["How much?", "€636.", "And gas?", "Sixty euros."]);
});

test("a file made again comes again, and only it", async () => {
  await meet();
  await until(async () => (await Shelf.keys("files")).length === 3, "the files");
  asked.length = 0;
  const [first, last] = chats.c1.turns;
  pc["keep?chat=c1"] = [200, { ...chats.c1, at: 120, turns: [first, last, { role: "user", text: "Again", at: 110 }, { role: "assistant", text: "Done.", at: 120, made: [last.made[0]] }] }];
  pc.keep = [200, { ...keep(), chats: [{ id: "c1", was: "120" }, { id: "c2", was: "90" }] }];
  open().say("home", home({ chats: rows.slice(1) }));
  await until(() => asked.some(([n]) => n.startsWith("made")), "the file");
  await settle(5);
  assert.deepEqual(asked.filter(([n]) => n.startsWith("made")).map(([n]) => n), ["made?chat=c1&file=f2"]);
});
