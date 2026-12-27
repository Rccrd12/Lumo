// Where a conversation is read, kept: what the chat's log (views/chat-place.ts)
// and a project's (views/orchestra.ts) share. Each has its own idea of whose
// place it is and when it is put back; here is how:
//
// - holdEnd: the log stuck to its end, and the arrow that brings it back there.
// - holdWidth: the width the log keeps while the island closes and opens, and
//   the wait for the island to hold its size.
// - pauseAnchoring: the browser's scroll anchoring off while new cards fit.
// - whenUserScrolls: the user scrolling, or about to.

import { watchEnd } from "./end-follow";

/** Further up from the end than this share of the log's height, the arrow down shows. */
const TO_END_ARROW_SCREENS = 1;
/** The island opening: the log gets its width back once the island has held its size this long. */
const SETTLE_MS = 160;
/** And no later than this, however long the island takes to open. */
const SETTLE_MAX_MS = 2000;

export interface EndHold {
  /** Stuck to the end of the log: it follows what is written there. */
  stuck: boolean;
  /** Stuck: down to the end of what is there now. */
  follow(): void;
  /** Says the log was just put at its end, where its next scroll event will find it. */
  put(): void;
  /** The arrow shows about a screenful up from the end, at the bottom of the log. */
  drawArrow(): void;
}

/**
 * Scrolled all the way down, `log` is stuck to its end and follows what is
 * written there, with no animation; the slightest scroll up by the user lets
 * go of it, never the log growing (views/end-follow.ts). Away from the end,
 * `arrow` shows over the log.
 *
 * `within`: this near its end (px), the log is at its end. `placing`: called at
 * each scroll of the log, true while its place is being put back: the island
 * closing or opening, or a panel leaving the log, moves it then, not the user,
 * and whether it follows its end stays as it was.
 */
export function holdEnd(log: HTMLElement, arrow: HTMLElement, { within, placing }: { within: number; placing: () => boolean }): EndHold {
  const fromEnd = () => log.scrollHeight - log.clientHeight - log.scrollTop;
  function drawArrow() {
    const away = log.clientHeight > 0 && fromEnd() > log.clientHeight * TO_END_ARROW_SCREENS;
    if (away) {
      arrow.style.top = `${log.offsetTop + log.clientHeight - 32}px`;
      arrow.style.left = `${log.offsetLeft + log.clientWidth / 2 - 13}px`;
    }
    if (arrow.hidden === away) arrow.hidden = !away;
  }
  function follow() {
    if (end.stuck && log.clientHeight > 0) {
      log.scrollTop = log.scrollHeight;
      ends.put();
    }
    drawArrow();
  }
  const ends = watchEnd(log, follow);
  const end: EndHold = { stuck: true, follow, put: ends.put, drawArrow };
  log.addEventListener("scroll", () => {
    if (log.clientHeight === 0) return; // hidden behind a panel
    if (placing()) return;
    if (fromEnd() <= within) end.stuck = true;
    // Stuck, and the end moved away while the log stayed where it was put (it grew): back down to it.
    else if (end.stuck && !ends.wentUp()) return follow();
    else end.stuck = false;
    drawArrow();
  }, { passive: true });
  // Show more opens a message downwards, from where it is read: the log lets
  // go of its end, so it is not carried to the message's last line.
  log.addEventListener("click", (e) => {
    if ((e.target as Element | null)?.closest?.(".msg-fold")) end.stuck = false;
  }, true);
  // A turn of the wheel upwards lets go at once, before the scroll it starts,
  // when it scrolls the log: not when the log cannot go up, nor over a block
  // that scrolls by itself.
  log.addEventListener("wheel", (e) => {
    if (ends.wheelsUp(e)) end.stuck = false;
  }, { passive: true });
  // Whatever grows the log (streamed text, the dots, a card fitting itself, a
  // picture loading, the island resizing) keeps it at its end while it is stuck there.
  if (typeof MutationObserver !== "undefined") {
    new MutationObserver(follow).observe(log, { childList: true, subtree: true, characterData: true });
  }
  if (typeof ResizeObserver !== "undefined") new ResizeObserver(follow).observe(log);
  log.addEventListener("load", follow, true);
  return end;
}

export interface WidthHold {
  /** The log keeps the width it has now, whatever the island's. */
  hold(): void;
  /** Its width follows the island again. */
  release(): void;
  /** The island closes: no more waiting for its size. */
  stop(): void;
  /** The island opens: waits until it holds its size, then lets the width go. */
  start(): void;
}

/**
 * The island closing narrows a log to its small size and opening widens it
 * back. Followed frame by frame, every line wrapped again at each step of the
 * island's spring: the text shook, the whole log was laid out again at every
 * frame (the opening stuttered), and the browser's scroll anchoring could lose
 * the place read. So as the log leaves the screen it keeps the width it had
 * (the island clips it while it is smaller), and gets it back only once the
 * island has held its size, open again.
 *
 * `onScreen`: the log is on screen, or coming. `step`: after each step of the
 * opening, in the same frame, before it is painted. `settled`: the island
 * holds its size and the width was let go.
 */
export function holdWidth(log: HTMLElement, { onScreen, step, settled }: { onScreen: () => boolean; step: () => void; settled: () => void }): WidthHold {
  /** The width kept; 0 when the log follows the island. */
  let held = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let openedAt = 0;
  const watch = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(() => {
    if (!onScreen()) return;
    step();
    settleLater();
  });
  function hold() {
    if (held || log.clientWidth <= 0) return;
    held = log.getBoundingClientRect().width;
    log.style.width = `${held}px`;
  }
  function release() {
    if (!held) return;
    held = 0;
    log.style.width = "";
  }
  function stop() {
    if (timer !== undefined) clearTimeout(timer);
    timer = undefined;
    watch?.disconnect();
  }
  function settle() {
    stop();
    if (!onScreen()) return;
    release();
    settled();
  }
  function settleLater() {
    if (timer !== undefined) clearTimeout(timer);
    timer = performance.now() - openedAt >= SETTLE_MAX_MS ? undefined : setTimeout(settle, SETTLE_MS);
    if (timer === undefined) settle();
  }
  function start() {
    openedAt = performance.now();
    if (!watch || !log.parentElement) {
      settle();
      return;
    }
    watch.observe(log);
    watch.observe(log.parentElement);
    settleLater();
  }
  return { hold, release, stop, start };
}

/**
 * A log drawn again puts back the place it was read at. Its cards are new and
 * fit themselves once laid out (rich/resize.ts), so for that first frame one
 * can be taller than it was: the browser's scroll anchoring would hold on to
 * that and leave the log higher up than where it was read. The function given
 * back turns it off until the cards have fitted, two frames, with `each` at
 * each of them.
 */
export function pauseAnchoring(log: HTMLElement): (each?: () => void) => void {
  let frame = 0;
  return (each) => {
    if (typeof requestAnimationFrame === "undefined") return;
    log.style.overflowAnchor = "none";
    cancelAnimationFrame(frame);
    frame = requestAnimationFrame(() => {
      each?.();
      frame = requestAnimationFrame(() => {
        each?.();
        frame = 0;
        log.style.overflowAnchor = "";
      });
    });
  };
}

/** The user scrolling `log`, or about to: takes over from whatever puts its place back. */
export function whenUserScrolls(log: HTMLElement, takeOver: () => void): void {
  for (const type of ["wheel", "pointerdown", "keydown", "touchstart"]) {
    log.addEventListener(type, takeOver, { passive: true, capture: true });
  }
}
