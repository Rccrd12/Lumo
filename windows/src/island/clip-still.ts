/**
 * The island's clip (#island-clip) only rounds and cuts what the island
 * holds: it never scrolls. Its overflow is hidden, which still lets the page
 * scroll it to bring an element into view. The chat's field, focused as an
 * answer ended with the island closed (32 px tall, the field far below),
 * slid everything in the clip up by that much: the closed island stayed as
 * wide as what it says, empty but for Lumo's eyes (drawn outside the clip),
 * until it was opened again. Any such scroll is undone as it happens, before
 * the frame is painted.
 */
export function keepUnscrolled(el: Pick<HTMLElement, "scrollTop" | "scrollLeft" | "addEventListener">) {
  el.addEventListener("scroll", () => {
    if (el.scrollTop !== 0) el.scrollTop = 0;
    if (el.scrollLeft !== 0) el.scrollLeft = 0;
  });
}
