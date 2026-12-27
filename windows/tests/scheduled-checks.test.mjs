// Tasks a chat's CLI runs on a timer (Claude Code's CronCreate and /loop,
// Antigravity CLI's schedule): how often and when next the Agents card says
// (core/cron.ts, views/agents-card.ts scheduleText), and the line over each
// check's answer in the chat (views/markdown.ts scheduledCheck). Concept:
// project files aggiornamenti-automatici/prima-dopo.png.

import { test } from "node:test";
import assert from "node:assert/strict";
import { installFakeDom } from "./fakedom.mjs";

installFakeDom();
const { cronValues, cronWeekdays, everyMinutes, nextRun } = await import("../src/core/cron.ts");
const { scheduleText } = await import("../src/views/agents-card.ts");
const { scheduledCheck, scheduledLine, withoutScheduledLines } = await import("../src/views/markdown.ts");

const at = (h, m) => new Date(2026, 11, 4, h, m, 30).getTime();

test("a cron field's values, and what it can't read", () => {
  assert.deepEqual(cronValues("7,22,37,52", 0, 59), [7, 22, 37, 52]);
  assert.deepEqual(cronValues("*/20", 0, 59), [0, 20, 40]);
  assert.deepEqual(cronValues("5/20", 0, 59), [5, 25, 45]);
  assert.deepEqual(cronValues("9-11", 0, 23), [9, 10, 11]);
  assert.equal(cronValues("L", 1, 31), null);
  assert.equal(cronValues("70", 0, 59), null);
});

test("minutes evenly spaced all round the hour are every so many minutes", () => {
  assert.equal(everyMinutes("7,22,37,52"), 15);
  assert.equal(everyMinutes("*/10"), 10);
  assert.equal(everyMinutes("0,15,30"), null, "not all round");
  assert.equal(everyMinutes("5"), null);
});

test("the next run, in the computer's time", () => {
  // As the chat of 4 Dec: at 17:56, the next of 7,22,37,52 is 18:07, not 17:52.
  assert.equal(nextRun("7,22,37,52 * * * *", at(17, 56)), new Date(2026, 11, 4, 18, 7).getTime());
  assert.equal(nextRun("0 9 * * *", at(17, 56)), new Date(2026, 11, 5, 9, 0).getTime());
  assert.equal(nextRun("0 9 * * 1", at(17, 56)), null, "past two days: not said");
  assert.equal(nextRun("nonsense", at(17, 56)), null);
  assert.equal(nextRun(undefined, at(17, 56)), null);
});

test("the Agents card says how often and when next", () => {
  assert.equal(scheduleText("7,22,37,52 * * * *"), "Repeats every 15 min");
  assert.match(scheduleText("7,22,37,52 * * * *", at(17, 56)), /^Repeats every 15 min · next around 0?6:07 PM$|^Repeats every 15 min · next around 18:07$/);
  assert.match(scheduleText(undefined, at(17, 56), new Date(2026, 11, 4, 18, 30).getTime()), /^Runs once around (0?6:30 PM|18:30)$/);
  // As before, without a time.
  assert.equal(scheduleText("*/15 * * * *"), "Repeats every 15 min");
  assert.equal(scheduleText("5 * * * *"), "Repeats every hour");
});

test("a check's answer starts with its own line, which Copy leaves out", () => {
  const line = scheduledLine(new Date(2026, 11, 4, 18, 7).getTime());
  assert.equal(line, "[[scheduled 18:07]]");
  assert.match(scheduledCheck(line), /^(0?6:07 PM|18:07)$/);
  assert.equal(scheduledCheck("[[scheduled 25:07]]"), null);
  assert.equal(scheduledCheck("Il prossimo è alle [[scheduled 18:07]]"), null, "only alone on its line");
  assert.equal(withoutScheduledLines(`Prima.\n\n${line}\n\nNovità: 54 tok/s.`), "Prima.\n\nNovità: 54 tok/s.");
});

test("Sunday is 0 or 7, in a range too", () => {
  assert.deepEqual(cronWeekdays("7"), [0]);
  assert.deepEqual(cronWeekdays("5-7"), [0, 5, 6]);
  assert.deepEqual(cronWeekdays("1-7"), [0, 1, 2, 3, 4, 5, 6]);
  assert.deepEqual(cronWeekdays("1-7/2"), [0, 1, 3, 5]);
  assert.deepEqual(cronWeekdays("*/7"), [0]);
  // No Sunday nobody named.
  assert.deepEqual(cronWeekdays("1-5"), [1, 2, 3, 4, 5]);
  assert.deepEqual(cronWeekdays("1/2"), [1, 3, 5]);
  assert.deepEqual(cronWeekdays("*"), [0, 1, 2, 3, 4, 5, 6]);
  assert.equal(cronWeekdays("8"), null);
  assert.equal(cronValues("7", 0, 6), null, "only a week has two numbers for a day");
  // Saturday 5 December 2026, 10:00: at 9 on Fridays to Sundays, tomorrow.
  const saturday = new Date(2026, 11, 5, 10, 0).getTime();
  assert.equal(nextRun("0 9 * * 5-7", saturday), new Date(2026, 11, 6, 9, 0).getTime());
  assert.equal(nextRun("0 9 * * */7", saturday), new Date(2026, 11, 6, 9, 0).getTime());
});
