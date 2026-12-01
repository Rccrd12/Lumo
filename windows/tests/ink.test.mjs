// The answer written in ink (src/views/ink.ts): where the text so far may be
// cut to be drawn, so nothing shows half-written and then changes.

import { test } from "node:test";
import assert from "node:assert/strict";
import { installFakeDom } from "./fakedom.mjs";

installFakeDom();
const { cutPoints, lastCut, inkWorks } = await import("../src/views/ink.ts");

/** What would be drawn of `text` with the pace at `at`. */
const drawn = (text, at = text.length, complete = false) => text.slice(0, lastCut(cutPoints(text, complete), at));

test("cuts after whole words, and the end only once the answer is complete", () => {
  assert.equal(drawn("Il test runner di No"), "Il test runner di");
  assert.equal(drawn("Il test runner di Node"), "Il test runner di");
  assert.equal(drawn("Il test runner di Node", undefined, true), "Il test runner di Node");
  assert.equal(drawn("Il test runner di Node. ", 9), "Il test");
});

test("a formula waits until it is complete", () => {
  assert.equal(drawn("Con $u = x$ e $dv = e^x"), "Con $u = x$ e");
  assert.equal(drawn("Quindi:\n\n$$\n\\int_0^1 x\\,dx = \\frac{1}{"), "Quindi:");
  assert.equal(drawn("Quindi:\n\n$$\n\\int_0^1 x\\,dx\n$$\n\nE poi "), "Quindi:\n\n$$\n\\int_0^1 x\\,dx\n$$\n\nE poi");
  assert.equal(drawn("Vale \\(a + b\\) e \\(c + "), "Vale \\(a + b\\) e");
  assert.equal(drawn("Vale\n\n\\[\na + b"), "Vale");
});

test("a price is not a formula, and a lone dollar lets go at the end of its line", () => {
  assert.equal(drawn("Costa $5 al mese e "), "Costa $5 al mese e");
  assert.equal(drawn("Il segno $ da solo\nE poi "), "Il segno $ da solo\nE poi");
});

test("inline code, links and bold text come whole", () => {
  assert.equal(drawn("Lancia `node --test su "), "Lancia");
  assert.equal(drawn("Lancia `node --test` su "), "Lancia `node --test` su");
  assert.equal(drawn("Vedi [la guida di Node](https://nod"), "Vedi");
  assert.equal(drawn("Un **punto molto importante** e "), "Un **punto molto importante** e");
  assert.equal(drawn("Un **punto molto "), "Un");
});

test("a list marker comes with its word, a code block flows from its first word", () => {
  assert.equal(drawn("Ecco:\n\n- "), "Ecco:");
  assert.equal(drawn("Ecco:\n\n1. Primo "), "Ecco:\n\n1. Primo");
  assert.equal(drawn("Così:\n\n```ts\nconst "), "Così:\n\n```ts\nconst");
  assert.equal(drawn("Così:\n\n```ts\n"), "Così:");
  // Inside code a dollar is only a dollar.
  assert.equal(drawn("```sh\necho $HOME e poi "), "```sh\necho $HOME e poi");
});

test("a finished answer is drawn whole, even when it ends in a lone number or marker", () => {
  assert.equal(drawn("5.", undefined, true), "5.");
  assert.equal(drawn("The answer is:\n\n42.", undefined, true), "The answer is:\n\n42.");
  assert.equal(drawn("Steps\n-", undefined, true), "Steps\n-");
  // Still coming in, a lone marker waits for its words.
  assert.equal(drawn("Steps\n\n1.", undefined, false), "Steps");
});

test("a table row comes whole", () => {
  assert.equal(drawn("Tabella:\n\n| a | b |\n| - | "), "Tabella:\n\n| a | b |");
});

test("without a real page (tests, reduced motion) the answer is drawn as it comes", () => {
  assert.equal(inkWorks(), false);
});

