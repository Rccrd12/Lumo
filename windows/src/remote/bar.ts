// The bar with the arrows that iOS puts over its keyboard, when it stays with
// no keyboard under it: over the page's field. Back from another app or from
// the photos iOS shows it again, though the cursor went meanwhile, and nothing
// on the page says so.

import { step } from "./story";

/** Back on screen it may come late, with the app's own animation: looked after more than once. */
const BACK_MS = [300, 1000, 2500];

/** A field of no use, out of sight, there only meanwhile: the bar's arrows never lead to it. */
function spare(): HTMLInputElement {
  const field = document.createElement("input");
  field.setAttribute("aria-hidden", "true");
  field.tabIndex = -1;
  // Under 16 px iOS zooms the page in on it.
  field.style.cssText = "position:fixed;top:0;left:0;width:1px;height:1px;font-size:16px;opacity:0;pointer-events:none";
  document.body.append(field);
  return field;
}

/**
 * Makes iOS draw again what goes over the page: a cursor that comes and goes
 * at once opens no keyboard, and with none left the bar goes.
 */
export function clearBar() {
  const field = spare();
  field.setAttribute("inputmode", "none");
  field.focus({ preventScroll: true });
  field.blur();
  field.remove();
  step("clear");
}

/**
 * Asks iOS for the keyboard of `area`, which may have the cursor already. Taking
 * it away and giving it back at once asks nothing: as long as iOS believes that
 * field's keyboard is up, the engine doesn't even tell it (WebKit,
 * WebPage::shouldDispatchUpdateAfterFocusingElement). Coming from another field, it does.
 */
export function askKeys(area: HTMLElement) {
  const field = spare();
  field.focus({ preventScroll: true });
  area.focus();
  field.remove();
}

/**
 * `on`: a tap is asking for the keyboard again, and the page stays as it is, or the field would go from
 * under the finger; then `over`. `retries`: the page is asking by itself (main.ts).
 */
export const Hold = { on: false, over: () => {}, retries: false };

/** `writes`: the cursor is in a field of the page, whose keyboard and bar are right. `after`: the last look is over. */
export function barLeft(writes: () => boolean, after: () => void) {
  let looks: ReturnType<typeof setTimeout>[] = [];
  let since = -Infinity;
  const stop = () => {
    for (const look of looks) clearTimeout(look);
    looks = [];
  };
  return {
    /** The page is on screen again. */
    back() {
      // Its own cursor may read as one more time back.
      if (looks.length && performance.now() - since < BACK_MS[0]) return;
      stop();
      since = performance.now();
      looks = BACK_MS.map((ms, i) => setTimeout(() => {
        if (!document.hidden && !writes()) clearBar();
        if (i < BACK_MS.length - 1) return;
        looks = [];
        after();
      }, ms));
    },
    away: stop,
  };
}
