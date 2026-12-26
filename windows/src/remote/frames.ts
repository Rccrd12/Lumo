// The PC's screen as it happens, picture by picture (computer_live.rs): each
// is only what changed since the one the page has. The page asks for the next
// one before the last has come, so the way there and back costs no time.

import { answered } from "./link";

/** What the PC says beside a picture. */
export interface Shot {
  /** Its number: with it, the page has everything up to there. */
  n: number;
  /** The whole screen's size, and where this picture goes in it; no `at`: only the mouse moved. */
  w: number;
  h: number;
  at: [x: number, y: number, w: number, h: number] | null;
  /** Where the mouse is; null: on another screen. */
  pointer: [x: number, y: number] | null;
  /** The clicks so far. */
  clicks: number;
}

/** Why there is no picture: nobody is at work on the screen, or who is at the PC paused it. */
export type Dark = "off" | "paused";

/** Asked at the same time: the one that comes, and the one after it. */
const AT_ONCE = 2;
/** The PC answers within 8 seconds, changed or not. */
const LIMIT_MS = 14_000;
/** Before asking again after a word instead of a picture, or no answer. */
const AGAIN_MS = 700;

/** Which picture to ask after: the last the page has, or the first past it nobody asked after yet. */
export function nextAfter(known: number, asked: ReadonlySet<number>): number {
  let after = known;
  while (asked.has(after)) after++;
  return after;
}

/**
 * Of the pictures that came (each with the one it was asked after), one to
 * take now that the page has everything up to `known`. One made for a page
 * that has more than that waits for what is still on its way.
 */
export function taken<T extends { after: number; shot: Pick<Shot, "n"> }>(came: readonly T[], known: number): T | undefined {
  return came.find((c) => c.after <= known || c.shot.n <= known);
}

interface Came {
  after: number;
  shot: Shot;
  picture: ImageBitmap | null;
}

export interface Frames {
  /** Follows the work of `chat` on the screen, until another's or none. */
  follow(chat: string | null): void;
}

/** `dark`: a word instead of a picture; null when the PC didn't answer, or it was lost on the way. */
export function frames(on: { shot: (shot: Shot, picture: ImageBitmap | null) => void; dark: (why: Dark | null) => void }): Frames {
  let chat: string | null = null;
  let known = 0;
  /** What is on its way for the chat followed. */
  let ways = new Set<AbortController>();
  /** Asked after, until its picture is taken. */
  const asked = new Set<number>();
  let came: Came[] = [];
  let again: ReturnType<typeof setTimeout> | undefined;

  function fill() {
    // The first is the whole screen: one is enough.
    while (chat != null && again === undefined && asked.size < (known ? AT_ONCE : 1)) void get(chat, nextAfter(known, asked), ways);
  }

  async function get(of: string, after: number, mine: Set<AbortController>) {
    asked.add(after);
    const way = new AbortController();
    mine.add(way);
    const timer = setTimeout(() => way.abort(), LIMIT_MS);
    let said: Partial<Shot> & { state?: Dark } = {};
    let picture: ImageBitmap | null = null;
    let lost = false;
    try {
      const r = await fetch(`/api/screen?chat=${encodeURIComponent(of)}&after=${after}`, { cache: "no-store", signal: way.signal });
      if (!r.ok) answered(r.status, await r.text());
      said = JSON.parse(r.headers.get("Lumo-Frame") ?? "{}");
      const jpeg = await r.blob();
      if (jpeg.size) picture = await createImageBitmap(jpeg);
    } catch {
      lost = true;
    }
    clearTimeout(timer);
    mine.delete(way);
    // Another is followed by now, or none.
    if (mine !== ways) return picture?.close();
    if (lost || said.state) {
      asked.delete(after);
      on.dark(said.state ?? null);
      again ??= setTimeout(() => {
        again = undefined;
        fill();
      }, AGAIN_MS);
      return;
    }
    // Nothing changed for a while: the same is asked again.
    if (said.n === undefined) asked.delete(after);
    else came.push({ after, shot: said as Shot, picture });
    for (let next = taken(came, known); next; next = taken(came, known)) {
      came.splice(came.indexOf(next), 1);
      asked.delete(next.after);
      if (next.shot.n > known) {
        known = next.shot.n;
        on.shot(next.shot, next.picture);
      }
      next.picture?.close();
    }
    fill();
  }

  return {
    follow(next) {
      if (next === chat) return;
      const over = ways;
      ways = new Set();
      for (const way of over) way.abort();
      for (const c of came) c.picture?.close();
      came = [];
      asked.clear();
      clearTimeout(again);
      again = undefined;
      known = 0;
      chat = next;
      fill();
    },
  };
}
