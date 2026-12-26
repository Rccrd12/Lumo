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
/** A picture lifted is drawn with this many pixels on its short side. */
const PICTURE_PX = 480;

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

/** Where `el` is with no finger on it: pressed it is a little smaller, and a copy that small would break its lines elsewhere. */
function atRest(el: HTMLElement): DOMRect {
  const { transition, transform } = el.style;
  Object.assign(el.style, { transition: "none", transform: "none" });
  const at = el.getBoundingClientRect();
  Object.assign(el.style, { transition, transform });
  return at;
}

/** How much of its height what is lifted grows by, over and under (remote.css rm-lift-bub). */
const GROWS = 0.03;

/**
 * Where a row and its menu go, one clear of the other: the row where it was, cut
 * if it is too long for both, and the menu under it, or over it with no room there.
 */
export function places(row: { top: number; height: number }, menu: number, page: { top: number; bottom: number }): { y: number; tall: number; menuAt: number; under: boolean } {
  const room = page.bottom - page.top - menu - GAP_PX;
  const tall = Math.min(row.height, room / (1 + GROWS));
  const gap = GAP_PX + tall * GROWS;
  const y = Math.max(page.top, Math.min(row.top, page.bottom - tall));
  if (y + tall + gap + menu <= page.bottom) return { y, tall, menuAt: y + tall + gap, under: true };
  if (y - gap - menu >= page.top) return { y, tall, menuAt: y - gap - menu, under: false };
  const up = Math.max(page.top, page.bottom - menu - gap - tall);
  return { y: up, tall, menuAt: up + tall + gap, under: true };
}

/** `el` again, its pictures drawn as they are: their addresses were given back once loaded. */
function again(el: HTMLElement): HTMLElement {
  const copy = el.cloneNode(true) as HTMLElement;
  copy.classList.remove("pressed");
  copy.setAttribute("tabindex", "-1");
  const drawn = copy.querySelectorAll("img");
  el.querySelectorAll("img").forEach((img, i) => {
    const { naturalWidth: w, naturalHeight: tall } = img;
    if (!w || !tall) return;
    const by = Math.min(1, PICTURE_PX / Math.min(w, tall));
    const canvas = h("canvas", { width: Math.round(w * by), height: Math.round(tall * by) }) as HTMLCanvasElement;
    canvas.getContext("2d")?.drawImage(img, 0, 0, canvas.width, canvas.height);
    drawn[i].replaceWith(canvas);
  });
  return copy;
}

/** `on`, one thing or one over the other, lifted off the page, over the rest of it, with `choices` beside it, `note` over them. `cls`: what it is, for its look. */
export function lift(on: HTMLElement | HTMLElement[], choices: Choice[], cls = "", note = "") {
  const parts = [on].flat();
  const rests = parts.map(atRest);
  const row = {
    top: Math.min(...rests.map((r) => r.top)), bottom: Math.max(...rests.map((r) => r.bottom)),
    left: Math.min(...rests.map((r) => r.left)), right: Math.max(...rests.map((r) => r.right)),
  };
  const [width, height] = [row.right - row.left, row.bottom - row.top];
  const place = h("div", { class: "rm-lifted", "aria-hidden": "true" }, ...parts.map((el, i) => {
    const copy = again(el);
    const { left, top, width } = rests[i];
    Object.assign(copy.style, { position: "absolute", margin: "0", left: `${left - row.left}px`, top: `${top - row.top}px`, width: `${width}px` });
    return copy;
  }));
  const layer = h("div", { class: `rm-over rm-lift ${cls}` }, place);
  const menu = offer(layer, choices, note);
  // Where the row was; the menu under it, or over it near the end of the page. Never on it:
  // with room neither under nor over, the row goes up.
  const page = layer.getBoundingClientRect();
  const style = getComputedStyle(layer);
  const top = page.top + parseFloat(style.paddingTop);
  const bottom = page.bottom - parseFloat(style.paddingBottom);
  const { y, tall, menuAt, under } = places({ top: row.top, height }, menu.offsetHeight, { top, bottom });
  place.classList.toggle("cut", tall < height);
  Object.assign(place.style, { top: `${y - page.top}px`, left: `${row.left - page.left}px`, width: `${width}px`, height: `${tall}px` });
  menu.style.top = `${menuAt - page.top}px`;
  // Along the side the row is nearer to.
  const [before, after] = [row.left - page.left, page.right - row.right];
  const [start, end] = document.documentElement.dir === "rtl" ? [after, before] : [before, after];
  if (start > end + 1) menu.style.insetInlineEnd = `${end}px`;
  else menu.style.insetInlineStart = `${start}px`;
  menu.classList.toggle("above", !under);
  menu.focus({ preventScroll: true });
}
