// The Listening panel's form (src/views/listening.ts): Start pressed twice, or
// Enter after a click, is one watch.

import { test } from "node:test";
import assert from "node:assert/strict";
import { installFakeDom } from "./fakedom.mjs";
import { internals } from "./tauri.mjs";

installFakeDom();

const { State, DEFAULT_SETTINGS } = await import("../src/core/state.ts");
const { buildListeningPanel } = await import("../src/views/listening.ts");

const flush = () => new Promise((r) => setTimeout(r, 0));

test("Start pressed again while the first press is at work starts nothing more", async () => {
  State.settings = { ...DEFAULT_SETTINGS };
  State.listening = [];
  const asked = [];
  let answer;
  const plain = internals.invoke;
  internals.invoke = async (cmd, args) => {
    if (cmd !== "listen_add") return plain(cmd, args);
    asked.push(args);
    return new Promise((r) => { answer = r; });
  };
  try {
    const panel = buildListeningPanel({ activeChat: () => "c1", goToChat() {}, close() {}, openWorkshop() {}, openPills() {} });
    panel.opened();
    const [cards] = panel.el.find(".listen-cards");
    cards.children.at(-1).fire("click");
    panel.el.find(".listen-catalog-grid")[0].children[0].fire("click");
    const [target] = panel.el.find(".listen-input");
    const [start] = panel.el.find(".listen-add");
    target.value = "not a pull request";
    start.fire("click");
    await flush();
    assert.equal(asked.length, 0);

    // A wrong one leaves Start free for the next.
    target.value = "owner/repo#12";
    start.fire("click");
    start.fire("click");
    target.fire("keydown", { key: "Enter" });
    await flush();
    assert.equal(asked.length, 1);

    // It failed: the form is still there, to try again.
    answer(null);
    await flush();
    start.fire("click");
    await flush();
    assert.equal(asked.length, 2);
  } finally {
    internals.invoke = plain;
  }
});
