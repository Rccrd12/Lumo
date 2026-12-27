// The pieces the page's views share: Lumo's eyes, the bar on top, the rows,
// the field, the panel that comes up from below and the word that passes.

import { h, svg } from "../views/dom";
import { ICONS } from "../views/icons";
import type { RemotePlan } from "../core/remote";
import { N_, t } from "../i18n/i18n";
import { fromHere } from "./alone";
import { askKeys, clearBar, Hold } from "./bar";
import { IOS } from "./device";
import { MAX_FILES, upload, type Coming } from "./files";
import type { SentFile } from "./keep";
import { forget, Now, Refused, Unreached } from "./link";
import { tapped } from "./story";
import { showPicture } from "./zoom";

/** Lumo's eyes: open, small beside an answer, or closed when the PC is away. */
export function eyes(kind: "" | "small" | "shut" = ""): HTMLElement {
  return h("div", { class: `rm-eyes ${kind}`, "aria-hidden": "true" }, h("i"), h("i"));
}

export function dot(color: string): HTMLElement {
  return h("i", { class: "rm-dot", style: `background:${color}` });
}

export function round(icon: SVGElement, name: string, run: () => void, cls = "rm-round"): HTMLButtonElement {
  return h("button", { class: cls, type: "button", "aria-label": name, title: name, onclick: run }, icon) as HTMLButtonElement;
}

/** The click a browser still makes of a tap already taken comes within this. */
const ECHO_MS = 700;

/**
 * `run` on a tap on `btn`, as soon as the finger is lifted. A click isn't
 * enough where the page changes many times a second: iOS makes none of a
 * finger that slid a little, nor when something came up under it meanwhile.
 */
export function onTap(btn: HTMLElement, run: () => void) {
  let from: { id: number; x: number; y: number } | null = null;
  let taken = -Infinity;
  btn.addEventListener("pointerdown", (e) => (from = e.pointerType === "mouse" ? null : { id: e.pointerId, x: e.clientX, y: e.clientY }));
  btn.addEventListener("pointercancel", () => (from = null));
  btn.addEventListener("pointerup", (e) => {
    const was = from;
    if (was?.id !== e.pointerId) return;
    from = null;
    if ((btn as HTMLButtonElement).disabled || Math.hypot(e.clientX - was.x, e.clientY - was.y) > SLIDES_PX) return;
    taken = performance.now();
    run();
  });
  // Its click would land on what is there now.
  btn.addEventListener("touchend", (e) => {
    if (performance.now() - taken < ECHO_MS && e.cancelable) e.preventDefault();
  });
  btn.addEventListener("click", () => {
    if (performance.now() - taken > ECHO_MS) run();
  });
}

export const icon = {
  back: () => svg(ICONS.chevronLeft, 22, { stroke: 2.2 }),
  plus: () => svg(ICONS.plus, 20),
  more: () => svg(ICONS.ellipsis, 22),
  down: () => svg(ICONS.chevronDown, 11, { stroke: 2.6 }),
  next: () => svg(ICONS.chevronRight, 15, { stroke: 2.2 }),
  check: () => svg(ICONS.check, 18, { stroke: 2.2 }),
  clock: () => svg(ICONS.clock, 15, { stroke: 1.8 }),
  copy: () => svg(ICONS.copy, 17),
  face: () => svg("M3.5 8V5.5a2 2 0 0 1 2-2H8M16 3.5h2.5a2 2 0 0 1 2 2V8M20.5 16v2.5a2 2 0 0 1-2 2H16M8 20.5H5.5a2 2 0 0 1-2-2V16M8.5 9v1.5M15.5 9v1.5M12 9v4h-1M8.8 15.5a4.5 4.5 0 0 0 6.4 0", 21, { stroke: 2 }),
};

/** The bar on top: a button, what this is, a button. */
export function bar(left: Node | null, middle: Node, right: Node | null): HTMLElement {
  return h("header", { class: "rm-bar" }, left ?? h("span"), h("div", { class: "rm-bar-mid" }, middle), right ?? h("span"));
}

