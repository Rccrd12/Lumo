// A row as a button: it gives under the finger, opens with a tap, and held it
// lifts off the page with what can be done to it.

import { h, svg } from "../views/dom";
import { over } from "./ui";

/** Held this long, a press is no longer a tap. */
const HOLD_MS = 420;
/** Moved this far, it is a scroll. */
const SLOP_PX = 10;
/** Room between the row and its menu, and around both. */
const GAP_PX = 8;

/** `hold` opens on the right button of a mouse too. */
export function press(el: HTMLElement, tap: () => void, hold: () => void) {
  let timer: ReturnType<typeof setTimeout> | undefined;
  let from: { x: number; y: number } | null = null;
  let held = false;
  const end = () => {
    clearTimeout(timer);
    from = null;
    el.classList.remove("pressed");
  };
  const open = () => {
    end();
    held = true;
    navigator.vibrate?.(8);
    hold();
  };
  el.addEventListener("pointerdown", (e) => {
    held = false;
    if (!e.isPrimary || e.button !== 0) return;
    from = { x: e.clientX, y: e.clientY };
    el.classList.add("pressed");
    clearTimeout(timer);
    timer = setTimeout(open, HOLD_MS);
  });
  el.addEventListener("pointermove", (e) => {
    if (from && Math.hypot(e.clientX - from.x, e.clientY - from.y) > SLOP_PX) end();
  });
  for (const name of ["pointerup", "pointercancel", "pointerleave"]) el.addEventListener(name, end);
  el.addEventListener("contextmenu", (e) => {
    e.preventDefault();
    if (!held) open();
  });
  el.addEventListener("click", () => {
    if (held) held = false;
    else tap();
  });
}

export interface Choice {
  icon: string;
  /** The icon is a shape, not a line. */
  filled?: boolean;
  text: string;
  /** Asked again on the button itself before it is done. */
  sure?: string;
  bad?: boolean;
  run: () => void;
}

/** `choices` as a menu in `layer`, which is over the page from now on. `note`: a line over them. */
function offer(layer: HTMLElement, choices: Choice[], note = ""): HTMLElement {
  const menu = h("div", { class: "rm-choices", role: "menu", tabindex: "-1" }, note ? h("small", { text: note }) : null);
  layer.append(menu);
  const close = over(layer);
  for (const c of choices) {
    const says = h("span", { text: c.text });
    const btn = h("button", { type: "button", class: c.bad ? "bad" : "", role: "menuitem" }, says, svg(c.icon, 19, c.filled ? {} : { stroke: 1.7 }));
    let asked = !c.sure;
    btn.addEventListener("click", () => {
      if (!asked) {
        asked = true;
        says.textContent = c.sure!;
        btn.classList.add("sure");
        return;
      }
      close();
      c.run();
    });
    menu.append(btn);
  }
  return menu;
}

/** `choices` under the button `btn`, from its side of the page. */
export function drop(btn: HTMLElement, choices: Choice[]) {
  const layer = h("div", { class: "rm-over rm-drop" });
  const menu = offer(layer, choices);
  const page = layer.getBoundingClientRect();
  const at = btn.getBoundingClientRect();
  menu.style.top = `${at.bottom + GAP_PX - page.top}px`;
  menu.style.insetInlineEnd = `${document.documentElement.dir === "rtl" ? at.left - page.left : page.right - at.right}px`;
  menu.focus({ preventScroll: true });
}

/** `el` lifted off the page, over the rest of it, with `choices` beside it, `note` over them. `cls`: what it is, for its look. */
export function lift(el: HTMLElement, choices: Choice[], cls = "", note = "") {
  const copy = el.cloneNode(true) as HTMLElement;
  copy.classList.remove("pressed");
  const place = h("div", { class: "rm-lifted", "aria-hidden": "true" }, copy);
  copy.setAttribute("tabindex", "-1");
  const layer = h("div", { class: `rm-over rm-lift ${cls}` }, place);
  const menu = offer(layer, choices, note);
  // Where the row was; the menu under it, or over it near the end of the page.
  const page = layer.getBoundingClientRect();
  const row = el.getBoundingClientRect();
  const style = getComputedStyle(layer);
  const top = page.top + parseFloat(style.paddingTop);
  const bottom = page.bottom - parseFloat(style.paddingBottom);
  // A long message shows its first lines: the menu has to be in sight with it.
  const tall = Math.min(row.height, bottom - top - GAP_PX - menu.offsetHeight);
  place.classList.toggle("cut", tall < row.height);
  const y = Math.max(top, Math.min(row.top, bottom - tall));
  const under = y + tall + GAP_PX + menu.offsetHeight <= bottom;
  Object.assign(place.style, { top: `${y - page.top}px`, left: `${row.left - page.left}px`, width: `${row.width}px`, height: `${tall}px` });
  menu.style.top = `${(under ? y + tall + GAP_PX : y - GAP_PX - menu.offsetHeight) - page.top}px`;
  // Along the side the row is nearer to.
  const [before, after] = [row.left - page.left, page.right - row.right];
  const [start, end] = document.documentElement.dir === "rtl" ? [after, before] : [before, after];
  if (start > end + 1) menu.style.insetInlineEnd = `${end}px`;
  else menu.style.insetInlineStart = `${start}px`;
  menu.classList.toggle("above", !under);
  menu.focus({ preventScroll: true });
}
