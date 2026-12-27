// Settings → Security, under computer use: the model that plans the work on
// the screen and the one that carries it out (src/settings/computer-models.ts),
// each picked from a menu like the projects' one; none picked, the chat's own.

import { beforeEach, test } from "node:test";
import assert from "node:assert/strict";
import { installFakeDom } from "./fakedom.mjs";
import { internals, sent, calls } from "./tauri.mjs";

installFakeDom();
document.removeEventListener = () => {};
// The menu is placed in the window: no bar on top, room below.
document.querySelector = () => null;
globalThis.innerHeight = 900;
globalThis.addEventListener ??= () => {};
globalThis.removeEventListener ??= () => {};
const { computerModelRows, isFast, pickName, placeMenu } = await import("../src/settings/computer-models.ts");
const store = await import("../src/settings/store.ts");
const { DEFAULT_SETTINGS } = await import("../src/core/state.ts");

const LISTED = [
  { id: "default", label: "Default" },
  { id: "claude-opus-5-5", label: "Opus 5.5" },
  { id: "claude-haiku-5-5", label: "Haiku 5.5" },
];
const plainInvoke = internals.invoke;
let setUp = ["claude-code", "google", "codex", "antigravity-cli"];
// Set up: Claude Code, Google with its key, Codex, and Antigravity CLI, which can't take a part.
const GOOGLE = [{ id: "gemini-3.8-flash", label: "gemini-3.8-flash", reasoning: ["low", "high"] }];
const CODEX = [{ id: "gpt-5.5-codex", label: "GPT-5.5 Codex" }];
internals.invoke = async (cmd, args) => {
  const result = await plainInvoke(cmd, args);
  if (cmd === "chat_providers") return setUp;
  if (cmd === "chat_models") return args.provider === "google" ? GOOGLE : args.provider === "codex" ? CODEX : LISTED;
  return result;
};
const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

beforeEach(() => {
  calls.length = 0;
  store.setSettings({ ...DEFAULT_SETTINGS, chatProvider: "claude-code", chatComputerUse: true });
});

const label = (row) => row.find(".setting-label")[0].textContent;
const shows = (row) => row.find(".cm-main")[0].find("B")[0].textContent;

test("none picked: the chat's model plans, and the one that plans carries out", async () => {
  const [plans, carries] = computerModelRows();
  assert.deepEqual([label(plans), label(carries)], ["Plans", "Carries out"]);
  await flush();
  assert.deepEqual([shows(plans), shows(carries)], ["The chat's model", "The one that plans"]);
  assert.ok(plans.classList.contains("setting-under"), "under computer use");
  assert.equal(pickName("computerPlanner", { provider: "claude-code", model: "claude-opus-5-5", effort: "" }), "Opus 5.5");
});

test("a model and its effort picked from the menu, then back to none", async () => {
  const [, carries] = computerModelRows();
  await flush();
  carries.find(".cm-field")[0].fire("click");
  const menu = carries.find(".cm-pop")[0];
  assert.ok(menu, "the menu opens under the field");
  await flush();
  // Claude Code's own models, not its "Default", after the chat's choice; then
  // each provider Lumo runs itself, Codex too, never Antigravity CLI.
  const names = () => menu.find(".cm-opt-name").map((n) => n.textContent);
  await flush();
  assert.deepEqual(names(), ["The one that plans", "Opus 5.5", "Haiku 5.5", "GPT-5.5 Codex", "gemini-3.8-flash"]);
  assert.deepEqual(menu.find(".cm-grp").map((g) => g.textContent), ["Default", "Claude Code", "Codex", "Google"]);
  assert.ok(menu.find(".cm-effort")[0].hidden, "no effort without a model");
  // The quick models are marked, in Carries out's menu.
  const marked = menu.find(".cm-opt").filter((o) => o.find(".cm-fast").length).map((o) => o.find(".cm-opt-name")[0].textContent);
  assert.deepEqual(marked, ["Haiku 5.5", "gemini-3.8-flash"]);

  menu.find(".cm-opt")[2].fire("click");
  assert.deepEqual(store.settings.computerExecutor, { provider: "claude-code", model: "claude-haiku-5-5", effort: "" });
  assert.ok(sent("save_settings").length >= 1);
  assert.equal(shows(carries), "Haiku 5.5");

  await flush();
  const low = menu.find(".cm-seg")[0].find("BUTTON").find((b) => b.getAttribute("data-effort") === "low");
  low.fire("click");
  assert.equal(store.settings.computerExecutor.effort, "low");
  assert.equal(carries.find(".cm-sub")[0].textContent, "Claude Code · Low");

  // A search narrows the list.
  const input = menu.find(".cm-search-input")[0];
  input.value = "opus";
  input.fire("input");
  assert.deepEqual(names(), ["Opus 5.5"]);
  input.value = "";
  input.fire("input");

  // A model of another provider, with the efforts it takes.
  menu.find(".cm-opt")[4].fire("click");
  assert.deepEqual(store.settings.computerExecutor, { provider: "google", model: "gemini-3.8-flash", effort: "" });
  assert.equal(shows(carries), "gemini-3.8-flash");
  assert.equal(carries.find(".cm-sub")[0].textContent, "Google");
  await flush();
  const levels = menu.find(".cm-seg")[0].find("BUTTON").map((b) => b.getAttribute("data-effort"));
  assert.deepEqual(levels, ["", "low", "high"]);

  menu.find(".cm-opt")[0].fire("click");
  assert.deepEqual(store.settings.computerExecutor, { provider: "", model: "", effort: "" });
  assert.equal(shows(carries), "The one that plans");
});