/** When a message the answer being written hasn't read will be: `next`, at its next step. */
export const readWhen = (next: boolean) => (next ? t("At the next step") : t("Goes when this answer ends"));

/** A row's text: its name, whose it is, and a line under it. */
export function rowText(name: string, aside: string, line: string, mono = false): HTMLElement {
  return h("div", { class: "rm-t" },
    h("div", { class: "rm-n" }, h("span", { text: name }), aside ? h("em", { text: ` · ${aside}` }) : null),
    line ? h("div", { class: mono ? "rm-s mono" : "rm-s", text: line }) : null);
}

export function label(text: string, count = 0): HTMLElement {
  return h("h3", { class: "rm-label" }, h("span", { text }), count ? h("s", { text: String(count) }) : null);
}

/** A plan's steps, each with how it stands. */
export function planList(steps: RemotePlan): HTMLElement {
  return h("ol", { class: "rm-steps" }, ...steps.map((s) => h("li", { class: s.status }, h("i", {}, s.status === "done" ? svg(ICONS.check, 13, { stroke: 3 }) : null), h("span", { text: s.text }))));
}

export interface Ring {
  el: HTMLElement;
  set(done: number, total: number): void;
}

/** A circle that fills as a plan goes on, full once every step is done. */
export function planRing(): Ring {
  const NS = "http://www.w3.org/2000/svg";
  const drawing = document.createElementNS(NS, "svg");
  drawing.setAttribute("viewBox", "0 0 24 24");
  const [track, arc] = ["track", "arc"].map((cls) => {
    const c = document.createElementNS(NS, "circle");
    c.classList.add(cls);
    for (const [name, value] of Object.entries({ cx: "12", cy: "12", r: "10", pathLength: "100" })) c.setAttribute(name, value);
    return c;
  });
  drawing.append(track, arc);
  const el = h("i", { class: "rm-ring-of", "aria-hidden": "true" }, drawing, svg(ICONS.check, 13, { stroke: 3 }));
  return {
    el,
    set(done, total) {
      arc.setAttribute("style", `stroke-dasharray:${total ? (done / total) * 100 : 0} 100`);
      el.classList.toggle("none", done === 0);
      el.classList.toggle("full", total > 0 && done === total);
    },
  };
}

/** All that comes after `first` is drawn again; it stays, and what moves in it goes on. */
export function redraw(first: HTMLElement, ...rest: (Node | string)[]) {
  while (first.nextSibling) first.nextSibling.remove();
  first.after(...rest);
}

/** What each list shows now, by key: an item drawn again only when it changes. */
const drawn = new WeakMap<HTMLElement, Map<string, { el: HTMLElement; was: string }>>();

/**
 * `into` shows `items`, in order. An item that is still there keeps its
 * element, drawn again inside when it changed, so a tap on it is never lost.
 */
export function keyed<T>(into: HTMLElement, items: readonly T[], key: (item: T) => string, make: (item: T) => HTMLElement, fill: (el: HTMLElement, item: T) => void) {
  const before = drawn.get(into) ?? new Map<string, { el: HTMLElement; was: string }>();
  const now = new Map<string, { el: HTMLElement; was: string }>();
  items.forEach((item, i) => {
    const id = key(item);
    const was = JSON.stringify(item);
    const kept = before.get(id) ?? { el: make(item), was: "" };
    if (kept.was !== was) {
      fill(kept.el, item);
      kept.was = was;
    }
    now.set(id, kept);
    if (into.children[i] !== kept.el) into.insertBefore(kept.el, into.children[i] ?? null);
  });
  for (const [id, { el }] of before) if (!now.has(id)) el.remove();
  drawn.set(into, now);
}

// ── The field ─────────────────────────────────────────────────────────────────

