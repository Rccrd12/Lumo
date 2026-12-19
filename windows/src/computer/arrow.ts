// The agent's arrow, a rounded kite on a 32-pixel grid (computer.rs
// arrow_pixels): drawn on the overlay where the agent's mouse is, beside the
// user's own, and on the wardrobe's buttons.

/** The dark arrow with a white edge, or Lucciola's butter one with a light in its tail. */
export type ArrowLook = "direct" | "lucciola";

/** The kite's corners on its 32-pixel grid: the tip, the right wing, the notch, the bottom wing. */
const KITE: [number, number][] = [[4.2, 4.2], [22.6, 11.4], [15.05, 15.05], [11.4, 22.6]];

/** Where the tip is on the grid: the point the arrow shows. */
export const ARROW_TIP = 4.2;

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

/** The arrow in the grid's units, at the context's origin (the caller scales it). */
export function drawArrow(ctx: CanvasRenderingContext2D, look: ArrowLook) {
  if (look === "lucciola") {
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
