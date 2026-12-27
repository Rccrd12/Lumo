// The mouse the AI wears while it uses the computer, drawn as computer.rs
// arrow_pixels draws it on the PC: for the wardrobe's buttons, and for the PC's
// screen on another device, whose picture leaves the mouse out.

import type { ComputerCursor } from "../character/wardrobe";

/** Its picture is a square of this many units, and it points here from its top left corner. */
export const CURSOR_GRID = 32;
export const CURSOR_TIP = 4.2;

/** Claude's arrow, a rounded kite. */
const KITE: [number, number][] = [[4.2, 4.2], [22.6, 11.4], [15.05, 15.05], [11.4, 22.6]];

function kite(ctx: CanvasRenderingContext2D, fill: string | CanvasGradient, width: number) {
  ctx.beginPath();
  KITE.forEach(([x, y], i) => (i ? ctx.lineTo(x, y) : ctx.moveTo(x, y)));
  ctx.closePath();
  ctx.fillStyle = fill;
  ctx.strokeStyle = fill;
  ctx.lineWidth = width;
  ctx.lineJoin = "round";
  ctx.fill();
  ctx.stroke();
}

/** `cursor` in its grid, from where `ctx` is. */
export function drawCursor(ctx: CanvasRenderingContext2D, cursor: ComputerCursor) {
  if (cursor === "lucciola") {
    const glow = ctx.createRadialGradient(17, 17, 0, 17, 17, 6);
    glow.addColorStop(0, "rgba(255,224,158,0.8)");
    glow.addColorStop(1, "rgba(255,224,158,0)");
    ctx.fillStyle = glow;
    ctx.fillRect(10, 10, 14, 14);
    kite(ctx, "#1a1412", 4.66);
    const body = ctx.createLinearGradient(4, 4, 18, 18);
    body.addColorStop(0, "#fff6d8");
    body.addColorStop(1, "#f3d98a");
    kite(ctx, body, 1.64);
  } else {
    kite(ctx, "#ffffff", 5.36);
    kite(ctx, "#1a1412", 2.56);
  }
}
