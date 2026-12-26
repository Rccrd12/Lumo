// The PC's screen over a chat, while the AI asked from here uses it: live and
// with the mouse, its plan and Stop one tap away. A tap makes it as big as the
// page (#/screen/ID), where the field stays: what is written there is read
// before the AI's next move.

import { h, svg } from "../views/dom";
import { ICONS } from "../views/icons";
import { oneLine } from "../core/chat-marks";
import { stepNowText, stepPlace } from "../core/computer-plan";
import { stepsDone } from "../core/computer-use";
import type { RemoteChat, RemoteComputer } from "../core/remote";
import { N_, t } from "../i18n/i18n";
import { frames, type Dark, type Shot } from "./frames";
import { ask, Now } from "./link";
import { become, go, here } from "./route";
import { dot, eyes, icon, keyed, planRing, readWhen, redraw, round, rowText, sheet, toast, whyOf } from "./ui";

const TEXT = {
  live: N_("Live"),
  stop: N_("Stop it"),
  bigger: N_("Full screen"),
  smaller: N_("Back to the chat"),
  coming: N_("Waiting for the screen…"),
  paused: N_("Paused on the PC"),
  hold: N_("Pause"),
  resume: N_("Resume"),
  held: N_("Paused"),
  read: N_("Message read"),
};

/** Over the chat, the picture takes at most this part of the page's height; beside it, on a phone lying down, more. */
const SHARE = 0.4;
const SHARE_BESIDE = 0.56;
const BESIDE = matchMedia("(orientation: landscape) and (max-height: 520px)");
const UPRIGHT = matchMedia("(orientation: portrait)");
/** The button and two taps make the picture as big as the page, and at least this much bigger than when all of it is seen. */
const NEARER = 1.9;
/** Two fingers make it at most this much bigger. */
const MOST = 6;
/** Two taps are this close, in time. */
const TAPS_MS = 280;
/** Near, the mouse goes this far from the middle, as a part of the room, before the picture follows it. */
const LOOSE = 0.24;
/** After a finger moved the picture, it stays there this long before it follows the mouse again. */
const HELD_MS = 4000;
/** After Pause its button does nothing for this long: a second tap in haste must not resume. */
const HASTE_MS = 900;
/** The PC says the new state within this long of the answer. */
const TOLD_MS = 1500;
/** "Message read" stays this long. */
const READ_MS = 3500;
/** Between the AI that plans and the one that carries out, nobody is at work for a moment. */
const GAP_MS = 2000;
/** A finger that moves more than this drags; less, it taps. */
const DRAG_PX = 8;

/** The mouse, as Windows draws it: its top left corner is where it points. */
const ARROW = "M1 1v18.2l4.9-4.6 3 6.9 3.4-1.5-3-6.7 6.7-.5z";
/** ICONS.expand the other way round. */
const SHRINK = "M19.5 4.5l-6 6M13.5 5.5v5h5M4.5 19.5l6-6M10.5 18.5v-5h-5";

type Point = readonly [x: number, y: number];

const wholeScale = ([w, h]: Point, [rw, rh]: Point) => Math.min(rw / w, rh / h);

/** How many times bigger than whole the picture is when it leaves no room empty. */
export const filling = (size: Point, room: Point): number => Math.min(MOST, Math.max(NEARER, Math.max(room[0] / size[0], room[1] / size[1]) / wholeScale(size, room)));

/** Where a picture goes in its room, `zoom` times bigger than when all of it is seen: its scale, and its top left corner. `at` is the point kept in the middle, as far as its sides allow. */
export function placed([w, h]: Point, [rw, rh]: Point, zoom: number, at: Point): { scale: number; x: number; y: number } {
  const scale = wholeScale([w, h], [rw, rh]) * zoom;
  const side = (size: number, room: number, point: number) => (size * scale <= room ? (room - size * scale) / 2 : Math.min(0, Math.max(room - size * scale, room / 2 - point * scale)));
  return { scale, x: side(w, rw, at[0]), y: side(h, rh, at[1]) };
}

