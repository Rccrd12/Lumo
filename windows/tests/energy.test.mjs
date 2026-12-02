// Settings → General → Energy (src/core/energy.ts; src-tauri/src/energy.rs
// has the same rules for Rust's pollers): what each choice means, and Lumo
// still enough, saving energy, for the island to stop drawing him.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import {
  MAINS, byEffort, distanceTo, effectiveEffort, parseEnergyMode, parseOnPower, parsePower,
} from "../src/core/energy.ts";
import { BotEngine } from "../src/character/engine.ts";
import { DEFAULT_SETTINGS, State } from "../src/core/state.ts";

const BATTERY = { onBattery: true, windowsSaver: false };
const WINDOWS_SAVER = { onBattery: false, windowsSaver: true };

test("the choice and the power source make the effort", () => {
  assert.equal(effectiveEffort("none", "light", BATTERY), "realtime");
  assert.equal(effectiveEffort("light", "none", BATTERY), "light");
  assert.equal(effectiveEffort("saver", "none", MAINS), "saver");
  assert.equal(effectiveEffort("auto", "light", BATTERY), "saver");
  assert.equal(effectiveEffort("auto", "none", BATTERY), "saver", "on battery Automatic always saves");
  assert.equal(effectiveEffort("auto", "light", MAINS), "light");
  assert.equal(effectiveEffort("auto", "none", MAINS), "realtime");
  assert.equal(effectiveEffort("turbo", "none", MAINS), "light", "an unknown choice is the usual way");
  assert.equal(byEffort("realtime", 1, 2, 3), 1);
  assert.equal(byEffort("light", 1, 2, 3), 2);
  assert.equal(byEffort("saver", 1, 2, 3), 3);
});

test("Automatic, plugged in as usual, is the default: nothing changes until the battery", () => {
  assert.equal(parseEnergyMode(DEFAULT_SETTINGS.energyMode), "auto");
  assert.equal(parseOnPower(DEFAULT_SETTINGS.energyOnPower), "light");
  assert.equal(parseEnergyMode("whatever"), "auto");
  assert.equal(parseOnPower("whatever"), "light");
  State.settings = { ...DEFAULT_SETTINGS };
  State.power = MAINS;
  assert.equal(State.effort, "light");
  State.power = BATTERY;
  assert.equal(State.effort, "saver");
  State.power = MAINS;
});

test("Automatic also saves while Windows' energy saver is on, plugged in or not", () => {
  assert.equal(effectiveEffort("auto", "none", WINDOWS_SAVER), "saver");
  assert.equal(effectiveEffort("auto", "light", WINDOWS_SAVER), "saver");
  assert.equal(effectiveEffort("auto", "light", { onBattery: true, windowsSaver: true }), "saver");
  // A choice of its own is kept whatever Windows does.
  assert.equal(effectiveEffort("none", "light", WINDOWS_SAVER), "realtime");
  assert.equal(effectiveEffort("light", "light", WINDOWS_SAVER), "light");
  // What Rust sends, and anything else.
  assert.deepEqual(parsePower({ onBattery: true, windowsSaver: false }), BATTERY);
  assert.deepEqual(parsePower({ onBattery: false, windowsSaver: true }), WINDOWS_SAVER);
  assert.deepEqual(parsePower(true), MAINS, "the old payload, a bare boolean, reads as mains");
  assert.deepEqual(parsePower(null), MAINS);
  assert.deepEqual(parsePower({ onBattery: "yes" }), MAINS);
});

test("how far the mouse is from the island", () => {
  const r = { x: 100, y: 0, w: 200, h: 40 };
  assert.equal(distanceTo(150, 20, r), 0, "inside");
  assert.equal(distanceTo(50, 20, r), 50);
  assert.equal(distanceTo(300, 70, r), 30);
  assert.equal(distanceTo(340, 70, r), 50);
});

let clock = 5000;
const realNow = performance.now;
const step = (e, seconds, fps = 30) => {
  for (let i = 0; i < seconds * fps; i++) {
    clock += 1000 / fps;
    e.update(1 / fps);
  }
};

