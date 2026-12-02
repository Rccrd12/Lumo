// Stuck to the end of a conversation (the chat's log, views/chat.ts, and a
// project's, views/orchestra.ts): what lets go of the end, and what grows it.
//
// Only the log moving up lets go: the user scrolling (wheel, keys, touchpad,
// the scrollbar) or a jump up to something in it. The end moving away while
// the log stays where it was put is the log growing, not a reason to let go:
// a card fitting itself, a picture or a formula taking its size, a block
// opening as the answer is written can make it taller between being put at
// its end and the scroll event that follows, and that scroll event then found
// the log a few pixels from its end and let go while the answer went on
// below. A turn of the wheel upwards over a log that cannot go up (the answer
// still short, or a block under the pointer scrolling instead) let go too,
// with nothing moving: the answer then grew out of sight.

import { innerScroller } from "./dom";

export interface EndWatch {
  /** In the log's scroll event: it went up since it was last seen or put at its end. */
  wentUp(): boolean;
  /** Says the log was just put at its end (follow), where its next scroll event will find it. */
  put(): void;
  /** A wheel event upwards scrolls the log itself (not a block inside it, and the log can go up). */
  wheelsUp(e: WheelEvent): boolean;
}

/**
 * Watches where `log` is scrolled and keeps `follow` (stuck: down to the
 * end) called whenever one of its rows changes size. Made before the log's
 * own scroll listener, so `wentUp` is up to date when it runs.
 */
export function watchEnd(log: HTMLElement, follow: () => void): EndWatch {
  let lastTop = log.scrollTop || 0;
  let up = false;
  log.addEventListener("scroll", () => {
    const top = log.scrollTop;
    up = top < lastTop - 0.5;
    lastTop = top;
  }, { passive: true });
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
    wentUp: () => up,
    put: () => (lastTop = log.scrollTop),
    wheelsUp: (e) => e.deltaY < 0 && !e.ctrlKey && !e.shiftKey && log.scrollTop > 0.5 && !innerScroller(e.target, log, false),
  };
}
