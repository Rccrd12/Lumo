// The keyboard of an iPhone, on the page of the other devices: a tap that
// brought none asks again in a way iOS hears, and what happened is told to the
// PC. iOS's own rules are WebKit's (WebPage.cpp, WKContentViewInteraction.mm).

import { beforeEach, test } from "node:test";
import assert from "node:assert/strict";
import { installFakeDom } from "./fakedom.mjs";

installFakeDom();
Object.defineProperty(globalThis, "navigator", { value: { userAgent: "Mozilla/5.0 (iPhone; CPU iPhone OS 26_0 like Mac OS X)", maxTouchPoints: 5 }, configurable: true });
globalThis.localStorage = { getItem: () => null, setItem() {}, removeItem() {} };
globalThis.window ??= globalThis;
window.addEventListener ??= () => {};
globalThis.matchMedia = () => ({ matches: true, addEventListener() {} });
const root = document.createElement("html");
document.documentElement = root;

/** What the page asked the PC. */
const asked = [];
globalThis.fetch = async (path, init) => {
  asked.push([path, JSON.parse(init.body)]);
  return { status: 200, text: async () => "{}" };
};

/** What iOS hears of the cursor: a field that had it a moment ago, with its keyboard believed up, says nothing. */
let ios;
const make = document.createElement;
document.createElement = (tag) => {
  const el = make(tag);
  if (tag !== "input" && tag !== "textarea") return el;
  el.focus = () => {
    if (document.activeElement === el) return;
    document.activeElement?.blur?.();
    document.activeElement = el;
    const same = ios.last === el && ios.shows;
    ios.last = null;
    if (same) return void ios.heard.push("nothing");
    ios.cursor = el;
    el.fire?.("focus");
  };
  el.blur = () => {
    if (document.activeElement !== el) return;
    document.activeElement = null;
    ios.cursor = null;
    ios.last = el;
    ios.left = el;
  };
  return el;
};
/** The page's turn is over: iOS is told where the cursor is now. */
const turn = () => {
  if (ios.cursor) (ios.heard.push(ios.cursor.tagName), (ios.shows = true));
  else if (ios.left && ios.last) (ios.heard.push("gone"), (ios.shows = false));
  ios.cursor = ios.last = ios.left = null;
};

const { field } = await import("../src/remote/ui.ts");
const { askKeys, clearBar, Hold } = await import("../src/remote/bar.ts");
const { came, left, step, tapped } = await import("../src/remote/story.ts");

beforeEach(() => {
  ios = { heard: [], cursor: null, last: null, left: null, shows: false };
  document.activeElement = null;
  root.className = "";
  asked.length = 0;
  Hold.on = false;
  Hold.over = () => {};
  left();
});

/** The field of a chat, and where one writes in it. */
function written() {
  const { el } = field({ send() {} });
  const [a] = el.find("textarea");
  el.contains = (node) => [...el.walk()].includes(node);
  a.closest = () => null;
  return { el, a };
}
const finger = (target, y = 0) => ({ target, timeStamp: performance.now(), touches: [{ identifier: 1, clientX: 0, clientY: y, target }], changedTouches: [{ identifier: 1, clientX: 0, clientY: y, target }], preventDefault() {} });
const down = (el, target) => el.fire("touchstart", finger(target));
const up = (el, target, y) => el.fire("touchend", finger(target, y));

test("the cursor taken away and given back at once isn't heard, by way of another field it is", () => {
  const a = document.createElement("textarea");
  a.focus();
  turn();
  a.blur();
  a.focus();
  turn();
  assert.deepEqual(ios.heard, ["TEXTAREA", "nothing"], "what the page did before");
  askKeys(a);
  turn();
  assert.deepEqual(ios.heard.slice(2), ["TEXTAREA"]);
  assert.equal(document.activeElement, a);
  assert.equal(document.body.children.length, 0, "nothing stays on the page");
});

test("a tap on a field with the cursor and no keyboard asks again, and the page keeps its size meanwhile", async () => {
  const { el, a } = written();
  down(el, a);
  up(el, a);
  turn();
  assert.deepEqual(ios.heard, ["TEXTAREA"]);
  // Its keyboard is up: a tap says where to write, and nothing else.
  down(el, a);
  up(el, a);
  turn();
  assert.deepEqual([ios.heard.length, Hold.on], [1, false]);

  root.classList.add("no-keys");
  await new Promise((resolve) => setTimeout(resolve, 520));
  let over = 0;
  Hold.over = () => (over += 1);
  down(el, a);
  turn();
  assert.deepEqual([ios.heard.at(-1), Hold.on, over], ["gone", true, 0]);
  up(el, a);
  turn();
  assert.deepEqual([ios.heard.at(-1), document.activeElement === a, Hold.on, over], ["TEXTAREA", true, false, 1]);
});

test("a tap that asks again and becomes something else lets the page go", async () => {
  const { el, a } = written();
  a.focus();
  root.classList.add("no-keys");
  for (const ends of [() => up(el, a, 60), () => el.fire("touchcancel", finger(a, 60)), () => el.fire("touchstart", { ...finger(a), touches: [1, 2].map((identifier) => ({ identifier, clientX: 0, clientY: 0, target: a })) })]) {
    a.focus();
    await new Promise((resolve) => setTimeout(resolve, 520));
    down(el, a);
    assert.equal(Hold.on, true);
    ends();
    assert.deepEqual([Hold.on, document.activeElement], [false, null]);
  }
});

test("a tap iOS takes back for its line at the foot of the screen is a tap, its swipe isn't", () => {
  const { el, a } = written();
  const lost = (target, y, held = 0) => {
    down(el, target);
    el.fire("touchcancel", { ...finger(target, y), timeStamp: performance.now() + held });
    turn();
    return document.activeElement === a;
  };
  el.contains = () => true;
  el.closest = () => null;
  const button = { closest: () => button };
  assert.equal(lost(el, -40), false, "the app going away");
  assert.equal(lost(el, 0, 700), false, "a finger that stays");
  assert.equal(lost(button, 0), false, "beside the field's own buttons");
  assert.deepEqual(ios.heard, []);
  assert.equal(lost(el, 3), true);
  assert.deepEqual(ios.heard, ["TEXTAREA"]);
});

test("back from another app what iOS still holds goes before the keyboard is asked", () => {
  const { el, a } = written();
  root.classList.add("unsettled");
  down(el, a);
  turn();
  assert.deepEqual(ios.heard, ["gone"]);
  up(el, a);
  turn();
  assert.deepEqual(ios.heard, ["gone", "TEXTAREA"]);
});

test("a keyboard that doesn't come is told to the PC, one that comes isn't", (c) => {
  c.mock.timers.enable({ apis: ["setTimeout"] });
  let now = 1000;
  c.mock.method(performance, "now", () => now);
  const pass = (ms) => {
    now += ms;
    c.mock.timers.tick(ms);
  };
  step("shown");
  pass(400);
  tapped();
  pass(300);
  came();
  // Long enough to be another story.
  pass(13_000);
  assert.deepEqual(asked, []);

  step("sight 852/852");
  tapped();
  step("down textarea");
  pass(742);
  step("sight 852/852");
  step("retry");
  pass(2000);
  // A second tap is of the same story.
  tapped();
  pass(300);
  came();
  assert.deepEqual(asked.splice(0), [["/api/keys", { text: "after 3042: 0 sight 852/852, 0 down textarea, 742 retry" }]]);

  tapped();
  pass(8000);
  assert.match(asked[0][1].text, /^never: /);
  assert.ok(asked[0][1].text.length < 1000);
});
