// The computer use overlay: a window over the screen Claude works on
// (computer.rs), click-through and left out of every screenshot. It draws a
// light along the screen's edge, brightest by Claude's mouse, while Claude uses
// the computer; Claude's own arrow, beside the user's mouse, which stays
// theirs; a halo that follows the arrow as it glides and settles with a
// small bounce where it lands; corners that close in on where it is about to
// click (Aim, switched off in the wardrobe); and what each action does: a ring
// and sparks for clicks, a trail for drags, chevrons for scrolling, a bubble
// for typed text and keys.
//
// The arrow and the halo glide here only: Rust takes the real mouse for the
// moment of a click, a drag or a scroll, then gives it back where it was.

import "./computer.css";
import { Bridge, onEvent } from "../core/bridge";
import type { Settings } from "../core/state";
import { N_, resolveLanguage, setLanguage, systemLanguages, t } from "../i18n/i18n";
import { ARROW_TIP, drawArrow, type ArrowLook } from "./arrow";
import { HINT_MS, aimBox, aimSide, along, hintBox, keyCaps, sparks, toCss, typedTail, type Fx } from "./fx";

const root = document.createElement("div");
root.id = "fx";
const glow = document.createElement("div");
glow.className = "glow";
const halo = document.createElement("div");
halo.className = "halo";
/** Claude's arrow: the size of the system's, its tip where Claude's mouse is. */
const ARROW = 32;
const arrow = document.createElement("canvas");
arrow.className = "arrow";
root.append(glow, halo, arrow);

function paintArrow(look: ArrowLook) {
  const dpr = window.devicePixelRatio || 1;
  arrow.width = Math.round(ARROW * dpr);
  arrow.height = Math.round(ARROW * dpr);
  arrow.style.width = arrow.style.height = `${ARROW}px`;
  const ctx = arrow.getContext("2d");
  if (!ctx) return;
  ctx.setTransform(1, 0, 0, 1, 0, 0);
  ctx.clearRect(0, 0, arrow.width, arrow.height);
  ctx.scale((ARROW * dpr) / 32, (ARROW * dpr) / 32);
  drawArrow(ctx, look);
}
paintArrow("direct");
document.body.append(root);
// The window is only shown while Claude uses the computer: on at once.
root.className = "on";

const SVG = "http://www.w3.org/2000/svg";

/** Where Claude's mouse is, in CSS pixels; null before its first move. */
let at: { x: number; y: number } | null = null;
let glide: number | null = null;
let bubble: HTMLElement | null = null;
let bubbleText = "";
let bubbleTimer: number | null = null;
let aimEl: HTMLElement | null = null;
let aimTimer: number | null = null;
let aimFrame: number | null = null;
let clicks = 0;
/** The wardrobe's Lucciola: the light sits in the arrow's tail and leaves a trail. */
let lucciola = false;

const css = (p: [number, number]) => toCss(p, window.devicePixelRatio || 1);

function place(el: HTMLElement | SVGElement, p: { x: number; y: number }) {
  el.style.left = `${p.x}px`;
  el.style.top = `${p.y}px`;
}

function setHalo(p: { x: number; y: number }, moving: boolean) {
  at = p;
  halo.style.transform = `translate(${p.x}px, ${p.y}px)`;
  arrow.style.transform = `translate(${p.x - ARROW_TIP}px, ${p.y - ARROW_TIP}px)`;
  arrow.classList.add("on");
  // The edge lights up nearest the mouse.
  root.style.setProperty("--x", `${p.x}px`);
  root.style.setProperty("--y", `${p.y}px`);
  halo.classList.add("on");
  halo.classList.toggle("idle", !moving);
}

/** Adds `el`, and takes it away after `ms`. */
function flash(el: Element, ms: number) {
  root.append(el);
  window.setTimeout(() => el.remove(), ms);
}

/** The halo settles where the mouse lands, with a small bounce. */
function land() {
  halo.classList.remove("land");
  void halo.offsetWidth;
  halo.classList.add("land");
}