test("dozing still, Lumo eases into his sleep and asks for no more frames", (t) => {
  Object.defineProperty(performance, "now", { value: () => clock, configurable: true, writable: true });
  t.after(() => Object.defineProperty(performance, "now", { value: realNow, configurable: true, writable: true }));

  const e = new BotEngine();
  e.ambient = 1;
  e.setState("sleeping");
  step(e, 3);
  assert.equal(e.busy, true, "asleep he breathes and his z's float");

  e.still = true;
  step(e, 3);
  assert.equal(e.busy, false, "dozing for energy: nothing moves");
  assert.equal(e.ambientActive, false);

  // At rest with the mouse still, awake: his idle hover stops too.
  const a = new BotEngine();
  a.ambient = 1;
  a.setState("idle");
  step(a, 3);
  assert.equal(a.ambientActive, true, "calm, he hovers");
  a.still = true;
  step(a, 3);
  assert.equal(a.ambientActive, false);
  assert.equal(a.busy, false);

  // The mouse moves again: he comes back to life.
  a.still = false;
  assert.equal(a.ambientActive, true);
});

test("the leaf steps aside for a new email, already when it comes (island.ts)", () => {
  // CompactStrip.sync() is what decides an email or a request is shown: the
  // leaf asked before it saw the email that just came as not there yet, and
  // stayed under the email's X until something else moved the island.
  const island = readFileSync(new URL("../src/island/island.ts", import.meta.url), "utf8");
  const sync = island.indexOf("this.compact.sync(compactOn)");
  const leaf = island.indexOf("this.leafEl.classList.toggle(\"on\"");
  assert.ok(sync > 0 && leaf > 0);
  assert.ok(sync < leaf, "the leaf is decided after the closed island knows what it shows");
});

test("away, Lumo does not sleep through an agent finished or failed, still all the same (island.ts)", () => {
  const island = readFileSync(new URL("../src/island/island.ts", import.meta.url), "utf8");
  const body = island.slice(island.indexOf("private applyEnergy("), island.indexOf("onScreenLocked("));
  assert.match(body, /const tells = shown === "finished" \|\| shown === "error";/);
  assert.match(body, /this\.dozing = away && !tells;/, "he dozes only when there is nothing to tell");
  assert.match(body, /this\.engine\.still = saving && !waiting && \(away \|\|/, "still when away, telling or not: no frames");
  // A mouse moving far away does not wake him either while he tells.
  assert.match(island, /const stillAway = this\.restingAway && /);
});

test("still, finished or failed, Lumo asks for no more frames", (t) => {
  Object.defineProperty(performance, "now", { value: () => clock, configurable: true, writable: true });
  t.after(() => Object.defineProperty(performance, "now", { value: realNow, configurable: true, writable: true }));
  for (const state of ["finished", "error"]) {
    const e = new BotEngine();
    e.ambient = 1;
    e.setState(state);
    e.still = true;
    step(e, 4);
    assert.equal(e.busy, false, `${state}: nothing moves`);
  }
});

test("the session locked, the island draws nothing and the music is not asked", () => {
  const island = readFileSync(new URL("../src/island/island.ts", import.meta.url), "utf8");
  const frame = island.slice(island.indexOf("const sparing = State.mode"), island.indexOf("private updateBotTargets"));
  assert.ok(frame.indexOf("if (State.screenLocked)") >= 0 && frame.indexOf("if (State.screenLocked)") < frame.indexOf("requestAnimationFrame"),
    "locked, the loop stops before any frame is asked for");
  const compact = readFileSync(new URL("../src/island/compact.ts", import.meta.url), "utf8");
  assert.match(compact, /this\.pollMedia\(mediaWanted && !State\.screenLocked && /);
  const main = readFileSync(new URL("../src/main.ts", import.meta.url), "utf8");
  assert.match(main, /onEvent<boolean>\("screen-locked"/);
  const rust = readFileSync(new URL("../src-tauri/src/island.rs", import.meta.url), "utf8");
  assert.match(rust, /emit_to\(WINDOW_LABEL, "screen-locked", now\)/);
  State.screenLocked = false;
});
