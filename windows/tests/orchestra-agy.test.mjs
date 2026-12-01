// Projects and Antigravity CLI (core/orchestra-picks.ts, src/views/orchestra.ts),
// on a fake DOM through the real bridge: while Lumo may not run agy on its own
// with the user's Google sign-in (core/terms.ts), agy is never a thread and
// leads a project of its own as its coordinator, its plans followed as
// threads that are never written to (orchestra.rs agy_led).

import { beforeEach, test } from "node:test";
import assert from "node:assert/strict";
import { installFakeDom } from "./fakedom.mjs";
import { emit, internals } from "./tauri.mjs";

installFakeDom();
const { buildPrompt } = await import("../src/views/chat.ts");
const { DEFAULT_SETTINGS, State } = await import("../src/core/state.ts");
const { orchestraAllowed, agyLed } = await import("../src/core/orchestra-picks.ts");
const { setAgyHeadless } = await import("../src/core/terms.ts");

let answers;
const plainInvoke = internals.invoke;
internals.invoke = async (cmd, args) => {
  const result = await plainInvoke(cmd, args);
  if (cmd in answers) return typeof answers[cmd] === "function" ? answers[cmd](args) : structuredClone(answers[cmd]);
  return result;
};
const flush = async () => {
  for (let i = 0; i < 4; i++) await new Promise((resolve) => setTimeout(resolve, 0));
};

const AGY = { provider: "antigravity-cli", model: "gemini-pro-orchestrator-neon", effort: "" };
const EXECUTOR = { ...AGY, model: "gemini-4-hydrogen-medium" };
const member = (id, title, state, messages, pick) => ({ id, chat: `orc-o1-${id}`, title, task: "", pick, state, activity: null, plan: [], queued: 0, messages });
const SNAP = {
  id: "o1", title: "Leases", created: 1, updated: 2, icon: "house", color: "#f5b942", goal: "Compare the three leases.", folder: "", resume: true, threadPick: EXECUTOR,
  plan: [], locks: [], led: "antigravity-cli",
  coordinator: member("coordinator", "Coordinator", "idle", [
    { id: "c1", at: 1, kind: "user", from: "user", text: "Compare the leases" },
    { id: "plan1-made", at: 2, kind: "assistant", from: "coordinator", text: "1. Read the leases." },
    { id: "plan1-started", at: 2, kind: "note", from: "plan1", text: "Plan 1", note: "started" },
  ], AGY),
  threads: [member("plan1", "Plan 1", "working", [{ id: "plan1-plan", at: 2, kind: "relay", from: "coordinator", text: "1. Read the leases." }], EXECUTOR)],
};

let view;
beforeEach(() => {
  answers = {
    orchestra_list: [{ id: "o1", title: "Leases", icon: "house", color: "#f5b942", goal: "Compare the three leases.", updated: 2, state: "working", working: 1, asking: "", planDone: 0, planTotal: 0, coordinator: AGY, thread: EXECUTOR }],
    orchestra_open: SNAP,
  };
  State.settings = { ...DEFAULT_SETTINGS, chatModels: {}, orchestraMode: true, orchestraCoordinator: AGY, orchestraThread: EXECUTOR };
  State.chatHistory = [];
  State.view = "prompt";
  State.chatSlot = "chat";
  view = buildPrompt(() => {});
  view.sync();
});

const $ = (cls) => view.el.querySelector(cls);
const item = (id) => view.el.find(".orc-item").find((e) => e.dataset?.member === id || e.getAttribute("data-member") === id);

test("agy is a thread only while Lumo may run it on its own; then it coordinates as any, its Orchestrator a model as the others", () => {
  assert.ok(!orchestraAllowed("antigravity-cli", "thread"));
  assert.ok(orchestraAllowed("antigravity-cli", "coordinator"));
  assert.ok(agyLed(AGY) && !agyLed({ provider: "claude-code", model: "", effort: "" }));
  setAgyHeadless(true);
  assert.ok(orchestraAllowed("antigravity-cli", "thread") && orchestraAllowed("antigravity-cli", "coordinator"));
  assert.ok(!agyLed({ provider: "antigravity-cli", model: "orchestrator:gemini-4-neon-high:gemini-4-hydrogen-high", effort: "" }));
  assert.ok(!agyLed({ provider: "antigravity-cli", model: "gemini-pro-orchestrator-neon", effort: "" }));
  assert.ok(!agyLed({ provider: "antigravity-cli", model: "gemini-4-hydrogen-medium", effort: "" }));
  assert.ok(!orchestraAllowed("codex", "coordinator") && orchestraAllowed("claude-code", "coordinator"));
  setAgyHeadless(false);
});

