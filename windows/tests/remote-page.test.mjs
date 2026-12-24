// The page on another device (src/remote/): its link with the PC, the
// messages that wait for it, what it keeps, its addresses, and the QR code
// Settings shows for it.

import { beforeEach, test } from "node:test";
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
window.addEventListener ??= () => {};
document.addEventListener ??= () => {};
Object.defineProperty(document, "hidden", { value: false, configurable: true });

/** What the PC answers, by path; missing: it doesn't answer at all. */
let pc = {};
const asked = [];
globalThis.fetch = async (path, init = {}) => {
  const name = path.replace("/api/", "");
  const body = init.body ? JSON.parse(init.body) : undefined;
  asked.push([name, body]);
  const says = pc[name.split("?")[0]];
  if (!says) throw new TypeError("Failed to fetch");
  const [status, value] = typeof says === "function" ? says(body) : says;
  return { status, text: async () => JSON.stringify(value) };
};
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
const { look, newDraft, Now, onOpened, send, start, takeBack } = await import("../src/remote/link.ts");
const { routeOf } = await import("../src/remote/route.ts");
const { qrModules } = await import("../src/core/qr.ts");

const flush = async () => {
  for (let i = 0; i < 10; i++) await new Promise((resolve) => setImmediate(resolve));
};
const model = { provider: "claude", model: "m", name: "M", color: "#fff" };
const home = (extra = {}) => ({ requests: [], working: [], chats: [], model, ...extra });
const chat = (extra = {}) => ({ id: "c1", title: "Bills", model, turns: [], live: null, queued: [], ...extra });
const hello = (extra = {}) => [200, { paired: true, secure: true, lang: "en", user: "Ada", pc: "PC", answers: true, ...extra }];
const open = () => streams.findLast((s) => !s.closed);
const messages = () => asked.filter(([name]) => name === "send").map(([, body]) => body);

const opened = [];
onOpened((m, id) => opened.push([m.text, id]));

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
  assert.deepEqual(routeOf("#/request/r1"), { name: "request", id: "r1" });
  assert.deepEqual(routeOf("#/chat/%E0%A4%A"), { name: "home" });
  assert.deepEqual(routeOf("#/chat/"), { name: "home" });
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
