// The right-click menu's items and text actions (src/core/context-menu.ts).

import { test } from "node:test";
import assert from "node:assert/strict";

const { DEFAULT_MENU, MENU_ITEMS, pickedItems, textActions, withItem } = await import("../src/core/context-menu.ts");

test("the picked items come in the menu's order, known ones only, each once", () => {
  assert.deepEqual(pickedItems(["settings", "pin", "nonsense", "pin"]).map((i) => i.id), ["pin", "settings"]);
  assert.deepEqual(pickedItems(undefined).map((i) => i.id), DEFAULT_MENU, "settings written before it");
  assert.deepEqual(pickedItems([]), [], "all turned off stays off");
  for (const id of DEFAULT_MENU) assert.ok(MENU_ITEMS.some((i) => i.id === id), id);
});

test("a switch in Settings adds or takes out one item, keeping the order", () => {
  assert.deepEqual(withItem(["settings"], "newChat", true), ["newChat", "settings"]);
  assert.deepEqual(withItem(["newChat", "settings"], "newChat", false), ["settings"]);
  assert.deepEqual(withItem(["settings"], "settings", true), ["settings"]);
});

test("the text actions are only those that apply", () => {
  assert.deepEqual(textActions({ editable: true, selected: true, hasText: true }), ["cut", "copy", "paste", "selectAll"]);
  assert.deepEqual(textActions({ editable: true, selected: false, hasText: false }), ["paste"]);
  assert.deepEqual(textActions({ editable: false, selected: true, hasText: false }), ["copy"]);
  assert.deepEqual(textActions({ editable: false, selected: false, hasText: false }), []);
});

test("the menu never starts or ends with a separator, nor shows two in a row", async () => {
  const { menuEntries } = await import("../src/views/context-menu.ts");
  const item = (label) => ({ kind: "item", label, run() {} });
  const sep = { kind: "sep" };
  const kinds = (entries) => menuEntries(entries).map((e) => e.kind);
  assert.deepEqual(kinds([item("a"), sep, sep]), ["item"]);
  assert.deepEqual(kinds([sep, sep, item("a"), sep, sep, item("b"), sep]), ["item", "sep", "item"]);
  assert.deepEqual(kinds([sep, sep]), []);
});

// A number's or an email's field, as browsers have it: no selectionStart, no setRangeText.
class Field {
  constructor(type, value, start = 0, end = 0) {
    Object.assign(this, { type, value, start, end, readOnly: false, disabled: false, heard: 0 });
  }
  get typed() { return this.type === "number" || this.type === "email"; }
  get selectionStart() { return this.typed ? null : this.start; }
  get selectionEnd() { return this.typed ? null : this.end; }
  setRangeText(text, start, end) {
    if (this.typed) throw new Error("InvalidStateError");
    this.value = this.value.slice(0, start) + text + this.value.slice(end);
  }
  closest() { return this; }
  focus() { document.activeElement = this; }
  dispatchEvent() { this.heard++; }
}

test("Cut, Copy and Paste work in a number's and an email's field too", async () => {
  const { installFakeDom } = await import("./fakedom.mjs");
  installFakeDom();
  const { textContextOf, textEntries } = await import("../src/views/context-menu.ts");
  const was = Object.fromEntries(["Element", "HTMLInputElement", "HTMLTextAreaElement", "getSelection"].map((k) => [k, globalThis[k]]));
  const navigatorWas = Object.getOwnPropertyDescriptor(globalThis, "navigator");
  let written = null;
  let selection = "";
  try {
    Object.assign(globalThis, { Element: Field, HTMLInputElement: Field, HTMLTextAreaElement: class {}, getSelection: () => ({ toString: () => selection }) });
    Object.defineProperty(globalThis, "navigator", { configurable: true, value: { clipboard: { readText: async () => "42", writeText: async (s) => { written = s; } } } });
    // The page refuses its own command: the hard way for all of them.
    document.execCommand = () => false;
    const run = async (field, label) => {
      textEntries(field).find((e) => e.label === label).run();
      await new Promise((r) => setTimeout(r, 0));
    };
    const number = new Field("number", "12345");
    selection = "12345";
    assert.equal(textContextOf(number).context.selected, false, "selected in another field");
    number.focus();
    assert.equal(textContextOf(number).context.selected, true);
    await run(number, "Copy");
    assert.equal(written, "12345");
    await run(number, "Paste");
    assert.equal(number.value, "42");
    assert.equal(number.heard, 1, "the field hears it, as typing");

    const email = new Field("email", "ada@example.com");
    email.focus();
    selection = "example.com";
    await run(email, "Cut");
    assert.deepEqual([written, email.value], ["example.com", "ada@"]);
    selection = "";
    assert.equal(textContextOf(email).context.selected, false);
    await run(email, "Paste");
    assert.equal(email.value, "ada@42", "nothing selected: at the end");

    const text = new Field("text", "hello", 1, 3);
    await run(text, "Paste");
    assert.equal(text.value, "h42lo");
  } finally {
    Object.assign(globalThis, was);
    if (navigatorWas) Object.defineProperty(globalThis, "navigator", navigatorWas);
  }
});