/** The Aim corners around `p`, `side` CSS pixels wide; null takes them away. */
function aimAt(p: { x: number; y: number } | null, side = 0) {
  if (aimTimer != null) window.clearTimeout(aimTimer);
  aimTimer = null;
  if (aimFrame != null) cancelAnimationFrame(aimFrame);
  aimFrame = null;
  if (!p) {
    const el = aimEl;
    aimEl = null;
    if (el) {
      el.classList.add("out");
      window.setTimeout(() => el.remove(), 250);
    }
    return;
  }
  if (!aimEl) {
    aimEl = document.createElement("div");
    aimEl.className = "aim";
    for (let i = 0; i < 4; i++) aimEl.append(document.createElement("i"));
    root.append(aimEl);
  }
  place(aimEl, aimBoxAt(p, side));
  aimEl.style.width = aimEl.style.height = `${side}px`;
}

/** The Aim square's place: whole on the screen, even for a click in a corner. */
function aimBoxAt(p: { x: number; y: number }, side: number) {
  const box = aimBox(p, side, window.innerWidth, window.innerHeight);
  return { x: box.left, y: box.top };
}

/** The Aim corners close in on `p` over `ms`, before the mouse sets off for it. */
function aimIn(p: { x: number; y: number }, ms: number) {
  const start = performance.now();
  const step = (now: number) => {
    const elapsed = now - start;
    aimAt(p, aimSide(elapsed, ms));
    if (elapsed < ms) aimFrame = requestAnimationFrame(step);
  };
  step(start);
}

function glideTo(
  from: { x: number; y: number },
  to: { x: number; y: number },
  ms: number,
  onEnd?: () => void,
  aim = false,
) {
  if (glide != null) cancelAnimationFrame(glide);
  // The corners already on the spot (an "aim" just before) wait for the mouse there.
  if (aimEl && !aim) aimAt(null);
  const start = performance.now();
  let mote = start;
  const step = (now: number) => {
    const elapsed = now - start;
    const p = along(from, to, elapsed, ms);
    setHalo(p, elapsed < ms);
    // Lucciola: a short firefly trail behind the tail as it glides.
    if (lucciola && elapsed < ms && now - mote >= 45) {
      mote = now;
      const dot = document.createElement("div");
      dot.className = "mote";
      place(dot, p);
      flash(dot, 500);
    }
    if (elapsed < ms) {
      glide = requestAnimationFrame(step);
    } else {
      glide = null;
      land();
      // The corners stay on the spot for the click, then go.
      if (aim && aimEl) aimTimer = window.setTimeout(() => aimAt(null), 450);
      onEnd?.();
    }
  };
  glide = requestAnimationFrame(step);
}

function rings(p: { x: number; y: number }, button: string, count: number) {
  for (let i = 0; i < Math.max(1, count); i++) {
    window.setTimeout(() => {
      const ring = document.createElement("div");
      ring.className = `ring ${button}`;
      place(ring, p);
      flash(ring, 600);
    }, i * 110);
  }
  // Lumo's sparks fly out of the click.
  clicks++;
  for (const { dx, dy } of sparks(7, (clicks * 0.37) % 1)) {
    const spark = document.createElement("div");
    spark.className = "spark";
    place(spark, p);
    spark.style.setProperty("--dx", `${dx}px`);
    spark.style.setProperty("--dy", `${dy}px`);
    flash(spark, 700);
  }
}

function trail(from: { x: number; y: number }, to: { x: number; y: number }, ms: number) {
  const svg = document.createElementNS(SVG, "svg");
  svg.setAttribute("class", "trail");
  const line = document.createElementNS(SVG, "line");
  line.setAttribute("x1", String(from.x));
  line.setAttribute("y1", String(from.y));
  line.setAttribute("x2", String(to.x));
  line.setAttribute("y2", String(to.y));
  svg.append(line);
  flash(svg, ms + 900);
}

function scrollMark(p: { x: number; y: number }, dx: number, dy: number) {
  const el = document.createElement("div");
  const vertical = dy !== 0;
  el.className = vertical ? "scroll" : "scroll h";
  const glyph = vertical ? (dy > 0 ? "︿" : "﹀") : dx > 0 ? "›" : "‹";
  for (let i = 0; i < 3; i++) {
    const s = document.createElement("span");
    s.textContent = glyph;
    el.append(s);
  }
  place(el, p);
  flash(el, 900);
}

