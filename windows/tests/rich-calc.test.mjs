// The ```lumo-calc and ```lumo-plot cards (src/views/rich/calc.ts): how a
// block is read, forgiving the ways models get it slightly wrong but never a
// formula it can't read; the results following the sliders, kept across the
// chat's redraws; and the chart's curves, broken where they are no number.

import { test } from "node:test";
import assert from "node:assert/strict";
import { installFakeDom } from "./fakedom.mjs";

installFakeDom();
const calcModule = await import("../src/views/rich/calc.ts");
const { parseCalc, parsePlot, renderCalc, renderPlot, parseInput, parseRange, niceStep, formatNumber, formatValue, texName, tracePlot, autoRange, evaluateCalc, hairline, canvasPixels } = calcModule;
const markdownModule = await import("../src/views/markdown.ts");
const { renderMarkdown } = markdownModule;
const { keyOf } = await import("../src/views/rich/index.ts");

const OHM = [
  "formula: I = \\frac{V}{R}",
  "input: V | voltage | 0..24 | 12 | V",
  "input: R | resistance | 1..100 | 10 | Ω",
  "output: I | current | V / R | A",
  "output: P | power | V * I | W",
].join("\n");

const SINE = [
  "formula: y = A\\sin(\\omega x)",
  "y: A * sin(omega * x)",
  "x: 0..12",
  "input: A | amplitude | 0..2 | 1.4",
  "input: omega | angular frequency | 0.5..4 | 1.6 | rad/s",
].join("\n");

const ctx = {
  markdown: () => {},
  inline: (into, text) => into.append(text),
  math: (tex) => {
    const el = document.createElement("math");
    el.append(document.createTextNode(tex));
    return el;
  },
  copyButton: () => document.createElement("button"),
};

const strip = (input) => {
  const { expr, ...rest } = input;
  return rest;
};

// ── Reading ───────────────────────────────────────────────────────────────────

test("a calculator: its formula, inputs and outputs", () => {
  const calc = parseCalc(" Ohm's law ", OHM);
  assert.equal(calc.title, "Ohm's law");
  assert.equal(calc.formula, "I = \\frac{V}{R}");
  assert.deepEqual(calc.inputs, [
    { name: "V", label: "voltage", min: 0, max: 24, step: 0.1, value: 12, unit: "V" },
    { name: "R", label: "resistance", min: 1, max: 100, step: 1, value: 10, unit: "Ω" },
  ]);
  assert.deepEqual(calc.outputs.map(strip), [
    { name: "I", label: "current", unit: "A" },
    { name: "P", label: "power", unit: "W" },
  ]);
  assert.deepEqual(evaluateCalc(calc, { V: 12, R: 10 }), Object.assign(Object.create(null), { I: 1.2, P: 14.399999999999999 }));
});

test("ranges as models write them", () => {
  assert.deepEqual(parseRange("0..24"), { min: 0, max: 24, step: null });
  assert.deepEqual(parseRange("-10..10"), { min: -10, max: 10, step: null });
  assert.deepEqual(parseRange("0.5..4"), { min: 0.5, max: 4, step: null });
  assert.deepEqual(parseRange("0 … 1"), { min: 0, max: 1, step: null });
  assert.deepEqual(parseRange("1 to 100"), { min: 1, max: 100, step: null });
  assert.deepEqual(parseRange("1–100"), { min: 1, max: 100, step: null });
  assert.deepEqual(parseRange("[0..10]"), { min: 0, max: 10, step: null });
  assert.deepEqual(parseRange("10..0"), { min: 0, max: 10, step: null });
  assert.deepEqual(parseRange("0..10 step 0.5"), { min: 0, max: 10, step: 0.5 });
  const twoPi = parseRange("0..2pi");
  assert.equal(twoPi.max, 2 * Math.PI);
  assert.equal(parseRange("1..1"), null);
  assert.equal(parseRange("a..b"), null);
  assert.equal(parseRange("12"), null);
  assert.deepEqual(parseRange("  0   ..    10  "), { min: 0, max: 10, step: null });
});

test("a range full of spaces is read at once", () => {
  // 600 spaces took the pattern about 5 s, with the island frozen.
  const started = performance.now();
  assert.equal(parseRange(" ".repeat(600)), null);
  assert.equal(parseRange("1..2" + " ".repeat(600) + "x"), null);
  assert.equal(parseRange("1..2" + " ".repeat(150) + "x"), null);
  assert.ok(performance.now() - started < 200);
});

test("a nice step, about a hundredth of the range, tenths for a few units to a few tens", () => {
  assert.equal(niceStep(24), 0.1);
  assert.equal(niceStep(99), 1);
  assert.equal(niceStep(2), 0.1);
  assert.equal(niceStep(3.5), 0.1);
  assert.equal(niceStep(49), 0.1);
  assert.equal(niceStep(1), 0.01);
  assert.equal(niceStep(0.5), 0.005);
  assert.equal(niceStep(1000), 10);
  // The card's design: 12.0 V, 10 Ω, 1.4 and 1.6 rad/s, with no step written.
  assert.equal(formatValue(12, parseInput("V | 0..24 | 12").step), "12.0");
  assert.equal(formatValue(10, parseInput("R | 1..100 | 10").step), "10");
  assert.equal(formatValue(1.4, parseInput("A | 0..2 | 1.4").step), "1.4");
  assert.equal(formatValue(1.6, parseInput("omega | 0.5..4 | 1.6").step), "1.6");
});

