// The models each provider lists, kept for the menus that show them
// (src/core/model-lists.ts): instant when opened again, never for long, and
// never an empty list or a failure.

import { test } from "node:test";
import assert from "node:assert/strict";
import { modelLists } from "../src/core/model-lists.ts";

const MODEL = [{ id: "m1", label: "M1" }];

test("a list is asked once for the menus of a minute, then again", async () => {
  let clock = 0;
  const asked = [];
  const models = modelLists(async (provider) => {
    asked.push(provider);
    return MODEL;
  }, () => clock);
  // Two menus at once share the same answer, each provider with its own.
  const [a, b] = await Promise.all([models("google"), models("google")]);
  assert.deepEqual([a, b], [MODEL, MODEL]);
  await models("openai");
  assert.deepEqual(asked, ["google", "openai"]);
  clock = 59_000;
  await models("google");
  assert.equal(asked.length, 2);
  clock = 60_000;
  await models("google");
  assert.deepEqual(asked, ["google", "openai", "google"]);
});

test("an empty list or a failure is asked again at once", async () => {
  const answers = [[], new Error("offline"), MODEL];
  let asked = 0;
  const models = modelLists(async () => {
    const answer = answers[asked++];
    if (answer instanceof Error) throw answer;
    return answer;
  }, () => 0);
  assert.deepEqual(await models("google"), []);
  await assert.rejects(models("google"), /offline/);
  assert.deepEqual(await models("google"), MODEL);
  assert.deepEqual(await models("google"), MODEL);
  assert.equal(asked, 3, "the good one is kept");
});

test("a slow failure doesn't drop the list that came after it", async () => {
  let clock = 0;
  let fail;
  let asked = 0;
  const models = modelLists(() => (asked++ ? Promise.resolve(MODEL) : new Promise((_, reject) => { fail = reject; })), () => clock);
  const slow = models("google");
  clock = 60_000;
  assert.deepEqual(await models("google"), MODEL);
  fail(new Error("timed out"));
  await assert.rejects(slow, /timed out/);
  assert.deepEqual(await models("google"), MODEL);
  assert.equal(asked, 2);
});