test("a provider set up since is in the menu the next time it opens", async () => {
  const before = setUp;
  setUp = ["claude-code"];
  try {
    const [, carries] = computerModelRows();
    const groups = async () => {
      carries.find(".cm-field")[0].fire("click");
      for (let i = 0; i < 4; i++) await flush();
      const found = carries.find(".cm-pop")[0].find(".cm-grp").map((g) => g.textContent);
      carries.find(".cm-field")[0].fire("click");
      return found;
    };
    assert.deepEqual(await groups(), ["Default", "Claude Code"]);
    // A key saved elsewhere in Settings, Lumo still running.
    setUp = ["claude-code", "google"];
    assert.deepEqual(await groups(), ["Default", "Claude Code", "Google"]);
  } finally {
    setUp = before;
  }
});

test("the menu opens above the field when there is more room there, its effort always in sight", () => {
  const field = (top) => ({ getBoundingClientRect: () => ({ top, bottom: top + 32 }) });
  const parts = () => {
    const list = { style: { maxHeight: "" }, offsetHeight: 300, scrollHeight: 400 };
    const classes = new Set();
    const menu = { classList: { toggle: (c, on) => (on ? classes.add(c) : classes.delete(c)) }, offsetHeight: 300 + 110 };
    return { list, menu, classes };
  };
  // Room below: under the field, the list at its tallest.
  let p = parts();
  placeMenu(field(100), p.menu, p.list);
  assert.equal(p.classes.has("up"), false);
  assert.equal(p.list.style.maxHeight, "300px");
  // Near the window's bottom: above it.
  p = parts();
  placeMenu(field(760), p.menu, p.list);
  assert.equal(p.classes.has("up"), true);
  assert.equal(p.list.style.maxHeight, "300px");
  // Little room either way: on the roomier side, the list shorter so the effort stays on screen.
  globalThis.innerHeight = 420;
  p = parts();
  placeMenu(field(250), p.menu, p.list);
  assert.equal(p.classes.has("up"), true);
  assert.equal(p.list.style.maxHeight, `${250 - 6 - 8 - 110}px`);
  globalThis.innerHeight = 900;
});

test("the quick models are known by their names", () => {
  for (const id of ["claude-haiku-5-5", "gemini-3.1-flash-lite", "gpt-6-mini", "gpt-5-nano", "Flash Lite"]) assert.ok(isFast(id), id);
  for (const id of ["claude-opus-5-5", "gemini-3-pro", "gpt-5.5-codex", "gemini-2.5-pro", "minimax-m2"]) assert.ok(!isFast(id), id);
  assert.ok(isFast("x-1", "GPT mini"), "by its label too");
});

test("a press anywhere on the field leaves its menu to the click, which closes it", async () => {
  const [plans] = computerModelRows();
  await flush();
  const field = plans.find(".cm-field")[0];
  const proto = Object.getPrototypeOf(field);
  proto.contains ??= function (node) {
    for (let n = node; n; n = n.parentNode) if (n === this) return true;
    return false;
  };
  let press = null;
  const plain = document.addEventListener;
  document.addEventListener = (type, fn) => {
    if (type === "pointerdown") press = fn;
  };
  try {
    field.fire("click");
    const [menu] = plans.find(".cm-pop");
    // As a browser: the data-role attribute is in dataset too.
    menu.dataset.role = menu.getAttribute("data-role");
    // The words inside the field, not the field itself: closed here, the click opened it again.
    press({ target: field.find("B")[0] });
    assert.equal(plans.find(".cm-pop").length, 1);
    field.fire("click");
    assert.equal(plans.find(".cm-pop").length, 0);
    field.fire("click");
    press({ target: document.body });
    assert.equal(plans.find(".cm-pop").length, 0, "anywhere else closes it");
  } finally {
    document.addEventListener = plain;
  }
});