/** The bubble beside the mouse: what is typed, or the keys pressed. */
function showBubble(p: { x: number; y: number }, fill: (el: HTMLElement) => void) {
  if (!bubble) {
    bubble = document.createElement("div");
    bubble.className = "bubble";
    root.append(bubble);
  }
  bubble.classList.remove("out");
  place(bubble, p);
  bubble.replaceChildren();
  fill(bubble);
  if (bubbleTimer != null) window.clearTimeout(bubbleTimer);
  bubbleTimer = window.setTimeout(() => {
    bubble?.classList.add("out");
    bubbleTimer = window.setTimeout(() => {
      bubble?.remove();
      bubble = null;
      bubbleText = "";
    }, 400);
  }, 1400);
}

let typing: number | null = null;

/** The text being typed stops coming into the bubble. */
function stopTyping() {
  if (typing != null) window.clearInterval(typing);
  typing = null;
}

/** The text appears in the bubble a little at a time, as it is typed. */
function typed(p: { x: number; y: number }, text: string) {
  stopTyping();
  const chars = [...text];
  const per = Math.max(1, Math.ceil(chars.length / 40));
  let shown = 0;
  const draw = () => {
    showBubble(p, (el) => {
      const glyph = document.createElement("span");
      glyph.textContent = "⌨";
      const words = document.createElement("span");
      words.textContent = typedTail(bubbleText);
      const caret = document.createElement("i");
      caret.className = "caret";
      el.append(glyph, words, caret);
    });
  };
  typing = window.setInterval(() => {
    const next = chars.slice(shown, shown + per).join("");
    shown += per;
    bubbleText += next;
    draw();
    if (shown >= chars.length && typing != null) {
      window.clearInterval(typing);
      typing = null;
    }
  }, 28);
}

function keys(p: { x: number; y: number }, combo: string) {
  // The text typed just before (Enter after it) would go on drawing over the keys.
  stopTyping();
  bubbleText = "";
  showBubble(p, (el) => {
    keyCaps(combo).forEach((cap, i) => {
      if (i > 0) {
        const plus = document.createElement("span");
        plus.className = "plus";
        plus.textContent = "+";
        el.append(plus);
      }
      const kbd = document.createElement("kbd");
      kbd.textContent = cap;
      el.append(kbd);
    });
  });
}

function waitRing(p: { x: number; y: number }, ms: number) {
  const svg = document.createElementNS(SVG, "svg");
  svg.setAttribute("class", "wait");
  svg.setAttribute("viewBox", "0 0 40 40");
  const circle = document.createElementNS(SVG, "circle");
  circle.setAttribute("cx", "20");
  circle.setAttribute("cy", "20");
  circle.setAttribute("r", "16");
  const length = 2 * Math.PI * 16;
  circle.setAttribute("stroke-dasharray", String(length));
  circle.setAttribute("stroke-dashoffset", String(length));
  svg.append(circle);
  place(svg, p);
  root.append(svg);
  circle.animate([{ strokeDashoffset: length }, { strokeDashoffset: 0 }], { duration: ms, easing: "linear", fill: "forwards" });
  window.setTimeout(() => svg.remove(), ms + 200);
}

/** The pointer hint's words: who has the mouse, and the key that gives it back. */
const HINT_TEXT = {
  using: N_("{agent} is using the mouse"),
  pauses: N_("{key} pauses"),
};

let hintEl: HTMLElement | null = null;
let hintTimer: number | null = null;

/** `words` with `{key}` drawn as a keycap. */
function withKey(words: string, key: string): Node[] {
  const at = words.indexOf("{key}");
  const kbd = document.createElement("kbd");
  kbd.textContent = key;
  if (at < 0) return [kbd, document.createTextNode(` ${words}`)];
  return [document.createTextNode(words.slice(0, at)), kbd, document.createTextNode(words.slice(at + 5))];
}

/**
 * The user moved or clicked the mouse the agent holds: a small dark tooltip
 * by their pointer says who has it and that Esc pauses. A new one takes the
 * old one's place; each goes after HINT_MS.
 */
