// The ```lumo-cards block (src/views/rich/cards.ts): cards side by side, read
// forgivingly from what a model writes, their icon colours checked strictly,
// the row's scroll kept across the chat's redraws.

import { test } from "node:test";
import assert from "node:assert/strict";
import { installFakeDom } from "./fakedom.mjs";

installFakeDom();
const { parseCards, parseIcon, cardColor, renderCards } = await import("../src/views/rich/cards.ts");
const { renderMarkdown } = await import("../src/views/markdown.ts");

/** What markdown.ts hands over, in plain text: enough to see what went where. */
const ctx = {
  markdown: (into, text) => into.append(text),
  inline: (into, text) => into.append(text),
  math: (tex) => document.createTextNode(tex),
  copyButton: () => document.createElement("button"),
};

const PLANETS = [
  "## Mercury",
  "sub: Closest to the Sun",
  "icon: planet #c9c2b8",
  "- Distance: 58 million km",
  "- Day: 176 Earth days",
  "Hot by day, **430 °C**.",
  "## Saturn",
  "Subtitle: The ringed one",
  "Icon: planet amber ring",
  "* Moons: 146",
  "**Day:** 10.7 hours",
].join("\n");

// ── Reading the block ─────────────────────────────────────────────────────────

test("each heading starts a card, with its subtitle, icon, rows and text", () => {
  assert.deepEqual(parseCards(" Planets ", PLANETS), {
    title: "Planets",
    cards: [
      {
        title: "Mercury",
        sub: "Closest to the Sun",
        icon: { kind: "planet", color: "#c9c2b8", ring: false },
        fields: [
          ["Distance", "58 million km"],
          ["Day", "176 Earth days"],
        ],
        text: ["Hot by day, **430 °C**."],
      },
      {
        title: "Saturn",
        sub: "The ringed one",
        icon: { kind: "planet", color: "var(--amber)", ring: true },
        fields: [
          ["Moons", "146"],
          ["Day", "10.7 hours"],
        ],
        text: [],
      },
    ],
  });
});

test("two to eight cards, or the block stays code", () => {
  const block = (n) => Array.from({ length: n }, (_, i) => `## Card ${i + 1}\n- Value: ${i}`).join("\n");
  assert.equal(parseCards("", block(1)), null);
  assert.equal(parseCards("", block(9)), null);
  assert.equal(parseCards("", "just some text\n- a: b"), null);
  assert.equal(parseCards("", ""), null);
  assert.equal(parseCards("", block(2)).cards.length, 2);
  assert.equal(parseCards("", block(8)).cards.length, 8);
  // An empty heading with nothing under it is not a card.
  assert.equal(parseCards("", `${block(1)}\n##\n`), null);
});

test("what models write a little wrong still reads", () => {
  const cards = parseCards(
    "",
    [
      "Intro line before any card",
      "### **Inverting**",
      "**Sub:** Opposite phase",
      "- **Gain**: $-\\frac{R_2}{R_1}$",
      "- Time: 10:30",
      "- Moons:",
      "- just a point",
      "Note: a sentence with a colon stays text.",
      "",
      "# Follower ##",
      "- icon: 1 green",
      "+ Gain: 1",
    ].join("\r\n"),
  );
  assert.deepEqual(cards.cards[0], {
    title: "Inverting",
    sub: "Opposite phase",
    icon: null,
    fields: [
      ["Gain", "$-\\frac{R_2}{R_1}$"],
      ["Time", "10:30"],
      ["Moons", ""],
    ],
    text: ["• just a point", "Note: a sentence with a colon stays text."],
  });
  assert.deepEqual(cards.cards[1], {
    title: "Follower",
    sub: "",
    icon: { kind: "glyph", text: "1", color: "var(--green-2)" },
    fields: [["Gain", "1"]],
    text: [],
  });
});

test("a plain line right under the name, with rows after it, is the subtitle", () => {
  const cards = parseCards(
    "",
    [
      "## Mercurio",
      "Il più vicino al Sole",
      "- Distanza: 58 mln km",
      "Di giorno **430 °C**.",
      "## Venere",
      "sub: Il più caldo",
      "A second plain line stays text",
      "- Lune: 0",
      "## Terra",
      "Only a line of text, no rows",
      "## Marte",
      "- Lune: 2",
      "A line after the rows is text",
    ].join("\n"),
  );
  assert.deepEqual(
    cards.cards.map((c) => [c.sub, c.text]),
    [
      ["Il più vicino al Sole", ["Di giorno **430 °C**."]],
      ["Il più caldo", ["A second plain line stays text"]],
      ["", ["Only a line of text, no rows"]],
      ["", ["A line after the rows is text"]],
    ],
  );
});