export interface Field {
  el: HTMLElement;
  /** `stop`: an answer is being written, and with nothing typed the button stops it. */
  sync(words: string, stop: "" | "stop" | "stopping"): void;
  /** The shield: what the chat may do without asking, lit where it isn't everything asked; null: it has no such choice. */
  guard(mode: { name: string; lit: boolean } | null): void;
  put(text: string): void;
  /** Files dropped on the page go with the next message. */
  take(files: Iterable<File>): void;
  /** `text` is written again: what is sent next goes to `send` in place of a new message. `note` says what it does. */
  edit(text: string, note: string, send: (text: string) => void): void;
  /** Back to a new message, with what was being written before. */
  leave(): void;
  focus(): void;
}

/** A phone or a tablet: Enter makes a new line there, and sends elsewhere. */
const TOUCH = matchMedia("(hover: none) and (pointer: coarse)").matches;

/** What waits in the field to go with the message. */
interface Waiting {
  el: HTMLElement;
  coming: Coming;
  /** The PC has it. */
  sent?: SentFile;
}

/** A tap: no longer, and no further, than this. */
const TAP_MS = 500;
const TAP_PX = 10;
/** A thumb at the foot of the screen slides as it taps, and iOS hears no tap then. */
export const SLIDES_PX = 24;
/** A finger back this soon after the keyboard was asked is the same one, not another try. */
const AGAIN_MS = 500;

/**
 * A finger anywhere in `el`, but on its buttons, writes in `area`. iOS opens
 * the keyboard only for a tap right on the field, a thin line here, and
 * sometimes leaves the field the focus without it: a tap there says nothing.
 */
function easyToOpen(el: HTMLElement, area: HTMLTextAreaElement) {
  let from: { id: number; x: number; y: number; at: number } | null = null;
  let focused = 0;
  // The + button's own click on the hidden input comes by here too: taken for a tap on
  // the field, it gave it the cursor with no keyboard, and iOS's bar of arrows over it.
  const others = "button, .rm-att, [type=file]";
  /** The field had the cursor and no keyboard: this tap took it away, to give it back as the finger is lifted. */
  let asks = false;
  const release = () => {
    asks = false;
    if (!Hold.on) return;
    Hold.on = false;
    Hold.over();
  };
  area.addEventListener("focus", () => {
    // Asked again by the page itself (main.ts): a finger then is a try of its own.
    if (!Hold.retries) focused = performance.now();
  });
  el.addEventListener("touchstart", (e) => {
    // The hand that holds the phone may touch the screen too: only the fingers here count.
    const here = [...e.touches].filter((one) => el.contains(one.target as Node));
    const [one] = here;
    from = here.length === 1 ? { id: one.identifier, x: one.clientX, y: one.clientY, at: e.timeStamp } : null;
    // Another finger: this is no tap.
    if (!from) return release();
    if (!IOS || (e.target as Element).closest(others)) return;
    const root = document.documentElement.classList;
    if (document.activeElement === area) {
      if (!root.contains("no-keys")) return;
      tapped();
      if (performance.now() - focused < AGAIN_MS) return;
      // Now, not with the focus: iOS must hear that the cursor went before it is asked again.
      asks = Hold.on = true;
      area.blur();
      return;
    }
    tapped();
    // What it still holds of another app, or of before, would answer for this keyboard.
    if (root.contains("unsettled")) clearBar();
  }, { passive: true });
  /**
   * The finger is lifted. A tap by the line at the foot of the screen, where a thumb goes for the
   * field, iOS keeps for its own swipe and takes back from the page (touchcancel): the finger
   * neither moved nor stayed, and it is a tap all the same. A swipe that takes the app away moves,
   * and the cursor goes with the page (main.ts).
   */
  const lifted = (e: TouchEvent) => {
    const was = from;
    const one = [...e.changedTouches].find((x) => x.identifier === was?.id);
    const lost = e.type === "touchcancel";
    if (!was || !one) return lost ? release() : undefined;
    from = null;
    const again = asks;
    const slid = Math.hypot(one.clientX - was.x, one.clientY - was.y);
    const tap = e.timeStamp - was.at <= TAP_MS && slid <= TAP_PX;
    if (lost && !(IOS && tap)) return release();
    if (slid > SLIDES_PX || (e.target as Element).closest(others)) return release();
    if (document.activeElement === area) return;
    const words = tap && e.target === area && area.value !== "";
    // On words already there the tap itself says where to write among them. On an iPhone it
    // is not left to it to open the keyboard: with the page changing meanwhile it may not.
    if (words && !IOS) return;
    // Held longer, iOS has something of its own to show: Paste.
    if (tap && !words && !lost) e.preventDefault();
    if (again) askKeys(area);
    else area.focus();
    // Once it has the cursor back: the page didn't move meanwhile.
    release();
  };
  el.addEventListener("touchend", lifted);
  el.addEventListener("touchcancel", lifted);
  // A mouse, beside the field.
  el.addEventListener("click", (e) => {
    if (e.target !== area && !(e.target as Element).closest(others)) area.focus();
  });
}

