// A picture as big as its room: two fingers or a wheel make it bigger, one
// moves it, two taps go near and back.

import { h, svg } from "../views/dom";
import { ICONS } from "../views/icons";
import { t } from "../i18n/i18n";
import { noCursor, over, round } from "./ui";

/** How near it goes, and where two taps take it. */
const MOST = 8;
const NEAR = 2.6;
const TAPS_MS = 300;
const TAP_PX = 10;

type Point = { x: number; y: number };

/** The place of a picture `scale` times its room: never past its own sides. */
export function held(at: Point, scale: number, room: { width: number; height: number }): Point {
  const side = (v: number, size: number) => {
    const free = (size * (scale - 1)) / 2;
    return Math.max(-free, Math.min(free, v));
  };
  return { x: side(at.x, room.width), y: side(at.y, room.height) };
}

/** Where the picture goes so that what is under `point` (from the middle of the room) stays under it at the new scale. */
export const around = (at: Point, point: Point, from: number, to: number): Point => ({ x: point.x - ((point.x - at.x) * to) / from, y: point.y - ((point.y - at.y) * to) / from });

/** `file`, a picture of this device, over the whole page. */
export function showPicture(file: Blob, name: string) {
  noCursor();
  const src = URL.createObjectURL(file);
  const layer = h("div", { class: "rm-over rm-photo", role: "dialog", "aria-label": name });
  const x = round(svg(ICONS.xmark, 17, { stroke: 2.2 }), t("Close"), () => close());
  layer.append(zoomable(h("img", { class: "rm-picture", src, alt: name })), x);
  const shut = over(layer);
  const close = () => {
    shut();
    URL.revokeObjectURL(src);
  };
}

export function zoomable(img: HTMLImageElement): HTMLElement {
  const box = h("div", { class: "rm-zoom" }, img);
  img.draggable = false;
  let scale = 1;
  let at: Point = { x: 0, y: 0 };
  const fingers = new Map<number, Point>();
  let tapped = -Infinity;
  let moved = false;

  const show = (glide = false) => {
    at = held(at, scale, box.getBoundingClientRect());
    img.classList.toggle("glide", glide);
    img.style.transform = scale === 1 ? "" : `translate(${at.x}px, ${at.y}px) scale(${scale})`;
    box.classList.toggle("near", scale > 1);
  };
  const to = (next: number, point: Point, glide = false) => {
    const from = scale;
    scale = Math.max(1, Math.min(MOST, next));
    at = around(at, point, from, scale);
    show(glide);
  };
  const middle = (points: Point[]): Point => {
    const page = box.getBoundingClientRect();
    const sum = points.reduce((a, b) => ({ x: a.x + b.x, y: a.y + b.y }));
    return { x: sum.x / points.length - page.left - page.width / 2, y: sum.y / points.length - page.top - page.height / 2 };
  };
  const apart = ([a, b]: Point[]) => Math.hypot(a.x - b.x, a.y - b.y);

  box.addEventListener("pointerdown", (e) => {
    fingers.set(e.pointerId, { x: e.clientX, y: e.clientY });
    box.setPointerCapture(e.pointerId);
    if (fingers.size === 1) moved = false;
    if (fingers.size > 1) moved = true;
  });
  box.addEventListener("pointermove", (e) => {
    const was = fingers.get(e.pointerId);
    if (!was) return;
    const before = [...fingers.values()];
    const now = { x: e.clientX, y: e.clientY };
    if (fingers.size === 1 && !moved && Math.hypot(now.x - was.x, now.y - was.y) < TAP_PX) return;
    moved = true;
    fingers.set(e.pointerId, now);
    const after = [...fingers.values()];
    if (after.length === 2) {
      const [from, point] = [middle(before), middle(after)];
      at = { x: at.x + point.x - from.x, y: at.y + point.y - from.y };
      to((scale * apart(after)) / Math.max(1, apart(before)), point);
    } else if (after.length === 1 && scale > 1) {
      at = { x: at.x + now.x - was.x, y: at.y + now.y - was.y };
      show();
    }
  });
  const up = (e: PointerEvent) => {
    if (!fingers.delete(e.pointerId) || fingers.size || moved || e.type !== "pointerup") return;
    if (e.timeStamp - tapped < TAPS_MS) {
      tapped = -Infinity;
      to(scale > 1 ? 1 : NEAR, middle([{ x: e.clientX, y: e.clientY }]), true);
    } else tapped = e.timeStamp;
  };
  box.addEventListener("pointerup", up);
  box.addEventListener("pointercancel", up);
  box.addEventListener("wheel", (e) => {
    e.preventDefault();
    to(scale * Math.exp(-e.deltaY / (e.ctrlKey ? 100 : 400)), middle([{ x: e.clientX, y: e.clientY }]));
  }, { passive: false });
  // The phone turned: its sides are elsewhere.
  new ResizeObserver(() => show()).observe(box);
  return box;
}