test("an input forgives: a unit with its value, no value, a step, Greek and TeX names", () => {
  assert.deepEqual(parseInput("V | voltage | 0..24 | 12 V"), { name: "V", label: "voltage", min: 0, max: 24, step: 0.1, value: 12, unit: "V" });
  assert.deepEqual(parseInput("R | 1..100"), { name: "R", label: "", min: 1, max: 100, step: 1, value: 50.5, unit: "" });
  assert.deepEqual(parseInput("R | resistance | 1..100 | Ω"), { name: "R", label: "resistance", min: 1, max: 100, step: 1, value: 50.5, unit: "Ω" });
  assert.equal(parseInput("n | count | 0..10 step 1 | 3").step, 1);
  assert.equal(parseInput("n | count | 0..10 | 3 | | 0.5").step, 0.5);
  assert.equal(parseInput("n | count | 0..10 | 30").value, 10, "kept within the range");
  assert.equal(parseInput("ω | angular frequency | 0.5..4 | 1.6 | rad/s").name, "omega");
  assert.equal(parseInput("$\\omega$ | angular frequency | 0.5..4 | 1.6").name, "omega");
  assert.equal(parseInput("$V_{out}$ | output | 0..5").name, "V_out");
  assert.equal(parseInput("2x | no | 0..1"), null);
  assert.equal(parseInput("V | voltage | lots"), null);
});

test("keys in any case, list markers, and outputs written as `I = V / R`", () => {
  const calc = parseCalc("", ["- Input: V | voltage | 0..24 | 12 | V", "INPUT: R | 1..100 | 10", "Output: I = V / R | current | A", "result: P | V * I"].join("\n"));
  assert.deepEqual(calc.inputs.map((i) => i.name), ["V", "R"]);
  assert.deepEqual(calc.outputs.map(strip), [
    { name: "I", label: "current", unit: "A" },
    { name: "P", label: "", unit: "" },
  ]);
  assert.equal(calc.formula, "");
  // Lines that are not key: value are left out.
  assert.ok(parseCalc("", `Here is the calculator.\n${OHM}\n\nTry it!`));
  // A formula between dollars.
  assert.equal(parseCalc("", OHM.replace("formula: I = \\frac{V}{R}", "formula: $I = \\frac{V}{R}$")).formula, "I = \\frac{V}{R}");
});

test("fields separated by commas, as the system prompt spells the template", () => {
  const commas = OHM.replaceAll(" | ", ", ");
  const calc = parseCalc("Ohm's law", commas);
  const bars = parseCalc("Ohm's law", OHM);
  assert.deepEqual(calc.inputs, bars.inputs);
  assert.deepEqual(calc.outputs.map(strip), bars.outputs.map(strip));
  assert.equal(calc.outputs[0].expr.evaluate({ V: 12, R: 10 }), 1.2);
  assert.deepEqual(parsePlot("", SINE.replaceAll(" | ", ", ")).inputs, parsePlot("", SINE).inputs);
  // A comma inside parentheses is the formula's, not a field's.
  const max = parseCalc("", "input: a, 0..10, 2\ninput: b, 0..10, 7\noutput: m, larger, max(a, b), cm").outputs[0];
  assert.deepEqual(strip(max), { name: "m", label: "larger", unit: "cm" });
  assert.equal(max.expr.evaluate({ a: 2, b: 7 }), 7);
  // A line with a bar splits on bars only: its commas are words.
  assert.equal(parseInput("V | voltage, in volts | 0..24 | 12 | V").label, "voltage, in volts");
});

test("a calculator that can't be read is no card", () => {
  // No input, no output.
  assert.equal(parseCalc("", "output: I | current | 1 / 2 | A"), null);
  assert.equal(parseCalc("", "input: V | voltage | 0..24 | 12"), null);
  // A formula that can't be read, or that names something never declared.
  assert.equal(parseCalc("", OHM.replace("V / R", "V / (R")), null);
  assert.equal(parseCalc("", OHM.replace("V / R", "V / Q")), null);
  assert.equal(parseCalc("", OHM.replace("V / R", "eval(V)")), null);
  // An output using one declared after it.
  assert.equal(parseCalc("", OHM.replace("V / R", "P / V")), null);
  // Two of one name.
  assert.equal(parseCalc("", `${OHM}\ninput: V | again | 0..1`), null);
  assert.equal(parseCalc("", `${OHM}\noutput: V | again | R`), null);
  // An input without a range.
  assert.equal(parseCalc("", OHM.replace("0..24", "big")), null);
  // Too many.
  const many = (kind, n) => Array.from({ length: n }, (_, i) => (kind === "in" ? `input: a${i} | 0..1` : `output: b${i} | a0`)).join("\n");
  assert.ok(parseCalc("", `${many("in", 6)}\n${many("out", 6)}`));
  assert.equal(parseCalc("", `${many("in", 7)}\n${many("out", 1)}`), null);
  assert.equal(parseCalc("", `${many("in", 1)}\n${many("out", 7)}`), null);
});

test("a chart: its curves, ranges and inputs", () => {
  const plot = parsePlot("Sine wave", SINE);
  assert.equal(plot.title, "Sine wave");
  assert.equal(plot.formula, "y = A\\sin(\\omega x)");
  assert.deepEqual(plot.x, [0, 12]);
  assert.deepEqual(plot.curves.map((c) => c.source), ["A * sin(omega * x)"]);
  assert.deepEqual(plot.inputs.map((i) => [i.name, i.value, i.unit]), [["A", 1.4, ""], ["omega", 1.6, "rad/s"]]);
  // Auto range: what the curve spans wherever the sliders go (±2, A at its
  // most), padded a twentieth: the curve never leaves the frame.
  assert.ok(Math.abs(plot.y[0] + 2.2) < 0.01 && Math.abs(plot.y[1] - 2.2) < 0.01, String(plot.y));
});

test("a chart forgives: no x range, `y = …`, `y: a..b` as the range, no inputs", () => {
  const plot = parsePlot("", "y = x^2\ny: -1..5");
  assert.deepEqual(plot.x, [-10, 10]);
  assert.deepEqual(plot.y, [-1, 5]);
  assert.deepEqual(plot.inputs, []);
  assert.deepEqual(parsePlot("", "y: x\nyrange: 0..1").y, [0, 1]);
  const three = parsePlot("", "y: sin(x)\ny: cos(x)\ny: x/10");
  assert.equal(three.curves.length, 3);
});

