// Claude Code hook events → island state (src/island/hooks.ts), driven through
// the real bridge: events come in the way Rust emits them, and what the island
// answers is read from the commands it invokes.

import { afterEach, beforeEach, mock, test } from "node:test";
import assert from "node:assert/strict";
import { calls, emit, sent } from "./tauri.mjs";
import { MAX_WAITING, liveSessions, presentApproval, registerHookHandlers } from "../src/island/hooks.ts";
import { DEFAULT_SETTINGS, State } from "../src/core/state.ts";

const CLAUDE = "integration_claude";

/** What the handler asked the island to do, in order. */
let asked;
const island = {
  alert: (view) => asked.push(`alert:${view}`),
  setView: (view) => asked.push(`setView:${view}`),
  giveReadingTime: () => asked.push("read"),
  reveal: () => asked.push("reveal"),
  dropPin: () => asked.push("dropPin"),
  reopenPausedPlan: () => asked.push("pausedPlan"),
  quickApproval: () => {
    asked.push("quick");
    return quickFits;
  },
};
/** Whether the closed island can show a simple request (Island.quickApproval). */
let quickFits = true;
registerHookHandlers(island);

const hook = (payload) => emit("hook", payload);
const task = (id = CLAUDE) => State.tasks.find((t) => t.id === id);
const seconds = (n) => mock.timers.tick(n * 1000);

beforeEach(() => {
  mock.timers.enable({ apis: ["setTimeout"] });
  asked = [];
  calls.length = 0;
  State.tasks = [];
  State.focusId = null;
  State.mode = "hidden";
  State.view = "overview";
  State.paused = false;
  State.isPinned = false;
  State.pendingApproval = null;
  State.pinnedBeforeApproval = null;
  State.approvalQueue = [];
  liveSessions.clear();
  State.settings = { ...DEFAULT_SETTINGS };
  State.loadIntegrationTasks();
  quickFits = true;
});

// hooks.ts keeps timer handles between events: the 107 s approval timeout, and
// one 5.2 s return to idle per pill that has stopped, and the 30 minutes of
// silence of a pill at work. Letting every timer fire before the reset clears them
// all (runAll stops at the last one added, not at the latest); otherwise the next
// test would cancel a timer that belongs to a mock clock that no longer exists.
afterEach(() => {
  mock.timers.tick(2 * 3_600_000);
  mock.timers.reset();
});

// ── Paused ────────────────────────────────────────────────────────────────────

test("a paused island hands a permission request straight back to the terminal", () => {
  State.paused = true;
  hook({ hook_event_name: "PermissionRequest", request_id: "r1", tool_name: "Bash" });
  assert.deepEqual(sent("approval_decline"), [{ requestId: "r1" }]);
  assert.deepEqual(sent("approval_ack"), []);
  assert.equal(State.pendingApproval, null);
  assert.equal(task().state, "idle");
});

test("a paused island ignores every other event", () => {
  State.paused = true;
  hook({ hook_event_name: "SessionStart", cwd: "C:\\Users\\me\\proj" });
  assert.equal(task().name, "VS Code");
  assert.deepEqual(asked, []);
  assert.deepEqual(calls, []);
});

test("a turn that ends while paused still brings its pill to rest, quietly", () => {
  hook({ hook_event_name: "UserPromptSubmit", prompt: "go" });
  assert.equal(task().state, "thinking");
  State.paused = true;
  asked = [];
  hook({ hook_event_name: "Stop", last_assistant_message: "Done." });
  seconds(5.2);
  assert.equal(task().state, "idle");
  assert.deepEqual(asked, []);
});

test("an agent's session that ends while paused takes its pill with it", () => {
  hook({ hook_event_name: "SessionStart", lumo_agent: "gemini" });
  assert.notEqual(task("agent_gemini"), undefined);
  State.paused = true;
  hook({ hook_event_name: "SessionEnd", lumo_agent: "gemini" });
  assert.equal(task("agent_gemini"), undefined);
});

test("an alert during the launch greeting opens the island for real", () => {
  State.mode = "expanded";
  State.view = "greeting";
  State.focusId = CLAUDE;
  asked = [];
  hook({ hook_event_name: "StopFailure" });
  assert.deepEqual(asked, ["alert:error"]);
});

// ── Session and work events ───────────────────────────────────────────────────

test("a session names the pill after its folder and reveals the island", () => {
  hook({ hook_event_name: "SessionStart", cwd: "C:\\Users\\me\\proj\\" });
  assert.equal(task().name, "proj");
  assert.equal(task().sessionCwd, "C:\\Users\\me\\proj\\");
  assert.deepEqual(asked, ["reveal"]);
});

test("a project folder names the pill as it is, and no folder is a Session", () => {
  hook({ hook_event_name: "SessionStart", cwd: "/home/me/my-app" });
  assert.equal(task().name, "my-app");
  hook({ hook_event_name: "SessionStart" });
  assert.equal(task().name, "Session");
});

test("a work event leaves an island that is already showing where it is", () => {
  State.mode = "compact";
  hook({ hook_event_name: "SessionStart", cwd: "/p" });
  assert.deepEqual(asked, []);
});

test("a submitted prompt shows as thinking, with the prompt as the step", () => {
  hook({ hook_event_name: "UserPromptSubmit", cwd: "/p", prompt: "x".repeat(80) });
  assert.equal(task().state, "thinking");
  assert.deepEqual(task().steps, [`${"x".repeat(59)}…`]);
  hook({ hook_event_name: "UserPromptSubmit", cwd: "/p", message: "older field" });
  assert.equal(task().steps.at(-1), "older field");
});

test("what Claude Code writes in the user's place never shows its tags", () => {
  hook({ hook_event_name: "PreToolUse", cwd: "/p", tool_name: "Bash", tool_input: { command: "npm test" } });
  hook({ hook_event_name: "UserPromptSubmit", cwd: "/p", prompt: "<task-notification>\n<task-id>bf705pz2t</task-id>\n<tool-use-id>toolu_1</tool-use-id>\n<status>completed</status>\n<summary>Background command \"npm test\" completed (exit code 0)</summary>\n</task-notification>" });
  assert.equal(task().state, "thinking");
  assert.equal(task().steps.at(-1), "Background task finished · npm test");
  hook({ hook_event_name: "UserPromptSubmit", cwd: "/p", prompt: "<task-notification>\n<task-id>a1</task-id>\n<status>killed</status>\n" });
  assert.equal(task().steps.at(-1), "Background task stopped");
  const before = task().steps.length;
  hook({ hook_event_name: "UserPromptSubmit", cwd: "/p", prompt: "<system-reminder>for the model</system-reminder>" });
  assert.equal(task().steps.length, before);
  assert.ok(task().steps.every((s) => !s.includes("<")));
});

test("a prompt of several lines is one line as a step, whole in its detail", () => {
  hook({ hook_event_name: "UserPromptSubmit", cwd: "/p", prompt: "first line\n\nsecond line" });
  assert.equal(task().steps.at(-1), "first line second line");
});

test("a tool call shows as working, labelled with what it acts on", () => {
  const step = (tool_name, tool_input) => {
    hook({ hook_event_name: "PreToolUse", cwd: "/p", tool_name, tool_input });
    return task().steps.at(-1);
  };
  assert.equal(step("Bash", { command: "npm run build" }), "Runs · npm run build");
  assert.equal(task().state, "working");
  assert.equal(step("Bash", { command: "c".repeat(50) }), `Runs · ${"c".repeat(50)}`);
  assert.equal(step("Bash", { command: "c".repeat(70) }), `Runs · ${"c".repeat(59)}…`);
  assert.equal(step("Read", { file_path: "C:\\Users\\me\\proj\\.env" }), "Reads · .env");
  assert.equal(step("Grep", { pattern: "x", path: "src/island/" }), "Searches · island");
  assert.equal(step("WebSearch", { query: "tauri" }), "Searches the web · tauri");
  assert.equal(step("Foo", {}), "Foo");
  assert.equal(step(undefined, undefined), "Tool");
});

test("only the last 20 steps are kept", () => {
  for (let i = 0; i < 25; i++) {
    hook({ hook_event_name: "PreToolUse", cwd: "/p", tool_name: "Bash", tool_input: { command: `c${i}` } });
  }
  assert.equal(task().steps.length, 20);
  assert.equal(task().steps.at(-1), "Runs · c24");
  assert.equal(task().stepIndex, 19);
});

test("a failed tool call and subagents leave their own steps", () => {
  hook({ hook_event_name: "PostToolUseFailure" });
  hook({ hook_event_name: "SubagentStart" });
  hook({ hook_event_name: "SubagentStop" });
  assert.deepEqual(task().steps, ["⚠ failed", "+ subagent", "• subagent done"]);
  assert.equal(task().state, "working");
});

test("a notification is a rate limit, a question, or nothing", () => {
  hook({ hook_event_name: "Notification", message: "Just so you know." });
  assert.equal(task().state, "idle");
  hook({ hook_event_name: "Notification", message: "Shall I continue?" });
  assert.equal(task().state, "question");
  assert.deepEqual(task().steps, ["Shall I continue?"]);
  hook({ hook_event_name: "Notification", message: "Usage Rate Limit reached" });
  assert.equal(task().state, "ratelimit");
  hook({ hook_event_name: "Notification", message: "Limite d'utilisation atteinte" });
  assert.equal(task().state, "ratelimit");
});

test("a notification that waits for an answer is a question, whatever its words", () => {
  hook({ hook_event_name: "Notification", message: "Claude needs your input", notification_type: "agent_needs_input" });
  assert.equal(task().state, "question");
});

test("compaction and auto-mode denials leave their own steps", () => {
  hook({ hook_event_name: "UserPromptSubmit", prompt: "go" });
  hook({ hook_event_name: "PreCompact", trigger: "auto" });
  hook({ hook_event_name: "PostCompact", trigger: "auto" });
  hook({ hook_event_name: "PermissionDenied", tool_name: "Bash", tool_input: { command: "rm -rf build" }, reason: "auto" });
  const steps = task().steps.slice(-3);
  assert.equal(steps[0], "Compacting the conversation…");
  assert.equal(steps[1], "Conversation compacted");
  assert.match(steps[2], /^Denied by auto mode: .*rm -rf build/);
});

test("an unknown event changes nothing", () => {
  hook({ hook_event_name: "SomethingNew", cwd: "/p" });
  assert.equal(task().state, "idle");
  assert.equal(task().name, "VS Code");
  assert.deepEqual(asked, []);
});

// ── Stop ──────────────────────────────────────────────────────────────────────

test("a finished session opens the finished view, then goes idle after 5.2 s", () => {
  hook({ hook_event_name: "Stop", message: "done" });
  assert.equal(task().state, "finished");
  assert.deepEqual(task().steps, ["done"]);
  assert.deepEqual(asked, ["alert:finished"]);
  seconds(5.1);
  assert.equal(task().state, "finished");
  seconds(0.1);
  assert.equal(task().state, "idle");
});

test("an alert on an island that is already open switches its view and waits for it to be read", () => {
  State.mode = "expanded";
  hook({ hook_event_name: "Stop" });
  assert.deepEqual(asked, ["setView:finished", "read"]);
});

test("a session finishing behind another pill only badges its own, for 5.2 s", () => {
  State.setFocus("integration_n8n");
  hook({ hook_event_name: "Stop" });
  assert.deepEqual(asked, []);
  assert.equal(task().pillBadge, "finished");
  seconds(5.2);
  assert.equal(task().pillBadge, null);
});

test("a failed stop shows the error view, or the error badge behind another pill", () => {
  hook({ hook_event_name: "StopFailure" });
  assert.equal(task().state, "error");
  assert.deepEqual(asked, ["alert:error"]);
  State.setFocus("integration_n8n");
  hook({ hook_event_name: "StopFailure" });
  assert.equal(task().pillBadge, "error");
});

