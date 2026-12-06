// The pages' storage under the app's old name (src/core/legacy.ts) moves to Lumo's keys once.

import { test } from "node:test";
import assert from "node:assert/strict";

const { moveOldStorage, renameOldEngine, OLD_PREFIX: OLD } = await import("../src/core/legacy.ts");

function storage(entries) {
  const map = new Map(Object.entries(entries));
  return {
    getItem: (k) => (map.has(k) ? map.get(k) : null),
    setItem: (k, v) => map.set(k, String(v)),
    removeItem: (k) => map.delete(k),
    map,
  };
}

test("old keys move, and never over what Lumo already has", () => {
  const s = storage({ [`${OLD}chats.v1`]: "[old]", [`${OLD}settings.page`]: "voice", "lumo.settings.page": "chat", other: "x" });
  moveOldStorage(s);
  assert.deepEqual(Object.fromEntries(s.map), { "lumo.chats.v1": "[old]", "lumo.settings.page": "chat", other: "x" });
  moveOldStorage(s);
  assert.equal(s.map.size, 3, "a second run changes nothing");
  moveOldStorage(null);
});

test("the chats saved on the local engine by its name before take its name of now", () => {
  const chats = [
    { id: "a", provider: "maya", model: "inkling-2-mini", turns: [{ role: "user", content: "maya" }], agents: [{ source: "maya" }] },
    { id: "b", provider: "ollama", model: "maya", turns: [] },
  ];
  const s = storage({ "lumo.chats.v1": JSON.stringify(chats) });
  renameOldEngine(s);
  const after = JSON.parse(s.map.get("lumo.chats.v1"));
  assert.equal(after[0].provider, "mantissa");
  assert.equal(after[0].agents[0].source, "mantissa");
  assert.equal(after[0].turns[0].content, "maya", "what was written stays");
  assert.deepEqual(after[1], chats[1], "a model named so stays");
  const once = s.map.get("lumo.chats.v1");
  renameOldEngine(s);
  assert.equal(s.map.get("lumo.chats.v1"), once, "a second run changes nothing");
  renameOldEngine(storage({ "lumo.chats.v1": "not json" }));
  renameOldEngine(null);
});
