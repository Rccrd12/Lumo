// How tall the page is. Usually as tall as its window, but an iPhone's Home
// screen app is told a window that leaves out the status bar it is drawn
// under, and back from another app it may still be told the one that app's
// keyboard left. The screen's own size is right there, and the keyboard
// counts only while one is typing here.

export interface Room {
  /** Opened from its icon on an iPhone or an iPad. */
  iosApp: boolean;
  window: { width: number; height: number };
  /** As iOS says it: the same however the device is held. */
  screen: { width: number; height: number };
  /** The height in sight (visualViewport); 0 where the browser doesn't say. */
  sight: number;
  /** One of the page's own fields has the cursor. */
  writing: boolean;
  /** The most there was in sight, held this way, with nobody writing. */
  rest: number;
  /** What is over the page with nobody writing didn't go when asked to (bar.ts). */
  stays: boolean;
}

/** Less than this isn't a keyboard: the bars of the browser come and go. */
const KEYBOARD_PX = 75;
/** No keyboard is lower than this; the bar with the arrows iOS puts over it is. */
const KEYS_PX = 150;
/** That bar with no keyboard under it is taller than this. */
const BAR_PX = 30;
/** The keyboard takes less than this to come up, a slow one too. */
export const RISES_MS = 2500;
/** Gone for this long, the keyboard isn't just changing. */
export const GONE_MS = 400;

/** `whole`: without the keyboard; `page`: what is left over it. `bare`: a field has the cursor, and there are no keys to write with. */
export function heights(room: Room): { whole: number; page: number; keyboard: boolean; bare: boolean } {
  const { window: win, screen } = room;
  // Beside another app its window is no side of the screen: what it is told is right.
  const whole = !room.iosApp ? win.height
    : win.width === screen.width ? screen.height
    : win.width === screen.height ? screen.width
    : win.height;
  const keyboard = room.writing && room.sight > 0 && whole - room.sight > KEYBOARD_PX;
  const over = room.rest - room.sight;
  // More than the bar is another app's keyboard, no longer there: iOS says so late.
  const bar = !room.writing && room.stays && room.sight > 0 && over > BAR_PX && over < KEYS_PX;
  return { whole, page: keyboard || bar ? room.sight : whole, keyboard, bare: room.writing && room.sight > 0 && whole - room.sight < KEYS_PX };
}