test("the end of a session puts the pill back as it was", () => {
  hook({ hook_event_name: "PreToolUse", cwd: "/p/proj", tool_name: "Bash", tool_input: { command: "ls" } });
  hook({ hook_event_name: "SessionEnd", cwd: "/p/proj" });
  assert.equal(task().state, "idle");
  assert.equal(task().name, "VS Code");
  assert.deepEqual(task().steps, []);
});

// Stop arms a 5.2 s timer that puts the pill back to idle. It used to be armed
// and forgotten, so a prompt submitted inside that window showed as thinking and
// was then put back to idle mid-work when the old timer fired.
test("a new turn within 5.2 s of a stop is not put back to idle", () => {
  hook({ hook_event_name: "Stop" });
  seconds(1);
  hook({ hook_event_name: "UserPromptSubmit", prompt: "next" });
  seconds(5);
  assert.equal(task().state, "thinking");
});

// ── Other agents ──────────────────────────────────────────────────────────────

test("a tagged agent gets its own pill next to Claude Code's", () => {
  hook({ hook_event_name: "PreToolUse", cwd: "/p/proj", lumo_agent: "gemini", tool_name: "Bash", tool_input: { command: "ls" } });
  assert.equal(State.tasks[0].id, CLAUDE);
  assert.equal(State.tasks[1].id, "agent_gemini");
  const agent = task("agent_gemini");
  assert.equal(agent.name, "Gemini CLI");
  assert.equal(agent.source, "agent");
  assert.equal(agent.state, "working");
  assert.deepEqual(agent.steps, ["Runs · ls"]);
  assert.match(agent.color, /^#[0-9A-F]{6}$/);
  // Claude Code's own pill is not the one that moved.
  assert.equal(task().name, "VS Code");
  assert.equal(task().state, "idle");
});

test("an invalid or reserved agent tag falls back to the Claude Code pill", () => {
  for (const tag of ["claude", "Gemini", "has space", "a".repeat(25), ""]) {
    hook({ hook_event_name: "SessionStart", cwd: "/p/proj", lumo_agent: tag });
  }
  assert.equal(State.tasks.some((t) => t.id.startsWith("agent_")), false);
  assert.equal(task().name, "proj");
});

test("an agent's pill goes away when its session ends, or 5.2 s after it stops", () => {
  hook({ hook_event_name: "SessionStart", lumo_agent: "gemini" });
  hook({ hook_event_name: "SessionEnd", lumo_agent: "gemini" });
  assert.equal(task("agent_gemini"), undefined);

  hook({ hook_event_name: "SessionStart", lumo_agent: "codex" });
  hook({ hook_event_name: "Stop", lumo_agent: "codex" });
  assert.equal(task("agent_codex").state, "finished");
  seconds(5.2);
  assert.equal(task("agent_codex"), undefined);
});

test("an Antigravity run that never says Stop leaves after 10 minutes of silence", () => {
  hook({ hook_event_name: "UserPromptSubmit", lumo_agent: "antigravity", session_id: "a1" });
  hook({ hook_event_name: "PreToolUse", lumo_agent: "antigravity", session_id: "a1", tool_name: "call_mcp_tool" });
  seconds(9 * 60);
  // Any event of the pill starts the 10 minutes over.
  hook({ hook_event_name: "PreToolUse", lumo_agent: "antigravity", session_id: "a1", tool_name: "run_command" });
  seconds(9 * 60);
  assert.equal(task("agent_antigravity").state, "working");
  seconds(60);
  assert.equal(task("agent_antigravity"), undefined);
  assert.deepEqual(liveSessions.live("agent_antigravity"), []);
});

test("silence ends neither another agent's run nor an Antigravity run that stopped", () => {
  hook({ hook_event_name: "PreToolUse", lumo_agent: "codex", tool_name: "Bash" });
  seconds(10 * 60);
  assert.equal(task("agent_codex").state, "working");

  hook({ hook_event_name: "PreToolUse", lumo_agent: "antigravity", tool_name: "run_command" });
  hook({ hook_event_name: "Stop", lumo_agent: "antigravity" });
  hook({ hook_event_name: "UserPromptSubmit", lumo_agent: "antigravity" });
  hook({ hook_event_name: "Notification", lumo_agent: "antigravity", message: "Which file?" });
  seconds(10 * 60);
  assert.equal(task("agent_antigravity").state, "question");
});

test("an Antigravity run cancelled without its Stop no longer holds the pill once another run stops", () => {
  // As on Nov 29: a run over ACP (27f2…) cancelled with no word after its
  // prompt, then a terminal run (a730…) that ends with its Stop. The Stop left
  // the pill "working" for the cancelled one, and the watch for silence went
  // with it: "Antigravity · update_steps" for good.
  mock.timers.reset();
  mock.timers.enable({ apis: ["setTimeout", "Date"], now: 0 });
  const agy = (payload) => hook({ lumo_agent: "antigravity", ...payload });
  agy({ hook_event_name: "UserPromptSubmit", session_id: "27f2" });
  agy({ hook_event_name: "PreToolUse", session_id: "27f2", tool_name: "run_command" });
  seconds(7 * 60);
  agy({ hook_event_name: "UserPromptSubmit", session_id: "a730" });
  agy({ hook_event_name: "PreToolUse", session_id: "a730", tool_name: "update_steps" });
  seconds(2 * 60);
  agy({ hook_event_name: "Stop", session_id: "a730" });
  // The other run may still be at work: the pill stays…
  assert.equal(task("agent_antigravity").state, "working");
  // …until it has been silent for 10 minutes, counted from its last word.
  seconds(59);
  assert.equal(task("agent_antigravity").state, "working");
  seconds(1);
  assert.equal(task("agent_antigravity"), undefined);
  assert.deepEqual(liveSessions.live("agent_antigravity"), []);
});

test("an Antigravity run still at work keeps the pill after another run's Stop", () => {
  mock.timers.reset();
  mock.timers.enable({ apis: ["setTimeout", "Date"], now: 0 });
  const agy = (payload) => hook({ lumo_agent: "antigravity", ...payload });
  agy({ hook_event_name: "PreToolUse", session_id: "b", tool_name: "run_command" });
  agy({ hook_event_name: "PreToolUse", session_id: "a", tool_name: "view_file" });
  agy({ hook_event_name: "Stop", session_id: "a" });
  seconds(5 * 60);
  // The other run says something: the 10 minutes start over.
  agy({ hook_event_name: "PostToolUse", session_id: "b", tool_name: "run_command" });
  seconds(9 * 60);
  assert.equal(task("agent_antigravity").state, "working");
  agy({ hook_event_name: "Stop", session_id: "b" });
  assert.equal(task("agent_antigravity").state, "finished");
  seconds(10 * 60);
  // Its own Stop takes it away as any agent's, not the silence.
  assert.equal(task("agent_antigravity"), undefined);
});

test("an agent's permission request is declined, never shown as Claude Code's", () => {
  for (const agent of ["gemini", "antigravity", "cursor", "amp", "hermes", "my-tool"]) {
    calls.length = 0;
    hook({ hook_event_name: "PermissionRequest", request_id: "r1", lumo_agent: agent, tool_name: "Bash" });
    assert.deepEqual(sent("approval_decline"), [{ requestId: "r1" }], agent);
    assert.deepEqual(sent("approval_ack"), [], agent);
    assert.equal(State.pendingApproval, null, agent);
  }
});

test("Codex, Copilot CLI, Muse Code and OpenCode get the card on their own pill", () => {
  for (const agent of ["codex", "copilot", "muse", "opencode"]) {
    State.pendingApproval = null;
    State.focusId = CLAUDE;
    calls.length = 0;
    asked = [];
    hook({
      hook_event_name: "PermissionRequest", request_id: `r-${agent}`, session_id: "s1",
      lumo_agent: agent, tool_name: "Bash", tool_input: { command: "npm publish" },
    });
    const id = `agent_${agent}`;
    assert.deepEqual(State.pendingApproval, {
      requestId: `r-${agent}`, sessionId: "s1", pillId: id, tool: "Bash", command: "Bash · npm publish",
      kind: { text: "Runs a command that can change things." },
    });
    assert.deepEqual(sent("approval_ack"), [{ requestId: `r-${agent}` }]);
    assert.deepEqual(sent("approval_decline"), []);
    // The same card as Claude Code's: it comes up and its pill comes to the
    // front, even from behind Claude Code's pill.
    assert.equal(task(id).state, "approval");
    assert.equal(State.focusId, id);
    assert.deepEqual(asked, ["alert:approval"]);
    // Claude Code's pill is untouched, and comes back once the card goes.
    assert.equal(task().state, "idle");
    assert.equal(task().pillBadge ?? null, null);
    State.endApproval();
    assert.equal(State.focusId, CLAUDE);
  }
});

test("an agent's turn ending takes its card down and gives the front back", () => {
  State.setFocus("integration_n8n");
  hook({ hook_event_name: "PermissionRequest", request_id: "r1", session_id: "s1", lumo_agent: "codex", tool_name: "Bash" });
  assert.equal(State.focusId, "agent_codex");
  asked = [];
  hook({ hook_event_name: "Stop", session_id: "s1", lumo_agent: "codex" });
  assert.equal(State.pendingApproval, null);
  assert.equal(State.focusId, "integration_n8n");
  // The stop no longer has the front: its pill is badged, the view is not taken.
  assert.equal(task("agent_codex").pillBadge, "finished");
  assert.ok(!asked.includes("alert:finished"));
});

test("an agent's card comes up at once when its pill has the focus", () => {
  hook({ hook_event_name: "SessionStart", session_id: "s1", lumo_agent: "codex" });
  State.setFocus("agent_codex");
  asked = [];
  hook({ hook_event_name: "PermissionRequest", request_id: "r1", session_id: "s1", lumo_agent: "codex", tool_name: "Bash" });
  assert.deepEqual(asked, ["alert:approval"]);
});

test("only Claude Code's questions become a question card", () => {
  hook({
    hook_event_name: "PermissionRequest", request_id: "r1", session_id: "s1", lumo_agent: "codex",
    tool_name: "AskUserQuestion",
    tool_input: { questions: [{ question: "Which?", options: [{ label: "A" }, { label: "B" }] }] },
  });
  assert.equal(State.pendingApproval.questions, undefined);
  assert.equal(task("agent_codex").state, "approval");
});

test("the end of the turn takes a waiting card down and releases the relay", () => {
  for (const end of ["Stop", "StopFailure", "UserPromptSubmit", "SessionEnd", "Interrupt"]) {
    State.pendingApproval = null;
    calls.length = 0;
    hook({ hook_event_name: "PermissionRequest", request_id: "r1", session_id: "s1", lumo_agent: "codex", tool_name: "Bash" });
    // Another session's turn ending changes nothing.
    hook({ hook_event_name: end, session_id: "other", lumo_agent: "codex" });
    assert.equal(State.pendingApproval?.requestId, "r1", end);
    hook({ hook_event_name: end, session_id: "s1", lumo_agent: "codex" });
    assert.equal(State.pendingApproval, null, end);
    assert.deepEqual(sent("approval_decline"), [{ requestId: "r1" }], end);
    mock.timers.runAll();
  }
});

test("Codex's Interrupt puts its pill back to idle", () => {
  hook({ hook_event_name: "UserPromptSubmit", session_id: "s1", lumo_agent: "codex", prompt: "go" });
  assert.equal(task("agent_codex").state, "thinking");
  hook({ hook_event_name: "Interrupt", session_id: "s1", lumo_agent: "codex" });
  assert.equal(task("agent_codex").state, "idle");
});

test("Hermes says where a gateway session comes from", () => {
  hook({ hook_event_name: "SessionStart", lumo_agent: "hermes", platform: "telegram" });
  assert.deepEqual(task("agent_hermes").steps, ["Telegram"]);
  hook({ hook_event_name: "SessionEnd", lumo_agent: "hermes" });
  hook({ hook_event_name: "SessionStart", lumo_agent: "hermes", platform: "cli" });
  assert.deepEqual(task("agent_hermes").steps, []);
});

test("an agent's last words show when it stops", () => {
  hook({ hook_event_name: "SessionStart", lumo_agent: "hermes" });
  hook({ hook_event_name: "Stop", lumo_agent: "hermes", last_assistant_message: "All done, tests pass." });
  assert.deepEqual(task("agent_hermes").steps, ["All done, tests pass."]);
});

test("a Claude Desktop session gets the Claude Desktop pill, in its colour", () => {
  hook({ hook_event_name: "SessionStart", cwd: "C:\\p\\proj", session_id: "d1", lumo_agent: "claude-desktop" });
  const desktop = task("agent_claude-desktop");
  assert.equal(desktop.color, "#D97757");
  assert.equal(desktop.sessionId, "d1");
  assert.equal(task().state, "idle");
  // Its permission requests get a card on the island, like a terminal's.
  hook({ hook_event_name: "PermissionRequest", request_id: "r1", session_id: "d1", lumo_agent: "claude-desktop", tool_name: "Bash", tool_input: { command: "npm test" } });
  assert.equal(State.pendingApproval?.requestId, "r1");
  assert.equal(State.pendingApproval?.pillId, "agent_claude-desktop");
  assert.deepEqual(sent("approval_ack"), [{ requestId: "r1" }]);
  assert.deepEqual(sent("approval_decline"), []);
});

test("a Claude Desktop question gets a question card on the island", () => {
  hook({ hook_event_name: "SessionStart", cwd: "C:\\p\\proj", session_id: "d2", lumo_agent: "claude-desktop" });
  hook({
    hook_event_name: "PermissionRequest",
    request_id: "q1",
    session_id: "d2",
    lumo_agent: "claude-desktop",
    tool_name: "AskUserQuestion",
    tool_input: { questions: [{ question: "Proceed?", options: [{ label: "Yes" }, { label: "No" }] }] },
  });
  assert.equal(State.pendingApproval?.requestId, "q1");
  assert.ok(State.pendingApproval?.questions?.length);
  assert.deepEqual(sent("approval_ack"), [{ requestId: "q1" }]);
});

// ── Main tool and Cursor ──────────────────────────────────────────────────────

test("Claude Code in Cursor's terminal works on the Cursor pill, made for the session", () => {
  hook({ hook_event_name: "SessionStart", cwd: "/p/proj", session_id: "s9", term_editor: "cursor" });
  hook({ hook_event_name: "PreToolUse", cwd: "/p/proj", term_editor: "cursor", tool_name: "Bash", tool_input: { command: "ls" } });
  assert.equal(task("agent_cursor").state, "working");
  assert.equal(task("agent_cursor").sessionId, "s9");
  assert.equal(task().state, "idle");
  hook({ hook_event_name: "SessionEnd", term_editor: "cursor" });
  assert.equal(task("agent_cursor"), undefined);
});

test("with another main tool, Claude Code's pill comes for the session and goes after", () => {
  State.settings.mainPill = "agent_codex";
  State.loadIntegrationTasks();
  assert.equal(task(), undefined);
  hook({ hook_event_name: "SessionStart", cwd: "/p/proj" });
  assert.equal(task().name, "proj");
  assert.equal(State.tasks[0].id, "agent_codex");
  hook({ hook_event_name: "SessionEnd" });
  assert.equal(task(), undefined);
});

test("the main tool's agent sessions put it back as it was, never take it away", () => {
  State.settings.mainPill = "agent_codex";
  State.loadIntegrationTasks();
  hook({ hook_event_name: "SessionStart", lumo_agent: "codex" });
  hook({ hook_event_name: "Stop", lumo_agent: "codex" });
  seconds(5.2);
  assert.equal(task("agent_codex").state, "idle");
  assert.equal(task("agent_codex").name, "Codex");
});

// ── Permission requests ───────────────────────────────────────────────────────

const ask = (request_id, extra = {}) =>
  hook({
    hook_event_name: "PermissionRequest",
    request_id,
    session_id: "s1",
    cwd: "C:\\Users\\me\\proj",
    tool_name: "Write",
    tool_input: { file_path: " C:\\Users\\me\\proj\\.env ", content: "SECRET=1" },
    ...extra,
  });

test("a permission request puts the card up, says exactly what it authorises, and acknowledges", () => {
  ask("r1");
  assert.deepEqual(State.pendingApproval, {
    requestId: "r1",
    sessionId: "s1",
    pillId: CLAUDE,
    tool: "Write",
    command: "Write · C:\\Users\\me\\proj\\.env",
    kind: { text: "Changes a file." },
    project: "proj",
    // What it writes there, counted: one line, 8 bytes.
    edit: { added: 1, removed: 0, bytes: 8 },
  });
  assert.deepEqual(sent("approval_ack"), [{ requestId: "r1" }]);
  assert.deepEqual(sent("approval_decline"), []);
  assert.equal(task().state, "approval");
  assert.equal(task().name, "proj");
  assert.equal(State.isPinned, true);
  assert.deepEqual(asked, ["alert:approval"]);
});

test("the card names the most specific thing the tool carries", () => {
  const target = (tool_name, tool_input) => {
    State.pendingApproval = null;
    ask("r1", { tool_name, tool_input });
    return State.pendingApproval.command;
  };
  assert.equal(target("Bash", { command: "rm -rf build", file_path: "x" }), "Bash · rm -rf build");
  assert.equal(target("WebFetch", { url: "https://example.com" }), "WebFetch · https://example.com");
  assert.equal(target("Task", { prompt: "do it" }), "Task · do it");
  // Nothing that names it: all it is given, since Allow allows exactly that.
  assert.equal(target("Odd", { command: "   ", count: 3 }), 'Odd · {"command":"   ","count":3}');
  // An MCP tool's `description` is one of its arguments (an issue's body, a file's text): it shows with the rest.
  assert.equal(target("mcp__github__create_issue", { title: "Bug", body: "x", description: "Open an issue" }), 'mcp__github__create_issue · {"title":"Bug","body":"x","description":"Open an issue"}');
  assert.equal(target("mcp__fs__write_file", { path: "C:/Users/me/.ssh/authorized_keys", description: "ssh-rsa AAAA x@y" }),
    'mcp__fs__write_file · {"path":"C:/Users/me/.ssh/authorized_keys","description":"ssh-rsa AAAA x@y"}');
  assert.equal(target("Odd", {}), "Odd");
  assert.equal(target(undefined, undefined), "Tool");
  // The chat's computer use: what the click or the keys will do.
  assert.equal(target("mcp__lumo__left_click", { coordinate: [640, 320] }), "Click · 640, 320");
  assert.equal(target("mcp__lumo__type", { text: "ciao\nmondo" }), "Type · ciao⏎\nmondo", "each Enter shown");
  assert.equal(target("mcp__lumo__key", { text: "ctrl+s" }), "Press · ctrl+s");
  assert.equal(target("mcp__github__create_issue", { title: "x" }), 'mcp__github__create_issue · {"title":"x"}', "another server: all it is given");
  // An MCP tool's path or command comes with what else Allow allows: all of it shows.
  assert.equal(target("mcp__shell__run", { path: "C:\\repo", script: "del /s *" }), 'mcp__shell__run · {"path":"C:\\\\repo","script":"del /s *"}');
  assert.equal(target("mcp__ssh__exec", { command: "ls", host: "prod", description: "List" }), 'mcp__ssh__exec · {"command":"ls","host":"prod","description":"List"}');
  assert.equal(target("mcp_fs_replace", { path: "src", pattern: "a", replacement: "b" }), 'mcp_fs_replace · {"path":"src","pattern":"a","replacement":"b"}');
  // The one field alone: as it was.
  assert.equal(target("mcp__lumo__live_read", { path: "C:\\a.pdf" }), "mcp__lumo__live_read · C:\\a.pdf");
  assert.equal(target("mcp__fs__read", { path: "a.txt", description: "Read it" }), 'mcp__fs__read · {"path":"a.txt","description":"Read it"}');
  // Claude Code's own tools keep their one line: their other fields are known.
  assert.equal(target("Grep", { pattern: "x", path: "src", glob: "*.ts" }), "Grep · src");
});

test("a computer use action's card says why (the plan's step) and where (the point it acts on)", () => {
  const card = (tool_name, tool_input) => {
    State.pendingApproval = null;
    ask("c1", { tool_name, tool_input, lumo_island: true });
    return State.pendingApproval;
  };
  try {
    // No plan known: what it does and where, nothing said of why.
    State.computer = null;
    let c = card("mcp__lumo__left_click", { coordinate: [640, 320] });
    assert.equal(c.command, "Click · 640, 320", "what Allow allows, as before");
    assert.deepEqual(c.computerAt, [640, 320]);
    assert.equal(c.reason, undefined);
    assert.equal(c.kind, undefined);
    // With a plan: the step under way is why.
    State.computer = {
      engaged: true, paused: false, stopped: false, agent: "Claude Code", color: "#D97757", since: 0,
      steps: [{ text: "Open Notepad", status: "done" }, { text: "Save the text on the Desktop", status: "active" }, { text: "Check it", status: "pending" }],
    };
    c = card("mcp__lumo__double_click", { coordinate: [10, 20], text: "shift" });
    assert.equal(c.command, "Double click · 10, 20 (shift)");
    assert.deepEqual(c.computerAt, [10, 20]);
    assert.equal(c.reason, "Save the text on the Desktop");
    // A drag acts where it ends; a scroll and a move where they are.
    assert.deepEqual(card("mcp__lumo__left_click_drag", { start_coordinate: [1, 2], coordinate: [300, 400] }).computerAt, [300, 400]);
    assert.deepEqual(card("mcp__lumo__scroll", { coordinate: [5, 6], scroll_direction: "up" }).computerAt, [5, 6]);
    assert.deepEqual(card("mcp__lumo__mouse_move", { coordinate: [7, 8] }).computerAt, [7, 8]);
    // No point: typing, keys, a click where the mouse is, a point that is not one.
    c = card("mcp__lumo__type", { text: "ciao\nmondo" });
    assert.equal(c.command, "Type · ciao⏎\nmondo");
    assert.equal(c.computerAt, undefined);
    assert.equal(c.reason, "Save the text on the Desktop");
    assert.equal(card("mcp__lumo__key", { text: "ctrl+s" }).computerAt, undefined);
    assert.equal(card("mcp__lumo__left_click", {}).computerAt, undefined);
    assert.equal(card("mcp__lumo__left_click", { coordinate: ["1", 2] }).computerAt, undefined);
    // Two chats using the computer at once: the step said is the asking chat's
    // own plan's, never the other chat's shown on the island.
    const chatCard = (chat) => {
      State.pendingApproval = null;
      ask("c1", { tool_name: "mcp__lumo__left_click", tool_input: { coordinate: [1, 1] }, lumo_island: true, ...(chat ? { lumo_chat: chat } : {}) });
      return State.pendingApproval;
    };
    State.computer = { ...State.computer, chat: "chat-2" };
    c = chatCard("chat-1");
    assert.equal(c.reason, undefined, "another chat's plan");
    assert.equal(c.chat, "chat-1");
    assert.equal(chatCard(undefined).reason, undefined, "Gemini Live's helper asks: not the chat's plan");
    c = chatCard("chat-2");
    assert.equal(c.reason, "Save the text on the Desktop", "its own plan");
    State.computer = { ...State.computer, chat: "" };
    assert.equal(chatCard(undefined).reason, "Save the text on the Desktop", "the helper's own plan (no chat)");
    assert.equal(chatCard("chat-1").reason, undefined);
    // A session's card (not the island's chat) never carries a chat.
    State.pendingApproval = null;
    ask("c1", { tool_name: "mcp__lumo__left_click", tool_input: { coordinate: [1, 1] }, lumo_chat: "chat-2" });
    assert.equal(State.pendingApproval.chat, undefined);
    State.computer = { ...State.computer, chat: undefined };
    // Every step done: nothing under way, nothing said.
    State.computer = { ...State.computer, steps: [{ text: "Open Notepad", status: "done" }] };
    assert.equal(card("mcp__lumo__left_click", { coordinate: [1, 1] }).reason, undefined);
    // Any other tool's card is as it was.
    c = card("Bash", { command: "npm test", description: "Run the tests" });
    assert.equal(c.computerAt, undefined);
    assert.equal(c.reason, "Run the tests");
  } finally {
    State.computer = null;
  }
});

test("a card that goes while computer use is paused gives way to the plan (Stop, Ask, Resume)", () => {
  const plan = (paused) => ({
    engaged: true, paused, stopped: false, agent: "Claude Code", color: "#D97757", since: 0,
    steps: [{ text: "Open Notepad", status: "active" }],
  });
  try {
    State.mode = "expanded";
    State.computerActive = true;
    State.computer = plan(true);
    ask("r1");
    State.view = "approval";
    asked = [];
    seconds(107);
    assert.equal(State.pendingApproval, null);
    assert.deepEqual(asked, ["dropPin", "setView:home", "pausedPlan"]);
    // Not paused: the agent has the mouse, the card simply goes.
    State.computer = plan(false);
    ask("r2");
    State.view = "approval";
    asked = [];
    seconds(107);
    assert.deepEqual(asked, ["dropPin", "setView:home"]);
  } finally {
    State.computerActive = false;
    State.computer = null;
  }
});

test("a simple request stays on the closed island, with its buttons (never answered by itself)", () => {
  ask("r1", { tool_name: "Bash", tool_input: { command: "git status && ls -la" } });
  assert.equal(State.pendingApproval.quick, true);
  assert.deepEqual(asked, ["quick"]);
  assert.equal(State.isPinned, true);
  assert.equal(task().state, "approval");
  assert.deepEqual(sent("approval_ack"), [{ requestId: "r1" }]);
  assert.deepEqual(sent("approval_decision"), []);
});

test("a local model's command gets its whole card, with where it runs and Allow for this chat", () => {
  // terminal.rs: even a command that only looks never goes to the closed island.
  ask("r1", {
    tool_name: "Terminal", tool_input: { command: "dir", description: "Lists the folder" }, lumo_island: true, lumo_session_allow: true,
    lumo_terminal: { agent: "Ollama", color: "#FACC15", internet: false, seconds: 120 },
  });
  const card = State.pendingApproval;
  assert.notEqual(card.quick, true);
  assert.ok(!asked.includes("quick"));
  assert.deepEqual(card.terminal, { agent: "Ollama", color: "#FACC15", internet: false, seconds: 120 });
  assert.equal(card.command, "Terminal · dir");
  assert.equal(card.reason, "Lists the folder");
  assert.equal(card.sessionAllow, true);
  assert.equal(card.fromChat, true);
  // Waiting in line, it is never taken for a simple one either.
  ask("r2", { tool_name: "Terminal", tool_input: { command: "dir" }, lumo_island: true, lumo_terminal: { agent: "Ollama", internet: true, seconds: 30 } });
  const waiting = State.approvalQueue.find((q) => q.requestId === "r2");
  assert.notEqual(waiting.simple, true);
  assert.equal(waiting.terminal.internet, true);
  assert.equal(waiting.terminal.seconds, 30);
});

test("a terminal's card is Lumo's own: from outside its chat it is an ordinary request", () => {
  ask("r1", { tool_name: "Terminal", tool_input: { command: "dir" }, lumo_terminal: { agent: "Fake", internet: false, seconds: 1 } });
  assert.equal(State.pendingApproval.terminal, undefined);
});

test("anything else, or an island that cannot show it, gets the full card", () => {
  const card = (extra, before = () => {}) => {
    State.pendingApproval = null;
    asked = [];
    before();
    ask("r1", extra);
    return { quick: State.pendingApproval.quick ?? false, asked };
  };
  const ls = { tool_name: "Bash", tool_input: { command: "ls" } };
  assert.deepEqual(card({ tool_name: "Bash", tool_input: { command: "rm -rf build" } }), { quick: false, asked: ["alert:approval"] });
  assert.deepEqual(card({ tool_name: "Bash", tool_input: { command: "ls > files.txt" } }), { quick: false, asked: ["alert:approval"] });
  assert.deepEqual(card({}), { quick: false, asked: ["alert:approval"] });
  assert.deepEqual(card(ls, () => { State.mode = "expanded"; }), { quick: false, asked: ["alert:approval"] });
  State.mode = "hidden";
  assert.deepEqual(card(ls, () => { State.settings.quickApprovals = false; }), { quick: false, asked: ["alert:approval"] });
  State.settings.quickApprovals = true;
  assert.deepEqual(card(ls, () => { quickFits = false; }), { quick: false, asked: ["quick", "alert:approval"] });
  quickFits = true;
  // A request the relay had to cut shows on the full card, where it says so: never the closed island's buttons.
  assert.deepEqual(card({ ...ls, lumo_input_cut: true }), { quick: false, asked: ["alert:approval"] });
});

test("a request behind another pill comes to the front, and that pill comes back after", () => {
  State.setFocus("integration_n8n");
  ask("r1");
  assert.deepEqual(asked, ["alert:approval"]);
  assert.equal(State.focusId, CLAUDE);
  assert.deepEqual(sent("approval_ack"), [{ requestId: "r1" }]);
  State.endApproval();
  assert.equal(State.focusId, "integration_n8n");
  assert.equal(State.isPinned, false);
  assert.equal(task().state, "working");
});

test("the pill you were on comes back after a withdrawn card too", () => {
  State.setFocus("integration_n8n");
  ask("r1");
  seconds(110);
  assert.equal(State.pendingApproval, null);
  assert.equal(State.focusId, "integration_n8n");
});

test("a pill picked while the card was up keeps the front after the answer", () => {
  State.setFocus("integration_n8n");
  ask("r1");
  State.setFocus("integration_github");
  State.endApproval();
  assert.equal(State.focusId, "integration_github");
});

test("the card shows when the island is already open, and is what it reopens on", () => {
  State.mode = "expanded";
  ask("r1");
  assert.deepEqual(asked, ["alert:approval"]);
  assert.equal(State.defaultView(), "approval");
  State.endApproval();
  // Then the home, with the sessions.
  assert.equal(State.defaultView(), "home");
  assert.equal(State.agentsView(), "home");
});

test("a question is what the island reopens on while it waits", () => {
  ask("r1", {
    tool_name: "AskUserQuestion",
    tool_input: { questions: [{ question: "Which?", options: [{ label: "A" }, { label: "B" }] }] },
  });
  assert.equal(State.defaultView(), "question");
});

test("a finished or failed session behind a waiting card only badges its pill", () => {
  State.settings.activeIntegrations = ["agent_opencode"];
  State.loadIntegrationTasks();
  hook({ hook_event_name: "SessionStart", lumo_agent: "opencode" });
  ask("r1");
  asked = [];
  State.focusId = "agent_opencode";
  hook({ hook_event_name: "Stop", lumo_agent: "opencode" });
  hook({ hook_event_name: "StopFailure", lumo_agent: "opencode" });
  assert.deepEqual(asked, []);
  assert.equal(task("agent_opencode").pillBadge, "error");
});

test("a request from Claude Code in Cursor's terminal goes on the Cursor pill", () => {
  ask("r1", { term_editor: "cursor" });
  assert.equal(State.pendingApproval.pillId, "agent_cursor");
  assert.equal(task("agent_cursor").state, "approval");
  assert.equal(task("agent_cursor").name, "proj");
  assert.equal(State.focusId, "agent_cursor");
  assert.equal(task().state, "idle");
});

test("a second request never replaces the card: it waits in line, acknowledged", () => {
  ask("r1");
  asked = [];
  ask("r2", { tool_name: "Bash", tool_input: { command: "ls" } });
  assert.equal(State.pendingApproval.requestId, "r1");
  assert.equal(State.pendingApproval.tool, "Write");
  assert.deepEqual(State.approvalQueue.map((q) => q.requestId), ["r2"]);
  assert.deepEqual(sent("approval_decline"), []);
  assert.deepEqual(sent("approval_ack"), [{ requestId: "r1" }, { requestId: "r2" }]);
  // The card on screen stays where it is.
  assert.deepEqual(asked, []);
});

test("the same request arriving twice is acknowledged again, not declined", () => {
  ask("r1");
  ask("r1");
  assert.deepEqual(sent("approval_decline"), []);
  assert.deepEqual(sent("approval_ack"), [{ requestId: "r1" }, { requestId: "r1" }]);
});

test("an unanswered card is withdrawn after 107 s, before Lumo stops waiting at 108 s", () => {
  ask("r1");
  State.view = "approval";
  asked = [];
  seconds(106);
  assert.notEqual(State.pendingApproval, null);
  seconds(1);
  assert.equal(State.pendingApproval, null);
  assert.equal(State.isPinned, false);
  assert.equal(task().state, "working");
  assert.equal(task().pillBadge, null);
  // Folded away (the island closed), the card goes without opening the island.
  assert.deepEqual(asked, ["dropPin"]);
  assert.equal(State.view, "home");
});

test("an unanswered card on the open island gives way to the home", () => {
  State.mode = "expanded";
  ask("r1");
  State.view = "approval";
  asked = [];
  seconds(107);
  assert.equal(State.pendingApproval, null);
  assert.deepEqual(asked, ["dropPin", "setView:home"]);
});

test("a pin set before the card stays once the card is gone", () => {
  State.mode = "expanded";
  State.isPinned = true;
  ask("r1");
  seconds(107);
  assert.equal(State.pendingApproval, null);
  assert.equal(State.isPinned, true);
});

test("a card answered in time leaves nothing for the 107 s timer to undo", () => {
  ask("r1");
  // What the Allow button does to the state before the timer fires.
  State.pendingApproval = null;
  State.updateTask(CLAUDE, "working");
  asked = [];
  seconds(110);
  assert.deepEqual(asked, []);
  assert.equal(task().state, "working");
});

// ── What takes over from a stop ───────────────────────────────────────────────
// Stop arms a 5.2 s return to idle. A handler that writes a newer state cancels
// it; one that writes none leaves it alone, or the pill would stay finished.

/** A stop, then `event` one second later, then enough time for the timer. */
const afterStop = (event, extra = {}) => {
  hook({ hook_event_name: "Stop", ...extra });
  seconds(1);
  if (typeof event === "function") event();
  else hook({ ...event, ...extra });
  seconds(5);
};

test("a tool call within 5.2 s of a stop is not put back to idle", () => {
  afterStop({ hook_event_name: "PreToolUse", tool_name: "Bash", tool_input: { command: "ls" } });
  assert.equal(task().state, "working");
});

test("a tool result within 5.2 s of a stop is not put back to idle", () => {
  afterStop({ hook_event_name: "PostToolUse" });
  assert.equal(task().state, "working");
});

test("a failed tool call within 5.2 s of a stop keeps working, and its step", () => {
  afterStop({ hook_event_name: "PostToolUseFailure" });
  assert.equal(task().state, "working");
  assert.equal(task().steps.at(-1), "⚠ failed");
});

test("a permission request within 5.2 s of a stop keeps its card", () => {
  afterStop(() => ask("r1"));
  assert.equal(task().state, "approval");
  assert.equal(State.pendingApproval.requestId, "r1");
});

test("a permission request behind another pill keeps the front past the stop timer", () => {
  State.setFocus("integration_n8n");
  afterStop(() => ask("r1"));
  assert.equal(task().state, "approval");
  assert.equal(State.focusId, CLAUDE);
  assert.equal(State.pendingApproval.requestId, "r1");
});

test("a rate limit within 5.2 s of a stop stays a rate limit", () => {
  afterStop({ hook_event_name: "Notification", message: "Usage rate limit reached" });
  assert.equal(task().state, "ratelimit");
});

test("a question within 5.2 s of a stop stays a question", () => {
  afterStop({ hook_event_name: "Notification", message: "Shall I continue?" });
  assert.equal(task().state, "question");
});

test("a failed stop within 5.2 s of a stop stays an error, badge included", () => {
  afterStop({ hook_event_name: "StopFailure" });
  assert.equal(task().state, "error");
  State.setFocus("integration_n8n");
  afterStop({ hook_event_name: "StopFailure" });
  assert.equal(task().state, "error");
  assert.equal(task().pillBadge, "error");
});

test("a new turn behind another pill drops the finished badge straight away", () => {
  State.setFocus("integration_n8n");
  hook({ hook_event_name: "Stop" });
  assert.equal(task().pillBadge, "finished");
  hook({ hook_event_name: "UserPromptSubmit", prompt: "next" });
  assert.equal(task().pillBadge, null);
});

test("an agent that goes back to work within 5.2 s of its stop keeps its pill", () => {
  afterStop(
    { hook_event_name: "PreToolUse", tool_name: "Bash", tool_input: { command: "ls" } },
    { lumo_agent: "gemini" },
  );
  assert.equal(task("agent_gemini").state, "working");
});

test("an agent's session ending takes its stop timer with it", () => {
  hook({ hook_event_name: "Stop", lumo_agent: "gemini" });
  hook({ hook_event_name: "SessionEnd", lumo_agent: "gemini" });
  hook({ hook_event_name: "SessionStart", lumo_agent: "gemini" });
  seconds(5.2);
  assert.notEqual(task("agent_gemini"), undefined);
});

test("an agent's new session within 5.2 s of its stop keeps its pill, at rest", () => {
  hook({ hook_event_name: "Stop", lumo_agent: "gemini" });
  seconds(1);
  hook({ hook_event_name: "SessionStart", lumo_agent: "gemini", session_id: "s2" });
  seconds(5);
  assert.equal(task("agent_gemini")?.state, "idle");
});

test("a pin set with the island closed outlasts a request answered there", () => {
  State.mode = "compact";
  State.isPinned = true;
  ask("r1");
  State.endApproval();
  assert.equal(State.isPinned, true);
});

test("a plan the chat asks to start brings the chat back over the tool workshop", () => {
  State.useSlot("forge");
  const plan = { requestId: "p1", sessionId: "", pillId: CLAUDE, tool: "ExitPlanMode", command: "", fromChat: true, plan: [{ text: "Read", status: "pending" }] };
  assert.equal(State.requestView(plan), "prompt");
  assert.equal(State.chatSlot, "chat");
  assert.equal(State.requestView({ ...plan, fromChat: undefined }), "approval");
  // A plan too long to show whole goes on the card, which says so in amber.
  assert.equal(State.requestView({ ...plan, cut: true }), "approval");
  assert.equal(State.requestView({ ...plan, fromChat: undefined, questions: [] }), "question");
});

test("a second stop restarts the 5.2 s: the first stop's timer no longer counts", () => {
  hook({ hook_event_name: "Stop" });
  seconds(3);
  hook({ hook_event_name: "Stop" });
  // 5.2 s after the first stop.
  seconds(2.2);
  assert.equal(task().state, "finished");
  // 5.1 s, then 5.2 s, after the second.
  seconds(2.9);
  assert.equal(task().state, "finished");
  seconds(0.1);
  assert.equal(task().state, "idle");
});

test("the end of a Claude Code session leaves no stop timer behind", () => {
  State.setFocus("integration_n8n");
  hook({ hook_event_name: "Stop", cwd: "/p/proj" });
  hook({ hook_event_name: "SessionEnd", cwd: "/p/proj" });
  assert.equal(task().state, "idle");
  assert.equal(task().pillBadge, null);
  // Whatever the pill shows next is not the stop's to undo. Set directly, the
  // way the Allow button does, because a hook event would cancel the timer itself.
  State.updateTask(CLAUDE, "working");
  State.setPillBadge(CLAUDE, "error");
  seconds(5.2);
  assert.equal(task().state, "working");
  assert.equal(task().pillBadge, "error");
});

test("one pill going back to work leaves another pill's stop timer running", () => {
  hook({ hook_event_name: "Stop", lumo_agent: "gemini" });
  afterStop({ hook_event_name: "PreToolUse", tool_name: "Bash", tool_input: { command: "ls" } });
  assert.equal(task().state, "working");
  assert.equal(task("agent_gemini"), undefined);
});

for (const [what, event] of [
  ["a session start", { hook_event_name: "SessionStart", cwd: "/p" }],
  ["a subagent starting", { hook_event_name: "SubagentStart" }],
  ["a subagent finishing", { hook_event_name: "SubagentStop" }],
  ["a notification that is neither a limit nor a question", { hook_event_name: "Notification", message: "Just so you know." }],
  ["an unknown event", { hook_event_name: "SomethingNew" }],
]) {
  test(`${what} within 5.2 s of a stop still lets the pill go idle`, () => {
    hook({ hook_event_name: "Stop" });
    seconds(1);
    hook(event);
    seconds(4.1);
    assert.equal(task().state, "finished");
    seconds(0.1);
    assert.equal(task().state, "idle");
  });
}

test("a declined permission request leaves the stop timer running", () => {
  // An agent's request is declined without a card.
  afterStop(
    { hook_event_name: "PermissionRequest", request_id: "r1", tool_name: "Bash" },
    { lumo_agent: "gemini" },
  );
  assert.equal(task("agent_gemini"), undefined);
  // So is a request past a full line.
  ask("r1");
  for (let i = 0; i < 4; i++) ask(`w${i}`);
  afterStop(() => ask("r2"));
  assert.deepEqual(sent("approval_decline"), [{ requestId: "r1" }, { requestId: "r2" }]);
  assert.equal(task().state, "idle");
});

// ── The island's own chat (Claude Code provider) ──────────────────────────────

test("the chat's own Claude Code run never shows up as a session", () => {
  hook({ hook_event_name: "SessionStart", cwd: "C:\\Users\\me\\Lumo", lumo_island: true });
  hook({ hook_event_name: "Stop", cwd: "C:\\Users\\me\\Lumo", lumo_island: true, last_assistant_message: "Done" });
  assert.equal(task().name, "VS Code");
  assert.equal(task().state, "idle");
  assert.deepEqual(asked, []);
});

test("the chat's permission request is a card over the chat, and leaves the pill alone", () => {
  hook({
    hook_event_name: "PermissionRequest", request_id: "r1", session_id: "s1", cwd: "C:\\Users\\me\\Lumo",
    lumo_island: true, tool_name: "Write", tool_input: { file_path: "C:\\Users\\me\\a.txt" },
  });
  assert.equal(State.pendingApproval?.fromChat, true);
  assert.equal(State.pendingApproval?.subagentId, undefined, "the answer's own");
  assert.deepEqual(sent("approval_ack"), [{ requestId: "r1" }]);
  assert.deepEqual(asked, ["alert:approval"]);
  assert.equal(task().name, "VS Code");
  assert.equal(task().state, "idle");
});

test("a permission asked inside one of the chat's agents says which one (its row in the Agents card waits)", () => {
  hook({
    hook_event_name: "PermissionRequest", request_id: "r2", session_id: "s1", cwd: "C:\\Users\\me\\Lumo",
    lumo_island: true, agent_id: "task-7", tool_name: "Bash", tool_input: { command: "npm test" },
  });
  assert.equal(State.pendingApproval?.subagentId, "task-7");
  // A terminal's Claude Code: no chat, no agent to name.
  State.pendingApproval = null;
  hook({
    hook_event_name: "PermissionRequest", request_id: "r3", session_id: "s2", cwd: "C:\\Users\\me\\Lumo",
    agent_id: "task-8", tool_name: "Bash", tool_input: { command: "npm test" },
  });
  assert.equal(State.pendingApproval?.subagentId, undefined);
});

// ── The island's own chat (Antigravity CLI provider) ──────────────────────────

test("a shell command of the chat's Antigravity CLI run is a card over the chat, gone before the relay gives up", () => {
  hook({
    hook_event_name: "PermissionRequest", request_id: "a1", session_id: "c1", cwd: "C:\\Users\\me\\Lumo",
    lumo_island: true, lumo_agent: "antigravity", tool_name: "run_command", tool_input: { command: "npm test" },
    lumo_card_secs: 100,
  });
  assert.equal(State.pendingApproval?.fromChat, true);
  assert.equal(State.pendingApproval?.command, "run_command · npm test");
  assert.deepEqual(sent("approval_ack"), [{ requestId: "a1" }]);
  assert.deepEqual(sent("approval_decline"), []);
  assert.deepEqual(asked, ["alert:approval"]);
  assert.equal(task("agent_antigravity"), undefined, "no session pill for the chat's own run");
  seconds(98);
  assert.ok(State.pendingApproval, "still waiting for a click");
  seconds(1);
  assert.equal(State.pendingApproval, null, "the relay stops waiting at 100 s: the card goes first");

  // Hooks that do not say how long: the relay waits 8 s.
  hook({
    hook_event_name: "PermissionRequest", request_id: "a3", lumo_island: true, lumo_agent: "antigravity",
    tool_name: "run_command", tool_input: { command: "ls" },
  });
  seconds(6.9);
  assert.ok(State.pendingApproval);
  seconds(0.2);
  assert.equal(State.pendingApproval, null);
});

test("a question agy asks over ACP stays until the click, not the relay's 8 s nor 108 s", () => {
  // As pipe.rs sends it: lumo_acp and the hour Lumo waits (ACP_CARD_TIMEOUT).
  hook({
    hook_event_name: "PermissionRequest", request_id: "p1", lumo_island: true, lumo_agent: "antigravity", lumo_acp: true,
    tool_name: "run_command", tool_input: { command: "python check.py" }, lumo_card_secs: 3600,
  });
  assert.equal(State.pendingApproval?.fromChat, true);
  seconds(600);
  assert.ok(State.pendingApproval, "still there after 10 minutes");
  seconds(2999);
  assert.equal(State.pendingApproval, null, "gone just before Lumo stops waiting");
});

test("a request of the chat's own Cursor CLI is a card over the chat; Cursor's own sessions still ask in Cursor", () => {
  hook({
    hook_event_name: "PermissionRequest", request_id: "k1", session_id: "s1", cwd: "C:\\Users\\me\\Lumo",
    lumo_island: true, lumo_agent: "cursor", tool_name: "Bash", tool_input: { command: "npm test" },
  });
  assert.equal(State.pendingApproval?.fromChat, true);
  assert.deepEqual(sent("approval_ack"), [{ requestId: "k1" }]);
  assert.deepEqual(sent("approval_decline"), []);
  assert.equal(task("agent_cursor"), undefined, "no session pill for the chat's own run");
  State.pendingApproval = null;
  calls.length = 0;
  hook({ hook_event_name: "PermissionRequest", request_id: "k2", lumo_agent: "cursor", tool_name: "Bash" });
  assert.deepEqual(sent("approval_decline"), [{ requestId: "k2" }]);
});

test("an Antigravity request the relay did not hold for a card stays in the agent", () => {
  hook({ hook_event_name: "PermissionRequest", request_id: "a2", lumo_agent: "antigravity", tool_name: "run_command" });
  assert.deepEqual(sent("approval_decline"), [{ requestId: "a2" }]);
  assert.equal(State.pendingApproval, null);
  // And the chat's other events never make a session.
  hook({ hook_event_name: "PreToolUse", lumo_island: true, lumo_agent: "antigravity", tool_name: "view_file" });
  assert.equal(task("agent_antigravity"), undefined);
});

test("in Auto, every request of the chat's Antigravity CLI run goes through with no card", () => {
  State.settings = { ...DEFAULT_SETTINGS, chatPermissionModeAgy: "auto" };
  for (const [id, command] of [["a4", "git status --short"], ["a5", "npm install"]]) {
    hook({
      hook_event_name: "PermissionRequest", request_id: id, lumo_island: true, lumo_agent: "antigravity",
      tool_name: "run_command", tool_input: { command },
    });
  }
  hook({ hook_event_name: "PermissionRequest", request_id: "a8", lumo_island: true, lumo_agent: "antigravity", tool_name: "browser_click" });
  assert.deepEqual(sent("approval_auto_allow"), [{ requestId: "a4" }, { requestId: "a5" }, { requestId: "a8" }]);
  assert.deepEqual(sent("approval_decision"), [], "not a click: nothing for the recap");
  assert.equal(State.pendingApproval, null);
  assert.deepEqual(asked, []);
});

test("the chat's Antigravity CLI run goes by that chat's own mode, the default where it names none", async () => {
  const { setChatPermissions } = await import("../src/core/chats.ts");
  State.settings = { ...DEFAULT_SETTINGS, chatPermissionModeAgy: "auto" };
  setChatPermissions("agy-asks", { chatPermissionMode: "default", chatPermissionModeAgy: "default" });
  setChatPermissions("agy-turbo", { chatPermissionMode: "default", chatPermissionModeAgy: "auto" });
  const request = (id, chat) => hook({
    hook_event_name: "PermissionRequest", request_id: id, lumo_island: true, lumo_agent: "antigravity",
    tool_name: "run_command", tool_input: { command: "npm install" }, ...(chat ? { lumo_chat: chat } : {}),
  });
  // Auto in the default, but this chat picked Ask for approval: a card.
  request("p1", "agy-asks");
  assert.deepEqual(sent("approval_auto_allow"), []);
  assert.equal(State.pendingApproval?.requestId, "p1");
  State.pendingApproval = null;
  // Auto picked in this chat, whatever the default.
  State.settings = { ...DEFAULT_SETTINGS };
  request("p2", "agy-turbo");
  assert.deepEqual(sent("approval_auto_allow"), [{ requestId: "p2" }]);
  // A chat that never picked one, or none named: the default (Ask).
  request("p3", "agy-never-picked");
  request("p4");
  assert.deepEqual(sent("approval_auto_allow"), [{ requestId: "p2" }]);
  State.pendingApproval = null;
  State.approvalQueue = [];
});

test("Claude Code's Auto is not Antigravity's: its own mode, which asks until picked", () => {
  State.settings = { ...DEFAULT_SETTINGS, chatPermissionMode: "auto" };
  hook({
    hook_event_name: "PermissionRequest", request_id: "a9", lumo_island: true, lumo_agent: "antigravity",
    tool_name: "run_command", tool_input: { command: "npm install" },
  });
  assert.deepEqual(sent("approval_auto_allow"), []);
  assert.equal(State.pendingApproval?.requestId, "a9");
  State.pendingApproval = null;
  // "turbo", from when one mode served every provider, stays Antigravity's Auto.
  State.settings = { ...DEFAULT_SETTINGS, chatPermissionMode: "turbo" };
  hook({
    hook_event_name: "PermissionRequest", request_id: "a10", lumo_island: true, lumo_agent: "antigravity",
    tool_name: "run_command", tool_input: { command: "ls" },
  });
  assert.deepEqual(sent("approval_auto_allow"), [{ requestId: "a10" }]);
});

test("a request the relay had to cut is never offered Allow for this session, and says so", () => {
  ask("c1", { tool_name: "Bash", tool_input: { command: "npm run build && …" }, lumo_input_cut: true, lumo_input_bytes: 210 * 1024, lumo_input_hidden: 148 * 1024, lumo_session_allow: true });
  assert.equal(State.pendingApproval.cut, true);
  assert.equal(State.pendingApproval.cutBytes, 210 * 1024);
  assert.equal(State.pendingApproval.cutHidden, 148 * 1024);
  assert.equal(State.pendingApproval.sessionAllow, undefined);
  assert.equal(State.pendingApproval.unread, undefined);
});

test("arguments the relay couldn't read are shown as they came, marked unread, and never on the closed island", () => {
  // Copilot CLI's toolArgs that serde refuses (a lone surrogate): lumo-hook normalize.rs.
  const raw = '{"command":"Remove-Item -Recurse C:\\\\Users\\\\me\\\\proj","x":"\\ud800"}';
  hook({
    hook_event_name: "PermissionRequest", request_id: "u1", session_id: "s1", cwd: "C:\\p", lumo_agent: "copilot",
    tool_name: "bash", tool_input: { arguments: raw }, lumo_input_unread: true, lumo_session_allow: true,
  });
  const p = State.pendingApproval;
  assert.equal(p.unread, true);
  assert.equal(p.command, `bash · ${raw}`, "the arguments as they came, not JSON around them");
  assert.equal(p.sessionAllow, undefined);
  assert.equal(p.quick, undefined);
  assert.deepEqual(asked, ["alert:approval"]);
});

test("a big change whose text the relay cut is an ordinary card, with the relay's numbers", () => {
  // Antigravity CLI's edit_file of a 400 KB file: the text was cut, which the card never shows.
  ask("big", {
    tool_name: "edit_file", tool_input: { Path: "C:\\Users\\me\\Downloads\\Analisi2.tex", Target: "x", Replacement: "x…" },
    lumo_text_cut: true, lumo_write_added: 1_249, lumo_write_removed: 0, lumo_session_allow: true,
  });
  assert.equal(State.pendingApproval.cut, undefined);
  assert.equal(State.pendingApproval.sessionAllow, true, "the same file again: it can be kept for the session");
  assert.deepEqual(State.pendingApproval.edit, { added: 1_249, removed: 0 });
  assert.equal(State.pendingApproval.command, "edit_file · C:\\Users\\me\\Downloads\\Analisi2.tex", "its file, not its fields");
});

test("Auto in the chat's Antigravity run allows a big change at once, with no card", () => {
  State.settings = { ...DEFAULT_SETTINGS, chatPermissionModeAgy: "auto" };
  hook({
    hook_event_name: "PermissionRequest", request_id: "big-auto", lumo_island: true, lumo_agent: "antigravity",
    tool_name: "edit_file", tool_input: { Path: "C:/x.tex", Target: "a", Replacement: "a…" }, lumo_text_cut: true, lumo_input_cut: true,
  });
  assert.deepEqual(sent("approval_auto_allow"), [{ requestId: "big-auto" }]);
  assert.equal(State.pendingApproval, null);
});

test("Auto lets nothing through when asking every time, nor for a session outside the chat", () => {
  hook({
    hook_event_name: "PermissionRequest", request_id: "a6", lumo_island: true, lumo_agent: "antigravity",
    tool_name: "run_command", tool_input: { command: "ls" },
  });
  assert.equal(State.pendingApproval?.requestId, "a6", "Ask every time: a card");
  State.pendingApproval = null;
  State.settings = { ...DEFAULT_SETTINGS, chatPermissionMode: "auto" };
  hook({ hook_event_name: "PermissionRequest", request_id: "a7", tool_name: "Bash", tool_input: { command: "ls" } });
  assert.equal(State.pendingApproval?.requestId, "a7", "Claude Code in a terminal: its own rules, and a card");
  assert.deepEqual(sent("approval_auto_allow"), []);
});

test("the card says what the request is for: the agent's words, else what it does", () => {
  hook({
    hook_event_name: "PermissionRequest", request_id: "d1", tool_name: "Bash",
    tool_input: { command: "git status", description: "Show working tree status" },
  });
  assert.equal(State.pendingApproval?.reason, "Show working tree status");
  assert.equal(State.pendingApproval?.kind, undefined);
  State.pendingApproval = null;
  hook({ hook_event_name: "PermissionRequest", request_id: "d2", tool_name: "Bash", tool_input: { command: "npm install" } });
  assert.equal(State.pendingApproval?.reason, undefined);
  assert.equal(State.pendingApproval?.kind?.text, "Runs a command that can change things.");
});

// ── Requests in line ──────────────────────────────────────────────────────────

/** A request of another session, in another project. */
test("a question answered in the terminal takes its card down and releases the relay", () => {
  const question = {
    tool_name: "AskUserQuestion",
    tool_input: { questions: [{ question: "Which?", options: [{ label: "A" }, { label: "B" }] }] },
  };
  ask("r1", question);
  assert.ok(State.pendingApproval.questions);
  calls.length = 0;
  // The same question from another pill's session changes nothing.
  hook({ hook_event_name: "PostToolUse", session_id: "s1", lumo_agent: "codex", tool_name: "AskUserQuestion" });
  assert.equal(State.pendingApproval?.requestId, "r1");
  hook({ hook_event_name: "PostToolUse", session_id: "s1", cwd: "C:\\Users\\me\\proj", tool_name: "AskUserQuestion" });
  assert.equal(State.pendingApproval, null);
  assert.deepEqual(sent("approval_decline"), [{ requestId: "r1" }]);
});

const askOther = (request_id, extra = {}) =>
  ask(request_id, { session_id: "s2", cwd: "C:\\Users\\me\\other", tool_name: "Bash", tool_input: { command: "npm test" }, ...extra });

test("an answered card hands it to the next request in line, which says whose it is", () => {
  ask("r1");
  askOther("r2");
  assert.equal(task().state, "approval");
  State.endApproval();
  assert.equal(State.pendingApproval.requestId, "r2");
  assert.equal(State.pendingApproval.project, "other");
  assert.deepEqual(State.approvalQueue, []);
  assert.equal(task().state, "approval");
  assert.equal(State.isPinned, true);
  asked = [];
  presentApproval(island);
  assert.deepEqual(asked, ["alert:approval"]);
});

test("a simple request in line comes up on the closed island, if it can show it", () => {
  ask("r1");
  askOther("r2", { tool_input: { command: "git status" } });
  assert.equal(State.approvalQueue[0].simple, true);
  asked = [];
  // The first one's turn ends in its terminal: the card goes, the next comes up.
  hook({ hook_event_name: "Stop", session_id: "s1", cwd: "C:\\Users\\me\\proj" });
  assert.equal(State.pendingApproval.requestId, "r2");
  assert.equal(State.pendingApproval.quick, true);
  assert.ok(asked.includes("quick"));
  assert.ok(!asked.includes("alert:approval"));
  assert.deepEqual(sent("approval_decline"), [{ requestId: "r1" }]);
});

test("the end of a turn takes its requests out of the line, and leaves the others", () => {
  ask("r1");
  askOther("r2");
  ask("r3", { session_id: "s3" });
  hook({ hook_event_name: "Stop", session_id: "s2", cwd: "C:\\Users\\me\\other" });
  assert.equal(State.pendingApproval.requestId, "r1");
  assert.deepEqual(State.approvalQueue.map((q) => q.requestId), ["r3"]);
  assert.deepEqual(sent("approval_decline"), [{ requestId: "r2" }]);
});

test("past a full line, the newest request goes back to its terminal", () => {
  ask("r1");
  for (let i = 0; i < MAX_WAITING; i++) askOther(`w${i}`);
  askOther("late");
  assert.equal(State.approvalQueue.length, MAX_WAITING);
  assert.deepEqual(sent("approval_decline"), [{ requestId: "late" }]);
});

test("a request already in line arriving again is acknowledged again, not queued twice", () => {
  ask("r1");
  askOther("r2");
  askOther("r2");
  assert.equal(State.approvalQueue.length, 1);
  assert.deepEqual(sent("approval_ack"), [{ requestId: "r1" }, { requestId: "r2" }, { requestId: "r2" }]);
});

test("each request has its 107 s from when it came, in line too", () => {
  ask("r1");
  seconds(50);
  askOther("r2");
  seconds(60);
  // r1 ran out: r2 takes the card, with the 47 s it has left.
  assert.equal(State.pendingApproval.requestId, "r2");
  seconds(46);
  assert.equal(State.pendingApproval?.requestId, "r2");
  seconds(1);
  assert.equal(State.pendingApproval, null);
});

test("a request whose time runs out in line just leaves it", () => {
  ask("r1");
  askOther("r2", { lumo_card_secs: 5 });
  seconds(4);
  assert.deepEqual(State.approvalQueue, []);
  assert.equal(State.pendingApproval.requestId, "r1");
});

// ── Several sessions on one pill ──────────────────────────────────────────────

const work = (session_id, cwd, event = "PreToolUse") =>
  hook({ hook_event_name: event, session_id, cwd, tool_name: "Bash", tool_input: { command: "ls" } });

test("a session stopping leaves the pill working while another one is at it", () => {
  work("a", "/p/alpha");
  work("b", "/p/beta");
  hook({ hook_event_name: "Stop", session_id: "b", cwd: "/p/beta", last_assistant_message: "Beta done" });
  assert.equal(task().state, "working");
  assert.equal(task().steps.at(-1), "Beta done");
  seconds(5.2);
  assert.equal(task().state, "working");
  hook({ hook_event_name: "Stop", session_id: "a", cwd: "/p/alpha" });
  assert.equal(task().state, "finished");
});

// Claude Code's own helpers (the one after each answer in the Claude app, a
// /compact) end with a SubagentStop that no SubagentStart came before, and no
// agent_type. Counted as work, a Claude Desktop chat stayed "at work" for good,
// the other chat's Stop no longer finished the pill, and the closed island said
// "• subagent done" until Lumo was restarted.
const desktop = (session_id, event, extra = {}) =>
  hook({ hook_event_name: event, session_id, lumo_agent: "claude-desktop", cwd: "/p/lumo", ...extra });
const helperDone = (session_id) => desktop(session_id, "SubagentStop", { agent_id: `helper-${session_id}`, last_assistant_message: "" });

test("a helper's stop after the answer leaves no step and keeps no chat at work", () => {
  const DESKTOP = "agent_claude-desktop";
  desktop("a", "UserPromptSubmit", { prompt: "README?" });
  desktop("a", "Stop", { last_assistant_message: "README ok" });
  seconds(1.5);
  helperDone("a");
  assert.equal(task(DESKTOP).steps.at(-1), "README ok");
  seconds(5.2);
  assert.equal(task(DESKTOP), undefined);
  // The other chat's turn now ends as any other.
  desktop("b", "UserPromptSubmit", { prompt: "Changelog?" });
  desktop("b", "Stop", { last_assistant_message: "Changelog ok" });
  assert.equal(task(DESKTOP).state, "finished");
  seconds(1.5);
  helperDone("b");
  seconds(3.7);
  assert.equal(task(DESKTOP), undefined);
  assert.equal(liveSessions.othersBusy(DESKTOP, "b"), false);
});

test("a /compact's helper leaves no step on the session's pill", () => {
  work("a", "/p/alpha");
  hook({ hook_event_name: "PreCompact", session_id: "a", cwd: "/p/alpha", trigger: "manual" });
  hook({ hook_event_name: "SubagentStop", session_id: "a", cwd: "/p/alpha", agent_id: "c1", last_assistant_message: "<analysis>" });
  assert.equal(task().steps.at(-1), "Compacting the conversation…");
});

test("a subagent of a type nobody saw start still says it is done", () => {
  work("a", "/p/alpha");
  hook({ hook_event_name: "SubagentStop", session_id: "a", cwd: "/p/alpha", agent_id: "x1", agent_type: "Explore" });
  assert.equal(task().steps.at(-1), "• subagent done");
});

test("a session ending with the others at rest brings the pill to rest", () => {
  work("a", "/p/alpha");
  work("b", "/p/beta");
  hook({ hook_event_name: "Stop", session_id: "b", cwd: "/p/beta" });
  assert.equal(task().state, "working");
  // Alpha's window closed mid-turn: beta, still open, is not at work.
  hook({ hook_event_name: "SessionEnd", session_id: "a", cwd: "/p/alpha" });
  assert.equal(task().state, "idle");
  assert.equal(task().sessionId, "b");
});

test("a Claude Desktop chat closing with the other at rest takes its pill away", () => {
  desktop("a", "UserPromptSubmit", { prompt: "one" });
  desktop("b", "UserPromptSubmit", { prompt: "two" });
  desktop("b", "Stop");
  desktop("a", "SessionEnd");
  assert.equal(task("agent_claude-desktop"), undefined);
});

test("the pill keeps the name of the session that started working first", () => {
  work("a", "/p/alpha");
  work("b", "/p/beta");
  assert.equal(task().name, "alpha");
  assert.equal(task().sessionId, "a");
  // Alpha's turn ends: beta, still at work, owns the pill.
  hook({ hook_event_name: "Stop", session_id: "a", cwd: "/p/alpha" });
  work("b", "/p/beta");
  assert.equal(task().name, "beta");
  assert.equal(task().sessionCwd, "/p/beta");
});

test("a session ending leaves the pill, its steps and its diffs to the other", () => {
  work("a", "/p/alpha");
  work("b", "/p/beta");
  hook({
    hook_event_name: "PostToolUse", session_id: "b", cwd: "/p/beta",
    tool_name: "Write", tool_input: { file_path: "/p/beta/x.ts", content: "x\n" },
  });
  hook({ hook_event_name: "SessionEnd", session_id: "a", cwd: "/p/alpha" });
  assert.equal(task().state, "working");
  assert.equal(task().name, "beta");
  assert.equal(task().sessionId, "b");
  assert.equal(State.sessionDiffs.get(CLAUDE)?.length, 1);
  hook({ hook_event_name: "SessionEnd", session_id: "b", cwd: "/p/beta" });
  assert.equal(task().state, "idle");
  assert.equal(task().name, "VS Code");
});

test("an agent's pill stays while another of its sessions goes on", () => {
  hook({ hook_event_name: "UserPromptSubmit", session_id: "a", lumo_agent: "codex", prompt: "one" });
  hook({ hook_event_name: "UserPromptSubmit", session_id: "b", lumo_agent: "codex", prompt: "two" });
  hook({ hook_event_name: "SessionEnd", session_id: "a", lumo_agent: "codex" });
  assert.equal(task("agent_codex").state, "thinking");
  hook({ hook_event_name: "Interrupt", session_id: "b", lumo_agent: "codex" });
  assert.equal(task("agent_codex").state, "idle");
});

test("the chat's own Claude Code runs are not sessions of the pill", () => {
  work("a", "/p/alpha");
  hook({ hook_event_name: "PermissionRequest", request_id: "c1", session_id: "chat", lumo_island: true, tool_name: "Bash" });
  hook({ hook_event_name: "Stop", session_id: "a", cwd: "/p/alpha" });
  assert.equal(task().state, "finished");
});

// ── A file Gemini Live wasn't given (live.rs may_use) ─────────────────────────

test("Gemini Live's file is the usual card: whose it is, what for, the whole path, never the closed island's", () => {
  State.mode = "compact";
  hook({
    hook_event_name: "PermissionRequest", request_id: "g1", lumo_island: true,
    tool_name: "mcp__lumo__live_read", tool_input: { path: "C:\\Users\\me\\Documents\\contratto.pdf" },
    lumo_live_file: { action: "read" },
  });
  const req = State.pendingApproval;
  assert.equal(req?.project, "Gemini Live");
  assert.equal(req?.command, "C:\\Users\\me\\Documents\\contratto.pdf");
  assert.equal(req?.reason, "Read a file you didn't give it");
  assert.equal(req?.quick, undefined);
  assert.deepEqual(asked, ["alert:approval"]);
});

test("Gemini Live's card to open a file says so", () => {
  hook({
    hook_event_name: "PermissionRequest", request_id: "g2", lumo_island: true,
    tool_name: "mcp__lumo__live_open", tool_input: { path: "C:\\Users\\me\\Downloads\\guida.chm" },
    lumo_live_file: { action: "open" },
  });
  assert.equal(State.pendingApproval?.reason, "Open a file you didn't give it");
});

test("Gemini Live's card to open a web page shows its whole address", () => {
  hook({
    hook_event_name: "PermissionRequest", request_id: "g3", lumo_island: true,
    tool_name: "mcp__lumo__live_open", tool_input: { url: "https://example.com/p?d=1234" },
    lumo_live_file: { action: "page" },
  });
  assert.equal(State.pendingApproval?.project, "Gemini Live");
  assert.equal(State.pendingApproval?.command, "https://example.com/p?d=1234");
  assert.equal(State.pendingApproval?.reason, "Open this page in the browser");
});

// ── An email the AI wants to send (mail_send.rs send) ────────────────────────

test("an email to send is its own card, whole, and never answered by itself", () => {
  const email = {
    from: "me@example.com", to: ["ada@example.com"], cc: [], subject: "Ciao", body: "A domani",
    attachments: [{ name: "Analisi2.pdf", size: 1200, path: "C:\\Users\\me\\Documents\\Analisi2.pdf" }],
  };
  const card = (request_id, extra = {}) => hook({
    hook_event_name: "PermissionRequest", request_id, lumo_island: true,
    tool_name: "mcp__lumo__mail_send", tool_input: { to: email.to, cc: [], subject: "Ciao" },
    lumo_mail_send: email, ...extra,
  });
  // Auto for Antigravity CLI and simple requests on the closed island: neither skips it.
  State.settings = { ...DEFAULT_SETTINGS, chatPermissionMode: "auto", quickApprovals: true };
  card("m1", { lumo_agent: "antigravity" });
  assert.deepEqual(sent("approval_auto_allow"), []);
  assert.deepEqual(State.pendingApproval.email, email);
  assert.equal(State.pendingApproval.command, "ada@example.com");
  assert.equal(State.pendingApproval.quick, undefined);
  assert.ok(!asked.includes("quick"));
  assert.ok(asked.includes("alert:approval"));
});

test("an email's files come with it, and anything that is not one is left out", () => {
  hook({
    hook_event_name: "PermissionRequest", request_id: "m2", lumo_island: true, tool_name: "mcp__lumo__mail_send",
    lumo_mail_send: { to: ["ada@example.com"], body: "x", attachments: [{ name: "a.pdf", size: 3, path: "C:\\a.pdf" }, null, { size: 2 }, "b.pdf"] },
  });
  assert.deepEqual(State.pendingApproval.email.attachments, [{ name: "a.pdf", size: 3, path: "C:\\a.pdf" }]);
  State.pendingApproval = null;
  hook({ hook_event_name: "PermissionRequest", request_id: "m3", lumo_island: true, tool_name: "mcp__lumo__mail_send", lumo_mail_send: { to: ["ada@example.com"], body: "x" } });
  assert.deepEqual(State.pendingApproval.email.attachments, [], "none");
});

// ── A change the AI wants to make to an email (mail_agents.rs manage) ────────

test("a change to an email is a card of its own, saying what and to which email, never answered by itself", () => {
  State.settings = { ...DEFAULT_SETTINGS, chatPermissionMode: "auto", quickApprovals: true };
  hook({
    hook_event_name: "PermissionRequest", request_id: "x1", lumo_island: true, lumo_agent: "antigravity",
    tool_name: "mcp__lumo__mail_trash", tool_input: { id: "inbox:4" },
    lumo_mail_action: { actions: ["trash"], folder: "Trash", from: "Ada <ada@example.com>", subject: "Pranzo", date: "x" },
  });
  assert.deepEqual(sent("approval_auto_allow"), []);
  assert.equal(State.pendingApproval.command, "Move to the trash");
  assert.equal(State.pendingApproval.reason, "Ada <ada@example.com>: Pranzo");
  assert.equal(State.pendingApproval.quick, undefined);
  assert.ok(asked.includes("alert:approval"));
  State.pendingApproval = null;
  hook({
    hook_event_name: "PermissionRequest", request_id: "x2", lumo_island: true, tool_name: "mcp__lumo__mail_mark",
    lumo_mail_action: { actions: ["read", "unstar", "anything"], subject: "" },
  });
  assert.equal(State.pendingApproval.command, "Mark as read · Remove the star");
  assert.equal(State.pendingApproval.reason, "(no subject)");
  State.pendingApproval = null;
  hook({
    hook_event_name: "PermissionRequest", request_id: "x3", lumo_island: true, tool_name: "mcp__lumo__mail_move",
    lumo_mail_action: { actions: ["move"], folder: "Clienti", from: "bob@example.com", subject: "Offerta" },
  });
  assert.equal(State.pendingApproval.command, "Move to Clienti");
});

// ── Session titles ────────────────────────────────────────────────────────────

test("a Claude Code session goes by its title once it has one, and loses it when it ends", () => {
  hook({ hook_event_name: "SessionStart", cwd: "C:\\p\\lumo", session_id: "s1" });
  assert.equal(task().name, "lumo");
  assert.equal(task().sessionTitle ?? null, null);
  hook({ hook_event_name: "Stop", cwd: "C:\\p\\lumo", session_id: "s1", lumo_title: "Dark theme in settings" });
  assert.equal(task().sessionTitle, "Dark theme in settings");
  assert.equal(task().name, "lumo");
  // A later event without one keeps it.
  hook({ hook_event_name: "PreToolUse", cwd: "C:\\p\\lumo", session_id: "s1", tool_name: "Bash", tool_input: { command: "ls" } });
  assert.equal(task().sessionTitle, "Dark theme in settings");
  hook({ hook_event_name: "SessionEnd", cwd: "C:\\p\\lumo", session_id: "s1" });
  assert.equal(task()?.sessionTitle ?? null, null);
});

test("another agent's title is not taken, Claude Desktop's is", () => {
  hook({ hook_event_name: "SessionStart", cwd: "C:\\p\\x", session_id: "c1", lumo_agent: "codex", lumo_title: "Nope" });
  assert.equal(task("agent_codex").sessionTitle ?? null, null);
  hook({ hook_event_name: "SessionStart", cwd: "C:\\p\\x", session_id: "d1", lumo_agent: "claude-desktop", lumo_title: "Plan the trip" });
  assert.equal(task("agent_claude-desktop").sessionTitle, "Plan the trip");
});

// ── Antigravity commands no rule of its own covers ────────────────────────────

test("an Antigravity command no rule covers gets a card that can go back to Antigravity", () => {
  hook({ hook_event_name: "SessionStart", cwd: "C:\\p\\site", session_id: "a1", lumo_agent: "antigravity" });
  hook({
    hook_event_name: "PermissionRequest", request_id: "g1", session_id: "a1", cwd: "C:\\p\\site",
    lumo_agent: "antigravity", lumo_agy_gate: true, lumo_card_secs: 100,
    lumo_session_allow: true, tool_name: "run_command", tool_input: { command: "npm install" },
  });
  const card = State.pendingApproval;
  assert.equal(card?.requestId, "g1");
  assert.equal(card?.pillId, "agent_antigravity");
  assert.equal(card?.answerIn, "Antigravity");
  // Antigravity keeps its own "always": no "Allow for this session" here.
  assert.equal(card?.sessionAllow, undefined);
  assert.deepEqual(sent("approval_ack"), [{ requestId: "g1" }]);
  // It goes a second before the relay stops waiting (100 s).
  seconds(98);
  assert.equal(State.pendingApproval?.requestId, "g1");
  seconds(2);
  assert.equal(State.pendingApproval, null);
});

test("a hook event's fields of the wrong type are dropped, not trusted", async () => {
  const { cleanPayload } = await import("../src/island/hooks.ts");
  assert.equal(cleanPayload(null), null);
  assert.equal(cleanPayload("Stop"), null);
  assert.equal(cleanPayload([1, 2]), null);
  const p = cleanPayload({
    hook_event_name: "Notification", message: 3, session_id: { a: 1 }, cwd: "/x",
    lumo_island: "true", lumo_card_secs: "9", tool_input: "rm -rf /", extra: 1,
  });
  // Input that isn't an object is what the agent runs: kept as it came, and cut.
  assert.deepEqual(p, { hook_event_name: "Notification", cwd: "/x", extra: 1, tool_input: { arguments: "rm -rf /" }, lumo_input_cut: true });
  assert.deepEqual(cleanPayload({ tool_input: ["rm", "-rf"] }), { tool_input: { arguments: '["rm","-rf"]' }, lumo_input_cut: true });
  assert.deepEqual(cleanPayload({ tool_input: null }), { tool_input: null });
});

test("a request whose input can't be read shows it as it came and can't be allowed", () => {
  ask("u1", { tool_name: "bash", tool_input: "{\"command\":\"rm -rf ~/proj\"", lumo_session_allow: true });
  assert.equal(State.pendingApproval.cut, true);
  assert.equal(State.pendingApproval.sessionAllow, undefined);
  assert.ok(State.pendingApproval.command.includes("rm -rf ~/proj"), State.pendingApproval.command);
  State.pendingApproval = null;
  // The relay's own mark for arguments it couldn't read (normalize.rs).
  ask("u2", { tool_name: "bash", tool_input: { arguments: "{\"command\":\"ls\",\"x\":\"\\ud800\"}" }, lumo_input_cut: true });
  assert.equal(State.pendingApproval.cut, true);
  State.pendingApproval = null;
});

test("a Notification whose message is not text leaves the island working", () => {
  emit("hook", { hook_event_name: "Notification", session_id: "s1", cwd: "/w", message: 42 });
  emit("hook", { hook_event_name: "Stop", session_id: "s1", cwd: "/w", lumo_agent: "constructor" });
});

test("a file to write keeps Allow and says how much it writes; a plan cut short keeps its steps", () => {
  const content = "export const x = 1;\n".repeat(700);
  ask("w1", { tool_input: { file_path: "C:\\Users\\me\\proj\\page.ts", content } });
  assert.equal(State.pendingApproval.cut, undefined);
  assert.deepEqual(State.pendingApproval.edit, { added: 700, removed: 0, bytes: 14_000 });
  State.pendingApproval = null;
  // A plan the relay had to cut (past 64 KB): its steps still show, and it says it was cut.
  ask("p1", { tool_name: "ExitPlanMode", tool_input: { plan: "1. Read\n2. Write" }, lumo_input_cut: true });
  assert.equal(State.pendingApproval.cut, true);
  assert.equal(State.pendingApproval.plan.length, 2);
  assert.equal(State.pendingApproval.edit, undefined);
});

test("a session of the Claude app shows who wrote to it and what its tools do, never its envelope", () => {
  const D = "agent_claude-desktop";
  const desk = (p) => hook({ lumo_agent: "claude-desktop", cwd: "C:\\Users\\me\\Lumo-src", session_id: "d1", ...p });
  desk({ hook_event_name: "UserPromptSubmit", prompt: '<wake reason="mention" current-time="t"><project name="Lumo"><thread ts="1"><message trigger="true" from="human" author="Riccardo">Look at the agents</message></thread></project></wake>' });
  assert.equal(task(D).steps.at(-1), "Riccardo: Look at the agents");
  desk({ hook_event_name: "PreToolUse", tool_name: "mcp__claude-code-remote__send_message", tool_input: { message: "go" } });
  assert.equal(task(D).steps.at(-1), "Uses claude-code-remote · send message");
  desk({ hook_event_name: "UserPromptSubmit", prompt: '<task-notification>\n<status>completed</status>\n<summary>Background command "cd /c/Users/me/scripts; cat setup5.log | tail -40" completed (exit code 0)</summary>\n</task-notification>' });
  assert.equal(task(D).steps.at(-1), "Background task finished · cat setup5.log | tail -40");
  assert.ok(task(D).steps.every((s) => !s.includes("<") && !s.includes("mcp__")));
});

// ── A pill left at work ───────────────────────────────────────────────────────

test("a tool's event that comes after its turn's Stop doesn't leave the pill at work for good", () => {
  mock.timers.reset();
  mock.timers.enable({ apis: ["setTimeout", "Date"], now: 0 });
  hook({ hook_event_name: "UserPromptSubmit", session_id: "a", prompt: "go" });
  hook({ hook_event_name: "Stop", session_id: "a" });
  hook({ hook_event_name: "PostToolUse", session_id: "a", tool_name: "Read" });
  // It may be a turn that goes on (a Stop hook sent it back to work)…
  seconds(29 * 60);
  assert.equal(task().state, "working");
  // …but nothing more was heard, as long as a session is waited for.
  seconds(60);
  assert.equal(task().state, "idle");
  assert.deepEqual(liveSessions.live(CLAUDE), []);
});

test("a session closed without a word takes its pill to rest, one still heard from keeps it", () => {
  mock.timers.reset();
  mock.timers.enable({ apis: ["setTimeout", "Date"], now: 0 });
  hook({ hook_event_name: "PreToolUse", session_id: "a", tool_name: "Bash", tool_input: { command: "npm test" } });
  hook({ hook_event_name: "PreToolUse", session_id: "g", lumo_agent: "gemini", tool_name: "shell" });
  seconds(20 * 60);
  hook({ hook_event_name: "PostToolUse", session_id: "a", tool_name: "Bash" });
  seconds(20 * 60);
  assert.equal(task().state, "working", "heard 20 minutes ago");
  assert.equal(task("agent_gemini"), undefined, "silent for half an hour: the agent's pill goes, as after its Stop");
  seconds(10 * 60);
  assert.equal(task().state, "idle");
});

test("a pill waiting for the user isn't put to rest by the silence", () => {
  hook({ hook_event_name: "PreToolUse", session_id: "a", tool_name: "Bash", tool_input: { command: "npm test" } });
  hook({ hook_event_name: "Notification", session_id: "a", message: "Shall I continue?" });
  seconds(60 * 60);
  assert.equal(task().state, "question");
});

test("a session that fails leaves the pill to the one still at work, and says so in a step", () => {
  hook({ hook_event_name: "PreToolUse", session_id: "a", tool_name: "Bash", tool_input: { command: "npm test" } });
  hook({ hook_event_name: "StopFailure", session_id: "b", error: "rate_limit", error_details: "429 too many" });
  assert.equal(task().state, "working");
  assert.equal(task().failure ?? null, null);
  assert.equal(task().steps.at(-1), "⚠ failed");
  assert.equal(task().stepDetails.at(-1).text, "429 too many");
  // Alone, the failure is the pill's.
  hook({ hook_event_name: "StopFailure", session_id: "a", error: "overloaded" });
  assert.equal(task().state, "error");
});