test("a chart that can't be read is no card", () => {
  assert.equal(parsePlot("", "x: 0..1"), null);
  assert.equal(parsePlot("", "y: sin(x\nx: 0..1"), null);
  assert.equal(parsePlot("", "y: k * x"), null, "k is never declared");
  assert.equal(parsePlot("", "y: x\nx: wide"), null);
  assert.equal(parsePlot("", Array.from({ length: 7 }, () => "y: x").join("\n")), null, "six curves at most");
  assert.equal(parsePlot("", "y: x\ninput: x | 0..1"), null, "x is the chart's own");
  const inputs = Array.from({ length: 5 }, (_, i) => `input: a${i} | 0..1`).join("\n");
  assert.equal(parsePlot("", `y: x\n${inputs}`), null);
});

test("the auto range leaves out a curve shooting off at its poles", () => {
  const plot = parsePlot("", "y: tan(x)\nx: -1.5..1.5");
  const [lo, hi] = plot.y;
  assert.ok(hi < 60 && lo > -60, String(plot.y));
  // Across several poles, the frame is the curve's middle, not its spikes.
  for (const body of ["y: tan(x)\nx: -6..6", "y: tan(x)\nx: -3..3", "y: 1/x\nx: -5..5"]) {
    const [a, b] = parsePlot("", body).y;
    assert.ok(a > -10 && b < 10 && b - a > 2, `${body}: ${a}, ${b}`);
  }
  // A sharp peak is no pole: a resonance keeps its top.
  assert.ok(parsePlot("", "y: 1 / sqrt((1 - x^2)^2 + (0.02 * x)^2)\nx: 0..3").y[1] > 50);
  assert.ok(parsePlot("", "y: exp(-50 * x^2)\nx: -10..10").y[1] > 1);
  // Curves that only grow keep their whole span.
  assert.ok(parsePlot("", "y: exp(x)\nx: 0..10").y[1] > 22000);
  assert.ok(parsePlot("", "y: x^2\nx: -10..10").y[1] > 100);
  // A slider that would make the frame far wider than the curve at its start
  // (exp(k·x) up to k = 3) leaves the frame to the start.
  const grow = parsePlot("", "y: exp(k * x)\nx: 0..5\ninput: k | 0.1..3 | 1");
  assert.ok(grow.y[1] > 148 && grow.y[1] < 170, String(grow.y));
  // A curve flat at the start takes the frame its sliders give it.
  const still = parsePlot("", "y: A * sin(x)\nx: 0..12\ninput: A | 0..2 | 0");
  assert.ok(Math.abs(still.y[0] + 2.2) < 0.01 && Math.abs(still.y[1] - 2.2) < 0.01, String(still.y));
  const line = parsePlot("", "y: k * x\nx: 0..2\ninput: k | 0..5 | 0");
  assert.ok(line.y[1] >= 10 && line.y[1] < 11, String(line.y));
  // A pole next to curves the sliders stretch: the pole is cut, the curves'
  // reach kept (A·sin x with A at 3 stays inside the frame).
  const mixed = parsePlot("", "y: A*sin(x)\ny: A*cos(x)\ny: 1/x\nx: -5..5\ninput: A | 0..3 | 1");
  assert.ok(mixed.y[1] >= 3 && mixed.y[1] < 6 && mixed.y[0] <= -3 && mixed.y[0] > -6, String(mixed.y));
  // A flat curve still gets a frame.
  assert.deepEqual(autoRange({ curves: parsePlot("", "y: 0").curves, x: [0, 1] }, {}), [-1, 1]);
  assert.deepEqual(autoRange({ curves: parsePlot("", "y: 4").curves, x: [0, 1] }, {}), [2, 6]);
  // Nothing but NaN: a default frame.
  assert.deepEqual(autoRange({ curves: parsePlot("", "y: sqrt(-1 - x^2)").curves, x: [0, 1] }, {}), [-1, 1]);
});

test("a curve breaks where it is no number, and across a pole", () => {
  const sqrt = parsePlot("", "y: sqrt(x)\nx: -1..1\nyrange: 0..1");
  const [pieces] = tracePlot(sqrt, {}, 100, 50);
  assert.equal(pieces.length, 1);
  assert.equal(pieces[0][0][0], 50, "starts at x = 0, the middle");
  assert.equal(pieces[0][0][1], 50, "y = 0 at the bottom");
  assert.equal(pieces[0].at(-1)[1], 0, "y = 1 at the top");

  const inverse = parsePlot("", "y: 1/x\nx: -1..1\nyrange: -5..5");
  const [parts] = tracePlot(inverse, {}, 101, 50);
  assert.equal(parts.length, 2, "no line from -∞ to +∞");
  for (const piece of parts) for (const [, y] of piece) assert.ok(y >= -50 && y <= 100);
});

test("the curves follow the inputs' values", () => {
  const plot = parsePlot("", "y: a * x\nx: 0..1\nyrange: 0..2\ninput: a | 0..2 | 1");
  const at = (a) => tracePlot(plot, { a }, 10, 100)[0][0].at(-1)[1];
  assert.equal(at(1), 50);
  assert.equal(at(2), 0);
});

// ── Numbers and names ─────────────────────────────────────────────────────────

