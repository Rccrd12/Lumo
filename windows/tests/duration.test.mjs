// How every timer of the island says a length of time (src/core/duration.ts):
// hours, minutes and seconds, in each language.

import { test } from "node:test";
import assert from "node:assert/strict";
import { installFakeDom } from "./fakedom.mjs";

installFakeDom();

const { durationText } = await import("../src/core/duration.ts");
const { setLanguage } = await import("../src/i18n/i18n.ts");

test("seconds, then minutes and seconds, then hours, minutes and seconds", () => {
  setLanguage("en");
  assert.equal(durationText(0), "0 s");
  assert.equal(durationText(400), "0 s");
  assert.equal(durationText(41_999), "41 s", "a second is said once it is reached");
  assert.equal(durationText(60_000), "1 min 00 s");
  assert.equal(durationText(125_000), "2 min 05 s");
  assert.equal(durationText(274_400), "4 min 34 s");
  assert.equal(durationText((59 * 60 + 59) * 1000), "59 min 59 s");
  assert.equal(durationText(3_600_000), "1 h 00 min 00 s");
  assert.equal(durationText((3600 + 2 * 60 + 9) * 1000), "1 h 02 min 09 s");
  assert.equal(durationText((26 * 3600 + 15 * 60) * 1000), "26 h 15 min 00 s");
});

test("nothing that is not a time says zero", () => {
  setLanguage("en");
  for (const x of [NaN, -5000, Infinity, -Infinity]) assert.equal(durationText(x), "0 s");
});

test("tenths under the given seconds, and whole seconds past them", () => {
  setLanguage("en");
  assert.equal(durationText(1_234, { tenthsUnder: 10 }), "1.2 s");
  assert.equal(durationText(2_300, { tenthsUnder: 10 }), "2.3 s");
  assert.equal(durationText(3_000, { tenthsUnder: 10 }), "3 s");
  assert.equal(durationText(12_345, { tenthsUnder: 10 }), "12 s");
  assert.equal(durationText(59_950, { tenthsUnder: 60 }), "59.9 s");
  assert.equal(durationText(279_400, { tenthsUnder: 60 }), "4 min 39 s");
});

test("each language its own words and its own decimal mark", () => {
  setLanguage("it");
  assert.equal(durationText(274_000), "4 min 34 s");
  assert.equal(durationText(3_888_000), "1 h 04 min 48 s");
  assert.equal(durationText(1_200, { tenthsUnder: 60 }), "1,2 s");
  setLanguage("ru");
  assert.equal(durationText(3_888_000), "1 ч 04 мин 48 с");
  setLanguage("zh-Hans");
  assert.equal(durationText(274_000), "4 分 34 秒");
  setLanguage("en");
});
