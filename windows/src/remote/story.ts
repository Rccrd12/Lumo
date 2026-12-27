// What happened around a tap on the field that brought no keyboard. iOS doesn't
// say why, and it happens only on the phone: what the page heard goes in the
// PC's own log (lumo.log), and nowhere else. Never a word of what is written.

import { IOS } from "./device";
import { ask } from "./link";

/** So long before the tap is told too: the page may have just come back from another app. */
const BEFORE_MS = 12_000;
/** A keyboard this late was late, and one that isn't there by then never came. */
const LATE_MS = 1500;
const NEVER_MS = 8000;
const LONGEST = 900;

let steps: { at: number; what: string }[] = [];
/** The last height told. */
let seen = "";
/** The first tap still without its keyboard. */
let since: { at: number; end: ReturnType<typeof setTimeout> } | null = null;

/** The name of `el` in the code. */
const nameOf = (el: Element) => [el.tagName.toLowerCase(), el.classList[0]].filter(Boolean).join(".");

/** Every finger, as the page hears it: on what, how far from the foot of the screen, and how late. */
export function hearFingers() {
  if (!IOS) return;
  for (const [name, word] of [["touchstart", "down"], ["touchend", "up"], ["touchcancel", "lost"]] as const) {
    document.addEventListener(name, (e) => {
      const late = Math.round(performance.now() - e.timeStamp);
      const foot = Math.round(window.innerHeight - (e.changedTouches[0]?.clientY ?? 0));
      step(`${word} ${nameOf(e.target as Element)} ${foot}${e.touches.length > 1 ? ` of ${e.touches.length}` : ""}${late > 60 ? ` late ${late}` : ""}`);
    }, { capture: true, passive: true });
  }
}

export function step(what: string) {
  if (!IOS) return;
  const at = performance.now();
  // The page looks at its height again and again: the same one says nothing more.
  if (what.startsWith("sight")) {
    if (seen === what) return;
    seen = what;
  }
  steps = steps.filter((s) => (since?.at ?? at) - s.at < BEFORE_MS);
  steps.push({ at, what });
}

/** A finger landed on the field, and there is no keyboard. */
export function tapped() {
  if (!IOS || since) return;
  since = { at: performance.now(), end: setTimeout(() => end("never"), NEVER_MS) };
}

/** The keyboard is there. */
export function came() {
  if (!since) return;
  const after = performance.now() - since.at;
  if (after > LATE_MS) return end(`after ${Math.round(after)}`);
  clearTimeout(since.end);
  since = null;
}

/** The page went, or the cursor did, before one could know. */
export function left() {
  if (!since) return;
  if (performance.now() - since.at > LATE_MS) return end("left");
  clearTimeout(since.end);
  since = null;
}

function end(how: string) {
  const { at } = since!;
  clearTimeout(since!.end);
  since = null;
  const text = steps.map((s) => `${Math.round(s.at - at)} ${s.what}`).join(", ").slice(-LONGEST);
  // Not heard with the PC away: it is not worth keeping.
  void ask("keys", { text: `${how}: ${text}` }).catch(() => {});
}