test("numbers in three or four significant digits, — for no number", () => {
  assert.equal(formatNumber(1.2), "1.20");
  assert.equal(formatNumber(14.4), "14.4");
  assert.equal(formatNumber(1.23456), "1.235");
  assert.equal(formatNumber(123.456), "123.5");
  assert.equal(formatNumber(12345.6), "12,346");
  assert.equal(formatNumber(0), "0");
  assert.equal(formatNumber(-2.5), "-2.50");
  assert.equal(formatNumber(2.5e7), "2.50\u202f×\u202f10⁷");
  assert.equal(formatNumber(0.00001234), "1.23\u202f×\u202f10⁻⁵");
  // Down to a ten-thousandth as plain decimals, as its neighbours read.
  assert.equal(formatNumber(0.00012), "0.000120");
  assert.equal(formatNumber(0.00144), "0.00144");
  assert.equal(formatNumber(NaN), "—");
  assert.equal(formatNumber(Infinity), "—");
  assert.equal(formatValue(12, 0.2), "12.0");
  assert.equal(formatValue(10, 1), "10");
  assert.equal(formatValue(1.6, 0.05), "1.60");
  assert.equal(formatValue(100, 10), "100");
  assert.equal(formatValue(9.81, 0.2), "9.81", "a first value off the step's grid keeps its decimals");
  assert.equal(formatValue(0.1 + 0.2, 0.1), "0.3", "not a float's long tail");
  // A step finer than a millionth: scientific notation, never 0.000000.
  assert.equal(formatValue(1e-7, parseInput("q | charge | 1e-9..1e-6 | 1e-7 | C").step), "1.0\u202f×\u202f10⁻⁷");
  assert.equal(formatValue(1.5e-7, 1e-8), "1.5\u202f×\u202f10⁻⁷");
  assert.equal(formatValue(550e-9, parseInput("l | wavelength | 380e-9..750e-9 | 550e-9 | m").step), "5.50\u202f×\u202f10⁻⁷");
  assert.equal(formatValue(0, 1e-8), "0");
});

test("names as TeX", () => {
  assert.equal(texName("V"), "V");
  assert.equal(texName("omega"), "\\omega");
  assert.equal(texName("Delta"), "\\Delta");
  assert.equal(texName("V_out"), "V_{out}");
  assert.equal(texName("omega_0"), "\\omega_{0}");
  assert.equal(texName("x_alpha"), "x_{\\alpha}");
  assert.equal(texName("speed"), "\\mathit{speed}");
});

test("names with primes: x' and y' as outputs", () => {
  assert.equal(texName("x'"), "x'");
  assert.equal(texName("omega_0''"), "\\omega_{0}''");
  const calc = parseCalc("Rotation", [
    "formula: x' = x\\cos\\theta - y\\sin\\theta",
    "input: x | x | -10..10 | 3",
    "input: y | y | -10..10 | 1",
    "input: theta | angle | 0..360 step 1 | 90 | °",
    "output: x' | rotated x | x*cos(theta*pi/180) - y*sin(theta*pi/180)",
    "output: y′ | rotated y | x*sin(theta*pi/180) + y*cos(theta*pi/180)",
    "output: d | moved | sqrt((x'-x)^2 + (y'-y)^2)",
  ].join("\n"));
  assert.ok(calc);
  assert.deepEqual(calc.outputs.map((o) => o.name), ["x'", "y'", "d"]);
  const r = evaluateCalc(calc, { x: 3, y: 1, theta: 90 });
  assert.ok(Math.abs(r["x'"] + 1) < 1e-12 && Math.abs(r["y'"] - 3) < 1e-12);
  assert.ok(Math.abs(r.d - Math.sqrt(20)) < 1e-12);
});

// ── The cards ─────────────────────────────────────────────────────────────────

const ranges = (el) => el.find("INPUT").filter((i) => i.getAttribute("type") === "range");
const results = (el) => el.find(".rc-out-num").map((n) => n.textContent);

test("the calculator: sliders, results, and both following each other", () => {
  const key = keyOf({ type: "calc", title: "Ohm's law", body: OHM });
  const el = renderCalc(parseCalc("Ohm's law", OHM), ctx, key);
  assert.ok(el.classList.contains("rc-card") && el.classList.contains("rc-calc"));
  assert.equal(el.querySelector(".rc-kind").textContent, "Calculator");
  assert.equal(el.querySelector(".rc-title").textContent, "Ohm's law");
  assert.equal(el.querySelector(".rc-head-tex").textContent, "I = \\frac{V}{R}");
  const [v, r] = ranges(el);
  assert.deepEqual([v.getAttribute("min"), v.getAttribute("max"), v.getAttribute("step"), v.getAttribute("value")], ["0", "24", "0.1", "12"]);
  assert.equal(v.getAttribute("aria-label"), "voltage");
  assert.equal(v.style["--p"], "50%");
  assert.deepEqual(results(el), ["1.20", "14.4"]);
  assert.deepEqual(el.find(".rc-out-unit").map((u) => u.textContent), ["A", "W"]);
  assert.deepEqual(el.find(".rc-out-unit").map((u) => u.getAttribute("title")), ["A", "W"], "a unit cut short reads whole on hover");
  assert.deepEqual(el.find(".rc-slider-val").map((c) => c.textContent), ["12.0 V", "10 Ω"]);

  v.value = "24";
  v.fire("input");
  assert.deepEqual(results(el), ["2.40", "57.6"]);
  assert.equal(el.find(".rc-slider-val")[0].textContent, "24.0 V");
  assert.equal(v.getAttribute("aria-valuetext"), "24.0 V");
  assert.equal(v.style["--p"], "100%");

  // A redraw of the chat builds the card anew where its sliders were.
  const again = renderCalc(parseCalc("Ohm's law", OHM), ctx, key);
  assert.deepEqual(results(again), ["2.40", "57.6"]);
  assert.equal(ranges(again)[0].getAttribute("value"), "24");

  r.value = "0";
  r.fire("input");
  assert.equal(results(el)[0], "—", "dividing by zero shows no number");
});

test("a slider reaches its max when the span is no multiple of its step", () => {
  const body = "input: R | resistance | 1..100000 | 10 | Ω\noutput: I | current | 12 / R | A";
  const el = renderCalc(parseCalc("", body), ctx, keyOf({ type: "calc", title: "", body }));
  const [r] = ranges(el);
  // Stops at 1, 1001, …, 99001: the end goes one stop further, read as the max.
  assert.equal(r.getAttribute("step"), "1000");
  assert.equal(r.getAttribute("max"), "100001");
  r.value = "100001";
  r.fire("input");
  assert.equal(el.find(".rc-slider-val")[0].textContent, "100,000 Ω");
  assert.equal(r.style["--p"], "100%");
  assert.equal(results(el)[0], "0.000120");
  // A span the step divides keeps its own max.
  const ohm = renderCalc(parseCalc("", OHM), ctx, "ohm-max");
  assert.equal(ranges(ohm)[0].getAttribute("max"), "24");
  assert.equal(ranges(ohm)[1].getAttribute("max"), "100");
  const turn = renderCalc(parseCalc("", "input: t | 0..2pi | 1\noutput: s | sin(t)"), ctx, "turn");
  assert.equal(ranges(turn)[0].getAttribute("max"), "6.3");
});

