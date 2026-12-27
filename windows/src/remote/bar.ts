// The bar with the arrows that iOS puts over its keyboard, when it stays with
// no keyboard under it: over the page's field. Back from another app or from
// the photos iOS shows it again, though the cursor went meanwhile, and nothing
// on the page says so.

/** Back on screen it may come late, with the app's own animation: looked after more than once. */
const BACK_MS = [300, 1000, 2500];

/**
 * Makes iOS draw again what goes over the page: a cursor that comes and goes
 * at once opens no keyboard, and with none left the bar goes. In a field of
 * its own, out of sight, there only meanwhile: the bar's arrows never lead to it.
 */
export function clearBar() {
  const field = document.createElement("input");
  field.setAttribute("inputmode", "none");
  field.setAttribute("aria-hidden", "true");
  field.tabIndex = -1;
  // Under 16 px iOS zooms the page in on it.
  field.style.cssText = "position:fixed;top:0;left:0;width:1px;height:1px;font-size:16px;opacity:0;pointer-events:none";
  document.body.append(field);
  field.focus({ preventScroll: true });
  field.blur();
  field.remove();
}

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
