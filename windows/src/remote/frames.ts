// The PC's screen as it happens, picture by picture (computer_live.rs): each
// is only what changed since the one the PC sent before it. Several asks wait
// on the PC at the same time, so no picture waits for the way there and back,
// which on a mobile network is long; when the pictures begin to queue on the
// way, fewer do, and what one sees stays near what happens.

import { answered } from "./link";

/** What the PC says beside a picture. */
export interface Shot {
  /** Its number: with it, the page has everything up to there. */
  n: number;
  /** The one it is made over: the page must have that already. 0: none, it is the whole screen. */
  after: number;
  /** The PC's clock as it was taken, in ms. */
  t: number;
  /** The whole screen's size, and where this picture goes in it; no `at`: only the mouse moved. */
  w: number;
  h: number;
  at: [x: number, y: number, w: number, h: number] | null;
  /** Where the mouse is; null: on another screen. */
  pointer: [x: number, y: number] | null;
  /** The clicks so far. */
  clicks: number;
}

/** Why there is no picture: nobody is at work on the screen, who is at the PC paused it, or none comes any more. */
export type Dark = "off" | "paused" | "lost";

/** Asked at the same time, at least. */
const LEAST = 2;
/** And at most: without HTTPS a browser opens six connections in all, and the rest of the page needs some. */
const MOST = globalThis.location?.protocol === "https:" ? 8 : 3;
/** The PC answers within 8 seconds, changed or not. */
const LIMIT_MS = 11_000;
/** Before asking again after a word instead of a picture, or no answer. */
const AGAIN_MS = 700;
/** One that others wait for is given up after this; twice as long each time, for a network that is only slow. */
const STUCK_MS = 2500;
/** This much later than the quickest, the pictures queue on the way; less than the other, they don't. */
const SLOW_MS = 260;
const QUICK_MS = 120;
/** The quickest counts a little less with each picture: a phone changes network. */
const FADES_MS = 3;

/** How many to ask for at the same time, by how `late` each picture came (this clock less the PC's: what the two differ by is in all of them). */
export function pace(most = MOST) {
  let quickest = Infinity;
  const now = {
    asks: Math.min(LEAST + 1, most),
    came(late: number) {
      quickest = Math.min(quickest + FADES_MS, late);
      if (late - quickest > SLOW_MS) now.asks = Math.max(LEAST, now.asks - 1);
      else if (late - quickest < QUICK_MS) now.asks = Math.min(most, now.asks + 1);
    },
  };
  return now;
}

/** Of the pictures that came, one to take now that the page has everything up to `known`: one made over a picture still on its way waits for it. */
export function taken<T extends { shot: Pick<Shot, "after"> }>(came: readonly T[], known: number): T | undefined {
  return came.find((c) => c.shot.after <= known);
}

interface Came {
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
  /** The PC knows by it what it sent here already. Another one after a loss: it goes on from what the page has. */
  let view = "";
  /** What is on its way for it. */
  let ways = new Set<AbortController>();
  let came: Came[] = [];
  /** Pictures come: until the first, one ask is enough. */
  let flows = false;
  let rate = pace();
  let losses = 0;
  let again: ReturnType<typeof setTimeout> | undefined;
  let stuck: ReturnType<typeof setTimeout> | undefined;
  let patience = STUCK_MS;

  /** From what the page has, with nothing on its way. */
  function begin() {
    const over = ways;
    ways = new Set();
    for (const way of over) way.abort();
    for (const c of came) c.picture?.close();
    came = [];
    flows = false;
    view = Math.random().toString(36).slice(2, 12);
    clearTimeout(again);
    clearTimeout(stuck);
    again = stuck = undefined;
  }

  function fill() {
    while (chat != null && again === undefined && ways.size < (flows ? rate.asks : 1)) void get(chat, ways);
  }

  function later() {
    again ??= setTimeout(() => {
      again = undefined;
      fill();
    }, AGAIN_MS);
  }

  async function get(of: string, mine: Set<AbortController>) {
    const way = new AbortController();
    mine.add(way);
    const timer = setTimeout(() => way.abort(), LIMIT_MS);
    let said: Partial<Shot> & { state?: Dark } = {};
    let picture: ImageBitmap | null = null;
    let lost = false;
    try {
      const r = await fetch(`/api/screen?chat=${encodeURIComponent(of)}&after=${known}&view=${view}`, { cache: "no-store", signal: way.signal });
      if (!r.ok) answered(r.status, await r.text());
      said = JSON.parse(r.headers.get("Lumo-Frame") ?? "{}");
      const jpeg = await r.blob();
      if (said.t !== undefined) rate.came(Date.now() - said.t);
      if (jpeg.size) picture = await createImageBitmap(jpeg);
    } catch {
      lost = true;
    }
    clearTimeout(timer);
    // Another is followed by now, or none, or it was given up.
    if (mine !== ways) return picture?.close();
    mine.delete(way);
    if (lost) {
      // What comes after it is made over it.
      begin();
      on.dark(++losses > 1 ? "lost" : null);
      return later();
    }
    losses = 0;
    if (said.state) {
      flows = false;
      on.dark(said.state);
      return later();
    }
    // Without a number nothing changed for a while: the same is asked again.
    if (said.n !== undefined) came.push({ shot: said as Shot, picture });
    for (let next = taken(came, known); next; next = taken(came, known)) {
      came.splice(came.indexOf(next), 1);
      if (next.shot.n > known) {
        known = next.shot.n;
        flows = true;
        on.shot(next.shot, next.picture);
      }
      next.picture?.close();
    }
    if (!came.length) {
      clearTimeout(stuck);
      stuck = undefined;
      if (said.n !== undefined) patience = STUCK_MS;
    } else {
      stuck ??= setTimeout(() => {
        patience = Math.min(patience * 2, LIMIT_MS);
        begin();
        fill();
      }, patience);
    }
    fill();
  }

  return {
    follow(next) {
      if (next === chat) return;
      begin();
      known = losses = 0;
      rate = pace();
      patience = STUCK_MS;
      chat = next;
      fill();
    },
  };
}
