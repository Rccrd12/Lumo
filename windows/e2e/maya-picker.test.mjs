// Maya in the chat's model picker: with Maya connected and off, Start Maya is
// under its model, at the bottom right (views/chat-models.ts paintServer).
// The folder is one that doesn't exist, so nothing is ever started.

import assert from "node:assert/strict";
import { after, before } from "node:test";

import { Lumo } from "./lib/app.mjs";
import { flow, step } from "./lib/flow.mjs";

const G = "Maya";
const app = new Lumo("maya-picker");
const d = app.d;

before(() =>
  app.launch({
    settings: {
      chatProvider: "maya",
      chatModels: { maya: "inkling-2-mini" },
      mayaDir: "C:\\lumo-e2e-no-maya",
      mayaUrl: "http://127.0.0.1:18000",
      mayaAutoStart: true,
    },
  }),
);
after(() => app.close());

flow(G, "With Maya off, the model picker shows Start Maya under its model", app, async () => {
  await app.open();
  step("opens the chat from the home's field, then the model picker");
  await app.click(await d.visible(".home-field", 8_000, "the home's Ask me anything field"));
  await d.visible(".chat-input", 5_000, "the chat's field");
  await app.click(await d.visible(".model-btn", 5_000, "the chat's model button"));
  await d.visible(".picker.models .picker-model", 10_000, "Maya's model in the picker");

  const shown = await d
    .until("const b = document.querySelector('.picker-server-btn'); return !!b && b.offsetParent != null;", 10_000, "Start Maya under the model")
    .then(() => true, () => false);
  // What Lumo says of Maya and what the picker holds, in the log either way.
  const status = await d.js("return window.__TAURI_INTERNALS__.invoke('maya_status').then((s) => JSON.stringify(s), (e) => 'error: ' + String(e));");
  const picker = await d.js(
    "const p = document.querySelector('.picker.models'); const s = document.querySelector('.picker-server'); return { provider: document.querySelector('.picker-chip.on')?.innerText, server: s ? s.outerHTML : null, hidden: s?.hidden };",
  );
  step(`maya_status: ${status}`);
  step(`the picker: ${JSON.stringify(picker)}`);
  assert.ok(shown, "Start Maya shows under Maya's model");
  const text = await d.js("return document.querySelector('.picker-server-btn').innerText.trim();");
  step(`the button says ${JSON.stringify(text)}`);
  assert.ok(text.length > 0, "the button has its words");
});