/** The point in the middle now that the mouse is at `mouse`: the same, until the mouse goes too far from it. */
export function followed(at: Point, mouse: Point, room: Point, scale: number): Point {
  const side = (i: 0 | 1) => {
    const free = (room[i] * LOOSE) / scale;
    return Math.min(mouse[i] + free, Math.max(mouse[i] - free, at[i]));
  };
  return [side(0), side(1)];
}

/** The nearest point to `at` that can be in the middle: the picture never goes past its sides. */
export function inside(at: Point, size: Point, room: Point, scale: number): Point {
  const side = (i: 0 | 1) => {
    const half = Math.min(room[i] / scale, size[i]) / 2;
    return Math.min(size[i] - half, Math.max(half, at[i]));
  };
  return [side(0), side(1)];
}

export interface Screen {
  el: HTMLElement;
  /** `chat`: the one on the page, or null. Without work on the PC's screen nothing is shown, nor asked. */
  sync(chat: RemoteChat | null): void;
  /** Another view has the page: nothing is asked until the next sync. */
  rest(): void;
}

export function buildScreen(goTo: (to: string) => void): Screen {
  // The picture, the mouse over it, and what is said when there is none.
  const canvas = h("canvas") as HTMLCanvasElement;
  const pen = canvas.getContext("2d", { alpha: false });
  const mouse = h("div", { class: "rm-mouse", hidden: true }, svg(ARROW, 20));
  const stage = h("div", { class: "rm-stage" }, canvas, mouse);
  const why = h("b");
  const veil = h("div", { class: "rm-veil" }, eyes("small"), why);
  const air = h("span", { text: t(TEXT.live) });
  const chip = h("div", { class: "rm-on-air" }, h("i"), air);
  // Full screen, over the picture's end: what the AI says, what was written to it, what it asks.
  const words = h("p");
  const mine = h("div", { class: "rm-mine" });
  const asks = h("button", { type: "button", class: "rm-row hot" });
  const captions = h("div", { class: "rm-captions" }, words, mine, asks);
  const room = h("div", { class: "rm-window", role: "button", tabindex: "0", "aria-label": t(TEXT.bigger) }, stage, veil, chip, h("div", { class: "rm-grow" }, svg(ICONS.expand, 16, { stroke: 2 })));
  const who = h("span");
  const nearer = round(svg(ICONS.expand, 18, { stroke: 2 }), "", () => {
    zoom = zoom > 1 ? 1 : filling(size, space());
    held = 0;
    drawZoom();
    place(true);
  });
  const ring = planRing();
  const plan = h("button", { type: "button", class: "rm-now" }, ring.el);
  const hold = h("button", { type: "button", class: "rm-hold" }) as HTMLButtonElement;
  const stop = h("button", { type: "button", class: "rm-stop" }, svg(ICONS.stop, 20), h("span", { text: t(TEXT.stop) })) as HTMLButtonElement;
  const el = h("section", { class: "rm-screen", hidden: true },
    h("div", { class: "rm-screen-top" }, round(svg(ICONS.chevronDown, 20, { stroke: 2.2 }), t(TEXT.smaller), leave), h("div", { class: "rm-who" }, h("i"), who), nearer),
    h("div", { class: "rm-view" }, room, captions), h("div", { class: "rm-screen-row" }, plan, hold, stop));

  let chat: string | null = null;
  let now: RemoteComputer | null = null;
  /** The page is all the screen's. */
  let full = false;
  /** Full screen, how many times bigger than whole the picture is. */
  let zoom = 1;
  let dark: Dark | null = null;
  /** The picture's size; 0: none came yet. */
  let size: Point = [0, 0];
  let points: Point | null = null;
  let clicks = -1;
  /** Zoomed in, the point of the picture in the middle, and until when it is where a finger left it. */
  let sight: Point = [0, 0];
  let held = 0;
  let stopping = false;
  /** Asked to pause (true) or to go on (false), until the PC says it is so. */
  let turning: boolean | null = null;
  let paused = -Infinity;
  /** Paused from here: the picture stays. */
  const holds = () => turning ?? now?.held === true;

  // ── The picture ─────────────────────────────────────────────────────────────

  const live = frames({
    shot(shot, picture) {
      dark = null;
      if (size[0] !== shot.w || size[1] !== shot.h) {
        size = [shot.w, shot.h];
        [canvas.width, canvas.height] = [shot.w, shot.h];
        sight = shot.pointer ?? [shot.w / 2, shot.h / 2];
        points = null;
        fit();
      }
      if (picture && shot.at) pen?.drawImage(picture, shot.at[0], shot.at[1]);
      drawMouse(shot);
      drawVeil();
    },
    dark(word) {
      // Lost once: the next one may come.
      if (!word) return;
      dark = word;
      drawVeil();
    },
  });

  function drawMouse(shot: Shot) {
    const was = points;
    points = shot.pointer;
    mouse.hidden = !points;
    if (points) {
      const at = `left:${(points[0] / shot.w) * 100}%;top:${(points[1] / shot.h) * 100}%`;
      // It comes up where it is, then glides.
      mouse.setAttribute("style", was ? at : `${at};transition:none`);
      if (clicks >= 0 && shot.clicks > clicks) {
        const ring = h("i", { class: "rm-ring", style: at });
        setTimeout(() => ring.remove(), 600);
        stage.append(ring);
      }
      if (full && zoom > 1 && (was?.[0] !== points[0] || was?.[1] !== points[1])) place(true);
    }
    clicks = shot.clicks;
  }

  const space = (): Point => [room.clientWidth, room.clientHeight];

  /** The picture where it goes in its room; `glide`: it moves there. */
  function place(glide = false) {
    const page = space();
    if (!size[0] || !page[0] || !page[1]) return;
    if (full && zoom > 1 && points && Date.now() > held) sight = followed(sight, points, page, placed(size, page, zoom, sight).scale);
    const { scale, x, y } = placed(size, page, full ? zoom : 1, sight);
    stage.classList.toggle("glide", glide);
    stage.style.width = `${size[0] * scale}px`;
    stage.style.height = `${size[1] * scale}px`;
    stage.style.transform = `translate(${x}px, ${y}px)`;
  }

  /** Over the chat the room has the picture's shape, up to a part of the page. */
  function fit() {
    const [w, h] = size[0] ? size : [16, 9];
    const page = document.getElementById("lumo")?.clientHeight ?? 0;
    room.style.height = full ? "" : `${Math.round(Math.min((room.clientWidth * h) / w, page * (BESIDE.matches ? SHARE_BESIDE : SHARE)))}px`;
    place();
  }
  const sizes = new ResizeObserver(fit);
  sizes.observe(room);
  sizes.observe(document.getElementById("lumo")!);

  function drawVeil() {
    const away = Now.phase === "away";
    const theirs = now?.paused === true || dark === "paused";
    veil.hidden = !away && !theirs && size[0] > 0 && dark !== "off";
    const says = away ? t("The PC doesn't answer") : t(theirs ? TEXT.paused : TEXT.coming);
    if (why.textContent !== says) why.textContent = says;
    chip.hidden = !veil.hidden;
    el.classList.toggle("dark", !veil.hidden);
  }

  function drawZoom() {
    const name = t(zoom > 1 ? "Zoom out" : "Zoom in");
    if (nearer.title === name) return;
    nearer.replaceChildren(svg(zoom > 1 ? SHRINK : ICONS.expand, 18, { stroke: 2 }));
    nearer.title = name;
    nearer.setAttribute("aria-label", name);
  }

  /** `next` times bigger than whole, with what was under `from` in the room now under `to`. */
  function zoomTo(next: number, from: Point, to: Point = from, glide = false) {
    const page = space();
    if (!size[0]) return;
    const was = placed(size, page, zoom, sight);
    zoom = Math.max(1, Math.min(MOST, next));
    const { scale } = placed(size, page, zoom, sight);
    const side = (i: 0 | 1) => (from[i] - [was.x, was.y][i]) / was.scale - (to[i] - page[i] / 2) / scale;
    sight = inside([side(0), side(1)], size, page, scale);
    held = Date.now() + HELD_MS;
    drawZoom();
    place(glide);
  }

  // The phone turned: the whole of it again.
  UPRIGHT.addEventListener("change", () => {
    zoom = 1;
    drawZoom();
    fit();
  });

  // ── Fingers on it ───────────────────────────────────────────────────────────

  /** One moves it, two make it bigger; `moved`: no tap any more. */
  const fingers = new Map<number, Point>();
  let moved = false;
  /** The tap that waits to know if another follows. */
  let alone: ReturnType<typeof setTimeout> | undefined;

  const spot = (e: PointerEvent): Point => {
    const page = room.getBoundingClientRect();
    return [e.clientX - page.left, e.clientY - page.top];
  };
  room.addEventListener("pointerdown", (e) => {
    moved = fingers.size > 0;
    fingers.set(e.pointerId, spot(e));
    // Its end is heard here even past the picture.
    room.setPointerCapture(e.pointerId);
  });
  room.addEventListener("pointermove", (e) => {
    const was = fingers.get(e.pointerId);
    if (!was) return;
    const now = spot(e);
    if (!moved && Math.hypot(now[0] - was[0], now[1] - was[1]) < DRAG_PX) return;
    moved = true;
    const other = [...fingers].find(([id]) => id !== e.pointerId)?.[1];
    fingers.set(e.pointerId, now);
    if (!full || !size[0]) return;
    if (!other) return zoom > 1 ? zoomTo(zoom, was, now) : undefined;
    const apart = (p: Point) => Math.max(1, Math.hypot(p[0] - other[0], p[1] - other[1]));
    const middle = (p: Point): Point => [(p[0] + other[0]) / 2, (p[1] + other[1]) / 2];
    zoomTo((zoom * apart(now)) / apart(was), middle(was), middle(now));
  });
  room.addEventListener("pointercancel", (e) => fingers.delete(e.pointerId));
  room.addEventListener("pointerup", (e) => {
    if (!fingers.delete(e.pointerId) || fingers.size || moved) return;
    if (!full) return tapped();
    if (alone === undefined) {
      alone = setTimeout(() => {
        alone = undefined;
        if (full) tapped();
      }, TAPS_MS);
      return;
    }
    clearTimeout(alone);
    alone = undefined;
    zoomTo(zoom > 1 ? 1 : filling(size, space()), spot(e), undefined, true);
  });
  room.addEventListener("keydown", (e) => {
    if (e.target !== room || (e.key !== "Enter" && e.key !== " ")) return;
    e.preventDefault();
    tapped();
  });

  /** Over the chat it grows; full screen, what is over the picture goes and comes back. */
  function tapped() {
    if (!chat) return;
    if (!full) return go(`#/screen/${encodeURIComponent(chat)}`);
    // With the keyboard up, that goes first.
    const writes = document.activeElement as HTMLElement | null;
    if (writes?.matches("textarea")) return writes.blur();
    el.parentElement?.classList.toggle("bare");
  }

  let leaving = false;
  function leave() {
    if (leaving) return;
    leaving = true;
    // It is opened from its chat, unless the page began right here.
    if ((history.state as { deep?: number } | null)?.deep) history.back();
    else if (chat) become(`#/chat/${encodeURIComponent(chat)}`);
  }

  // ── The plan, and Stop ──────────────────────────────────────────────────────

  /** The plan's panel, while it is open. */
  let panel: { el: HTMLElement; count: HTMLElement; note: HTMLElement; list: HTMLElement } | null = null;

  plan.addEventListener("click", () => {
    const [count, note, list] = [h("p", { class: "rm-count" }), h("p", { class: "rm-about" }), h("ol", { class: "rm-steps" })];
    panel = { el: h("div", {}, count, list, note), count, note, list };
    sheet(t("The plan"), panel.el, t("Done"));
    drawPlan();
  });

  function drawPlan() {
    if (!now) return;
    const at = stepPlace(now.steps);
    const line = holds() ? t(TEXT.held) : stepNowText(now.steps) ?? t("Using the computer");
    const { done, total } = stepsDone(now.steps);
    const shows = `${done} ${at.step}/${at.total} ${line}`;
    if (plan.dataset.shows !== shows) {
      plan.dataset.shows = shows;
      ring.set(done, total);
      redraw(ring.el, rowText(t("The plan"), at.total ? `${at.step}/${at.total}` : "", line), svg(ICONS.chevronUp, 13, { stroke: 2.4 }));
    }
    if (!panel?.el.isConnected) return;
    panel.count.textContent = t("{done} of {total}", { done, total });
    panel.count.hidden = !total;
    panel.note.textContent = now.says || (total ? "" : t("Using the computer"));
    keyed(panel.list, now.steps.map((step, i) => ({ ...step, i })), (step) => String(step.i), () => h("li"), (li, step) => {
      li.className = step.status;
      li.replaceChildren(h("i", {}, step.status === "done" ? svg(ICONS.check, 14, { stroke: 2.8 }) : null), h("span", { text: step.text }));
    });
  }

  stop.addEventListener("click", () => {
    if (!chat) return;
    stopping = true;
    drawStop();
    drawHold();
    ask("stop", { chat }).catch((err) => {
      stopping = false;
      drawStop();
      drawHold();
      toast(whyOf(err));
    });
  });

  // ── Pause, and on again ─────────────────────────────────────────────────────

  hold.addEventListener("click", () => {
    if (!chat || !now || performance.now() - paused < HASTE_MS) return;
    const on = !holds();
    if (on) paused = performance.now();
    turning = on;
    drawHold();
    const settled = () => {
      if (turning !== on) return;
      turning = null;
      drawHold();
    };
    ask(on ? "pause" : "resume", { chat }).then(() => setTimeout(settled, TOLD_MS), (err) => {
      settled();
      toast(whyOf(err));
    });
  });

  function drawHold() {
    const held = holds();
    hold.hidden = now?.paused === true;
    hold.disabled = stopping || Now.phase !== "open";
    const says = t(held ? TEXT.resume : TEXT.hold);
    if (hold.title !== says) {
      hold.title = says;
      hold.setAttribute("aria-label", says);
      hold.replaceChildren(svg(held ? ICONS.play : ICONS.pause, 21));
    }
    air.textContent = t(held ? TEXT.held : TEXT.live);
    if (now) who.textContent = held ? `${now.agent} · ${t(TEXT.held)}` : now.agent;
    el.classList.toggle("held", held);
    drawPlan();
  }

  function drawStop() {
    stop.disabled = stopping || Now.phase !== "open";
    const says = t(stopping ? "Stopping…" : TEXT.stop);
    const span = stop.querySelector("span")!;
    if (span.textContent !== says) span.textContent = says;
  }

  // ── Full screen: what is said ───────────────────────────────────────────────

  /** The last message written while it works, and when it was read; 0: not yet. */
  let wrote = { text: "", read: 0 };

  function drawCaptions(c: RemoteChat) {
    const waits = Now.outbox.filter((m) => m.chat === c.id && !m.why).at(-1) ?? c.queued.at(-1);
    if (waits?.text) wrote = { text: waits.text, read: 0 };
    else if (wrote.text && !wrote.read) {
      wrote.read = Date.now();
      setTimeout(() => Now.chat && drawCaptions(Now.chat), READ_MS + 50);
    }
    const shown = wrote.text !== "" && (!wrote.read || Date.now() - wrote.read < READ_MS);
    const later = c.queued.length > 0 && !c.queued.at(-1)!.next;
    const shows = shown ? JSON.stringify([wrote, later]) : "";
    if (mine.dataset.shows !== shows) {
      mine.dataset.shows = shows;
      mine.replaceChildren(h("span", { text: wrote.text }), h("small", {}, wrote.read ? icon.check() : icon.clock(), h("em", { text: wrote.read ? t(TEXT.read) : readWhen(!later) })));
      mine.classList.toggle("read", wrote.read > 0);
      mine.hidden = !shown;
    }
    // Its last words, once a line of them is whole.
    const says = oneLine(c.live?.text.trim().split(/\n{2,}/).at(-1) ?? "");
    if (words.textContent !== says) words.textContent = says;
    words.hidden = !says;
    const request = Now.home?.requests.find((r) => r.chat === c.id);
    asks.hidden = !request;
    if (request && asks.dataset.id !== request.id) {
      asks.dataset.id = request.id;
      asks.replaceChildren(dot("#f5a524"), rowText(request.title, "", [request.tool, request.command].filter(Boolean).join(" · "), !request.email), h("span", { class: "rm-go", text: t("View") }));
    }
  }
  asks.addEventListener("click", () => goTo(`#/request/${encodeURIComponent(asks.dataset.id ?? "")}`));

  // ── The page stays awake while it is watched ────────────────────────────────

  type Lock = { release(): Promise<void> };
  let awake: Promise<Lock | null> | null = null;
  function stayAwake(on: boolean) {
    if (on === (awake != null)) return;
    // Only over HTTPS, and not in every browser.
    const locks = (navigator as { wakeLock?: { request(kind: "screen"): Promise<Lock> } }).wakeLock;
    if (on) awake = locks?.request("screen").catch(() => null) ?? Promise.resolve(null);
    else {
      void awake?.then((lock) => lock?.release()).catch(() => {});
      awake = null;
    }
  }
  // Off screen nothing is asked, and the browser takes the lock back.
  document.addEventListener("visibilitychange", () => watch());

  /** This view has the page. */
  let onPage = false;
  function watch() {
    const seen = onPage && now != null && Now.phase === "open" && !document.hidden;
    live.follow(seen && !now!.paused ? chat : null);
    stayAwake(seen);
  }

  // ── The chat on the page ────────────────────────────────────────────────────

  let ended: ReturnType<typeof setTimeout> | undefined;

  function sync(c: RemoteChat | null) {
    if (c?.id !== chat) {
      chat = c?.id ?? null;
      now = null;
      size = [0, 0];
      clicks = -1;
      wrote = { text: "", read: 0 };
      stopping = false;
      turning = null;
    }
    if (c?.computer) {
      clearTimeout(ended);
      ended = undefined;
      now = c.computer;
    } else if (!c?.live || stopping) now = null;
    else if (now) {
      // The one that carries out the plan may be about to begin.
      ended ??= setTimeout(() => {
        ended = undefined;
        now = null;
        if (Now.chat?.id === chat) sync(Now.chat);
      }, GAP_MS);
    }
    if (!now) {
      size = [0, 0];
      dark = null;
      stopping = false;
      turning = null;
    }
    const grows = here().name === "screen";
    if (!grows) leaving = false;
    // The work is over: its answer is in the chat.
    else if (!now && c && Now.phase === "open") leave();
    const shown = now != null;
    if (el.hidden === shown || full !== (grows && shown)) {
      el.hidden = !shown;
      full = grows && shown;
      zoom = 1;
      held = 0;
      fingers.clear();
      if (points) sight = points;
      el.parentElement?.classList.toggle("full", full);
      el.parentElement?.classList.remove("bare");
      drawZoom();
      fit();
    }
    onPage = true;
    watch();
    if (!now || !c) return;
    if (c.live?.stopping) stopping = true;
    el.style.setProperty("--who", now.color);
    if (turning === (now.held === true)) turning = null;
    drawVeil();
    drawHold();
    drawStop();
    drawCaptions(c);
  }

  return {
    el,
    sync,
    rest() {
      onPage = false;
      watch();
    },
  };
}