test("many results lie in two columns, so the card stays low", () => {
  const body = "input: a | 0..1 | 0.5\n" + ["b", "c", "d", "f"].map((n) => `output: ${n} | a`).join("\n");
  const el = renderCalc(parseCalc("", body), ctx, keyOf({ type: "calc", title: "", body }));
  assert.ok(el.querySelector(".rc-calc-out.two"));
  assert.equal(el.querySelector(".rc-head-tex"), null, "no formula, nothing on the right");
});

test("the chart is drawn one pixel for each of the screen's, so nothing is stretched", () => {
  // 125 %: 915.8 CSS pixels laid on 1145 of the screen's, not the 1145 or 1144 a rounding guesses.
  assert.deepEqual(canvasPixels(915.8, 150, 1.25, { w: 1145, h: 188 }), [1145, 188]);
  assert.deepEqual(canvasPixels(916.33, 150, 1.5, { w: 1375, h: 225 }), [1375, 225]);
  // Not known yet, or known for another size (the card was just resized): rounded.
  assert.deepEqual(canvasPixels(915.8, 150, 1.25, null), [1145, 188]);
  assert.deepEqual(canvasPixels(915.8, 200, 1.25, { w: 1145, h: 188 }), [1145, 250]);
  // Past three times, three times at the most.
  assert.deepEqual(canvasPixels(100, 50, 4, { w: 400, h: 200 }), [300, 150]);
});

test("a line of the grid covers whole pixels of the screen at every scale", () => {
  for (const scale of [1, 1.25, 1.5, 1.75, 2, 2.5, 1145 / 915.8]) {
    const line = hairline(scale);
    const d = line.width * scale;
    assert.ok(Math.abs(d - Math.round(d)) < 1e-9 && d >= 1, `${scale}: ${d} pixels wide`);
    for (const v of [0, 0.3, 10.5, 77.25, 433.7]) {
      const left = (line.at(v) - line.width / 2) * scale;
      assert.ok(Math.abs(left - Math.round(left)) < 1e-6, `${scale}, ${v}: starts at ${left}`);
      assert.ok(Math.abs(line.at(v) - v) <= 1 / scale + 1e-9, `${scale}, ${v}: moved to ${line.at(v)}`);
    }
  }
});

test("the chart: a canvas over its sliders, quiet without a 2D context", () => {
  const key = keyOf({ type: "plot", title: "Sine wave", body: SINE });
  const el = renderPlot(parsePlot("Sine wave", SINE), ctx, key);
  assert.equal(el.querySelector(".rc-kind").textContent, "Chart");
  const canvas = el.find("CANVAS")[0];
  assert.equal(canvas.getAttribute("role"), "img");
  assert.equal(canvas.getAttribute("aria-label"), "y = A * sin(omega * x)");
  const [a] = ranges(el);
  a.value = "2";
  a.fire("input");
  assert.equal(el.find(".rc-slider-val")[0].textContent, "2.0");
  const again = renderPlot(parsePlot("Sine wave", SINE), ctx, key);
  assert.equal(ranges(again)[0].getAttribute("value"), "2");
});

test("through the Markdown: a card, or the block as code when it can't be read", () => {
  const good = document.createElement("div");
  renderMarkdown(good, "Try it:\n\n```lumo-calc Ohm's law\n" + OHM + "\n```\n");
  assert.equal(good.find(".rc-calc").length, 1);
  const plot = document.createElement("div");
  renderMarkdown(plot, "```lumo-plot Sine\n" + SINE + "\n```");
  assert.equal(plot.find(".rc-plot").length, 1);
  const bad = document.createElement("div");
  renderMarkdown(bad, "```lumo-calc Broken\ninput: V | 0..1\noutput: I | V / Q\n```");
  assert.equal(bad.find(".rc-calc").length, 0);
  assert.ok(bad.textContent.includes("output: I | V / Q"));
});

test("the chart takes the height the chat has room for: never under its usual, never past its most", () => {
  const { plotHeight, PLOT_HEIGHT, PLOT_MAX_HEIGHT } = calcModule;
  // The usual island: the chat has no more room than the usual chart.
  assert.equal(plotHeight(150, 96), PLOT_HEIGHT);
  // Pulled taller: the whole card fits the chat, the chart taking the rest.
  assert.equal(plotHeight(420, 96), 420 - 96 - 12);
  assert.equal(plotHeight(5000, 96), PLOT_MAX_HEIGHT);
});

test("a curve that spends its length in a band of the chart asks for more height; a wave or a line doesn't", () => {
  const { parsePlot, idealHeight, plotHeight, PLOT_HEIGHT, PLOT_WANT_HEIGHT } = calcModule;
  const want = (body) => idealHeight(parsePlot("", body));
  const wave = want("y: sin(x)\ny: cos(x)\nx: 0..12");
  const line = want("y: 0.5*x+1\nx: -5..5");
  const flat = want("y: 3\nx: 0..5");
  const exp = want("y: exp(x)\nx: 0..5");
  assert.equal(wave, PLOT_WANT_HEIGHT);
  assert.equal(flat, PLOT_WANT_HEIGHT);
  assert.equal(line, PLOT_WANT_HEIGHT);
  assert.ok(exp > 3 * PLOT_HEIGHT, `${exp}`);
  // As tall as it wants, as far as the chat has room.
  assert.equal(plotHeight(600, 96, wave), PLOT_WANT_HEIGHT);
  // The island at its usual height: the usual chart, whatever it wants.
  assert.equal(plotHeight(150, 96, exp), PLOT_HEIGHT);
  assert.equal(plotHeight(600, 96, exp), Math.round(exp));
  assert.equal(plotHeight(300, 96, exp), 300 - 96 - 12);

  // A wave whose amplitude slider goes to 3, at 1: the frame is three times
  // its height, but it is still a wave, never the whole island.
  const slid = want("formula: y = A \\sin(\\omega x)\ny: A*sin(w*x)\nx: -6.28..6.28\ninput: A | Ampiezza | 0..3 | 1\ninput: w | Frequenza | 0.5..3 | 1");
  assert.ok(slid > PLOT_WANT_HEIGHT && slid <= 1.75 * PLOT_WANT_HEIGHT, `${slid}`);
  assert.ok(want("y: sin(x)\nx: 0..12\nyrange: -10..10") <= 1.75 * PLOT_WANT_HEIGHT);
  // An exponential whose slider can take it far higher asks for its own
  // shape's height, not more for the room left above it.
  const grows = want("y: exp(k*x)\nx: -2..3\ninput: k | rate | 0.5..1.5 | 1");
  assert.equal(Math.round(grows), Math.round(want("y: exp(x)\nx: -2..3")));
});

