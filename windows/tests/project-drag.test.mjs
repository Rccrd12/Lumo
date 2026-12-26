// The projects' list (src/views/projects.ts): a card dragged to its place
// opens nothing, and the click after that opens its project.

import { test } from "node:test";
import assert from "node:assert/strict";
import { installFakeDom } from "./fakedom.mjs";

installFakeDom();

const { buildProjectList } = await import("../src/views/projects.ts");

const MODEL = { provider: "anthropic", model: "claude-opus-5-5" };
const project = (id) => ({ id, title: id, icon: "", color: "", goal: "", updated: 1, state: "idle", working: 0, asking: null, planDone: 0, planTotal: 0, coordinator: MODEL, thread: MODEL });

/** The list's first card, as a browser has it: listeners that can go, those of the capture phase first. */
function firstCard(opened) {
  const page = buildProjectList([project("p1"), project("p2")], {
    open: (id) => opened.push(id), create() {}, back() {}, settings() {}, rename: async () => null, remove() {}, reorder() {},
  });
  page.getBoundingClientRect = () => ({ top: 0, bottom: 500 });
  const cards = page.find(".pj-card");
  cards.forEach((c, i) => Object.assign(c, { offsetTop: i * 68, offsetHeight: 60 }));
  const card = cards[0];
  const added = [...card.listeners].flatMap(([type, fns]) => fns.map((fn) => ({ type, fn })));
  card.addEventListener = (type, fn, opts) => added.push({ type, fn, ...opts });
  card.removeEventListener = (type, fn) => {
    const at = added.findIndex((l) => l.type === type && l.fn === fn);
    if (at >= 0) added.splice(at, 1);
  };
  card.setPointerCapture = () => {};
  const fire = (type, extra = {}) => {
    let stopped = false;
    const event = { type, button: 0, pointerId: 1, target: card, preventDefault() {}, stopPropagation() {}, stopImmediatePropagation() { stopped = true; }, ...extra };
    for (const l of added.filter((x) => x.type === type).sort((a, b) => Number(!!b.capture) - Number(!!a.capture))) {
      if (l.once) card.removeEventListener(type, l.fn);
      l.fn(event);
      if (stopped) return;
    }
  };
  return fire;
}

const drag = (fire) => {
  fire("pointerdown", { clientY: 10 });
  fire("pointermove", { clientY: 30 });
};
const later = () => new Promise((r) => setTimeout(r, 5));

test("the click that ends a drag opens nothing, the next one does", async () => {
  const opened = [];
  const fire = firstCard(opened);
  drag(fire);
  fire("pointerup");
  fire("click");
  assert.equal(opened.length, 0);
  await later();
  fire("click");
  assert.equal(opened.length, 1);
});

test("a drag that ends with no click of its own doesn't eat the next one", async () => {
  for (const end of ["pointercancel", "pointerup"]) {
    const opened = [];
    const fire = firstCard(opened);
    drag(fire);
    fire(end);
    await later();
    fire("click");
    assert.equal(opened.length, 1, end);
  }
});