test("a heading's own hashes are part of its title, closing ones are not", () => {
  const cards = parseCards("", "## C#\n## F# ##\n##\n- a: b");
  assert.deepEqual(
    cards.cards.map((c) => c.title),
    ["C#", "F#", ""],
  );
});

test("a link or a long sentence in a bullet is not a row", () => {
  const cards = parseCards(
    "",
    "## A\n- https://example.com/x\n- [Docs](https://a.b): read them\n- Bip generati al volo: nessun file audio da scaricare\n- Tempo di cottura: 20 min\n- **Bip generati al volo**: si\n## B",
  );
  assert.deepEqual(cards.cards[0].fields, [
    ["Tempo di cottura", "20 min"],
    ["Bip generati al volo", "si"],
  ]);
  assert.equal(cards.cards[0].text.length, 3);
  assert.equal(cards.cards[0].text[2], "• Bip generati al volo: nessun file audio da scaricare");
});

test("icons: a character or two, an emoji, or a planet", () => {
  assert.deepEqual(parseIcon("A"), { kind: "glyph", text: "A", color: "#8fc7ff" });
  assert.deepEqual(parseIcon("Hg #F5A524"), { kind: "glyph", text: "Hg", color: "#f5a524" });
  assert.deepEqual(parseIcon("#fff +"), { kind: "glyph", text: "+", color: "#fff" });
  assert.deepEqual(parseIcon("🪐"), { kind: "glyph", text: "🪐", color: "#8fc7ff" });
  // An emoji made of several code points is still one character.
  assert.deepEqual(parseIcon("👩‍🚀 pink"), { kind: "glyph", text: "👩‍🚀", color: "var(--pink)" });
  assert.deepEqual(parseIcon("planet"), { kind: "planet", color: "#c9c2b8", ring: false });
  assert.deepEqual(parseIcon("Planet ring #8fd0ff"), { kind: "planet", color: "#8fd0ff", ring: true });
  assert.equal(parseIcon("rocket"), null);
  assert.equal(parseIcon(""), null);
});

test("a colour is a palette name or a #hex, nothing else reaches a style", () => {
  assert.equal(cardColor("#abc"), "#abc");
  assert.equal(cardColor("#A1B2C3"), "#a1b2c3");
  assert.equal(cardColor("Gray"), "var(--dim)");
  for (const bad of ["#abcd", "#ggg", "red;background:url(x)", "var(--x)", "rgb(1,2,3)", "url(https://x)", "constructor", "toString"]) {
    assert.equal(cardColor(bad), null, bad);
  }
  // An unknown colour leaves the default in place.
  assert.deepEqual(parseIcon("planet red;x:y"), { kind: "planet", color: "#c9c2b8", ring: false });
});

// ── The card ──────────────────────────────────────────────────────────────────

test("the card: its kind, title, count, and a card per heading", () => {
  const el = renderCards(parseCards("Rocky planets", PLANETS), ctx, "k-render");
  assert.ok(el.classList.contains("rc-card") && el.classList.contains("rc-cards"));
  assert.equal(el.querySelector(".rc-kind").textContent, "Comparison");
  assert.equal(el.querySelector(".rc-title").textContent, "Rocky planets");
  assert.equal(el.querySelector(".rc-cards-count").textContent, "2 cards");
  const minis = el.find(".rc-mini");
  assert.equal(minis.length, 2);
  assert.equal(minis[0].querySelector(".rc-mini-title").textContent, "Mercury");
  assert.equal(minis[0].querySelector(".rc-mini-sub").textContent, "Closest to the Sun");
  assert.deepEqual(
    minis[0].find(".rc-field").map((f) => [f.querySelector(".rc-field-key").textContent, f.querySelector(".rc-field-val").textContent]),
    [
      ["Distance", "58 million km"],
      ["Day", "176 Earth days"],
    ],
  );
  assert.equal(minis[0].querySelector(".rc-mini-text").textContent, "Hot by day, **430 °C**.");
  const planet = minis[1].querySelector(".rc-planet");
  assert.ok(planet.classList.contains("ring"));
  assert.equal(planet.style["--c"], "var(--amber)");
  // No subtitle, no icon: nothing empty left behind.
  const bare = renderCards(parseCards("", "## A\n## B"), ctx, "k-bare");
  assert.equal(bare.querySelector(".rc-mini-sub"), null);
  assert.equal(bare.querySelector(".rc-mono"), null);
  assert.equal(bare.querySelector(".rc-mini-text"), null);
});