// ── The plane ─────────────────────────────────────────────────────────────────

test("a region is read from its inequalities, chained or joined, and holds where they all do", () => {
  const { parseRegion, inRegion } = calcModule;
  const known = new Set(["x", "y"]);
  const d = parseRegion("x <= y <= 3x and x^2 + y^2 ≤ 1", known);
  assert.ok(d);
  assert.equal(d.conditions.length, 2);
  const at = (x, y) => inRegion(d, { x, y });
  assert.ok(at(0.3, 0.6), "between the lines, inside the circle");
  assert.ok(!at(0.6, 0.3), "under y = x");
  assert.ok(!at(0.1, 0.5), "over y = 3x");
  assert.ok(!at(0.6, 0.9), "outside the circle");
  // Commas outside parentheses join too, and > reads as ≥.
  assert.ok(parseRegion("y > max(x, 0), y < 2", known));
  assert.equal(parseRegion("y + x", known), null, "no comparison");
  assert.equal(parseRegion("y <= k", known), null, "k is never declared");
  assert.equal(parseRegion("y <= sin(x", known), null);
});

test("a chart may shade regions, alone or with curves, on axes of one scale", () => {
  const plot = parsePlot("D", "y: 3*x\ny: x\nx: 0..1\nyrange: 0..1\nregion: x <= y <= 3x and x^2 + y^2 <= 1");
  assert.equal(plot.regions.length, 1);
  assert.equal(plot.equal, true);
  const alone = parsePlot("", "region: x^2 + y^2 <= 4\nx: -3..3");
  assert.ok(alone);
  assert.deepEqual(alone.y, [-3, 3], "no curve to frame: as tall as it is wide");
  assert.equal(parsePlot("", "y: x\nscale: equal").equal, true);
  assert.equal(parsePlot("", "y: x").equal, false);
  assert.equal(parsePlot("", "region: y <= y0\ninput: y | 0..1"), null, "y is the plane's");
  assert.equal(parsePlot("", "y: x\nregion: nothing to compare"), null);
  // Six curves at most, three regions.
  assert.ok(parsePlot("", Array.from({ length: 6 }, (_, i) => `y: x + ${i}`).join("\n")));
  assert.equal(parsePlot("", "y: x\n" + Array.from({ length: 4 }, () => "region: y <= x").join("\n")), null);
});

test("a region's edge is a smooth line through its grid, not the grid's steps", () => {
  const { parseRegion, inRegion, regionDepth, regionShape } = calcModule;
  const known = new Set(["x", "y"]);
  // Its depth is at least 0 exactly where the region holds.
  const d = parseRegion("x^2/9 + y^2/4 <= 1 and 2x + 3y <= 6; y >= 1/x", known);
  for (let x = -4; x <= 4; x += 0.37)
    for (let y = -3; y <= 3; y += 0.41) assert.equal(regionDepth(d, { x, y }) >= 0, inRegion(d, { x, y }), `${x}, ${y}`);
  assert.equal(regionDepth(d, { x: 0, y: 1 }) < 0, true, "1/0 is no number: outside");

  // A circle of radius 2 on a 200 × 200 chart of -2.5..2.5: 40 pixels a unit.
  const circle = parseRegion("x^2 + y^2 <= 4", known);
  const view = { x: [-2.5, 2.5], y: [-2.5, 2.5] };
  const shape = regionShape(circle, {}, view, 200, 200, 3);
  // Every piece of its edge on the circle, well inside a cell of it.
  assert.ok(shape.edge.length > 100);
  for (const [x0, y0, x1, y1] of shape.edge)
    for (const [px, py] of [[x0, y0], [x1, y1]]) assert.ok(Math.abs(Math.hypot(px - 100, py - 100) - 80) < 0.5, `${px}, ${py}`);
  // The edge closes on itself: each end met by another piece.
  const ends = new Map();
  for (const [x0, y0, x1, y1] of shape.edge)
    for (const k of [`${x0},${y0}`, `${x1},${y1}`]) ends.set(k, (ends.get(k) ?? 0) + 1);
  assert.ok([...ends.values()].every((n) => n === 2));
  // Its shading as large as the circle, with no gap or overlap between cells.
  const area = shape.fill.reduce((sum, poly) => {
    let a = 0;
    for (let k = 0; k < poly.length; k += 2) {
      const n = (k + 2) % poly.length;
      a += poly[k] * poly[n + 1] - poly[n] * poly[k + 1];
    }
    return sum + a / 2;
  }, 0);
  assert.ok(Math.abs(area - Math.PI * 80 * 80) / (Math.PI * 80 * 80) < 0.002, `${area}`);
  // All wound the same way (clockwise on the screen), so one fill shows no seam.
  assert.ok(shape.fill.every((poly) => {
    let a = 0;
    for (let k = 0; k < poly.length; k += 2) a += poly[k] * poly[(k + 3) % poly.length] - poly[(k + 2) % poly.length] * poly[k + 1];
    return a > 0;
  }));

  // All of the chart: one rectangle a row, no edge; none of it: nothing.
  const all = regionShape(parseRegion("y <= 10", known), {}, view, 200, 200, 4);
  assert.equal(all.fill.length, 50);
  assert.equal(all.edge.length, 0);
  assert.deepEqual(regionShape(parseRegion("y >= 10", known), {}, view, 200, 200), { fill: [], edge: [] });
});

