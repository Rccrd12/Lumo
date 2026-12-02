// Stuck to the end of a conversation (the chat's log, views/chat.ts, and a
// project's, views/orchestra.ts): what lets go of the end, and what grows it.
//
// Only the user lets go, by moving the log up. The log moving because what is
// in it changed is not them: a card fitting itself, a picture or a formula
// taking its size, a block opening as the answer is written can make it
// taller between being put at its end and the scroll event that follows, and
// that scroll event then found the log a few pixels from its end and let go
// while the answer went on below. A turn of the wheel upwards over a log that
// cannot go up (the answer still short, or a block under the pointer
// scrolling instead) let go too, with nothing moving: the answer then grew
// out of sight.

import { innerScroller } from "./dom";

/** After the user's last wheel up, key up or touch, how long the log moving away from its end is theirs (ms). */
const USER_MS = 700;

export interface EndWatch {
  /** In the log's scroll event, away from its end: the user is moving it up (not the log growing). */
  userUp(): boolean;
  /** A wheel event upwards scrolls the log itself (not a block inside it, and the log can go up). */
  wheelsUp(e: WheelEvent): boolean;
}

/**
 * Watches `log` for the user and keeps `follow` (stuck: down to the end)
 * called whenever one of its rows changes size.
 */
export function watchEnd(log: HTMLElement, follow: () => void): EndWatch {
  /** When the user last moved towards the top: a wheel up, a key, a finger. */
  let upAt = -Infinity;
  /** The pointer held down on the log: the scrollbar dragged, or text selected past its top. */
  let held = false;
  /** The middle button clicked: the page scrolls with the mouse until the next click. */
  let autoscroll = false;
  const up = () => (upAt = performance.now());
  log.addEventListener("wheel", (e) => {
    if ((e as WheelEvent).deltaY < 0) up();
  }, { passive: true, capture: true });
  log.addEventListener("keydown", (e) => {
    const key = (e as KeyboardEvent).key;
    if (key === "PageUp" || key === "ArrowUp" || key === "Home" || (key === " " && (e as KeyboardEvent).shiftKey)) up();
  }, { passive: true, capture: true });
  for (const type of ["touchstart", "touchmove"]) log.addEventListener(type, up, { passive: true, capture: true });
  log.addEventListener("pointerdown", (e) => {
    held = true;
    autoscroll = (e as PointerEvent).button === 1;
  }, { passive: true, capture: true });
  const letGo = () => (held = false);
  // Let go wherever the pointer is then.
  log.addEventListener("pointerup", letGo, { passive: true, capture: true });
  if (typeof window !== "undefined" && typeof window.addEventListener === "function") {
    window.addEventListener("pointerup", letGo, { passive: true, capture: true });
    window.addEventListener("pointercancel", letGo, { passive: true, capture: true });
  }
  // Each row of the log (a message, a card, the dots) changing size, from
  // whatever inside it: a change the log's own observers do not see (a style,
  // a class, a picture or a font loading) keeps it at its end at once, before
  // it is painted.
  if (typeof ResizeObserver !== "undefined" && typeof MutationObserver !== "undefined") {
    const rows = new ResizeObserver(follow);
    for (const row of Array.from(log.children)) rows.observe(row);
    new MutationObserver((records) => {
      for (const r of records) {
        r.removedNodes.forEach((n) => n instanceof Element && rows.unobserve(n));
        r.addedNodes.forEach((n) => n instanceof Element && n.parentElement === log && rows.observe(n));
      }
    }).observe(log, { childList: true });
  }
  return {
    userUp: () => held || autoscroll || performance.now() - upAt < USER_MS,
    wheelsUp: (e) => e.deltaY < 0 && !e.ctrlKey && !e.shiftKey && log.scrollTop > 0.5 && !innerScroller(e.target, log, false),
  };
}