function hint(p: { x: number; y: number }, agent: string) {
  if (hintTimer != null) window.clearTimeout(hintTimer);
  hintEl?.remove();
  const el = document.createElement("div");
  el.className = "hint";
  const who = document.createElement("div");
  who.className = "hint-who";
  const words = t(HINT_TEXT.using, { agent: "{agent}" });
  const at = words.indexOf("{agent}");
  const name = document.createElement("b");
  name.textContent = agent.trim() || "AI";
  if (at < 0) who.append(name, ` ${words}`);
  else who.append(words.slice(0, at), name, words.slice(at + 7));
  const key = document.createElement("div");
  key.className = "hint-key";
  key.append(...withKey(t(HINT_TEXT.pauses, { key: "{key}" }), "Esc"));
  el.append(who, key);
  root.append(el);
  hintEl = el;
  // Measured where it is drawn, then placed clear of the pointer and whole on the screen.
  const box = hintBox(p, el.offsetWidth, el.offsetHeight, window.innerWidth, window.innerHeight);
  place(el, { x: box.left, y: box.top });
  hintTimer = window.setTimeout(() => {
    el.classList.add("out");
    hintTimer = window.setTimeout(() => {
      el.remove();
      if (hintEl === el) hintEl = null;
      hintTimer = null;
    }, 400);
  }, HINT_MS);
}

function handle(fx: Fx) {
  switch (fx.kind) {
    case "show":
      root.style.display = "";
      lucciola = fx.cursor === "lucciola";
      root.className = lucciola ? "on lucciola" : "on";
      paintArrow(lucciola ? "lucciola" : "direct");
      break;
    case "resume":
      root.classList.remove("paused");
      break;
    case "pause":
      root.classList.add("paused");
      break;
    case "hide":
      if (hintTimer != null) window.clearTimeout(hintTimer);
      hintTimer = null;
      hintEl?.remove();
      hintEl = null;
      // A glide or typing still running would put the halo back.
      if (glide != null) cancelAnimationFrame(glide);
      if (typing != null) window.clearInterval(typing);
      glide = typing = null;
      aimAt(null);
      root.className = "";
      halo.classList.remove("on", "idle");
      arrow.classList.remove("on");
      at = null;
      // Faded out: nothing left to animate while the window is hidden.
      window.setTimeout(() => {
        if (!root.classList.contains("on")) root.style.display = "none";
      }, 500);
      break;
    case "stopped":
      root.classList.add("stopped");
      break;
    case "look":
      glow.classList.remove("flash");
      void glow.offsetWidth;
      glow.classList.add("flash");
      break;
    case "aim":
      // Rust sends it only with Aim on in the wardrobe.
      aimIn(css(fx.at), fx.ms);
      break;
    case "move":
      glideTo(at ?? css(fx.from), css(fx.to), fx.ms, undefined, fx.aim === true);
      break;
    case "drag": {
      const from = css(fx.from);
      const to = css(fx.to);
      setHalo(from, true);
      trail(from, to, fx.ms);
      rings(from, "left", 1);
      glideTo(from, to, fx.ms, () => rings(to, "left", 1));
      break;
    }
    case "click": {
      const p = css(fx.at);
      setHalo(p, false);
      rings(p, fx.button, fx.count);
      // Already on the spot, no glide: the corners go once it is clicked.
      if (aimEl && glide == null && aimTimer == null) aimTimer = window.setTimeout(() => aimAt(null), 450);
      break;
    }
    case "scroll":
      scrollMark(css(fx.at), fx.dx, fx.dy);
      break;
    case "type":
      typed(css(fx.at), fx.text);
      break;
    case "key":
      keys(css(fx.at), fx.keys);
      break;
    case "wait":
      waitRing(css(fx.at), fx.ms);
      break;
    case "hint":
      if (Array.isArray(fx.at) && fx.at.length === 2) hint(css(fx.at), typeof fx.agent === "string" ? fx.agent : "");
      break;
  }
}

/** The hint speaks the island's language: the one Settings asks for, else the system's. */
function applyLanguage(settings: Pick<Settings, "language"> | null | undefined) {
  setLanguage(resolveLanguage(settings?.language, systemLanguages()));
}
void Bridge.boot().then((info) => applyLanguage(info?.settings)).catch(() => {});
void onEvent<Settings>("settings-changed", (s) => applyLanguage(s));

void onEvent<Fx>("computer-fx", handle);
// `npm run dev` in a browser: the effects can be tried by hand.
if (import.meta.env.DEV) (window as unknown as { lumoFx: typeof handle }).lumoFx = handle;
