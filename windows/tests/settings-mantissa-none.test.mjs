// Settings → Mantissa's page (src/settings/mantissa.ts) when its folder is
// gone, or isn't Mantissa's: Rust answers with no model at all.

import { test } from "node:test";
import assert from "node:assert/strict";
import { installFakeDom } from "./fakedom.mjs";
import { internals } from "./tauri.mjs";

installFakeDom();
globalThis.addEventListener ??= () => {};
globalThis.removeEventListener ??= () => {};
document.removeEventListener ??= () => {};
// What the page needs of the DOM and the tests' own one lacks.
const { h } = await import("../src/views/dom.ts");
const elProto = Object.getPrototypeOf(h("div", {}));
elProto.prepend ??= function (...nodes) {
  for (let i = nodes.length - 1; i >= 0; i--) {
    const n = nodes[i];
    if (n == null || n === false) continue;
    n.parentNode = this;
    this.childNodes.unshift(n);
  }
};
elProto.replaceWith ??= function (next) {
  if (!this.parentNode) return;
  const idx = this.parentNode.childNodes.indexOf(this);
  if (idx >= 0) {
    next.parentNode = this.parentNode;
    this.parentNode.childNodes[idx] = next;
  }
};

const store = await import("../src/settings/store.ts");
const { DEFAULT_SETTINGS } = await import("../src/core/state.ts");
const { mantissaBlock } = await import("../src/settings/mantissa.ts");

test("with no model found the page still draws, without the models' menu", async () => {
  const missing = "This folder doesn't exist.";
  const plain = internals.invoke;
  internals.invoke = async (cmd, args) => {
    if (cmd === "mantissa_install") {
      return { ready: false, missing, models: [], drafter: false, vision: false, visionCard: false, cardGb: null, searching: false, quants: [], setup: false, download: false, drafting: null };
    }
    if (cmd === "mantissa_status") return { state: "off", installed: false, owned: false, outdated: false, model: "", seconds: 0, error: "" };
    return plain(cmd, args);
  };
  store.setSettings({ ...DEFAULT_SETTINGS, mantissaUrl: "http://127.0.0.1:8787", mantissaDir: "C:\\gone" });
  const failed = [];
  const onFail = (err) => failed.push(err);
  process.on("unhandledRejection", onFail);
  try {
    const block = mantissaBlock(() => {});
    block.isConnected = true;
    document.body.append(block);
    for (let i = 0; i < 4; i++) await new Promise((r) => setTimeout(r, 5));
    assert.deepEqual(failed, []);
    assert.equal(block.find(".model-panel").length, 0);
    assert.ok(block.textContent.includes(missing), "it says why");
  } finally {
    process.off("unhandledRejection", onFail);
    internals.invoke = plain;
  }
});