const NEEDS_PC = N_("Files go only while the PC answers.");
const NOT_THERE = N_("{name} didn't arrive. Try again.");

export function field(actions: { send: (text: string, files: SentFile[]) => void; stop?: () => void; modes?: () => void }): Field {
  const area = h("textarea", { rows: 1, enterkeyhint: TOUCH ? "enter" : "send", autocomplete: "off" }) as HTMLTextAreaElement;
  const btn = h("button", { type: "button", class: "rm-send" }) as HTMLButtonElement;
  const pick = h("input", { type: "file", multiple: true, hidden: true, tabindex: "-1" }) as HTMLInputElement;
  const clip = h("button", { type: "button", class: "rm-clip", "aria-label": t("Attach files"), title: t("Attach files") }, icon.plus()) as HTMLButtonElement;
  const shield = h("button", { type: "button", class: "rm-clip rm-shield", onclick: () => actions.modes?.() }, svg(ICONS.shield, 21, { stroke: 1.8 }));
  let guarded = false;
  const row = h("div", { class: "rm-atts" });
  row.hidden = true;
  const editNote = h("small");
  const again = h("div", { class: "rm-again" }, svg(ICONS.pencil, 17, { stroke: 1.8 }), h("span", {}, h("b", { text: t("Edit your message") }), editNote),
    h("button", { type: "button", class: "rm-again-x", "aria-label": t("Cancel"), title: t("Cancel"), onclick: () => leave() }, svg(ICONS.xmark, 13)));
  again.hidden = true;
  const box = h("div", { class: "rm-field" }, again, row, h("div", { class: "rm-write" }, clip, pick, shield, area, btn));
  const waiting: Waiting[] = [];
  /** The message being written again, and what was in the field before it. */
  let editing: { send: (text: string) => void; before: string } | null = null;
  let stops = "";
  let shown = "";
  const grow = () => {
    // Its room is kept meanwhile: given up even for a moment, Safari slides the messages
    // over it down to fill it, and leaves them there.
    box.style.height = `${box.offsetHeight}px`;
    area.style.height = "auto";
    area.style.height = `${Math.min(area.scrollHeight, 160)}px`;
    box.style.height = "";
  };
  const draw = () => {
    const text = area.value.trim();
    const shows = stops && !text && !waiting.length && !editing ? "stop" : "send";
    if (shows !== shown) {
      shown = shows;
      btn.replaceChildren(svg(shows === "stop" ? ICONS.stop : ICONS.arrowUp, 20));
      btn.setAttribute("aria-label", t(shows === "stop" ? "Stop" : "Send"));
    }
    // A file still on its way: the message leaves with all of it.
    btn.disabled = shows === "stop" ? stops === "stopping" : editing ? !text : (!text && !waiting.length) || waiting.some((w) => !w.sent);
    // Nothing to send: a finger there, a good part of the field, wants to write (remote.css).
    btn.classList.toggle("none", shows === "send" && !text && (editing != null || !waiting.length));
    row.hidden = !waiting.length || editing != null;
    clip.hidden = editing != null;
    shield.hidden = !guarded || editing != null;
    again.hidden = editing == null;
    box.classList.toggle("on", stops !== "");
  };
  const go = () => {
    if (btn.disabled) return;
    const text = area.value.trim();
    if (editing) {
      const { send } = editing;
      leave();
      send(text);
      return;
    }
    if (text || waiting.length) {
      area.value = "";
      grow();
      const files = waiting.splice(0).flatMap((w) => w.sent ?? []);
      row.replaceChildren();
      actions.send(text, files);
    } else if (stops === "stop") actions.stop?.();
    draw();
  };
  const put = (text: string) => {
    area.value = text;
    grow();
    draw();
  };
  const leave = () => {
    if (!editing) return;
    const { before } = editing;
    editing = null;
    put(before);
  };
  const off = (w: Waiting) => {
    const at = waiting.indexOf(w);
    if (at < 0) return;
    waiting.splice(at, 1);
    w.el.remove();
    draw();
  };
  const take = (files: Iterable<File>) => {
    const all = [...files];
    if (!all.length) return;
    if (Now.phase !== "open" && !fromHere()) return toast(t(NEEDS_PC));
    leave();
    if (waiting.length + all.length > MAX_FILES) toast(t("At most {count} files", { count: MAX_FILES }));
    for (const file of all.slice(0, MAX_FILES - waiting.length)) {
      const picture = file.type.startsWith("image/") ? URL.createObjectURL(file) : "";
      const bar = h("i", { class: "rm-att-bar" });
      const drop = h("button", { type: "button", class: "rm-att-x", "aria-label": `${t("Remove")} ${file.name}` }, svg(ICONS.xmark, 11));
      const img = picture ? h("img", { src: picture, alt: "" }) as HTMLImageElement : null;
      const el = h("div", { class: `rm-att ${img ? "pic" : ""}`, title: file.name }, img, h("span", { text: file.name }), bar, drop);
      if (img) {
        // One the browser can't draw is shown by its name.
        img.onerror = () => (img.remove(), el.classList.remove("pic"));
        img.onload = () => URL.revokeObjectURL(picture);
        img.addEventListener("click", () => showPicture(file, file.name));
      }
      const w: Waiting = { el, coming: upload(file, (part) => (bar.style.width = `${Math.round(part * 100)}%`)) };
      drop.addEventListener("click", () => {
        if (w.sent) forget([w.sent]);
        else w.coming.stop();
        off(w);
      });
      w.coming.whole.then((sent) => {
        w.sent = sent;
        el.classList.add("there");
        draw();
      }, (err) => {
        // Taken off by hand: nothing to say.
        if (!waiting.includes(w)) return;
        off(w);
        toast(err instanceof Unreached ? t(NOT_THERE, { name: file.name }) : err instanceof Error ? err.message : t(NOT_THERE, { name: file.name }));
      });
      waiting.push(w);
      row.append(el);
    }
    draw();
  };
  clip.addEventListener("click", () => {
    if (Now.phase !== "open" && !fromHere()) return toast(t(NEEDS_PC));
    // iOS gives the cursor back after its panel, without the keyboard.
    noCursor();
    pick.click();
  });
  pick.addEventListener("change", () => {
    take(pick.files ?? []);
    pick.value = "";
  });
  area.addEventListener("paste", (e) => {
    const files = e.clipboardData?.files;
    if (!files?.length) return;
    e.preventDefault();
    take(files);
  });
  // The keyboard stays up: the button never takes the focus.
  btn.addEventListener("pointerdown", (e) => e.preventDefault());
  btn.addEventListener("click", go);
  area.addEventListener("input", () => (grow(), draw()));
  area.addEventListener("keydown", (e) => {
    if (e.key === "Escape") leave();
    if (e.key !== "Enter" || e.shiftKey || e.isComposing || TOUCH) return;
    e.preventDefault();
    go();
  });
  draw();
  const el = h("div", { class: "rm-comp" }, box);
  easyToOpen(el, area);
  return {
    el,
    sync(words, stop) {
      if (area.placeholder !== words) {
        area.placeholder = words;
        area.setAttribute("aria-label", words);
      }
      stops = stop;
      draw();
    },
    guard(mode) {
      guarded = mode != null;
      shield.hidden = !guarded || editing != null;
      if (!mode) return;
      const says = `${t("Permissions")} · ${mode.name}`;
      shield.classList.toggle("lit", mode.lit);
      if (shield.title === says) return;
      shield.title = says;
      shield.setAttribute("aria-label", says);
    },
    put,
    take,
    edit(text, note, send) {
      editing = { send, before: editing?.before ?? area.value };
      editNote.textContent = note;
      put(text);
      area.focus();
      area.setSelectionRange(text.length, text.length);
    },
    leave,
    focus: () => area.focus(),
  };
}