test("the notable points: zeros, highs and lows, crossings, and no zero at a pole", () => {
  const { notablePoints } = calcModule;
  const kinds = (body, view) => {
    const plot = parsePlot("", body);
    return notablePoints(plot, {}, view ?? plot);
  };
  const cubic = kinds("y: x^3 - 3*x\nx: -2.5..2.5");
  const near = (list, kind, x, y) => list.some((p) => p.kind === kind && Math.abs(p.x - x) < 1e-6 && Math.abs(p.y - y) < 1e-6);
  assert.ok(near(cubic, "zero", 0, 0));
  assert.ok(near(cubic, "zero", Math.sqrt(3), 0) && near(cubic, "zero", -Math.sqrt(3), 0));
  assert.ok(near(cubic, "max", -1, 2) && near(cubic, "min", 1, -2));
  assert.equal(cubic.length, 5);

  const lines = kinds("y: 3*x\ny: x^2\nx: -1..4\nyrange: -1..10");
  assert.ok(near(lines, "cross", 0, 0) && near(lines, "cross", 3, 9));

  // tan changes sign across its poles without crossing: only its true zeros.
  const tan = kinds("y: tan(x)\nx: -4..4\nyrange: -5..5");
  const zeros = tan.filter((p) => p.kind === "zero").map((p) => p.x);
  assert.equal(zeros.length, 3, String(zeros));
  for (const z of zeros) assert.ok(Math.abs(Math.sin(z)) < 1e-6);
  assert.ok(!tan.some((p) => p.kind === "max" || p.kind === "min"));

  // Dozens of zeros would hide the curve: that kind is left out for it.
  assert.ok(!kinds("y: sin(20*x)\nx: -5..5").some((p) => p.kind === "zero"));
  // Only what is in the view.
  assert.equal(kinds("y: x^3 - 3*x\nx: -2.5..2.5", { x: [0.5, 2.5], y: [-3, 3] }).filter((p) => p.kind === "max").length, 0);
});

test("the plane moves under a drag and zooms around a point, within limits", () => {
  const { zoomView, panView, equalView } = calcModule;
  const v = { x: [-10, 10], y: [-5, 5] };
  // Dragged right and down by a tenth: the plane follows the pointer.
  assert.deepEqual(panView(v, 20, 10, 200, 100), { x: [-12, 8], y: [-4, 6] });
  // Zoomed in by two around the middle, then around the left edge.
  assert.deepEqual(zoomView(v, 0.5), { x: [-5, 5], y: [-2.5, 2.5] });
  assert.deepEqual(zoomView(v, 0.5, 0, 1), { x: [-10, 0], y: [-5, 0] });
  // Never past ten thousand times in or out of the frame it opened on.
  let z = v;
  for (let i = 0; i < 100; i++) z = zoomView(z, 0.1, 0.5, 0.5, v);
  assert.ok(Math.abs(z.x[1] - z.x[0] - 20 / 1e4) < 1e-9);
  // One scale: the frame widened along x to fill a wide chart, all still in sight.
  const eq = equalView({ x: [0, 1], y: [0, 1] }, 400, 200);
  assert.deepEqual(eq, { x: [-0.5, 1.5], y: [0, 1] });
});

test("the chart's buttons zoom it, and bring back its frame once it has moved", () => {
  const body = "y: x^2\nx: -2..2";
  const key = keyOf({ type: "plot", title: "", body });
  const el = renderPlot(parsePlot("", body), ctx, key);
  const [reset, zoomIn, zoomOut] = el.find(".rc-plot-btn");
  assert.equal(zoomIn.getAttribute("aria-label"), "Zoom in");
  assert.equal(zoomOut.getAttribute("aria-label"), "Zoom out");
  assert.ok(reset.hidden, "at its frame: nothing to bring back");
  zoomIn.fire("click");
  assert.ok(!reset.hidden);
  // Drawn again (the chat's redraw), it keeps where it was moved to.
  const again = renderPlot(parsePlot("", body), ctx, key);
  assert.ok(!again.find(".rc-plot-btn")[0].hidden);
  again.find(".rc-plot-btn")[0].fire("click");
  assert.ok(again.find(".rc-plot-btn")[0].hidden);
});

test("TeX a model slips into the formulas is read as plain arithmetic", async () => {
  const { fromTeX, compile } = await import("../src/core/expr.ts");
  const at = (tex, scope = {}) => compile(fromTeX(tex)).evaluate(scope);
  assert.equal(fromTeX("x^2 + 1"), "x^2 + 1", "plain formulas come back as they were");
  assert.equal(at("\\sin(x)", { x: Math.PI / 2 }), 1);
  assert.equal(at("2\\pi"), 2 * Math.PI);
  assert.equal(at("\\frac{1}{2}"), 0.5);
  assert.equal(at("\\frac{\\frac{1}{2}}{4}"), 0.125);
  assert.equal(at("\\sqrt{9} \\cdot 2"), 6);
  assert.ok(Math.abs(at("\\sqrt[3]{8}") - 2) < 1e-12);
  assert.equal(at("2\\sin x", { x: Math.PI / 2 }), 2);
  assert.equal(at("e^{2x}", { x: 0 }), 1);
  assert.equal(at("\\left(x + 1\\right) \\times 3", { x: 1 }), 6);
  assert.equal(at("V_{out}", { V_out: 4 }), 4);
  assert.equal(at("$\\arctan(1)$"), Math.PI / 4);
  // A command right before a digit: never one name with it.
  assert.equal(at("3\\times10^{8}"), 3e8);
  assert.equal(at("2\\cdot3"), 6);
  assert.equal(fromTeX("x\\le3"), "x<=3");
  assert.equal(fromTeX("x\\leqslant3"), "x<=3");

  // The local model's sine: a chart, from 0 to 2π.
  const plot = parsePlot("", "formula: \\sin(x)\ny: \\sin(x)\nx: 0..2\\pi");
  assert.ok(plot);
  assert.deepEqual(plot.x, [0, 2 * Math.PI]);
  assert.equal(plot.formula, "\\sin(x)", "the top line stays TeX, drawn as math");
  // A region in TeX's comparisons.
  const d = parsePlot("", "y: x\nx: -1..1\nregion: x \\le y \\leq 3x \\land x^2 + y^2 \\le 1");
  assert.ok(d);
  assert.equal(d.regions[0].conditions.length, 2);
});