test("a glyph icon is text, and an emoji gets its own look", () => {
  const el = renderCards(parseCards("", "## A\nicon: − #34d399\n## B\nicon: 🌍"), ctx, "k-glyph");
  const [minus, earth] = el.find(".rc-mono");
  assert.equal(minus.textContent, "−");
  assert.equal(minus.style["--c"], "#34d399");
  assert.ok(!minus.classList.contains("emoji"));
  assert.ok(earth.classList.contains("emoji"));
});

test("the edge buttons are real buttons that scroll by one card", () => {
  const el = renderCards(parseCards("", PLANETS), ctx, "k-buttons");
  const buttons = el.find("BUTTON");
  assert.equal(buttons.length, 2);
  assert.deepEqual(
    buttons.map((b) => b.getAttribute("aria-label")),
    ["Previous card", "Next card"],
  );
  const row = el.querySelector(".rc-cards-row");
  const moves = [];
  row.scrollBy = (o) => moves.push(o);
  row.children[0].offsetWidth = 180;
  buttons[1].fire("click");
  buttons[0].fire("click");
  assert.deepEqual(moves, [
    { left: 188, behavior: "smooth" },
    { left: -188, behavior: "smooth" },
  ]);
});

/** A row laid out `width` wide with `content` worth of cards, scrolled to `left`. */
function layout(row, width, content, left) {
  row.clientWidth = width;
  row.scrollWidth = content;
  row.scrollLeft = left;
}

test("the scroll shows the fades and buttons it calls for, and is remembered", () => {
  const block = parseCards("", PLANETS);
  const first = renderCards(block, ctx, "k-scroll");
  const row = first.querySelector(".rc-cards-row");
  const clip = first.querySelector(".rc-cards-clip");

  layout(row, 400, 400, 0);
  row.fire("scroll");
  assert.ok(!first.classList.contains("more"), "everything fits");

  layout(row, 400, 800, 0);
  row.fire("scroll");
  assert.ok(first.classList.contains("more"));
  assert.ok(clip.classList.contains("at-start") && !clip.classList.contains("at-end"));

  row.scrollLeft = 400;
  row.fire("scroll");
  assert.ok(!clip.classList.contains("at-start") && clip.classList.contains("at-end"));

  row.scrollLeft = 150;
  row.fire("scroll");
  assert.ok(!clip.classList.contains("at-start") && !clip.classList.contains("at-end"));

  // The chat redraws: the new row goes back to where the old one was.
  const again = renderCards(block, ctx, "k-scroll");
  const row2 = again.querySelector(".rc-cards-row");
  layout(row2, 400, 800, 0);
  row2.fire("scroll");
  assert.equal(row2.scrollLeft, 150);
});

test("a card taller than the row allows fades at its bottom while there is more below", () => {
  const el = renderCards(parseCards("", PLANETS), ctx, "k-clipped");
  const row = el.querySelector(".rc-cards-row");
  const [tall, short] = el.find(".rc-mini");
  // What a card holds scrolls inside its frame.
  const [inTall, inShort] = el.find(".rc-mini-in");
  assert.equal(inTall.parentElement, tall);
  Object.assign(inTall, { clientHeight: 178, scrollHeight: 260, scrollTop: 0 });
  Object.assign(inShort, { clientHeight: 150, scrollHeight: 150, scrollTop: 0 });
  layout(row, 400, 800, 0);
  row.fire("scroll");
  assert.ok(tall.classList.contains("clipped"));
  assert.ok(!short.classList.contains("clipped"));
  // Scrolled to its bottom, nothing more to hint at.
  inTall.scrollTop = 82;
  inTall.fire("scroll");
  assert.ok(!tall.classList.contains("clipped"));
  inTall.scrollTop = 20;
  inTall.fire("scroll");
  assert.ok(tall.classList.contains("clipped"));
});