// ── Over the page ─────────────────────────────────────────────────────────────

/** What is over the page now, by how each closes. */
const open = new Set<() => void>();

/** The page moves on: what was over it goes. */
export function closeAll() {
  for (const close of open) close();
}

/** `layer` over the whole page, until a tap beside what it holds, Escape or the `close` it gives. */
export function over(layer: HTMLElement): () => void {
  const close = () => {
    if (!open.delete(close)) return;
    window.removeEventListener("keydown", key);
    layer.classList.add("going");
    setTimeout(() => layer.remove(), 200);
  };
  const key = (e: KeyboardEvent) => {
    // One at a time: of a panel over another, that one.
    if (e.key === "Escape" && [...open].at(-1) === close) close();
  };
  // The finger that opened it may still be down: letting go is no tap on what came under it.
  let own = false;
  layer.addEventListener("pointerdown", () => (own = true), true);
  layer.addEventListener("click", (e) => {
    if (!own && e.detail > 0) e.stopImmediatePropagation();
  }, true);
  layer.addEventListener("click", (e) => {
    if (e.target === layer) close();
  });
  window.addEventListener("keydown", key);
  open.add(close);
  document.getElementById("lumo")!.append(layer);
  return close;
}

/** The keyboard goes: what opens now takes its place, and iOS would leave it over that. */
export function noCursor() {
  const at = document.activeElement;
  if (TOUCH && at?.matches("textarea, input")) (at as HTMLElement).blur();
}