test("prices are cut where the chat reads them as prices (scan.ts), formulas whole", () => {
  // "25$, … 12$" is text in the chat: its words are drawn one by one.
  assert.deepEqual(cutPoints("Prezzo 25$, pranzo 12$ ok", true), [6, 11, 18, 22, 25]);
  assert.deepEqual(cutPoints("Costa $5 e $10 ok", true), [5, 8, 10, 14, 17]);
  // A formula still comes whole, and one not closed yet waits.
  assert.deepEqual(cutPoints("Sia $x_1$ ok", true), [3, 9, 12]);
  assert.equal(drawn("Sia $x_1 e"), "Sia");
});

test("a $$ the chat reads as text never holds the rest of the answer", () => {
  // In inline code: the words after it are drawn one by one.
  assert.equal(drawn("Usa `$$` all'inizio e poi continua a scrivere "), "Usa `$$` all'inizio e poi continua a scrivere");
  // Escaped.
  assert.equal(drawn("Scrivi \\$$ e poi continua "), "Scrivi \\$$ e poi continua");
  // While its code is still open it waits, as any inline code does.
  assert.equal(drawn("Usa `$$ e"), "Usa");
  // Left open, it stops at a blank line, a heading or a fence, as in the chat.
  assert.equal(drawn("Costa $$ tanto\n\nE poi altro "), "Costa $$ tanto\n\nE poi altro");
  assert.equal(drawn("Costa $$ tanto\n# Titolo\nE poi "), "Costa $$ tanto\n# Titolo\nE poi");
  // Until then it may still close, so it waits.
  assert.equal(drawn("Costa $$ tanto\nancora "), "Costa");
  assert.equal(drawn("Costa $$ tanto\n"), "Costa");
  // A real one across lines still comes whole.
  assert.equal(drawn("Sia\n$$\na+b\n$$\nok "), "Sia\n$$\na+b\n$$\nok");
  // A $$ in a code block is code.
  assert.equal(drawn("```\n$$\n```\nE poi "), "```\n$$\n```\nE poi");
});

test("an answer quiet for a moment shows its last word, whatever it does meanwhile", async (t) => {
  // agy wrote this, then thought with nothing said: "059." stayed covered.
  const { Ink, QUIET } = await import("../src/views/ink.ts");
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const ink = new Ink(() => {});
  const text = "Attualmente in esecuzione parallela: **Shard 057**, **Shard 058** e **Shard 059**.";
  const shown = () => text.slice(0, lastCut(ink.cuts, text.length));
  ink.update(text.slice(0, 40));
  t.mock.timers.tick(QUIET / 2);
  ink.update(text);
  t.mock.timers.tick(QUIET - 1);
  assert.equal(shown(), "Attualmente in esecuzione parallela: **Shard 057**, **Shard 058** e", "still being written");
  t.mock.timers.tick(1);
  assert.equal(shown(), text, "quiet: whole for now");
  // A complete answer has no wait, and a stopped one none left.
  ink.update(text + " Poi", true);
  ink.stop();
  t.mock.timers.tick(QUIET);
});

test("an answer that pauses for its tools shows its last word, and keeps it shown", async () => {
  const { withPauses } = await import("../src/views/ink.ts");
  // Claude Code wrote this, then went to run a command: "attiva." is whole.
  const text = "Prima di andare avanti controllo perché la parte CUDA non si attiva.";
  const paused = (t, pauses) => t.slice(0, lastCut(withPauses(cutPoints(t), pauses, t.length), t.length));
  assert.equal(drawn(text), "Prima di andare avanti controllo perché la parte CUDA non si");
  assert.equal(paused(text, [text.length]), text);
  // The next text after the tools: the pause is a cut whatever comes after it.
  assert.equal(paused(text + "\n\nOra ", [text.length]), text + "\n\nOra");
  assert.equal(paused(text + "Ora", [text.length]), text);
  // A pause beyond the text (the answer was written again) is left out.
  assert.deepEqual(withPauses([3, 6], [10], 8), [3, 6]);
  assert.deepEqual(withPauses([3, 9], [6, 9], 9), [3, 6, 9]);
});