test("a project led by Antigravity CLI: its plans are threads to follow, the field writes only to the coordinator", async () => {
  await flush();
  emit("orchestra-update", SNAP);
  await flush();
  view.sync();
  assert.ok(!$(".chat-input").readOnly, "the coordinator is the user's agy session");
  item("plan1").fire("click");
  view.sync();
  assert.ok($(".chat-input").readOnly);
  assert.equal($(".chat-input").placeholder, "It carries out its plan: to change it, write to the coordinator.");
  item("coordinator").fire("click");
  view.sync();
  assert.ok(!$(".chat-input").readOnly);
  assert.equal($(".chat-input").placeholder, "Write to the coordinator…");
});

test("the project form offers agy's Orchestrator alone for the coordinator", async () => {
  const { agyProjectModels } = await import("../src/views/projects.ts");
  const models = ["default", "gemini-pro-orchestrator-neon", "gemini-4-neon-low", "gemini-4-neon-high", "gemini-4-hydrogen-medium", "gemini-4-hydrogen-high"].map((id) => ({ id, label: id }));
  assert.deepEqual(agyProjectModels(models, "").map((m) => m.id), ["orchestrator:gemini-4-neon-high:gemini-4-hydrogen-high"]);
  // No Orchestrator from agy: nothing to lead with.
  assert.deepEqual(agyProjectModels(models.filter((m) => m.id !== "gemini-pro-orchestrator-neon"), ""), []);
});

test("the project form offers agy's Orchestrator as one row for the coordinator, the chat's planner and executor first", async () => {
  const { withOrchestrator, modelName } = await import("../src/views/projects.ts");
  const ids = [
    "gemini-pro-orchestrator", "gemini-pro-orchestrator-neon",
    "gemini-4-neon-low", "gemini-4-neon-high", "gemini-4-hydrogen-medium", "gemini-4-hydrogen-high",
  ];
  const models = ids.map((id) => ({ id, label: id }));
  const rows = withOrchestrator(models, "");
  assert.equal(rows.filter((m) => m.id.startsWith("orchestrator:")).length, 1);
  assert.ok(!rows.some((m) => m.id.startsWith("gemini-pro-orchestrator")));
  assert.equal(rows[0].id, "orchestrator:gemini-4-neon-high:gemini-4-hydrogen-high");
  assert.equal(rows[0].label, "Orchestrator · Neon → Hydrogen");
  assert.equal(modelName("antigravity-cli", rows[0].id), "Orchestrator · Neon → Hydrogen");
  // The chat's own Orchestrator pick, when agy still lists both.
  assert.equal(withOrchestrator(models, "orchestrator:gemini-4-neon-low:gemini-4-hydrogen-medium")[0].id, "orchestrator:gemini-4-neon-low:gemini-4-hydrogen-medium");
  // No Orchestrator row from agy: none.
  assert.ok(!withOrchestrator(models.slice(2), "").some((m) => m.id.startsWith("orchestrator:")));
});

test("the projects keep the order the user dragged them to, new ones on top, and name their models as the menus do", async () => {
  const { orderProjects, modelsLine } = await import("../src/views/projects.ts");
  const p = (id, updated) => ({ id, updated });
  const list = [p("a", 1), p("b", 5), p("c", 3), p("new", 9), p("newer", 10)];
  assert.deepEqual(orderProjects(list, ["c", "a", "b", "gone"]).map((x) => x.id), ["newer", "new", "c", "a", "b"]);
  assert.deepEqual(orderProjects(list, []).map((x) => x.id), ["newer", "new", "b", "c", "a"]);
  const pick = (provider, model) => ({ provider, model, effort: "" });
  assert.equal(modelsLine(pick("antigravity-cli", "orchestrator:gemini-4-neon-medium:gemini-4-hydrogen-high"), pick("claude-code", "claude-haiku-5-5")), "Orchestrator (Neon → Hydrogen) → Haiku 5.5");
  assert.equal(modelsLine(pick("claude-code", "claude-opus-5-5"), pick("lmstudio", "google/gemma-4-26b")), "Opus 5.5 → gemma-4-26b");
});
