// The page as the PC gives it now. A phone keeps an app's page for days, and
// opens the one it kept when the PC is slow to answer (public/remote/sw.js):
// after an update of Lumo it would go on with the one before. The PC says which
// files its page is made of, and one made of others opens once more, as soon as
// nothing is being done on it.

import { Kept } from "./kept";
import { Now } from "./link";

const RENEWED = "lumo.remote.renewed";
/** Someone is using it: looked at again after this. */
const LOOKS_MS = 3000;
/** The new one isn't waited for longer than this. */
const KEEPS_MS = 15_000;

/** The one kept for when the PC is off becomes the PC's of now, with its files. */
export async function keepNew(): Promise<void> {
  const worker = (await navigator.serviceWorker?.getRegistration().catch(() => undefined))?.active;
  if (!worker) return;
  await new Promise<void>((done) => {
    const said = new MessageChannel();
    said.port1.onmessage = () => done();
    setTimeout(done, KEEPS_MS);
    worker.postMessage("page", [said.port2]);
  });
}

/** This page is made of `files`. What it fetched since it opened is in its head too. */
export function madeOf(files: string[]): boolean {
  const own = [...document.querySelectorAll("head script[src], head link[href]")].map((el) => (el.getAttribute("src") ?? el.getAttribute("href"))!.split("/").pop());
  return files.every((name) => own.includes(name));
}

/** Something would be lost, or go from under the finger. */
function used(): boolean {
  const fields = [...document.querySelectorAll<HTMLInputElement>("#lumo :is(textarea, input:not([type=file]))")];
  return Now.phase !== "open" || Now.chat?.live != null || Now.outbox.length > 0 || [...Kept.owns.values()].some((o) => o.writing)
    || fields.some((f) => f === document.activeElement || f.value.trim() !== "") || document.querySelector("#lumo :is(.rm-over, .rm-att)") != null;
}

let looks = false;

export async function renew() {
  const files = Now.hello?.page;
  if (looks || !files?.length || madeOf(files)) return;
  looks = true;
  try {
    // Once for each: if it still opens the one before, there is no end to it.
    if (sessionStorage.getItem(RENEWED) === files.join()) return;
    let kept = false;
    while (!document.hidden) {
      if (!used()) {
        if (kept) {
          sessionStorage.setItem(RENEWED, files.join());
          return location.reload();
        }
        await keepNew();
        kept = true;
      } else await new Promise((later) => setTimeout(later, LOOKS_MS));
    }
  } catch {
    // Nowhere to say that it was done: it stays as it is.
  } finally {
    looks = false;
  }
}
