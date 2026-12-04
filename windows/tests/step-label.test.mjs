// The step each tool call shows, whatever agent made it (src/core/step-label.ts).

import { test } from "node:test";
import assert from "node:assert/strict";
import { clipped, commandShown, mcpTool, stepLabel } from "../src/core/step-label.ts";
import { sessionAside } from "../src/core/pills.ts";

test("every agent's tools read alike: Copilot's bash, Codex's shell, Antigravity's view_file", () => {
  assert.equal(stepLabel("bash", { command: "git status" }), "Runs · git status");
  assert.equal(stepLabel("shell", { command: ["bash", "-lc", "npm test"] }), "Runs · npm test");
  assert.equal(stepLabel("shell", { command: ["git", "diff"] }), "Runs · git diff");
  assert.equal(stepLabel("view_file", { AbsolutePath: "C:\\p\\README.md" }), "Reads · README.md");
  assert.equal(stepLabel("write_to_file", { TargetFile: "/p/a.ts" }), "Writes · a.ts");
  assert.equal(stepLabel("apply_patch", {}), "Edits");
  assert.equal(stepLabel("WebFetch", { url: "https://example.com" }), "Fetches · https://example.com");
  assert.equal(stepLabel("Unknown", {}), "Unknown");
  // Never one of Object's own names.
  assert.equal(stepLabel("constructor", {}), "constructor");
});

test("an MCP tool says its server and what it does, not its code name", () => {
  assert.deepEqual(mcpTool("mcp__claude-code-remote__send_message"), { server: "claude-code-remote", name: "send message" });
  assert.equal(stepLabel("mcp__claude-code-remote__send_message", { message: "hi" }), "Uses claude-code-remote · send message");
  assert.equal(mcpTool("Bash"), null);
});

test("a command without the cd it starts with, cut with an ellipsis", () => {
  assert.equal(commandShown("cd /c/Users/genti/maya-qwen4-scripts; cat setup5.log | tail -40"), "cat setup5.log | tail -40");
  assert.equal(commandShown('cd "C:\\My Dir" && cd src && npm\n test'), "npm test");
  // Only a cd: that is what it does.
  assert.equal(commandShown("cd /tmp"), "cd /tmp");
  assert.equal(clipped("abcdef", 4), "abc…");
  assert.equal(clipped("abc", 4), "abc");
});

test("a session's card names its folder next to an agent's name, not the agent twice", () => {
  assert.equal(sessionAside({ id: "agent_claude-desktop", name: "Claude Desktop", sessionCwd: "C:\\Users\\genti\\Lumo-src" }), "Lumo-src");
  assert.equal(sessionAside({ id: "agent_claude-desktop", name: "Claude Desktop" }), "Claude Desktop");
  // Claude Code's pill is named after its folder already.
  assert.equal(sessionAside({ id: "integration_claude", name: "lumo", sessionCwd: "C:\\dev\\lumo" }), "Claude Code");
});