test("a chart's lines in a fence left unnamed are the chart; other code stays code", () => {
  const { parseMarkdown } = markdownModule;
  const [plot] = parseMarkdown("```\nformula: \\sin(x)\ny: \\sin(x)\nx: 0..2\\pi\n```");
  assert.equal(plot.kind, "rich");
  assert.equal(plot.type, "plot");
  assert.equal(plot.open, false);
  assert.equal(parseMarkdown("```plot\ny: x^2\nx: -2..2\n```")[0].type, "plot");
  // No x range, other keys, or a language: code as written.
  assert.equal(parseMarkdown("```\ny: 1\n```")[0].kind, "code");
  assert.equal(parseMarkdown("```\ny: 1\nx: 2\nname: z\n```")[0].kind, "code");
  assert.equal(parseMarkdown("```yaml\ny: 1\nx: 2\n```")[0].kind, "code");
});

// Qwen4 35B A3B's RC discharge, as it wrote it: the threshold after a comma
// on the curve's line, the sliders under it, the fence without lumo-plot.
const RC = [
  "formula: V(t) = V_0\\, e^{-t/\\tau}",
  "y: V0*exp(-x/tau), 2",
  "x: 0..10",
  "input: V0 | Tensione iniziale V₀ | 0..20 | 12 | V",
  "input: tau | Costante di tempo τ | 0.5..5 | 1 | s",
].join("\n");

test("a curve and a threshold on one y: line are two curves", () => {
  const plot = parsePlot("", RC);
  assert.ok(plot);
  assert.deepEqual(plot.curves.map((c) => c.source), ["V0*exp(-x/tau)", "2"]);
  assert.deepEqual(plot.inputs.map((i) => i.name), ["V0", "tau"]);
  // A function's commas stay its own.
  assert.deepEqual(parsePlot("", "y: max(x, 0), min(x, 1)\nx: -2..2").curves.map((c) => c.source), ["max(x, 0)", "min(x, 1)"]);
  assert.deepEqual(parsePlot("", "y: max(x, 0)\nx: -2..2").curves.map((c) => c.source), ["max(x, 0)"]);
  // A decimal comma is no separator, and a piece that can't be read is no curve: code.
  assert.equal(parsePlot("", "y: 1,5*x\nx: 0..1"), null);
  assert.equal(parsePlot("", "y: x, \nx: 0..1"), null);
  assert.equal(parsePlot("", "y: x, k\nx: 0..1"), null);
  // Six curves at most, however they are written.
  assert.equal(parsePlot("", "y: x, 1, 2, 3\ny: 4, 5, 6\nx: 0..1"), null);
});

test("a chart with sliders is the chart, its fence unnamed, plot, text or lumo-chart", () => {
  const { parseMarkdown } = markdownModule;
  for (const fence of ["```", "```plot", "```text", "```lumo-plot", "```lumo-chart Scarica RC"]) {
    const [block] = parseMarkdown(`${fence}\n${RC}\n\`\`\``);
    assert.equal(block.kind, "rich", fence);
    assert.equal(block.type, "plot", fence);
  }
  // A data chart stays one; code in another language stays code.
  assert.equal(parseMarkdown("```lumo-chart bar Sales\nseries: 2024\nQ1: 1200\nQ2: 1300\n```")[0].type, "chart");
  assert.equal(parseMarkdown(`\`\`\`js\n${RC}\n\`\`\``)[0].kind, "code");
  // Drawn as the card, sliders and all.
  const el = document.createElement("div");
  renderMarkdown(el, `Ecco:\n\n\`\`\`\n${RC}\n\`\`\``);
  assert.equal(el.find(".rc-plot").length, 1);
  assert.equal(el.find(".rc-slider").length, 2);
  assert.equal(el.find(".md-pre").length, 0);
});

test("a line of a card with thousands of spaces is read at once, not in seconds", () => {
  const started = performance.now();
  const plot = parsePlot("", `y: x${" ".repeat(50_000)}\nx: 0..1`);
  assert.ok(performance.now() - started < 300);
  assert.deepEqual(plot.x, [0, 1]);
});

test("a zero on the first sample, or just where the curve starts being defined, is a notable point", () => {
  const { notablePoints } = calcModule;
  const zeros = (body) => {
    const plot = parsePlot("", body);
    return notablePoints(plot, {}, plot).filter((p) => p.kind === "zero").map((p) => p.x);
  };
  assert.deepEqual(zeros("y: x^2 - 4\nx: -2..2"), [-2, 2]);
  assert.deepEqual(zeros("y: x\nx: 0..10"), [0]);
  assert.deepEqual(zeros("y: sqrt(x)\nx: -5..5"), [0]);
});

test("an output written as a difference (M-C) is shown as written, under a name of its own", () => {
  const calc = parseCalc("Margin", "input: M | revenue | 0..50000 | 20000 | €\ninput: C | costs | 0..50000 | 15092 | €\noutput: M-C | margin | M - C | €");
  assert.equal(calc.outputs.length, 1);
  assert.equal(calc.outputs[0].shown, "M-C");
  assert.equal(evaluateCalc(calc, { M: 20000, C: 15092 })[calc.outputs[0].name], 4908);
  assert.equal(parseCalc("", "input: a | a | 0..1 | 1\noutput: x = y | b | a | m"), null);
});
