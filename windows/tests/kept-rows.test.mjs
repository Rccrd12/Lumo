// A long chat stays quick: the log drawn again keeps the rows that have not
// changed (views/kept-rows.ts), the ones out of sight are not laid out
// (styles/05-chat.css), and the wheel glides on past those that take their
// real height as they come near (views/dom.ts).

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { installFakeDom } from "./fakedom.mjs";
import "./tauri.mjs";

installFakeDom();

const { KeptRows, keeps, setChildren } = await import("../src/views/kept-rows.ts");
const messages = await import("../src/views/chat-messages.ts");
const { gentleWheel, h } = await import("../src/views/dom.ts");
const { State } = await import("../src/core/state.ts");

const ask = { id: 1, role: "user", content: "How are you?", at: 1000 };
const answer = { id: 2, role: "assistant", content: "Fine, **thanks**.", at: 2000 };
const opts = { chat: "c", scope: "c:0" };

/** One drawing of the log. */
function draw(kept, list, o = opts) {
  messages.setSentTimes([]);
  const rows = list.map((m) => kept.row(m, o));
  kept.drawn();
  return rows;
}

test("a message that has not changed keeps its row, with its time still refreshed", () => {
  const kept = new KeptRows();
  const first = draw(kept, [ask, answer]);
  const times = messages.sentTimes.length;
  assert.equal(times, 2);
  const again = draw(kept, [ask, answer]);
  assert.equal(again[0], first[0]);
  assert.equal(again[1], first[1]);
  assert.equal(messages.sentTimes.length, times);
});

test("a message, how it shows or a setting it follows changing makes a new row", () => {
  const kept = new KeptRows();
  const [row] = draw(kept, [answer]);
  const [edited] = draw(kept, [{ ...answer, content: "Not so well." }]);
  assert.notEqual(edited, row);
  const [faded] = draw(kept, [{ ...answer, content: "Not so well." }], { ...opts, dropped: true });
  assert.notEqual(faded, edited);
  assert.match(faded.className, /dropped/);
  const settings = State.settings;
  State.settings = { ...settings, chatTokenSpeed: settings.chatTokenSpeed === false };
  try {
    assert.notEqual(draw(kept, [{ ...answer, content: "Not so well." }], { ...opts, dropped: true })[0], faded);
  } finally {
    State.settings = settings;
  }
});

test("a row gone from the log is let go", () => {
  const kept = new KeptRows();
  const [row] = draw(kept, [answer]);
  draw(kept, [ask]);
  assert.notEqual(draw(kept, [answer])[0], row);
});

test("what depends on more than the message is always drawn again", () => {
  assert.equal(keeps(answer, opts), true);
  assert.equal(keeps(answer, { ...opts, onRetry() {} }), false);
  assert.equal(keeps(answer, { ...opts, workshop: true }), false);
  assert.equal(keeps({ ...answer, failed: true }, opts), false);
  assert.equal(keeps({ ...ask, midTurn: true }, opts), false);
  assert.equal(keeps({ ...answer, files: [{ path: "a.txt" }] }, opts), false);
  assert.equal(keeps({ ...answer, content: "To do:\n\n- [ ] milk" }, opts), false);
  assert.equal(keeps({ ...answer, content: "```lumo-chart\n{}\n```" }, opts), false);
  assert.equal(keeps({ ...answer, content: "```js\nlet a;\n```" }, opts), true);
});

test("the log's children: what stays is not moved, what is new goes in its place", () => {
  const log = h("div");
  const [a, b, c, d, dots] = ["a", "b", "c", "d", "dots"].map((text) => h("div", { text }));
  log.append(a, b, c, dots);
  const moved = [];
  const insert = log.insertBefore.bind(log);
  log.insertBefore = (node, ref) => {
    moved.push(node);
    return insert(node, ref);
  };
  setChildren(log, [a, c, d]);
  assert.deepEqual(log.children, [a, c, d]);
  assert.deepEqual(moved, [d]);
});

test("a row out of sight is not laid out, and the mouse over a row never changes how it is", () => {
  const css = readFileSync(new URL("../src/styles/05-chat.css", import.meta.url), "utf8");
  const rule = css.slice(css.indexOf(".chat-log > .chat-row {"));
  // Switched off under the mouse and on again as it left, a row took a guessed
  // height for a frame: near the end the log jumped from one row to the other for good.
  for (const [, selector, body] of css.replace(/\/\*[^]*?\*\//g, "").matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    if (/:hover|:focus/.test(selector)) assert.doesNotMatch(body, /content-visibility|contain/, selector.trim());
  }
  assert.match(rule, /^[^}]*content-visibility: auto;/);
  // Without it the log's column squeezes the rows out of sight to nothing.
  assert.match(rule, /^[^}]*flex-shrink: 0;/);
  assert.match(rule, /^[^}]*var\(--row-h, /);
  const tall = (content) => parseInt(new KeptRows().row({ ...answer, content }, opts).style["--row-h"], 10);
  assert.ok(tall("word ".repeat(400)) > 3 * tall("word"));
});

test("the wheel glides on when a row above takes its real height, and stops when the list is moved", () => {
  const frames = [];
  const raf = globalThis.requestAnimationFrame;
  globalThis.requestAnimationFrame = (fn) => frames.push(fn);
  const run = (n = 100) => {
    for (; n > 0 && frames.length; n--) frames.shift()();
  };
  const glide = () => {
    const el = h("div");
    Object.assign(el, { scrollTop: 5000, scrollHeight: 10000, clientHeight: 300 });
    gentleWheel(el);
    for (const fn of [el.listeners.get("wheel")].flat()) fn({ deltaY: -120, deltaMode: 0, target: null, preventDefault() {} });
    return el;
  };
  try {
    const still = glide();
    run();
    const share = 5000 - still.scrollTop;
    assert.ok(share > 0);
    const grown = glide();
    run(2);
    grown.scrollTop += 200;
    grown.scrollHeight += 200;
    run();
    assert.ok(Math.abs(grown.scrollTop - (5200 - share)) < 1);
    const moved = glide();
    run(2);
    moved.scrollTop = 900;
    run();
    assert.equal(moved.scrollTop, 900);
  } finally {
    globalThis.requestAnimationFrame = raf;
  }
});
