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
import { dot, eyes, icon, keyed, readWhen, round, rowText, sheet, toast, whyOf } from "./ui";

const TEXT = {
  live: N_("Live"),
  stop: N_("Stop it"),
  bigger: N_("Full screen"),
  smaller: N_("Back to the chat"),
  coming: N_("Waiting for the screen…"),
  paused: N_("Paused on the PC"),
  read: N_("Message read"),
};

/** Over the chat, the picture takes at most this part of the page's height; beside it, on a phone lying down, more. */
const SHARE = 0.4;
const SHARE_BESIDE = 0.56;
const BESIDE = matchMedia("(orientation: landscape) and (max-height: 520px)");
/** Taller than wide, the page shows a part of the screen near; else all of it. */
const UPRIGHT = matchMedia("(orientation: portrait)");
/** Near, the picture is at least this much bigger than when all of it is seen. */
const NEARER = 1.9;
/** Near, the mouse goes this far from the middle, as a part of the room, before the picture follows it. */
const LOOSE = 0.24;
/** After a finger moved the picture, it stays there this long before it follows the mouse again. */
const HELD_MS = 4000;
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

/** Where a picture goes in its room: its scale, and its top left corner. Near, `at` is the point kept in the middle, as far as its sides allow. */
export function placed([w, h]: Point, [rw, rh]: Point, near: boolean, at: Point): { scale: number; x: number; y: number } {
  const whole = Math.min(rw / w, rh / h);
  const scale = near ? Math.max(rw / w, rh / h, whole * NEARER) : whole;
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
  const chip = h("div", { class: "rm-on-air" }, h("i"), h("span", { text: t(TEXT.live) }));
  // Full screen, over the picture's end: what the AI says, what was written to it, what it asks.
  const words = h("p");
  const mine = h("div", { class: "rm-mine" });
  const asks = h("button", { type: "button", class: "rm-row hot" });
  const captions = h("div", { class: "rm-captions" }, words, mine, asks);
  const room = h("div", { class: "rm-window", role: "button", tabindex: "0", "aria-label": t(TEXT.bigger) }, stage, veil, chip, h("div", { class: "rm-grow" }, svg(ICONS.expand, 16, { stroke: 2 })));
  const who = h("span");
  const zoom = round(svg(ICONS.expand, 18, { stroke: 2 }), "", () => {
    near = !near;
    held = 0;
    drawZoom();
    place(true);
  });
  const plan = h("button", { type: "button", class: "rm-now" });
  const stop = h("button", { type: "button", class: "rm-stop" }, svg(ICONS.stop, 20), h("span", { text: t(TEXT.stop) })) as HTMLButtonElement;
  const el = h("section", { class: "rm-screen", hidden: true },
    h("div", { class: "rm-screen-top" }, round(svg(ICONS.chevronDown, 20, { stroke: 2.2 }), t(TEXT.smaller), leave), h("div", { class: "rm-who" }, h("i"), who), zoom),
    h("div", { class: "rm-view" }, room, captions), h("div", { class: "rm-screen-row" }, plan, stop));

  let chat: string | null = null;
  let now: RemoteComputer | null = null;
  /** The page is all the screen's. */
  let full = false;
  let near = false;
  let dark: Dark | null = null;
  /** The picture's size; 0: none came yet. */
  let size: Point = [0, 0];
  let points: Point | null = null;
  let clicks = -1;
  /** Near, the point of the picture in the middle, and until when it is where a finger left it. */
  let sight: Point = [0, 0];
  let held = 0;
  let stopping = false;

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
      if (full && near && (was?.[0] !== points[0] || was?.[1] !== points[1])) place(true);
    }
    clicks = shot.clicks;
  }

  /** The picture where it goes in its room; `glide`: it moves there. */
  function place(glide = false) {
    const space: Point = [room.clientWidth, room.clientHeight];
    if (!size[0] || !space[0] || !space[1]) return;
    const close = full && near;
    if (close && points && Date.now() > held) sight = followed(sight, points, space, placed(size, space, true, sight).scale);
    const { scale, x, y } = placed(size, space, close, sight);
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
    const paused = now?.paused === true || dark === "paused";
    veil.hidden = !away && !paused && size[0] > 0 && dark !== "off";
    const says = away ? t("The PC doesn't answer") : t(paused ? TEXT.paused : TEXT.coming);
    if (why.textContent !== says) why.textContent = says;
    chip.hidden = !veil.hidden;
    el.classList.toggle("dark", !veil.hidden);
  }

  function drawZoom() {
    const name = t(near ? "Zoom out" : "Zoom in");
    zoom.replaceChildren(svg(near ? SHRINK : ICONS.expand, 18, { stroke: 2 }));
    zoom.title = name;
    zoom.setAttribute("aria-label", name);
  }

  UPRIGHT.addEventListener("change", () => {
    near = full && UPRIGHT.matches;
    drawZoom();
    fit();
  });

  // ── A finger on it ──────────────────────────────────────────────────────────

  let drag: { id: number; x: number; y: number; from: Point; moved: boolean } | null = null;
  room.addEventListener("pointerdown", (e) => {
    drag = { id: e.pointerId, x: e.clientX, y: e.clientY, from: sight, moved: false };
  });
  room.addEventListener("pointermove", (e) => {
    if (drag?.id !== e.pointerId) return;
    const by: Point = [e.clientX - drag.x, e.clientY - drag.y];
    if (!drag.moved && Math.hypot(...by) < DRAG_PX) return;
    drag.moved = true;
    if (!full || !near || !size[0]) return;
    held = Date.now() + HELD_MS;
    const space: Point = [room.clientWidth, room.clientHeight];
    const { scale } = placed(size, space, true, sight);
    // Not past the picture's sides: the way back would start late.
    const side = (i: 0 | 1) => {
      const half = Math.min(space[i] / scale, size[i]) / 2;
      return Math.min(size[i] - half, Math.max(half, drag!.from[i] - by[i] / scale));
    };
    sight = [side(0), side(1)];
    place();
  });
  room.addEventListener("pointercancel", () => (drag = null));
  room.addEventListener("pointerup", (e) => {
    const tap = drag?.id === e.pointerId && !drag.moved;
    drag = null;
    if (tap) tapped();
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
    const line = stepNowText(now.steps) ?? t("Using the computer");
    const shows = `${at.step}/${at.total} ${line}`;
    if (plan.dataset.shows !== shows) {
      plan.dataset.shows = shows;
      plan.replaceChildren(svg(ICONS.plan, 21, { stroke: 1.7 }), rowText(t("The plan"), at.total ? `${at.step}/${at.total}` : "", line), svg(ICONS.chevronUp, 13, { stroke: 2.4 }));
    }
    if (!panel?.el.isConnected) return;
    const { done, total } = stepsDone(now.steps);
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
    ask("stop", { chat }).catch((err) => {
      stopping = false;
      drawStop();
      toast(whyOf(err));
    });
  });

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
    }
    const grows = here().name === "screen";
    if (!grows) leaving = false;
    // The work is over: its answer is in the chat.
    else if (!now && c && Now.phase === "open") leave();
    const shown = now != null;
    if (el.hidden === shown || full !== (grows && shown)) {
      el.hidden = !shown;
      full = grows && shown;
      near = full && UPRIGHT.matches;
      held = 0;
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
    if (who.textContent !== now.agent) who.textContent = now.agent;
    drawVeil();
    drawPlan();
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