/** A panel from below; `done`: the word of its button to close it, where a choice doesn't. One with a field takes the cursor after this. */
export function sheet(title: string, body: HTMLElement, done = ""): { close: () => void } {
  noCursor();
  const finish = done ? h("button", { type: "button", class: "rm-done", text: done }) : null;
  const panel = h("div", { class: "rm-sheet", role: "dialog", "aria-label": title }, h("div", { class: "rm-sheet-grip" }), h("div", { class: "rm-sheet-top" }, h("h2", { text: title }), finish), body);
  const close = over(h("div", { class: "rm-over" }, panel));
  finish?.addEventListener("click", close);
  return { close };
}

let toastTimer: ReturnType<typeof setTimeout> | undefined;
/** A word that passes, over the field. */
export function toast(text: string) {
  document.querySelector(".rm-toast")?.remove();
  clearTimeout(toastTimer);
  const el = h("div", { class: "rm-toast", role: "status", text });
  document.getElementById("lumo")!.append(el);
  toastTimer = setTimeout(() => el.remove(), 4000);
}

/** What went wrong, for the user. */
export function whyOf(err: unknown): string {
  if (err instanceof Refused) return err.message;
  if (err instanceof Unreached) return t(UNREACHED);
  return t(N_("It didn't work. Try again."));
}
const UNREACHED = N_("The PC doesn't answer.");