test("the wheel over the row scrolls the chat, never the row", () => {
  const el = renderCards(parseCards("", PLANETS), ctx, "k-wheel");
  const row = el.querySelector(".rc-cards-row");
  const moves = [];
  row.scrollBy = (o) => moves.push(o);
  layout(row, 400, 800, 0);
  const e = row.fire("wheel", { deltaY: 100, deltaX: 0, deltaMode: 0, target: row });
  assert.ok(!e.defaultPrevented, "the chat scrolls");
  assert.deepEqual(moves, []);
  assert.equal(row.scrollLeft, 0);
});

test("in an answer, a lumo-cards block becomes the card, a broken one stays code", () => {
  const into = document.createElement("div");
  renderMarkdown(into, "Two of them:\n\n```lumo-cards Rocky planets\n" + PLANETS + "\n```\n");
  assert.ok(into.querySelector(".rc-cards"));
  assert.equal(into.find(".rc-mini").length, 2);

  const broken = document.createElement("div");
  renderMarkdown(broken, "```lumo-cards Alone\n## Only one\n- a: b\n```\n");
  assert.equal(broken.querySelector(".rc-cards"), null);
  assert.match(broken.textContent, /Only one/);
});

// What a small local model wrote, asked for an example: no fence, and the
// cards as a list of bold names with their rows nested under them.
const LOCAL = [
  "Ecco due esempi pratici.",
  "",
  "### ☕ Tipi di Caffè",
  "",
  "lumo-cards",
  "- **Espresso**",
  "  - Subtitle: La base | ☕",
  "  - Icon: amber",
  "  - Volume: 25-30 ml",
  "  - Intensità: Alta",
  "",
  "- **Cappuccino**",
  "  - Subtitle: Classico italiano | 🥛",
  "  - Icon: pink",
  "  - Composizione: 1/3 espresso, 1/3 latte, 1/3 schiuma",
  "",
  "- **Latte Macchiato**",
  "  - Subtitle: Delicato | ☁️",
  "  - Base: Latte caldo",
  "",
  "---",
  "",
  "Vuoi altro?",
].join("\n");

test("a list of bold names, with no ## names, is read as the cards", () => {
  const body = LOCAL.split("lumo-cards\n")[1].split("\n\n---")[0];
  const cards = parseCards("", body);
  assert.ok(cards);
  assert.deepEqual(cards.cards.map((c) => c.title), ["Espresso", "Cappuccino", "Latte Macchiato"]);
  const [espresso, , latte] = cards.cards;
  assert.equal(espresso.sub, "La base");
  assert.deepEqual(espresso.icon, { kind: "glyph", text: "☕", color: cardColor("amber") });
  assert.deepEqual(espresso.fields, [["Volume", "25-30 ml"], ["Intensità", "Alta"]]);
  assert.deepEqual(latte.icon, { kind: "glyph", text: "☁️", color: cardColor("blue") }, "no colour: the usual one");

  // With ## names, a bold list item is a row as before, never a card.
  const headed = parseCards("", "## A\n- **Speed**\n- b: c\n## B\n- d: e");
  assert.deepEqual(headed.cards.map((c) => c.title), ["A", "B"]);
  // "- **Key**: value" at the start of a line is a row, not a name.
  assert.equal(parseCards("", "- **Speed**: fast\n- **Size**: small"), null);
});

test("in an answer, an unfenced lumo-cards line with a list under it is the card", () => {
  const into = document.createElement("div");
  renderMarkdown(into, LOCAL);
  assert.ok(into.querySelector(".rc-cards"));
  assert.equal(into.find(".rc-mini").length, 3);
  assert.doesNotMatch(into.textContent, /lumo-cards/);
  assert.match(into.textContent, /Vuoi altro\?/, "what follows the list stays text");
  assert.match(into.textContent, /Tipi di Caffè/);

  // A list that doesn't read as cards stays a list, the line with it.
  const plain = document.createElement("div");
  renderMarkdown(plain, "lumo-cards\n- just one thing\n- and another");
  assert.equal(plain.querySelector(".rc-cards"), null);
  assert.match(plain.textContent, /just one thing/);
});

test("an icon's colour may come before its character", () => {
  assert.deepEqual(parseIcon("red A"), parseIcon("A red"));
  assert.equal(parseIcon("red A").text, "A");
  assert.equal(parseIcon("red"), null, "a colour alone is no icon");
});
