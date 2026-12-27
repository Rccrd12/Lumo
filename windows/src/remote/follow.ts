// The chat stays at its end while an answer is written, until the user goes up:
// the least pull lets go of it. Back at the end, it stays there again.

/** A finger that comes down this far pulls the messages: a tap trembles less. */
const PULL_PX = 3;
/** At the end, but for what a screen rounds. */
const END_PX = 2;
/** Going down again, this near the end is there: the text grows meanwhile. */
const NEAR_PX = 90;
/** Going down again, not a finger that settles after its pull. */
const BACK_PX = 24;
/** A pull that moved nothing by now was none: a tap, a table slid aside. */
const MOVES_MS = 150;

export interface End {
  /** At the end from now on. */
  hold(): void;
  /** Something may have grown: at the end again, unless the user left it. */
  keep(): void;
  /** Another view had the page: where the user was. */
  back(): void;
}

/** `changed(away)`: the end is out of sight, or no longer. */
export function followEnd(scroll: HTMLElement, changed: (away: boolean) => void): End {
  let follows = true;
  let top = 0;
  /** The furthest up the user went since leaving the end. */
  let highest = 0;
  let finger: { x: number; y: number; left?: number } | null = null;
  const gap = () => scroll.scrollHeight - scroll.clientHeight - scroll.scrollTop;
  const tell = () => changed(!follows && gap() >= NEAR_PX);
  const leave = () => {
    follows = false;
    highest = scroll.scrollTop;
  };
  const keep = () => {
    if (follows) {
      scroll.scrollTop = scroll.scrollHeight;
      // Going up is told from here on: not from where it was before the text grew.
      top = scroll.scrollTop;
    }
    tell();
  };
  scroll.addEventListener("scroll", () => {
    const now = scroll.scrollTop;
    if (gap() <= END_PX) follows = true;
    else if (now < top && follows) leave();
    else if (!follows) {
      highest = Math.min(highest, now);
      if (now > top && now - highest > BACK_PX && gap() < NEAR_PX) follows = true;
    }
    top = now;
    tell();
  }, { passive: true });
  // The finger says it before the page moves, which it wouldn't while the text pulls it down.
  scroll.addEventListener("touchstart", (e) => {
    const [touch] = e.touches;
    finger = e.touches.length === 1 ? { x: touch.clientX, y: touch.clientY } : null;
  }, { passive: true });
  scroll.addEventListener("touchmove", (e) => {
    if (!finger || !follows) return;
    const down = e.touches[0].clientY - finger.y;
    if (down < PULL_PX || down < Math.abs(e.touches[0].clientX - finger.x)) return;
    leave();
    finger.left = scroll.scrollTop;
  }, { passive: true });
  const lifted = () => {
    const from = finger?.left;
    finger = null;
    if (from === undefined) return;
    setTimeout(() => {
      if (follows || finger || scroll.scrollTop < from) return;
      follows = true;
      keep();
    }, MOVES_MS);
  };
  scroll.addEventListener("touchend", lifted, { passive: true });
  scroll.addEventListener("touchcancel", lifted, { passive: true });
  return {
    hold: () => void (follows = true),
    keep,
    back() {
      if (!follows) scroll.scrollTop = top;
    },
  };
}
