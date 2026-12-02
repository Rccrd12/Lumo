// Island window: placement on the chosen display, the two window sizes
// (full panel / invisible wake strip), click-through and the cursor poll.
//
// There is no notch on a PC, so the island is a black shape drawn at the top
// centre of the main display inside a borderless, transparent, always-on-top
// window that never takes focus.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, Monitor, PhysicalPosition, PhysicalSize, WebviewWindow};

use crate::platform::{self, cursor_physical, left_button_down};

/// Logical size of the full window — the largest island view (Settings, 450
/// high) with the gap and the room around it.
pub const PANEL_W: f64 = 720.0;
pub const PANEL_H: f64 = 480.0;
/// Between the island and the edge of the screen it is docked to, in page pixels.
pub const EDGE_GAP: f64 = 10.0;

/// The gap Settings → Island → Distance from the edge asks for, in page
/// pixels (src/core/layout.ts edgeGap): "light" is the usual one; "medium" is
/// just past the 14 px hover margin, so the cursor crosses the edge above the
/// island without opening it.
pub fn edge_gap_of(name: &str) -> f64 {
    match name {
        "none" => 0.0,
        "medium" => 18.0,
        "wide" => 28.0,
        _ => EDGE_GAP,
    }
}

/// The gap of the island placed last (apply_geometry), for what reads it
/// between two placements: the anchor, a drop near an edge.
static GAP_BITS: AtomicU64 = AtomicU64::new(0x4024_0000_0000_0000); // 10.0

pub fn edge_gap() -> f64 {
    f64::from_bits(GAP_BITS.load(Ordering::Relaxed))
}
/// Logical size of the invisible strip that wakes the island when it is hidden:
/// as long as the closed island at its usual width (src/core/layout.ts COMPACT_W).
pub const STRIP_W: f64 = 288.0;

/// The closed island's width Settings → Island → Closed island width asks
/// for, in page pixels (src/core/layout.ts compactWidth): the wake strip is as
/// long.
pub fn compact_width_of(name: &str) -> f64 {
    match name {
        "narrower" => 216.0,
        "narrow" => 144.0,
        "lumo" => 72.0,
        _ => STRIP_W,
    }
}
pub const STRIP_H: f64 = 6.0;

pub const WINDOW_LABEL: &str = "island";

/// How big the island is drawn, as a zoom of the whole page: 1 is its design
/// size. A little bigger by default, since a PC's screen sits further away.
pub const DEFAULT_ZOOM: f64 = 1.15;
const MIN_ZOOM: f64 = 0.8;
const MAX_ZOOM: f64 = 1.6;

/// The zoom in effect, for the cursor poll and the input region.
static ZOOM_BITS: AtomicU64 = AtomicU64::new(DEFAULT_ZOOM.to_bits());

pub fn clamp_zoom(zoom: f64) -> f64 {
    if zoom.is_finite() { zoom.clamp(MIN_ZOOM, MAX_ZOOM) } else { DEFAULT_ZOOM }
}

pub fn zoom() -> f64 {
    f64::from_bits(ZOOM_BITS.load(Ordering::Relaxed))
}

/// Which edge of the display the island hangs from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Dock {
    #[default]
    Top,
    Bottom,
    Left,
    Right,
}

impl Dock {
    pub fn parse(s: &str) -> Self {
        match s {
            "bottom" => Dock::Bottom,
            "left" => Dock::Left,
            "right" => Dock::Right,
            _ => Dock::Top,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Dock::Top => "top",
            Dock::Bottom => "bottom",
            Dock::Left => "left",
            Dock::Right => "right",
        }
    }

    /// On a side the closed island stands upright.
    fn upright(self) -> bool {
        matches!(self, Dock::Left | Dock::Right)
    }
}

/// How big the island is and where the user put it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub zoom: f64,
    pub dock: Dock,
    /// From the middle of that edge, along it, in logical pixels.
    pub offset: f64,
    /// Floating: how far the window is from that edge (top or bottom only),
    /// in logical pixels. 0 = docked against it.
    pub float: f64,
    /// The open island's width, and the height the user gave it (0 = each
    /// view's own), in page pixels.
    pub width: f64,
    pub height: f64,
    /// Room the window keeps on each side of the open island (on the top and
    /// bottom edges), in page pixels: the window is wider by it on both sides,
    /// so the island stays centred and the home has room to be wider than the
    /// island's width (src/core/layout.ts homeWidth).
    pub beside: f64,
    /// Between the island and its edge of the screen, in page pixels (edge_gap_of).
    pub gap: f64,
    /// The closed island's width, so the wake strip's length, in page pixels (compact_width_of).
    pub strip: f64,
}

impl Placement {
    /// Where the island is and the room its window keeps: as wide and as tall
    /// as the largest size any view was given, so going from one view to
    /// another never has to resize the window (the cursor poll lets the mouse
    /// through around the island, whatever the window's size).
    pub fn of(s: &crate::settings::Settings) -> Self {
        let (width, height) = largest_size(s);
        let height = if s.chat_browser { height.max(BROWSER_H) } else { height };
        Self {
            zoom: s.island_zoom,
            dock: Dock::parse(&s.island_dock),
            offset: s.island_offset,
            float: s.island_float.max(0.0),
            width,
            height,
            beside: BESIDE_ROOM,
            gap: edge_gap_of(&s.island_edge_gap),
            strip: compact_width_of(&s.island_compact_width),
        }
    }
}

/// The views whose size is kept on its own (src/core/layout.ts sizeSlot): the
/// chat and a Gemini Live call share "chat", every other view has its own. Not
/// the drop zone and the upload, which keep their own 640 × 176 whatever was
/// dragged, as the launch greeting keeps its 640 × 150.
const SIZE_SLOTS: &[&str] = &[
    "home", "chat", "tools", "settings", "overview", "approval", "question", "error", "finished", "note",
    "recap", "wardrobe", "mail", "browser",
];

/// The slot a view's size is kept under, or `None` for a name that is not one.
pub fn size_slot(name: Option<&str>) -> Option<&'static str> {
    let name = name?;
    SIZE_SLOTS.iter().copied().find(|slot| *slot == name)
}

/// The size a slot was given, or the one every view shared before (and every
/// view without its own still takes).
pub fn size_of(s: &crate::settings::Settings, slot: Option<&str>) -> (f64, f64) {
    match slot.and_then(|slot| s.island_sizes.get(slot)) {
        Some(size) => (size.width, size.height),
        None => (s.island_width, s.island_height),
    }
}

/// The widest width and the tallest height kept, for the window.
fn largest_size(s: &crate::settings::Settings) -> (f64, f64) {
    let kept = SIZE_SLOTS.iter().filter_map(|slot| s.island_sizes.get(*slot)).map(|v| (v.width, v.height));
    std::iter::once((s.island_width, s.island_height))
        .chain(kept)
        .fold((f64::NAN, 0.0), |(w, h), (vw, vh)| (max_finite(w, vw), clamp_height(h).max(clamp_height(vh))))
}

fn max_finite(a: f64, b: f64) -> f64 {
    match (a.is_finite(), b.is_finite()) {
        (true, true) => a.max(b),
        (false, true) => b,
        _ => a,
    }
}

/// How wide the open island is by default.
pub const DEFAULT_WIDTH: f64 = 640.0;
const MIN_WIDTH: f64 = 560.0;
const MAX_WIDTH: f64 = 1200.0;
/// A height the user picked; 0 means each view keeps its own.
const MIN_HEIGHT: f64 = 160.0;
const MAX_HEIGHT: f64 = 640.0;
/// The agents' browser view's tallest by itself, a whole page at its width
/// (src/core/layout.ts BROWSER_VIEW_MAX_H): with Let agents browse the web on,
/// the window keeps room for it, past the height a user can pick.
const BROWSER_H: f64 = 720.0;
/// Room the window keeps around the island, for the hit margin and Lumo's glow.
const SIDE_ROOM: f64 = PANEL_W - DEFAULT_WIDTH;
const BOTTOM_ROOM: f64 = 20.0;

/// Room the window keeps on each side of the open island: what the live
/// activities and the Plan island took beside it before they became the
/// home's tiles and the chat's strip (280 wide, 12 away), kept so the window
/// and every view in it stay as they were.
const BESIDE_ROOM: f64 = 280.0 + 12.0;

/// The window grows in steps of this much, so a resize does not resize it at every pixel.
const PANEL_STEP: f64 = 40.0;

pub fn clamp_width(w: f64) -> f64 {
    clamp_width_to(w, MIN_WIDTH)
}

/// How narrow a view that asks for it lets a drag make the width: the new
/// look's home, which is wider than the width by 240 (src/core/layout.ts
/// NEW_LOOK_HOME_MIN_W). Every other view stays `MIN_WIDTH` wide at least,
/// whatever was kept.
const NARROWEST: f64 = 440.0;

/// The narrowest a drag may make the island: `MIN_WIDTH`, or what the view
/// asks for down to `NARROWEST`.
pub fn min_width_of(asked: Option<f64>) -> f64 {
    asked.filter(|m| m.is_finite()).map_or(MIN_WIDTH, |m| m.clamp(NARROWEST, MIN_WIDTH))
}

/// A width as kept, with `min` at its narrow end (`min_width_of`).
pub fn clamp_width_to(w: f64, min: f64) -> f64 {
    if w.is_finite() { w.clamp(min, MAX_WIDTH) } else { DEFAULT_WIDTH }
}

pub fn clamp_height(h: f64) -> f64 {
    if h.is_finite() && h > 0.0 { h.clamp(MIN_HEIGHT, MAX_HEIGHT) } else { 0.0 }
}

/// The height the window keeps room for: one picked, or the agents' browser's (BROWSER_H).
fn window_height(h: f64) -> f64 {
    if h.is_finite() && h > 0.0 { h.clamp(MIN_HEIGHT, MAX_HEIGHT.max(BROWSER_H)) } else { 0.0 }
}

fn finite(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

/// The window's logical size: the 720 × 320 panel, or more for a wider or
/// taller island. On a side the island is centred up and down, so it needs
/// room at both ends.
fn panel_size(p: Placement) -> (f64, f64) {
    let up = |v: f64| (v / PANEL_STEP).ceil() * PANEL_STEP;
    let ends = if p.dock.upright() { SIDE_ROOM } else { BOTTOM_ROOM + p.gap };
    // The same room on both sides keeps the island centred.
    let beside = if p.dock.upright() { 0.0 } else { 2.0 * finite(p.beside).max(0.0) };
    (
        PANEL_W.max(up(clamp_width(p.width) + SIDE_ROOM + beside)),
        PANEL_H.max(up(window_height(p.height) + ends)),
    )
}

/// The window's physical frame (x, y, width, height) in the display's usable
/// area `(ax, ay, aw, ah)`: the panel against its edge, moved along it by the
/// offset and kept whole, or the wake strip along that edge.
fn frame(area: (i32, i32, u32, u32), scale: f64, p: Placement, collapsed: bool) -> (i32, i32, u32, u32) {
    let (ax, ay, aw, ah) = (area.0 as f64, area.1 as f64, area.2 as f64, area.3 as f64);
    let z = clamp_zoom(p.zoom);
    let (lw, lh) = panel_size(p);
    let pw = (lw * z * scale).round().min(aw).max(1.0);
    let ph = (lh * z * scale).round().min(ah).max(1.0);
    let off = finite(p.offset) * scale;
    let along_x = (ax + (aw - pw) / 2.0 + off).clamp(ax, (ax + aw - pw).max(ax)).round();
    let along_y = (ay + (ah - ph) / 2.0 + off).clamp(ay, (ay + ah - ph).max(ay)).round();
    // A floating window stays on the display; the island inside it makes up
    // the difference (see `shift`).
    let lift = float_of(p) * scale;
    let (x, y) = match p.dock {
        Dock::Top => (along_x, (ay + lift).min(ay + ah - ph).max(ay).round()),
        Dock::Bottom => (along_x, (ay + ah - ph - lift).max(ay).round()),
        Dock::Left => (ax, along_y),
        Dock::Right => (ax + aw - pw, along_y),
    };
    if collapsed {
        let strip = if p.strip.is_finite() && p.strip > 0.0 { p.strip } else { STRIP_W };
        let long = (strip * z * scale).round().max(1.0);
        let thin = (STRIP_H * z * scale).round().max(1.0);
        // The strip is the piece of the edge the island went into
        // (`hide_edge`), right where it was and as long as the closed island:
        // moved along its edge, or floating, the edge nearest to it.
        let (cx, cy) = if float_of(p) > 0.0 {
            let (l, t, r, b) = floating_rect(area, scale, p);
            ((l + r) / 2.0, (t + b) / 2.0)
        } else {
            let (dx, dy) = shift(area, scale, p);
            let k = scale * z;
            (x + pw / 2.0 + dx * k, y + ph / 2.0 + dy * k)
        };
        let along = |centre: f64, start: f64, size: f64| (centre - long / 2.0).round().clamp(start, (start + size - long).max(start));
        let (sx, sy, sw, sh) = match hide_edge(area, scale, p) {
            Dock::Top => (along(cx, ax, aw), ay, long, thin),
            Dock::Bottom => (along(cx, ax, aw), ay + ah - thin, long, thin),
            Dock::Left => (ax, along(cy, ay, ah), thin, long),
            Dock::Right => (ax + aw - thin, along(cy, ay, ah), thin, long),
        };
        return (sx as i32, sy as i32, sw as u32, sh as u32);
    }
    // Floating, the window reaches the edge the island hides into, so the
    // page can close it all the way there (src/island/edge-close.ts); the
    // island is drawn where it floats in it (`shift`).
    if float_of(p) > 0.0 {
        let (r, b) = (x + pw, y + ph);
        let (x, y, r, b) = match hide_edge(area, scale, p) {
            Dock::Top => (x, ay, r, b),
            Dock::Bottom => (x, y, r, ay + ah),
            Dock::Left => (ax, y, r, b),
            Dock::Right => (x, y, ax + aw, b),
        };
        return (x as i32, y as i32, (r - x) as u32, (b - y) as u32);
    }
    (x as i32, y as i32, pw as u32, ph as u32)
}

/// The closed island floating off its edge, as a physical rectangle (left,
/// top, right, bottom): where the page draws it (`shift`), its gap away from
/// the ends of the display.
fn floating_rect(area: (i32, i32, u32, u32), scale: f64, p: Placement) -> (f64, f64, f64, f64) {
    let (ax, ay, aw, ah) = (area.0 as f64, area.1 as f64, area.2 as f64, area.3 as f64);
    let k = scale * clamp_zoom(p.zoom);
    let strip = if p.strip.is_finite() && p.strip > 0.0 { p.strip } else { STRIP_W };
    let (w, h) = (strip * k, NOTCH_PILL.1 * k);
    let gap = finite(p.gap).max(0.0) * k;
    let lift = float_of(p) * scale;
    let mid = ax + aw / 2.0 + finite(p.offset) * scale;
    let cx = if aw > w + 2.0 * gap { mid.clamp(ax + gap + w / 2.0, ax + aw - gap - w / 2.0) } else { ax + aw / 2.0 };
    let top = match p.dock {
        Dock::Bottom => ay + ah - lift - gap - h,
        _ => ay + lift + gap,
    };
    (cx - w / 2.0, top, cx + w / 2.0, top + h)
}

/// The edge the hidden island goes into: the one nearest to the closed
/// island, wherever it is (src/island/edge-close.ts closes it into it).
/// Docked, nothing is nearer than its own edge; floating, the nearest of the
/// four, its own on a tie.
pub fn hide_edge(area: (i32, i32, u32, u32), scale: f64, p: Placement) -> Dock {
    if float_of(p) <= 0.0 {
        return p.dock;
    }
    let island = floating_rect(area, scale, p);
    let nearest = nearest_edge(area, island);
    if gap_to(area, island, p.dock) <= gap_to(area, island, nearest) { p.dock } else { nearest }
}

fn float_of(p: Placement) -> f64 {
    if p.dock.upright() { 0.0 } else { finite(p.float).max(0.0) }
}

/// How far, in page pixels, the island is drawn from its usual place in the
/// window: where a floating island (or one floated near a corner) really is,
/// once the window was kept on the display.
pub fn shift(area: (i32, i32, u32, u32), scale: f64, p: Placement) -> (f64, f64) {
    shift_in(area, scale, p, frame(area, scale, p, false))
}

/// The same for a window that is not where `frame` puts it: one a grip made
/// bigger (`resize`), which keeps its place until the island next hides.
fn shift_in(area: (i32, i32, u32, u32), scale: f64, p: Placement, window: (i32, i32, u32, u32)) -> (f64, f64) {
    let (ax, ay, aw, ah) = (area.0 as f64, area.1 as f64, area.2 as f64, area.3 as f64);
    let (x, y, w, h) = window;
    let (x, y, w, h) = (x as f64, y as f64, w as f64, h as f64);
    let k = scale * clamp_zoom(p.zoom);
    let off = finite(p.offset) * scale;
    let lift = float_of(p) * scale;
    let tidy = |v: f64| if v.abs() < 0.5 { 0.0 } else { (v * 10.0).round() / 10.0 };
    match p.dock {
        Dock::Top => (tidy((ax + aw / 2.0 + off - (x + w / 2.0)) / k), tidy((ay + lift - y) / k)),
        Dock::Bottom => (tidy((ax + aw / 2.0 + off - (x + w / 2.0)) / k), tidy((ay + ah - lift - (y + h)) / k)),
        Dock::Left | Dock::Right => (0.0, tidy((ay + ah / 2.0 + off - (y + h / 2.0)) / k)),
    }
}

/// Let go this close to an edge (logical pixels), the island docks to it;
/// further away it floats where it was left.
const SNAP_EDGE: f64 = 48.0;

/// An offset this far along its edge (logical pixels, either way) puts the
/// island in that end's corner: further than any display, so the window stops
/// against the end of the edge (`frame`) and the page draws the island against
/// it, its own gap away (src/island/island.ts anchoredRect). Whatever its
/// width, closed or open, it keeps to the corner: it grows away from it.
pub const CORNER: f64 = 100_000.0;

/// Let go close to a corner (near the top or the bottom and near a side, as
/// close as `landing` counts), the island docks to the top or bottom edge, in
/// that corner: the dock and the offset it keeps (±`CORNER`).
fn corner(area: (i32, i32, u32, u32), scale: f64, zoom: f64, island: (f64, f64, f64, f64)) -> Option<(Dock, f64)> {
    let (ax, ay, aw, ah) = (area.0 as f64, area.1 as f64, area.2 as f64, area.3 as f64);
    let (l, t, r, b) = island;
    let near = |gap: f64| gap / scale < SNAP_EDGE + edge_gap() * zoom;
    let (top, bottom, left, right) = (t - ay, ay + ah - b, l - ax, ax + aw - r);
    let dock = match (near(top), near(bottom)) {
        (true, true) => if top <= bottom { Dock::Top } else { Dock::Bottom },
        (true, false) => Dock::Top,
        (false, true) => Dock::Bottom,
        (false, false) => return None,
    };
    match (near(left), near(right)) {
        (true, true) => None,
        (true, false) => Some((dock, -CORNER)),
        (false, true) => Some((dock, CORNER)),
        (false, false) => None,
    }
}

/// Where a let-go island goes, given as a physical rectangle (left, top,
/// right, bottom): against an edge it is close to, or floating where it is,
/// growing down in the upper half of the display and up in the lower half.
fn landing(area: (i32, i32, u32, u32), scale: f64, zoom: f64, island: (f64, f64, f64, f64)) -> (Dock, f64) {
    let (ay, ah) = (area.1 as f64, area.3 as f64);
    let (_, t, _, b) = island;
    let dock = nearest_edge(area, island);
    let (ax, aw) = (area.0 as f64, area.2 as f64);
    let gap = match dock {
        Dock::Top => t - ay,
        Dock::Bottom => ay + ah - b,
        Dock::Left => island.0 - ax,
        Dock::Right => ax + aw - island.2,
    };
    // The island keeps a gap from its edge, so "close" counts from there.
    if gap / scale < SNAP_EDGE + edge_gap() * zoom {
        return (dock, 0.0);
    }
    let gap_px = edge_gap() * zoom * scale;
    if (t + b) / 2.0 < ay + ah / 2.0 {
        (Dock::Top, ((t - ay - gap_px) / scale).round().max(0.0))
    } else {
        (Dock::Bottom, ((ay + ah - b - gap_px) / scale).round().max(0.0))
    }
}

/// The edge of the area nearest to the island, given as a physical rectangle
/// (left, top, right, bottom): where a dropped island goes. An island still
/// touching its edge stays on it, however it was grabbed.
fn nearest_edge(area: (i32, i32, u32, u32), island: (f64, f64, f64, f64)) -> Dock {
    let gaps = [Dock::Top, Dock::Bottom, Dock::Left, Dock::Right].map(|d| (gap_to(area, island, d), d));
    gaps.iter().fold(gaps[0], |best, g| if g.0 < best.0 { *g } else { best }).1
}

/// How far the island, a physical rectangle (left, top, right, bottom), is from `edge` of the area.
fn gap_to(area: (i32, i32, u32, u32), island: (f64, f64, f64, f64), edge: Dock) -> f64 {
    let (ax, ay, aw, ah) = (area.0 as f64, area.1 as f64, area.2 as f64, area.3 as f64);
    let (l, t, r, b) = island;
    match edge {
        Dock::Top => t - ay,
        Dock::Bottom => ay + ah - b,
        Dock::Left => l - ax,
        Dock::Right => ax + aw - r,
    }
}

/// Where along `dock` an island whose centre is at the physical point `centre`
/// sits, in logical pixels from the middle of the edge. Close to the middle it
/// snaps to it.
fn offset_along(area: (i32, i32, u32, u32), scale: f64, dock: Dock, centre: (f64, f64)) -> f64 {
    let (ax, ay, aw, ah) = (area.0 as f64, area.1 as f64, area.2 as f64, area.3 as f64);
    let (pos, mid, len) = if dock.upright() {
        (centre.1, ay + ah / 2.0, ah)
    } else {
        (centre.0, ax + aw / 2.0, aw)
    };
    let off = (pos - mid) / scale;
    let snap = (len / scale * SNAP_FRACTION).max(SNAP_MIN);
    if off.abs() < snap { 0.0 } else { off.round() }
}

/// Dropped this close to the middle of an edge (a share of its length, at
/// least SNAP_MIN logical px), the island centres itself.
const SNAP_FRACTION: f64 = 0.1;
const SNAP_MIN: f64 = 80.0;

/// A docked island's offset, kept on the display: its centre no further than
/// the end of its edge. The window stays whole on the display (`frame`), and
/// the island is drawn off its middle to be where it was let go (`shift`):
/// once the window was kept whole, the island stopped hundreds of pixels
/// short of the corner, the window being far wider than the island.
fn docked_offset(area: (i32, i32, u32, u32), scale: f64, dock: Dock, offset: f64) -> f64 {
    let len = if dock.upright() { area.3 } else { area.2 } as f64;
    let half = (len / scale / 2.0).floor();
    finite(offset).clamp(-half, half)
}

/// Margin around the island that still counts as "on the island", in logical px.
/// Generous, because a click must never be swallowed.
const HIT_MARGIN: f64 = 14.0;

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct CursorPayload {
    pub x: f64,
    pub y: f64,
    /// A window is being moved or sized (platform::window_moving): the cursor
    /// passing over the island is carrying it, so it does not open the island
    /// (src/island/window-move.ts).
    pub window_moving: bool,
}

/// The island shape in window-logical coordinates, pushed by the front end.
/// The poll thread owns the click-through decision so it lands in the same 16 ms
/// tick as the cursor read — an IPC round trip here loses clicks.
#[derive(Clone, Copy, Default)]
pub struct IslandRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Wakes / parks the cursor poll thread so a hidden island costs literally nothing.
pub struct PollGate {
    active: Mutex<bool>,
    cv: Condvar,
    pub collapsed: AtomicBool,
    pub rect: Mutex<IslandRect>,
    /// Mirrors the window flag so we only call into the OS when it changes.
    ignoring: AtomicBool,
}

impl PollGate {
    pub fn new() -> Self {
        Self {
            active: Mutex::new(false),
            cv: Condvar::new(),
            collapsed: AtomicBool::new(true),
            rect: Mutex::new(IslandRect::default()),
            ignoring: AtomicBool::new(false),
        }
    }

    /// The island lets the mouse through right now (the cursor is off its shape).
    pub fn lets_mouse_through(&self) -> bool {
        self.ignoring.load(Ordering::Relaxed)
    }

    pub fn set_rect(&self, rect: IslandRect) {
        *self.rect.lock().unwrap() = rect;
    }

    /// Forces the next poll tick to re-apply the flag (after a window resize).
    pub fn forget_ignore_state(&self) {
        self.ignoring.store(false, Ordering::Relaxed);
    }

    pub fn set_active(&self, on: bool) {
        let mut guard = self.active.lock().unwrap();
        *guard = on;
        self.cv.notify_all();
    }

    pub(crate) fn wait_until_active(&self) {
        let mut guard = self.active.lock().unwrap();
        while !*guard {
            guard = self.cv.wait(guard).unwrap();
        }
    }

    pub(crate) fn is_active(&self) -> bool {
        *self.active.lock().unwrap()
    }

    /// Runs `f` only while the poll is on, holding the lock `set_active` takes:
    /// a tick that read the cursor before the island hid can no longer make
    /// the window click-through after the wake strip was told to take the mouse.
    fn while_active(&self, f: impl FnOnce()) {
        let guard = self.active.lock().unwrap();
        if *guard {
            f();
        }
    }
}

pub fn window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(WINDOW_LABEL)
}

fn monitor_contains(m: &Monitor, x: f64, y: f64) -> bool {
    let p = m.position();
    let s = m.size();
    x >= p.x as f64
        && x < (p.x + s.width as i32) as f64
        && y >= p.y as f64
        && y < (p.y + s.height as i32) as f64
}

/// A display's logical origin, the key `at:<x>,<y>` preferences are matched on.
/// Names are no good for that: two monitors of the same model share one.
fn logical_origin(m: &Monitor) -> (i32, i32) {
    let scale = m.scale_factor();
    let p = m.position();
    ((p.x as f64 / scale).round() as i32, (p.y as f64 / scale).round() as i32)
}

/// One entry of the "Island lives on" list in Settings.
#[derive(Serialize, Clone)]
pub struct MonitorChoice {
    pub key: String,
    pub label: String,
}

pub fn monitor_choices(app: &AppHandle) -> Vec<MonitorChoice> {
    let Ok(monitors) = app.available_monitors() else { return Vec::new() };
    let ids: Vec<DisplayId> = monitors.iter().map(describe).collect();
    let primary = app.primary_monitor().ok().flatten().map(|p| describe(&p));
    let main = primary.and_then(|p| ids.iter().position(|d| *d == p));
    let labels = display_labels(&ids, main);
    ids.iter().zip(labels).map(|(d, label)| MonitorChoice { key: d.key(), label }).collect()
}

/// Where a display sits next to the main one, for its label.
fn side_of(d: &DisplayId, main: &DisplayId) -> &'static str {
    let (cx, cy) = (d.x * 2 + d.w - main.x * 2 - main.w, d.y * 2 + d.h - main.y * 2 - main.h);
    if cx.abs() >= cy.abs() {
        if cx < 0 { crate::i18n::n_("{display} · on the left") } else { crate::i18n::n_("{display} · on the right") }
    } else if cy < 0 {
        crate::i18n::n_("{display} · above")
    } else {
        crate::i18n::n_("{display} · below")
    }
}

/// "Display 2 — 1440×900 · on the left": numbered from left to right, the
/// main one said so, the others placed next to it. The system's own names
/// (`\\.\DISPLAY5` on Windows) mean nothing to people.
fn display_labels(ids: &[DisplayId], main: Option<usize>) -> Vec<String> {
    let mut order: Vec<usize> = (0..ids.len()).collect();
    order.sort_by_key(|&i| (ids[i].x, ids[i].y));
    let mut out = vec![String::new(); ids.len()];
    for (n, &i) in order.iter().enumerate() {
        let d = &ids[i];
        let display = crate::i18n::tf(
            "Display {n} — {width}×{height}",
            &[("n", &(n + 1).to_string()), ("width", &d.w.to_string()), ("height", &d.h.to_string())],
        );
        out[i] = match main {
            _ if ids.len() == 1 => display,
            Some(m) if m == i => crate::i18n::tf("{display} · main", &[("display", &display)]),
            Some(m) => crate::i18n::tf(side_of(d, &ids[m]), &[("display", &display)]),
            None => display,
        };
    }
    out
}

/// What a display is remembered by: its logical origin, plus its name and
/// logical size, so it is still found after the layout is rearranged or the
/// resolution changes (Tauri has no stable ID for a display).
#[derive(Debug, Clone, PartialEq)]
struct DisplayId {
    name: String,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

impl DisplayId {
    /// `at:<x>,<y>` stays first, so a preference saved before still matches.
    fn key(&self) -> String {
        format!("at:{},{}|{}|{}x{}", self.x, self.y, self.name.replace('|', " "), self.w, self.h)
    }
}

fn describe(m: &Monitor) -> DisplayId {
    let (x, y) = logical_origin(m);
    let scale = m.scale_factor();
    let s = m.size();
    DisplayId {
        name: m.name().cloned().unwrap_or_else(|| "Display".into()),
        x,
        y,
        w: (s.width as f64 / scale).round() as i32,
        h: (s.height as f64 / scale).round() as i32,
    }
}

/// Which display a saved `at:` preference points at, best match first: same
/// place and name; the same name and size elsewhere (layout rearranged); the
/// same name alone when unique (resolution changed); the same place. None
/// means unplugged, and the caller falls back to the primary display.
fn pick_display(pref: &str, displays: &[DisplayId]) -> Option<usize> {
    let rest = pref.strip_prefix("at:")?;
    let mut parts = rest.split('|');
    let (x, y) = parts.next()?.split_once(',')?;
    let (x, y) = (x.trim().parse::<i32>().ok()?, y.trim().parse::<i32>().ok()?);
    let name = parts.next();
    let size = parts.next().and_then(|s| {
        let (w, h) = s.split_once('x')?;
        Some((w.parse::<i32>().ok()?, h.parse::<i32>().ok()?))
    });
    let at = |d: &DisplayId| d.x == x && d.y == y;
    if let Some(name) = name {
        if let Some(i) = displays.iter().position(|d| at(d) && d.name == name) {
            return Some(i);
        }
        if let Some((w, h)) = size {
            if let Some(i) = displays.iter().position(|d| d.name == name && d.w == w && d.h == h) {
                return Some(i);
            }
        }
        let mut same_name = displays.iter().enumerate().filter(|(_, d)| d.name == name);
        if let (Some((i, _)), None) = (same_name.next(), same_name.next()) {
            return Some(i);
        }
    }
    displays.iter().position(at)
}

/// The display the island lives on: a chosen one, the primary one, or the one
/// under the cursor.
fn target_monitor(app: &AppHandle, pref: &str) -> Option<Monitor> {
    let monitors = app.available_monitors().ok()?;
    let ids: Vec<DisplayId> = monitors.iter().map(describe).collect();
    if let Some(i) = pick_display(pref, &ids) {
        return Some(monitors[i].clone());
    }
    if pref == "cursor" {
        if let Some((cx, cy)) = cursor_physical() {
            if let Some(m) = monitors.iter().find(|m| monitor_contains(m, cx, cy)) {
                return Some(m.clone());
            }
        }
    }
    app.primary_monitor()
        .ok()
        .flatten()
        .or_else(|| monitors.into_iter().next())
}

#[cfg(test)]
mod display_tests {
    #[test]
    fn a_hidden_island_never_has_its_wake_strip_made_click_through() {
        let gate = PollGate::new();
        let mut ran = false;
        gate.while_active(|| ran = true);
        assert!(!ran, "the poll is parked: the strip keeps taking the mouse");
        gate.set_active(true);
        gate.while_active(|| ran = true);
        assert!(ran);
    }

    use super::*;

    fn d(name: &str, x: i32, y: i32, w: i32, h: i32) -> DisplayId {
        DisplayId { name: name.into(), x, y, w, h }
    }

    #[test]
    fn a_display_is_found_again_after_changes() {
        let dell = d("DELL U2720Q", 1920, 0, 2560, 1440);
        let lap = d("eDP-1", 0, 0, 1920, 1200);
        let key = dell.key();
        assert_eq!(pick_display(&key, &[lap.clone(), dell.clone()]), Some(1));
        // Rearranged: the Dell moved to the left of the laptop.
        let moved = [d("eDP-1", 2560, 0, 1920, 1200), d("DELL U2720Q", 0, 0, 2560, 1440)];
        assert_eq!(pick_display(&key, &moved), Some(1));
        // Resolution changed, still the only Dell.
        let rescaled = [lap.clone(), d("DELL U2720Q", 1920, 0, 1920, 1080)];
        assert_eq!(pick_display(&key, &rescaled), Some(1));
        // Unplugged: nothing, so the caller falls back to the primary display.
        assert_eq!(pick_display(&key, std::slice::from_ref(&lap)), None);
    }

    #[test]
    fn two_identical_monitors_are_told_apart_by_place() {
        let a = d("LG 27UL500", 0, 0, 1920, 1080);
        let b = d("LG 27UL500", 1920, 0, 1920, 1080);
        assert_eq!(pick_display(&b.key(), &[a.clone(), b.clone()]), Some(1));
        assert_eq!(pick_display(&a.key(), &[a, b]), Some(0));
    }

    #[test]
    fn preferences_saved_before_still_match() {
        let lap = d("eDP-1", 0, 0, 1920, 1200);
        let ext = d("HDMI-1", 1920, 0, 1920, 1080);
        assert_eq!(pick_display("at:1920,0", &[lap.clone(), ext.clone()]), Some(1));
        assert_eq!(pick_display("primary", &[lap, ext]), None);
        assert_eq!(pick_display("at:nonsense", &[]), None);
    }
}

fn display_of(m: &Monitor) -> (i32, i32, u32, u32) {
    let (p, s) = (m.position(), m.size());
    (p.x, p.y, s.width, s.height)
}

/// The part of a display the island may use: the work area, so it never hides
/// under the taskbar.
fn area_of(m: &Monitor) -> (i32, i32, u32, u32) {
    let r = m.work_area();
    if r.size.width == 0 || r.size.height == 0 {
        return display_of(m);
    }
    (r.position.x, r.position.y, r.size.width, r.size.height)
}

/// A size dragged from one of the island's grips, as the page hears it.
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct SizePayload {
    width: f64,
    height: f64,
    /// The view's slot the size is kept under (`size_slot`), or none for the shared size.
    slot: Option<String>,
    /// How far the window's top left corner moved since the drag began, in
    /// page pixels: only against the end of the display (`grown_frame`). The
    /// page keeps the island where it was on the screen meanwhile.
    moved_x: f64,
    moved_y: f64,
}

/// The size a grip dragged by `d` page pixels gives. `fx` and `fy` say how
/// the grip moves the size: 2 for a side whose opposite side follows it (the
/// island stays centred), 1 or −1 for a free edge, 0 when it leaves that size
/// alone. `height` is the height drawn when the drag started; `room` is how
/// much the display allows, in page pixels. `min` is the narrowest width
/// (`min_width_of`).
fn resized(p: Placement, min: f64, f: (f64, f64), height: f64, d: (f64, f64), room: (f64, f64)) -> Placement {
    let mut next = p;
    if f.0 != 0.0 {
        let max = (room.0 - SIDE_ROOM).clamp(MIN_WIDTH, MAX_WIDTH);
        next.width = (clamp_width_to(p.width, min) + f.0 * d.0).clamp(min, max).round();
    }
    if f.1 != 0.0 {
        let ends = if p.dock.upright() { SIDE_ROOM } else { BOTTOM_ROOM + p.gap };
        let max = (room.1 - ends).clamp(MIN_HEIGHT, MAX_HEIGHT);
        next.height = (height + f.1 * d.1).clamp(MIN_HEIGHT, max).round();
    }
    next
}

/// Resizes the island with the mouse while the left button is held on one of
/// its grips (see `resized`). The page hears each new size (`island-resize`)
/// and springs to it, keeping the island where it was on the screen. The
/// window only grows meanwhile, so the island is never cut, toward the right
/// and the bottom (`grown_frame`), and keeps that room once the button is let
/// go: it is fitted again when the island next hides (set_collapsed), where
/// nobody sees it move. The page then hears where the island is drawn in it
/// (`island-resize-end`). Returns the size it ended at. Needs the cursor poll
/// (Windows): elsewhere it returns at once. `min` is the narrowest width
/// (`min_width_of`). `start` holds the size of the view being resized,
/// `window_now` the room the window keeps already (every view's largest size,
/// `Placement::of`), `slot` that view's slot.
#[allow(clippy::too_many_arguments)]
pub fn resize(
    app: &AppHandle,
    pref: &str,
    start: Placement,
    window_now: Placement,
    min: f64,
    f: (f64, f64),
    height: f64,
    slot: Option<&str>,
) -> Option<Placement> {
    let win = window(app)?;
    let m = target_monitor(app, pref)?;
    let area = area_of(&m);
    let scale = m.scale_factor();
    let k = scale * clamp_zoom(start.zoom);
    let (sx, sy) = cursor_physical()?;
    let f = (finite(f.0).clamp(-2.0, 2.0), finite(f.1).clamp(-2.0, 2.0));
    let room = (area.2 as f64 / k, area.3 as f64 / k);
    let height = if height.is_finite() && height > 0.0 { height } else { MIN_HEIGHT };
    // Where the window is now, which is not always where `frame` puts it: a
    // drag before this one may have made it bigger.
    let origin = win.outer_position().ok()?;
    let size = win.outer_size().ok()?;
    let mut now = (origin.x, origin.y, size.width, size.height);
    let start_at = (origin.x, origin.y);
    let mut p = start;
    // The largest size reached: the window keeps room for it until the end.
    let mut room_for = window_now;
    while left_button_down() {
        std::thread::sleep(Duration::from_millis(8));
        let Some((cx, cy)) = cursor_physical() else { break };
        let next = resized(start, min, f, height, ((cx - sx) / k, (cy - sy) / k), room);
        if next == p {
            continue;
        }
        p = next;
        let grown = Placement {
            width: clamp_width(room_for.width).max(clamp_width(p.width)),
            height: window_height(room_for.height).max(clamp_height(p.height)),
            ..p
        };
        if grown != room_for {
            room_for = grown;
            let (_, _, w, h) = frame(area, scale, room_for, false);
            let next = grown_frame(area, now, (w, h));
            if next != now {
                now = next;
                platform::set_frame(&win, now);
            }
        }
        let _ = app.emit_to(
            WINDOW_LABEL,
            "island-resize",
            SizePayload {
                width: clamp_width_to(p.width, min),
                height: p.height,
                slot: slot.map(str::to_string),
                moved_x: (now.0 - start_at.0) as f64 / k,
                moved_y: (now.1 - start_at.1) as f64 / k,
            },
        );
    }
    // Where the island is drawn in the window as it now is: where the page
    // kept it, so nothing moves when it goes back to placing it itself.
    let (x, y) = shift_in(area, scale, p, now);
    let _ = app.emit_to(WINDOW_LABEL, "island-resize-end", ShiftPayload { x, y, edge: hide_edge(area, scale, p) });
    Some(p)
}

/// Whether the window, as it is, holds the panel `placement` needs: a size
/// put back with a double click on a grip often fits in the room a drag left
/// it, and the window then stays where it is under the island.
pub fn window_holds(app: &AppHandle, pref: &str, placement: Placement) -> bool {
    let (Some(win), Some(m)) = (window(app), target_monitor(app, pref)) else { return false };
    let (_, _, w, h) = frame(area_of(&m), m.scale_factor(), placement, false);
    win.outer_size().is_ok_and(|size| size.width >= w && size.height >= h)
}

/// The page hears where a dropped island is going before the window moves.
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct DockPayload {
    dock: Dock,
    offset: f64,
    float: f64,
    shift_x: f64,
    shift_y: f64,
    /// The edge it hides into there (`hide_edge`).
    edge: Dock,
    /// When the window starts its spring (ms since 1970): the page starts
    /// the island's at the same moment (dock-ease.ts).
    start_at: f64,
}

/// Between the drop and the start of both springs: time for the page to hear
/// of it first, so the window and the island start together.
const DOCK_LEAD: Duration = Duration::from_millis(50);

/// Where the island is drawn in its window (see `shift`), and the edge it
/// hides into (`hide_edge`), for the page.
#[derive(Serialize, Clone, Copy)]
#[serde(rename_all = "camelCase")]
pub struct ShiftPayload {
    pub x: f64,
    pub y: f64,
    pub edge: Dock,
}

fn shift_payload(area: (i32, i32, u32, u32), scale: f64, p: Placement) -> ShiftPayload {
    let (x, y) = shift(area, scale, p);
    ShiftPayload { x, y, edge: hide_edge(area, scale, p) }
}

/// Where a grip drag makes the window grow to `need` (physical width and
/// height), from the frame it has `now` (x, y, width, height): to the right
/// and down, so its top left corner, and the page drawn from it, stay where
/// they are on the screen. Windows shows the page as it was drawn for a frame
/// or two after the window moves: moving it made the island jump back at each
/// step, and at the release, when it went back to its size. Against the right
/// or bottom end of the display it moves only as much as it must. Never
/// smaller than it is.
fn grown_frame(area: (i32, i32, u32, u32), now: (i32, i32, u32, u32), need: (u32, u32)) -> (i32, i32, u32, u32) {
    let (ax, ay, aw, ah) = area;
    let w = now.2.max(need.0).min(aw);
    let h = now.3.max(need.1).min(ah);
    let x = now.0.min(ax + aw as i32 - w as i32).max(ax);
    let y = now.1.min(ay + ah as i32 - h as i32).max(ay);
    (x, y, w, h)
}

/// One axis of a damped spring, for the window's bounce into place.
#[derive(Clone, Copy)]
struct Axis {
    x: f64,
    v: f64,
}

impl Axis {
    /// Semi-implicit Euler, in steps of at most 1/240 s as the page's springs
    /// (src/core/anim.ts), so a frame of any length moves it the same way.
    fn step(&mut self, target: f64, dt: f64) {
        let omega = 2.0 * std::f64::consts::PI / BOUNCE_RESPONSE;
        let dt = finite(dt).clamp(0.0, 1.0);
        let steps = (dt * 240.0).ceil().max(1.0);
        let h = dt / steps;
        for _ in 0..steps as u32 {
            let a = -omega * omega * (self.x - target) - 2.0 * BOUNCE_DAMPING * omega * self.v;
            self.v += a * h;
            self.x += self.v * h;
        }
    }

    fn settled(&self, target: f64) -> bool {
        (self.x - target).abs() < 0.5 && self.v.abs() < 20.0
    }
}

/// How the island settles into place: a spring of this period (s) and damping
/// ratio — just under 1, so it eases in with the faintest overshoot instead of
/// a bounce, and lands where it was let go when it floats. The page eases the
/// island inside its window with the same spring (dock-ease.ts).
const BOUNCE_RESPONSE: f64 = 0.36;
const BOUNCE_DAMPING: f64 = 0.75;
/// How quickly the dragged island catches up with the mouse (s): a few
/// milliseconds, so it stays under the cursor (it used to trail 45 ms behind,
/// and stopped short of where it was let go).
const FOLLOW: f64 = 0.01;

/// Where a dragged island ended: its edge, the offset along it, and the
/// display it was dropped on (its Settings key) when that changed.
pub struct Dropped {
    pub placement: Placement,
    pub screen: Option<String>,
}

/// Moves the island with the mouse while the left button is held — a drag
/// from its top, or Alt + drag anywhere on it. It follows the mouse, one move
/// per frame of the display; let go, it goes to the nearest edge of the
/// display it is on (upright on a side), snaps to the middle of that edge when
/// close to it, and bounces into place. `rect` is the island as last drawn, in
/// page pixels. Needs the cursor poll (Windows): elsewhere it returns at once.
pub fn drag(app: &AppHandle, pref: &str, start: Placement, rect: IslandRect) -> Option<Dropped> {
    let win = window(app)?;
    // A new drag takes over from a bounce still under way.
    let generation = DRAGS.fetch_add(1, Ordering::SeqCst) + 1;
    let (sx, sy) = cursor_physical()?;
    let origin = win.outer_position().ok()?;
    let (ox, oy) = (origin.x as f64, origin.y as f64);
    let (mut x, mut y) = (ox, oy);
    let mut shown = (origin.x, origin.y);
    let mut last = std::time::Instant::now();
    let (mut cx, mut cy) = (sx, sy);
    while left_button_down() {
        platform::wait_for_frame();
        let now = std::time::Instant::now();
        let dt = now.duration_since(last).as_secs_f64();
        last = now;
        if let Some(c) = cursor_physical() {
            (cx, cy) = c;
        }
        let pull = 1.0 - (-dt / FOLLOW).exp();
        x += (ox + cx - sx - x) * pull;
        y += (oy + cy - sy - y) * pull;
        let at = (x.round() as i32, y.round() as i32);
        if at != shown {
            let _ = win.set_position(PhysicalPosition::new(at.0, at.1));
            shown = at;
        }
    }

    // The display under the mouse, and its edge nearest to it.
    let monitors = app.available_monitors().ok()?;
    let m = monitors
        .iter()
        .find(|m| monitor_contains(m, cx, cy))
        .cloned()
        .or_else(|| target_monitor(app, pref))?;
    let current = target_monitor(app, pref);
    let screen = match &current {
        Some(c) if describe(c) == describe(&m) => None,
        _ => Some(describe(&m).key()),
    };
    let area = area_of(&m);
    let scale = m.scale_factor();
    let k = scale * clamp_zoom(start.zoom);

    // The island on screen where the mouse let it go (it may still be a
    // pixel or two behind): docked to an edge it is close to, or floating
    // there.
    let (rw, rh) = if rect.w > 0.0 { (rect.w, rect.h) } else { (NOTCH_PILL.0, NOTCH_PILL.1) };
    let (left, top) = (ox + cx - sx + rect.x * k, oy + cy - sy + rect.y * k);
    let island = (left, top, left + rw * k, top + rh * k);
    let centre = (left + rw * k / 2.0, top + rh * k / 2.0);
    let p = match corner(area, scale, clamp_zoom(start.zoom), island) {
        // Close to a corner: docked in it.
        Some((dock, offset)) => Placement { dock, float: 0.0, offset, ..start },
        None => {
            let (dock, float) = landing(area, scale, clamp_zoom(start.zoom), island);
            let offset = if float > 0.0 {
                // Floating, it stays exactly where it was let go, even near a corner.
                let mid = area.0 as f64 + area.2 as f64 / 2.0;
                ((centre.0 - mid) / scale).round()
            } else {
                // Docked, it goes as far along its edge as it was let go.
                docked_offset(area, scale, dock, offset_along(area, scale, dock, centre))
            };
            Placement { dock, float, offset, ..start }
        }
    };
    let moved = shift(area, scale, p);
    let begin = std::time::Instant::now() + DOCK_LEAD;
    let start_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| (d + DOCK_LEAD).as_secs_f64() * 1000.0)
        .unwrap_or(0.0);
    let _ = app.emit_to(
        WINDOW_LABEL,
        "island-dock",
        DockPayload { dock: p.dock, offset: p.offset, float: p.float, shift_x: moved.0, shift_y: moved.1, edge: hide_edge(area, scale, p), start_at },
    );

    // The window springs from where it is to its place, never jumping: the
    // page re-anchors the island in its new panel (another edge, another
    // shift) and eases it there from where it was drawn, with the same spring
    // started at the same moment (dock-ease.ts), so on screen the two make
    // one move. The window used to jump at once by the island's move in the
    // panel, while the page was still drawing it at the old place: for a
    // frame or two the island stood in the wrong spot, then snapped back.
    let (tx, ty, tw, th) = frame(area, scale, p, false);
    let mut ax = Axis { x, v: 0.0 };
    let mut ay = Axis { x: y, v: 0.0 };
    // Resized (another edge, another display) from its top-left corner, which
    // keeps where the page draws the island on screen (island.ts follows the
    // new size). The same size is not set again.
    let resized = win.inner_size().ok().is_none_or(|s| (s.width, s.height) != (tw, th));
    if resized {
        let _ = win.set_size(PhysicalSize::new(tw, th));
    }
    let mut last = begin;
    while std::time::Instant::now().saturating_duration_since(begin) < Duration::from_millis(1500) {
        if DRAGS.load(Ordering::SeqCst) != generation {
            // Picked up again mid-bounce: that drag places it now.
            return None;
        }
        let now = std::time::Instant::now();
        if now < begin {
            platform::wait_for_frame();
            continue;
        }
        let dt = now.saturating_duration_since(last).as_secs_f64();
        last = now;
        ax.step(tx as f64, dt);
        ay.step(ty as f64, dt);
        let at = (ax.x.round() as i32, ay.x.round() as i32);
        if at != shown {
            let _ = win.set_position(PhysicalPosition::new(at.0, at.1));
            shown = at;
        }
        if ax.settled(tx as f64) && ay.settled(ty as f64) {
            break;
        }
        platform::wait_for_frame();
    }
    if shown != (tx, ty) {
        let _ = win.set_position(PhysicalPosition::new(tx, ty));
    }
    // Dropped on a display of another scale, the window was resized on the
    // way: back to the size worked out for that display.
    if resized || screen.is_some() {
        let _ = win.set_size(PhysicalSize::new(tw, th));
        let _ = win.set_position(PhysicalPosition::new(tx, ty));
    }
    Some(Dropped { placement: p, screen })
}

/// Counts drags, so a bounce knows when a newer drag has taken the window.
static DRAGS: AtomicU64 = AtomicU64::new(0);

/// The closed island, in page pixels, when no shape was pushed yet.
const NOTCH_PILL: (f64, f64) = (288.0, 32.0);

/// Where the island is drawn in its window now, for the page's first draw.
pub fn current_shift(app: &AppHandle, pref: &str, placement: Placement) -> ShiftPayload {
    target_monitor(app, pref)
        .map(|m| shift_payload(area_of(&m), m.scale_factor(), placement))
        .unwrap_or(ShiftPayload { x: 0.0, y: 0.0, edge: placement.dock })
}

/// Places and sizes the window. `collapsed` picks the wake strip instead of the panel.
pub fn apply_geometry(app: &AppHandle, pref: &str, placement: Placement, collapsed: bool) {
    let Some(win) = window(app) else { return };
    let Some(m) = target_monitor(app, pref) else { return };

    let scale = m.scale_factor();
    let zoom = clamp_zoom(placement.zoom);
    ZOOM_BITS.store(zoom.to_bits(), Ordering::Relaxed);
    GAP_BITS.store(placement.gap.to_bits(), Ordering::Relaxed);
    let area = area_of(&m);
    let (x, y, pw, ph) = frame(area, scale, placement, collapsed);
    let _ = app.emit_to(WINDOW_LABEL, "island-shift", shift_payload(area, scale, placement));

    let _ = win.set_size(PhysicalSize::new(pw, ph));
    let _ = win.set_position(PhysicalPosition::new(x, y));
    // Moving across displays of different scales makes Windows resize the
    // window to its suggested rectangle, which can also move it: re-assert the
    // physical size, then the place.
    let _ = win.set_size(PhysicalSize::new(pw, ph));
    let _ = win.set_position(PhysicalPosition::new(x, y));
    // The page keeps its 720 × 320 layout; the webview draws it bigger.
    let _ = win.set_zoom(zoom);
    let _ = win.set_always_on_top(true);
    platform::raise_topmost(&win);
}

/// Another app came to the front (platform::watch_foreground): the island, its
/// wake strip included, goes back above it, even when it is always on top
/// too. Claude's hand (computer.rs) goes last, so it stays above the island.
pub fn keep_on_top(app: &AppHandle) {
    for label in [WINDOW_LABEL, crate::computer::OVERLAY] {
        let Some(win) = app.get_webview_window(label) else { continue };
        platform::raise_topmost(&win);
    }
}

/// Programs whose capture overlay the island stays under (platform::capturing),
/// by executable name without `.exe`: Windows' Snipping Tool (Win+Shift+S,
/// Print Screen; ScreenClippingHost on Windows 10) and the common ones people
/// install.
const CAPTURE_TOOLS: [&str; 13] = [
    "SnippingTool",
    "ScreenClippingHost",
    "ShareX",
    "Greenshot",
    "Lightshot",
    "SnagitCapture",
    "Snagit32",
    "PicPick",
    "flameshot",
    "Snipaste",
    "FSCapture",
    "Screenpresso",
    // PowerToys' Text Extractor (Win+Shift+T): a whole-screen overlay too.
    "PowerToys.PowerOCR",
];

pub fn is_capture_tool(exe: &str) -> bool {
    CAPTURE_TOOLS.iter().any(|tool| tool.eq_ignore_ascii_case(exe))
}

/// Windows' own capture: every always-on-top window it shows belongs to a
/// capture or a recording (the overlay, its toolbar, the recording bar), so
/// the island stays under each. The others also keep always-on-top windows
/// that are no capture (an image pinned to the screen, Snagit's capture
/// widget): theirs count only while one of them covers a whole display.
pub fn capture_is_any_window(exe: &str) -> bool {
    ["SnippingTool", "ScreenClippingHost"].iter().any(|tool| tool.eq_ignore_ascii_case(exe))
}

/// A window's rectangle (left, top, right, bottom) covers a display's whole:
/// a capture's overlay, not a window on it.
pub fn covers_display(window: (i32, i32, i32, i32), display: (i32, i32, i32, i32)) -> bool {
    display.2 > display.0
        && display.3 > display.1
        && window.0 <= display.0
        && window.1 <= display.1
        && window.2 >= display.2
        && window.3 >= display.3
}

/// One always-on-top window, as `capture_floor` sees it: its program, whether
/// it is on screen (visible, not cloaked), whether it covers a whole display.
pub struct TopWindow {
    pub hwnd: isize,
    pub pid: u32,
    pub on_screen: bool,
    pub whole_display: bool,
}

/// The window the island goes right under while a capture is open: the lowest
/// of the capture's windows in the always-on-top windows (`band`, front to
/// back), from `overlay` (the capture's window Lumo found) down. Its windows
/// are those on screen of the same program, every one for Windows' own tool
/// (`any_window`), the whole-display ones of another. The Snipping Tool shows
/// one overlay per display and only one of them is in front: the island goes
/// under all of them, not only under the one in front, else on any other
/// display it stays above that display's overlay.
pub fn capture_floor(band: &[TopWindow], overlay: isize, any_window: bool) -> isize {
    let Some(at) = band.iter().position(|w| w.hwnd == overlay) else { return overlay };
    let pid = band[at].pid;
    band[at + 1..]
        .iter()
        .rfind(|w| w.pid == pid && w.on_screen && (any_window || w.whole_display))
        .map_or(overlay, |w| w.hwnd)
}

/// A screen capture came to the front (platform::capturing): the island goes
/// right under its overlay, even if it climbed above it a moment before (the
/// tool brought a window of its own to the front first, or the event of the
/// window before came late). Claude's hand goes last, so it stays above the
/// island, as in `keep_on_top`.
pub fn stay_under(app: &AppHandle, overlay: isize) {
    for label in [WINDOW_LABEL, crate::computer::OVERLAY] {
        let Some(win) = app.get_webview_window(label) else { continue };
        platform::place_under(&win, overlay);
    }
}

#[cfg(test)]
mod placement_tests {
    use super::*;

    const FHD: (i32, i32, u32, u32) = (0, 0, 1920, 1080);
    const HOME: Placement = Placement { zoom: 1.0, dock: Dock::Top, offset: 0.0, float: 0.0, width: DEFAULT_WIDTH, height: 0.0, beside: 0.0, gap: EDGE_GAP, strip: STRIP_W };

    #[test]
    fn screen_capture_tools_are_known_by_their_program() {
        for exe in [
            "SnippingTool", "ScreenClippingHost", "sharex", "Greenshot", "PicPick", "SnagitCapture", "Snipaste", "FSCapture",
            "Screenpresso", "PowerToys.PowerOCR",
        ] {
            assert!(is_capture_tool(exe), "{exe}");
        }
        // Not a video player, a game overlay, the taskbar, PowerToys itself, or a name it only contains.
        for exe in ["vlc", "Discord", "explorer", "ShareXHelper", "PowerToys", "Snipaste2", ""] {
            assert!(!is_capture_tool(exe), "{exe}");
        }
    }

    /// The always-on-top windows measured on a PC with two displays, front to
    /// back, 400 ms after Print Screen, with the island added where it was
    /// put under the overlay in front: the taskbar's helpers, the Snipping
    /// Tool's overlay of the main display (in front), the island, the
    /// overlay of the other display (where the island is), the tool's root
    /// window over both (cloaked, never on screen).
    fn two_displays() -> Vec<TopWindow> {
        let w = |hwnd, pid, on_screen, whole_display| TopWindow { hwnd, pid, on_screen, whole_display };
        vec![
            w(1312754, 4, false, false),
            w(1640572, 4, false, false),
            w(8456192, 77, true, true),
            w(555, 9, true, false),
            w(1707640, 77, true, true),
            w(2101002, 77, false, true),
        ]
    }

    #[test]
    fn the_island_goes_under_every_display_overlay_not_only_the_one_in_front() {
        assert_eq!(capture_floor(&two_displays(), 8456192, true), 1707640);
        // Found from below too (the cursor poll finds the one above the island).
        assert_eq!(capture_floor(&two_displays(), 1707640, true), 1707640);
    }

    #[test]
    fn under_a_capture_s_toolbar_the_island_goes_under_its_overlay() {
        let w = |hwnd, pid, on_screen, whole_display| TopWindow { hwnd, pid, on_screen, whole_display };
        // ShareX: toolbar in front, its overlay under it, an image it pinned
        // elsewhere (no capture), another program's window, the island.
        let band = vec![w(1, 5, true, false), w(2, 5, true, true), w(3, 5, true, false), w(4, 6, true, true), w(9, 7, true, false)];
        assert_eq!(capture_floor(&band, 1, false), 2);
        // Windows' own tool: its every window on top is the capture's.
        assert_eq!(capture_floor(&band, 1, true), 3);
        // A window Lumo no longer finds among them: right under it, as before.
        assert_eq!(capture_floor(&band, 42, true), 42);
        // Only one window: under it.
        assert_eq!(capture_floor(&band[..1], 1, true), 1);
    }

    #[test]
    fn only_windows_own_capture_counts_every_window_on_top() {
        assert!(capture_is_any_window("SnippingTool"));
        assert!(capture_is_any_window("screenclippinghost"));
        // An image pinned to the screen by ShareX or Snipaste is no capture.
        for exe in ["ShareX", "Snipaste", "SnagitCapture", "Greenshot", ""] {
            assert!(!capture_is_any_window(exe), "{exe}");
        }
    }

    #[test]
    fn an_overlay_covers_a_whole_display_and_a_pinned_image_does_not() {
        let fhd = (0, 0, 1920, 1080);
        assert!(covers_display(fhd, fhd));
        // ShareX's overlay spans every display, the one on the left included.
        assert!(covers_display((-2560, -200, 1920, 1440), fhd));
        assert!(covers_display((-2560, -200, 1920, 1440), (-2560, 0, 0, 1440)));
        // A pinned image, a toolbar, a window one pixel short, a display it misses.
        assert!(!covers_display((100, 100, 600, 400), fhd));
        assert!(!covers_display((760, 0, 1160, 60), fhd));
        assert!(!covers_display((0, 0, 1920, 1079), fhd));
        assert!(!covers_display(fhd, (1920, 0, 4480, 1440)));
        // No display (an empty rectangle) is covered by nothing.
        assert!(!covers_display(fhd, (0, 0, 0, 0)));
    }

    #[test]
    fn the_distance_from_the_edge_is_none_medium_or_wide() {
        assert_eq!(edge_gap_of("none"), 0.0);
        assert_eq!(edge_gap_of("light"), EDGE_GAP);
        assert_eq!(edge_gap_of("anything else"), EDGE_GAP);
        assert!(edge_gap_of("medium") > HIT_MARGIN, "the cursor passes above it");
        assert_eq!(edge_gap_of("wide"), 28.0);
        // A wider gap leaves the island its room: the window is never shorter.
        let tall = Placement { height: 600.0, ..HOME };
        assert!(panel_size(Placement { gap: 28.0, ..tall }).1 >= panel_size(tall).1);
    }

    #[test]
    fn a_narrower_closed_island_has_a_shorter_wake_strip() {
        assert_eq!(compact_width_of("normal"), STRIP_W);
        assert_eq!(compact_width_of("anything else"), STRIP_W);
        let narrow = Placement { strip: compact_width_of("narrow"), ..HOME };
        assert_eq!(frame(FHD, 1.0, narrow, true), (888, 0, 144, 6));
        // Only the strip: the window the open island is drawn in stays as it was.
        assert_eq!(frame(FHD, 1.0, narrow, false), frame(FHD, 1.0, HOME, false));
        assert_eq!(frame(FHD, 1.0, Placement { strip: compact_width_of("lumo"), ..HOME }, true), (924, 0, 72, 6));
    }

    #[test]
    fn home_is_the_top_centre_and_the_zoom_grows_the_window() {
        assert_eq!(frame(FHD, 1.0, HOME, false), (600, 0, 720, 480));
        assert_eq!(frame(FHD, 1.0, Placement { zoom: 1.5, ..HOME }, false), (420, 0, 1080, 720));
        assert_eq!(frame(FHD, 2.0, HOME, false), (240, 0, 1440, 960));
        // The wake strip sits at the top of where the panel is.
        assert_eq!(frame(FHD, 1.0, HOME, true), (816, 0, 288, 6));
        // Silly zooms are brought back into range.
        assert_eq!(frame(FHD, 1.0, Placement { zoom: f64::NAN, ..HOME }, false).2, (720.0 * DEFAULT_ZOOM).round() as u32);
        assert_eq!(frame(FHD, 1.0, Placement { zoom: 9.0, ..HOME }, false).2, (720.0 * MAX_ZOOM) as u32);
    }

    #[test]
    fn each_edge_holds_the_panel_and_its_wake_strip() {
        // A taskbar 40 px high at the bottom: the work area stops above it.
        let work = (0, 0, 1920, 1040);
        let at = |dock, offset| Placement { dock, offset, ..HOME };
        assert_eq!(frame(work, 1.0, at(Dock::Bottom, 0.0), false), (600, 560, 720, 480));
        assert_eq!(frame(work, 1.0, at(Dock::Bottom, 0.0), true), (816, 1034, 288, 6));
        // On a side the panel is centred up and down, and the strip stands upright.
        assert_eq!(frame(work, 1.0, at(Dock::Left, 0.0), false), (0, 280, 720, 480));
        assert_eq!(frame(work, 1.0, at(Dock::Left, 0.0), true), (0, 376, 6, 288));
        assert_eq!(frame(work, 1.0, at(Dock::Right, -100.0), false), (1200, 180, 720, 480));
        assert_eq!(frame(work, 1.0, at(Dock::Right, -100.0), true), (1914, 276, 6, 288));
        // Moved along its edge, it stays whole on the display.
        assert_eq!(frame(work, 1.0, at(Dock::Top, -300.0), false), (300, 0, 720, 480));
        assert_eq!(frame(work, 1.0, at(Dock::Top, 5000.0), false), (1200, 0, 720, 480));
        assert_eq!(frame(work, 1.0, at(Dock::Left, -5000.0), false), (0, 0, 720, 480));
        // A second display to the right, at 150 %.
        let right = (1920, 0, 2560, 1440);
        assert_eq!(frame(right, 1.5, at(Dock::Top, 100.0), false), (1920 + 740 + 150, 0, 1080, 720));
    }

    #[test]
    fn a_dropped_island_goes_to_the_nearest_edge() {
        let pill = |x: f64, y: f64| (x, y, x + 288.0, y + 32.0);
        assert_eq!(nearest_edge(FHD, pill(800.0, 100.0)), Dock::Top);
        assert_eq!(nearest_edge(FHD, pill(800.0, 1000.0)), Dock::Bottom);
        assert_eq!(nearest_edge(FHD, pill(30.0, 500.0)), Dock::Left);
        assert_eq!(nearest_edge(FHD, pill(1600.0, 300.0)), Dock::Right);
        // An open island on the left, nudged up and grabbed far from the edge,
        // still touches the left edge: it stays there.
        assert_eq!(nearest_edge(FHD, (0.0, 200.0, 640.0, 360.0)), Dock::Left);
    }

    #[test]
    fn near_the_middle_of_an_edge_it_centres_itself() {
        // 10 % of 1920 is 192 px: closer than that is the middle.
        assert_eq!(offset_along(FHD, 1.0, Dock::Top, (960.0 + 150.0, 10.0)), 0.0);
        assert_eq!(offset_along(FHD, 1.0, Dock::Top, (960.0 - 400.0, 10.0)), -400.0);
        // Along a side it is the height that counts, in logical pixels.
        assert_eq!(offset_along(FHD, 2.0, Dock::Left, (5.0, 540.0 + 90.0)), 0.0);
        assert_eq!(offset_along(FHD, 2.0, Dock::Left, (5.0, 540.0 + 400.0)), 200.0);
        // Docked, it is remembered where it was let go, kept on the display.
        assert_eq!(docked_offset(FHD, 1.0, Dock::Top, 820.0), 820.0);
        assert_eq!(docked_offset(FHD, 1.0, Dock::Top, 5000.0), 960.0);
        assert_eq!(docked_offset(FHD, 2.0, Dock::Left, -5000.0), -270.0);
    }

    #[test]
    fn a_grip_grows_the_window_without_moving_its_corner() {
        // 720 wide at the top centre: 1100 wide, it grows to the right only…
        let now = frame(FHD, 1.0, HOME, false);
        assert_eq!(now, (600, 0, 720, 480));
        assert_eq!(grown_frame(FHD, now, (1100, 480)), (600, 0, 1100, 480));
        // …and down, never smaller than it is.
        assert_eq!(grown_frame(FHD, now, (640, 600)), (600, 0, 720, 600));
        // Against the right end of the display it moves only as much as it must…
        assert_eq!(grown_frame(FHD, now, (1500, 480)), (420, 0, 1500, 480));
        // …and at the bottom (an island on the bottom edge) it grows up.
        assert_eq!(grown_frame(FHD, (600, 600, 720, 480), (720, 600)), (600, 480, 720, 600));
        // Never bigger than the display.
        assert_eq!(grown_frame(FHD, now, (4000, 4000)), (0, 0, 1920, 1080));
    }

    #[test]
    fn the_island_stays_where_it_was_in_a_window_grown_to_the_right() {
        // Centred on the display: in a window grown 380 px to the right, it is
        // drawn 190 px left of the window's middle, where it was.
        assert_eq!(shift_in(FHD, 1.0, HOME, (600, 0, 1100, 480)), (-190.0, 0.0));
        // The window where `frame` puts it: as shift says.
        let far = Placement { offset: 820.0, ..HOME };
        assert_eq!(shift_in(FHD, 1.0, far, frame(FHD, 1.0, far, false)), shift(FHD, 1.0, far));
        // At a scale of 1.5 and a zoom of 1.15, in page pixels.
        let zoomed = Placement { zoom: 1.15, ..HOME };
        let (x, y, w, h) = frame(FHD, 1.5, zoomed, false);
        let (dx, dy) = shift_in(FHD, 1.5, zoomed, (x, y, w + 345, h));
        assert_eq!((dx, dy), (-100.0, 0.0));
    }

    #[test]
    fn docked_it_goes_all_the_way_along_its_edge() {
        // The window stops against the end of the edge (it used to stop the
        // island there too, 340 px short of the corner at 640 wide)…
        let far = Placement { offset: 820.0, ..HOME };
        assert_eq!(frame(FHD, 1.0, far, false), (1200, 0, 720, 480));
        // …and the island is drawn off the window's middle, where it was let go.
        assert_eq!(shift(FHD, 1.0, far), (220.0, 0.0));
        // On a side too, along the height.
        let low = Placement { offset: 400.0, dock: Dock::Left, ..HOME };
        assert_eq!(frame(FHD, 1.0, low, false), (0, 600, 720, 480));
        assert_eq!(shift(FHD, 1.0, low), (0.0, 100.0));
    }

    #[test]
    fn let_go_near_a_corner_it_docks_in_it() {
        let pill = |x: f64, y: f64| (x, y, x + 288.0, y + 32.0);
        // Near the top and near a side: in that corner of the top edge.
        assert_eq!(corner(FHD, 1.0, 1.0, pill(1920.0 - 288.0 - 30.0, 20.0)), Some((Dock::Top, CORNER)));
        assert_eq!(corner(FHD, 1.0, 1.0, pill(5.0, 5.0)), Some((Dock::Top, -CORNER)));
        // Dragged past the side, it still counts.
        assert_eq!(corner(FHD, 1.0, 1.0, pill(1800.0, -10.0)), Some((Dock::Top, CORNER)));
        // At the bottom, it docks to the bottom edge.
        assert_eq!(corner(FHD, 1.0, 1.0, pill(10.0, 1080.0 - 32.0 - 20.0)), Some((Dock::Bottom, -CORNER)));
        // An open island grabbed at the corner, as wide as it is.
        assert_eq!(corner(FHD, 1.0, 1.0, (1920.0 - 640.0 - 12.0, 8.0, 1908.0, 308.0)), Some((Dock::Top, CORNER)));
        // Near one edge only, or neither: not a corner.
        assert_eq!(corner(FHD, 1.0, 1.0, pill(800.0, 10.0)), None);
        assert_eq!(corner(FHD, 1.0, 1.0, pill(1920.0 - 290.0, 500.0)), None);
        assert_eq!(corner(FHD, 1.0, 1.0, pill(800.0, 500.0)), None);
        assert_eq!(corner(FHD, 1.0, 1.0, pill(1920.0 - 288.0 - 100.0, 20.0)), None);
        // At 150 % the distances are logical pixels: 60 px is 40.
        assert_eq!(corner(FHD, 1.5, 1.0, pill(1920.0 - 288.0 - 60.0, 60.0)), Some((Dock::Top, CORNER)));
    }

    #[test]
    fn in_a_corner_the_window_and_the_strip_stand_at_the_end_of_the_edge() {
        let right = Placement { offset: CORNER, ..HOME };
        let left = Placement { offset: -CORNER, ..HOME };
        assert_eq!(frame(FHD, 1.0, right, false), (1200, 0, 720, 480));
        assert_eq!(frame(FHD, 1.0, left, false), (0, 0, 720, 480));
        // The island is drawn further than the window goes: the page keeps it
        // against the window's end, closed or open (island.ts anchoredRect).
        assert!(shift(FHD, 1.0, right).0 > 1920.0);
        assert!(shift(FHD, 1.0, left).0 < -1920.0);
        // Hidden, the wake strip is the piece of edge in that corner.
        assert_eq!(frame(FHD, 1.0, right, true), (1920 - 288, 0, 288, 6));
        assert_eq!(frame(FHD, 1.0, left, true), (0, 0, 288, 6));
        let bottom = Placement { dock: Dock::Bottom, ..right };
        assert_eq!(frame(FHD, 1.0, bottom, false), (1200, 600, 720, 480));
        assert_eq!(frame(FHD, 1.0, bottom, true), (1920 - 288, 1074, 288, 6));
        // With no gap from the edge it is the same corner.
        assert_eq!(frame(FHD, 1.0, Placement { gap: 0.0, ..right }, true), (1920 - 288, 0, 288, 6));
    }

    #[test]
    fn let_go_near_an_edge_it_docks_elsewhere_it_floats() {
        let pill = |x: f64, y: f64| (x, y, x + 288.0, y + 32.0);
        // Within 48 px of the gap: docked, against that edge.
        assert_eq!(landing(FHD, 1.0, 1.0, pill(800.0, 40.0)), (Dock::Top, 0.0));
        assert_eq!(landing(FHD, 1.0, 1.0, pill(20.0, 500.0)), (Dock::Left, 0.0));
        assert_eq!(landing(FHD, 1.0, 1.0, pill(800.0, 1080.0 - 32.0 - 50.0)), (Dock::Bottom, 0.0));
        // Further out: floating, from the top in the upper half…
        assert_eq!(landing(FHD, 1.0, 1.0, pill(800.0, 300.0)), (Dock::Top, 290.0));
        // …from the bottom in the lower half, growing upwards.
        assert_eq!(landing(FHD, 1.0, 1.0, pill(800.0, 700.0)), (Dock::Bottom, 1080.0 - 732.0 - 10.0));
        // At 150 % the distances are logical pixels.
        assert_eq!(landing(FHD, 1.5, 1.0, pill(800.0, 300.0)), (Dock::Top, 190.0));
    }

    #[test]
    fn a_floating_island_stays_where_it_was_left() {
        let float = |offset, float| Placement { offset, float, ..HOME };
        // The window reaches up to the top, the edge it hides into, and the
        // island is drawn as low in it as it floats.
        assert_eq!(frame(FHD, 1.0, float(0.0, 200.0), false), (600, 0, 720, 680));
        assert_eq!(shift(FHD, 1.0, float(0.0, 200.0)), (0.0, 200.0));
        // Low down the window stops at the bottom of the display, and the island
        // is drawn lower in it.
        assert_eq!(frame(FHD, 1.0, float(0.0, 700.0), false).1, 600);
        assert_eq!(shift(FHD, 1.0, float(0.0, 700.0)), (0.0, 100.0));
        // Near a corner, it is drawn off the window's middle.
        assert_eq!(shift(FHD, 1.0, float(-900.0, 200.0)), (-300.0, 0.0));
        // Growing up from the bottom edge, the window down to it.
        let up = Placement { dock: Dock::Bottom, float: 300.0, ..HOME };
        assert_eq!(frame(FHD, 1.0, up, false), (600, 300, 720, 780));
        assert_eq!(shift(FHD, 1.0, up), (0.0, -300.0));
        // Hidden, it slips into the edge nearest to it, right where it was.
        assert_eq!(frame(FHD, 1.0, float(0.0, 200.0), true), (816, 0, 288, 6));
        // Moved to a side of its edge, the strip is the piece of edge above it.
        assert_eq!(frame(FHD, 1.0, Placement { offset: 500.0, ..HOME }, true), (1316, 0, 288, 6));
        // Up against a side, it goes into that side, beside itself.
        assert_eq!(frame(FHD, 1.0, float(-900.0, 200.0), true), (0, 82, 6, 288));
        // Docked on a side, there is nothing to float.
        assert_eq!(frame(FHD, 1.0, Placement { dock: Dock::Left, float: 300.0, ..HOME }, false), (0, 300, 720, 480));
    }

    #[test]
    fn a_hidden_island_goes_into_the_edge_nearest_to_it() {
        let float = |offset, float| Placement { offset, float, ..HOME };
        // Docked, into its own edge, even in a corner.
        assert_eq!(hide_edge(FHD, 1.0, HOME), Dock::Top);
        assert_eq!(hide_edge(FHD, 1.0, Placement { dock: Dock::Left, offset: -CORNER, ..HOME }), Dock::Left);
        assert_eq!(hide_edge(FHD, 1.0, Placement { dock: Dock::Bottom, offset: CORNER, ..HOME }), Dock::Bottom);
        // Floating, the nearest of the four.
        assert_eq!(hide_edge(FHD, 1.0, float(0.0, 200.0)), Dock::Top);
        assert_eq!(hide_edge(FHD, 1.0, float(-700.0, 200.0)), Dock::Left);
        assert_eq!(hide_edge(FHD, 1.0, float(700.0, 300.0)), Dock::Right);
        assert_eq!(hide_edge(FHD, 1.0, Placement { dock: Dock::Bottom, float: 100.0, ..HOME }), Dock::Bottom);
        // As near its own edge as a side: its own.
        assert_eq!(hide_edge(FHD, 1.0, float(-756.0, 50.0)), Dock::Top);
        // The window reaches that side, the island drawn where it floats; the
        // strip stands upright on it, beside the island.
        let left = float(-700.0, 200.0);
        assert_eq!(frame(FHD, 1.0, left, false), (0, 200, 720, 480));
        assert_eq!(shift(FHD, 1.0, left), (-100.0, 0.0));
        assert_eq!(frame(FHD, 1.0, left, true), (0, 82, 6, 288));
        let right = float(700.0, 300.0);
        assert_eq!(frame(FHD, 1.0, right, false), (1200, 300, 720, 480));
        assert_eq!(frame(FHD, 1.0, right, true), (1914, 182, 6, 288));
        // At 150 % with the island zoomed, the same in physical pixels.
        let big = Placement { zoom: 1.5, ..float(0.0, 200.0) };
        assert_eq!(frame(FHD, 1.5, big, true), (636, 0, 648, 14));
        assert_eq!(frame(FHD, 1.5, big, false).1, 0);
    }

    #[test]
    fn a_wider_or_taller_island_grows_the_window_round_its_place() {
        // 900 + 80 of room, rounded up to the next 40.
        assert_eq!(frame(FHD, 1.0, Placement { width: 900.0, ..HOME }, false), (460, 0, 1000, 480));
        // 500 + 20 of room + the 10 px gap, rounded up to the next 40.
        assert_eq!(frame(FHD, 1.0, Placement { height: 500.0, ..HOME }, false), (600, 0, 720, 560));
        // On a side the height needs room at both ends.
        assert_eq!(frame(FHD, 1.0, Placement { height: 500.0, dock: Dock::Left, ..HOME }, false), (0, 240, 720, 600));
        // Nothing narrower than the panel, and never more than the display.
        assert_eq!(frame(FHD, 1.0, Placement { width: 100.0, ..HOME }, false).2, 720);
        // The room kept beside it (BESIDE_ROOM): on both sides, the island still
        // centred; 640 + 80 + 2 × 292, rounded up to the next 40. None on a side.
        assert_eq!(frame(FHD, 1.0, Placement { beside: BESIDE_ROOM, ..HOME }, false), (300, 0, 1320, 480));
        assert_eq!(frame(FHD, 1.0, Placement { beside: BESIDE_ROOM, dock: Dock::Left, ..HOME }, false).2, 720);
        assert_eq!(Placement::of(&crate::settings::Settings::default()).beside, BESIDE_ROOM);
        assert_eq!(frame(FHD, 1.6, Placement { width: 1200.0, height: 640.0, ..HOME }, false), (0, 0, 1920, 1080));
        assert_eq!(frame(FHD, 1.0, Placement { width: f64::NAN, height: f64::NAN, offset: f64::NAN, ..HOME }, false), (600, 0, 720, 480));
    }

    #[test]
    fn a_grip_moves_the_size_it_holds_and_stops_at_the_limits() {
        let room = (1920.0, 1080.0);
        // A side whose opposite follows: 30 px out is 60 px wider.
        assert_eq!(resized(HOME, MIN_WIDTH, (2.0, 0.0), 300.0, (30.0, 0.0), room).width, 700.0);
        // A left grip: moving left (negative) widens.
        assert_eq!(resized(HOME, MIN_WIDTH, (-2.0, 0.0), 300.0, (-30.0, 0.0), room).width, 700.0);
        assert_eq!(resized(HOME, MIN_WIDTH, (2.0, 0.0), 300.0, (-500.0, 0.0), room).width, MIN_WIDTH);
        assert_eq!(resized(HOME, MIN_WIDTH, (2.0, 0.0), 300.0, (5000.0, 0.0), room).width, MAX_WIDTH);
        // A small display keeps the island inside it.
        assert_eq!(resized(HOME, MIN_WIDTH, (2.0, 0.0), 300.0, (5000.0, 0.0), (1000.0, 700.0)).width, 920.0);
        // The bottom starts from the height drawn and leaves the width alone.
        let tall = resized(HOME, MIN_WIDTH, (0.0, 1.0), 280.0, (400.0, 50.0), room);
        assert_eq!((tall.width, tall.height), (DEFAULT_WIDTH, 330.0));
        assert_eq!(resized(HOME, MIN_WIDTH, (0.0, 1.0), 280.0, (0.0, 900.0), (1920.0, 500.0)).height, 470.0);
        // A corner does both.
        let both = resized(HOME, MIN_WIDTH, (2.0, 1.0), 160.0, (20.0, 40.0), room);
        assert_eq!((both.width, both.height), (680.0, 200.0));
        // Never shorter than the smallest view.
        assert_eq!(resized(HOME, MIN_WIDTH, (0.0, 1.0), 160.0, (0.0, -100.0), room).height, MIN_HEIGHT);
    }

    #[test]
    fn each_view_keeps_its_own_size_and_the_window_has_room_for_the_largest() {
        use crate::settings::{Settings, ViewSize};
        let mut s = Settings { island_width: 700.0, island_height: 0.0, ..Settings::default() };
        // Before any view has a size of its own, every view takes the shared one.
        assert_eq!(size_of(&s, size_slot(Some("home"))), (700.0, 0.0));
        assert_eq!(size_of(&s, size_slot(Some("chat"))), (700.0, 0.0));
        // The chat made big leaves the home as it was.
        s.island_sizes.insert("chat".into(), ViewSize { width: 1100.0, height: 600.0 });
        s.island_sizes.insert("home".into(), ViewSize { width: 440.0, height: 0.0 });
        assert_eq!(size_of(&s, size_slot(Some("chat"))), (1100.0, 600.0));
        assert_eq!(size_of(&s, size_slot(Some("home"))), (440.0, 0.0));
        assert_eq!(size_of(&s, size_slot(Some("tools"))), (700.0, 0.0));
        // The window keeps room for the largest, so changing view never resizes it.
        let p = Placement::of(&s);
        assert_eq!((p.width, p.height), (1100.0, 600.0));
        // A name that is not a view's slot, from the page or the file, counts for nothing.
        assert_eq!(size_slot(Some("prompt")), None);
        // The drop zone and the upload keep their own 640 × 176: no size is kept for them.
        assert_eq!(size_slot(Some("upload")), None);
        assert_eq!(size_slot(Some("uploading")), None);
        assert_eq!(size_slot(Some("../x")), None);
        assert_eq!(size_slot(None), None);
        // Agents browsing the web: room for the browser view's whole page too, past a height a user picks.
        let browsing = Settings { chat_browser: true, ..s.clone() };
        assert_eq!(Placement::of(&browsing).height, BROWSER_H);
        assert!(panel_size(Placement::of(&browsing)).1 > panel_size(p).1);
        assert_eq!(clamp_height(BROWSER_H), MAX_HEIGHT, "never a height the grips give");
                s.island_sizes.insert("huge".into(), ViewSize { width: 5000.0, height: 5000.0 });
        s.island_sizes.insert("note".into(), ViewSize { width: f64::NAN, height: f64::INFINITY });
        let p = Placement::of(&s);
        assert_eq!((p.width, p.height), (1100.0, 600.0));
    }

    #[test]
    fn the_new_look_home_goes_narrower_and_the_other_views_do_not() {
        let room = (1920.0, 1080.0);
        let home = min_width_of(Some(440.0));
        assert_eq!(resized(HOME, home, (2.0, 0.0), 300.0, (-500.0, 0.0), room).width, 440.0);
        // A width kept that narrow is where the home's drag starts; anywhere else it is MIN_WIDTH.
        let narrow = Placement { width: 460.0, ..HOME };
        assert_eq!(resized(narrow, home, (2.0, 0.0), 300.0, (10.0, 0.0), room).width, 480.0);
        assert_eq!(resized(narrow, MIN_WIDTH, (2.0, 0.0), 300.0, (10.0, 0.0), room).width, MIN_WIDTH + 20.0);
        // Never narrower than NARROWEST, never wider than MIN_WIDTH at the narrow end; nothing asked is MIN_WIDTH.
        assert_eq!(min_width_of(Some(100.0)), NARROWEST);
        assert_eq!(min_width_of(Some(900.0)), MIN_WIDTH);
        assert_eq!(min_width_of(Some(f64::NAN)), MIN_WIDTH);
        assert_eq!(min_width_of(None), MIN_WIDTH);
        assert_eq!(clamp_width_to(460.0, home), 460.0);
        assert_eq!(clamp_width(460.0), MIN_WIDTH);
    }

    #[test]
    fn the_bounce_overshoots_a_little_and_settles() {
        let mut a = Axis { x: 0.0, v: 0.0 };
        let mut most: f64 = 0.0;
        let mut steps = 0;
        while !a.settled(100.0) && steps < 1000 {
            a.step(100.0, 0.008);
            most = most.max(a.x);
            steps += 1;
        }
        assert!(steps < 200, "took {steps} steps");
        assert!(most > 101.0 && most < 130.0, "overshoot {most}");
    }

    #[test]
    fn docks_read_back_from_their_names() {
        for d in [Dock::Top, Dock::Bottom, Dock::Left, Dock::Right] {
            assert_eq!(Dock::parse(d.name()), d);
        }
        assert_eq!(Dock::parse("nonsense"), Dock::Top);
    }

    #[test]
    fn displays_get_plain_names_numbered_from_the_left() {
        let d = |x, y, w, h| DisplayId { name: r"\\.\DISPLAY5".into(), x, y, w, h };
        let ids = vec![d(0, 0, 2560, 1440), d(-1440, -87, 1440, 900), d(560, -1080, 1920, 1080)];
        let labels = display_labels(&ids, Some(0));
        assert_eq!(labels[1], "Display 1 — 1440×900 · on the left");
        assert_eq!(labels[0], "Display 2 — 2560×1440 · main");
        assert_eq!(labels[2], "Display 3 — 1920×1080 · above");
        assert_eq!(display_labels(&ids[..1], Some(0)), vec!["Display 1 — 2560×1440"]);
    }
}

/// Position, size and scale of the monitor the island lives on. Any change here
/// means the island has to be placed again.
fn current_screen_key(app: &AppHandle) -> Option<(i32, i32, u32, u32, u64)> {
    let pref = app
        .try_state::<crate::Shared>()
        .map(|s| s.settings.lock().unwrap().screen.clone())
        .unwrap_or_else(|| "primary".into());
    let m = target_monitor(app, &pref)?;
    let p = m.position();
    let size = m.size();
    Some((p.x, p.y, size.width, size.height, m.scale_factor().to_bits()))
}

/// Saving energy, the cursor this far from the island (page pixels) is read
/// every FAR_PERIOD_MS instead of at 60 Hz.
const FAR_FROM_ISLAND: f64 = 160.0;
/// How close a dragged file comes to the island before it opens for the drop,
/// in page pixels: src/island/island.ts DRAG_NEAR.
const DRAG_NEAR: f64 = 120.0;
/// How far a press has to travel before it is a drag rather than a click
/// (page pixels; Windows' own threshold is 4 px).
const DRAG_START: f64 = 6.0;
const FAR_PERIOD_MS: u64 = 100;
/// How often the cursor poll asks whether the session is locked: every so
/// many ticks (about once a second) while it is not…
const LOCK_EVERY: u32 = 60;
/// …and every so many ms while it is, the mouse not read meanwhile.
const LOCKED_PERIOD_MS: u64 = 500;

/// Emits `cursor` (window-logical coordinates) at ~60 Hz while the island is
/// visible. Parked on a condvar the rest of the time.
pub fn spawn_cursor_poll(app: AppHandle, gate: Arc<PollGate>) {
    std::thread::spawn(move || {
        let mut pressed_in_panel = false;
        let mut pressed_at = (0.0, 0.0);
        // The thread of the window that press was meant for (platform::thread_under).
        let mut pressed_thread = 0u32;
        // That press, carried near the island as a drag that may hold a file
        // (platform::may_carry_file): from then on the island takes the mouse.
        let mut came_near = false;
        let mut was_down = false;
        // Remembered across wakes so a display change while hidden is noticed the
        // moment the island comes back.
        let mut last_screen: Option<(i32, i32, u32, u32, u64)> = None;
        let (period, screen_every) = (16, 30);
        // The session locked (platform::screen_locked), as the page was last told.
        let mut locked = false;
        loop {
            gate.wait_until_active();
            let mut last = (f64::MIN, f64::MIN);
            // Claude clicking for the chat (computer.rs): the island lets the mouse through.
            let mut was_acting = false;
            let mut ticks: u32 = 0;
            // Saving energy (energy.rs), a cursor far from the island is read
            // at 10 Hz: it only has to be seen coming back.
            let mut far = false;
            while gate.is_active() {
                let saving = far && crate::energy::current() == crate::energy::Effort::Saver;
                if saving {
                    // Still at 60 Hz for the button alone: a quick click would
                    // fall between two reads 100 ms apart.
                    for _ in 0..FAR_PERIOD_MS / period {
                        std::thread::sleep(Duration::from_millis(period));
                        if left_button_down() != was_down {
                            break;
                        }
                    }
                } else {
                    std::thread::sleep(Duration::from_millis(period));
                }
                // The island hid during the sleep: the window is the wake strip
                // now, which must keep taking the mouse.
                if !gate.is_active() {
                    break;
                }

                // Monitors get plugged in, unplugged, rearranged and rescaled, and
                // an island pinned to coordinates that no longer exist is an island
                // nobody can reach. Checked about twice a second — the cursor poll
                // is already running, so this costs one monitor query.
                ticks = ticks.wrapping_add(1);
                if ticks.is_multiple_of(screen_every) {
                    let now = current_screen_key(&app);
                    if now.is_some() && now != last_screen {
                        let first = last_screen.is_none();
                        last_screen = now;
                        if !first {
                            crate::log::line("display layout changed — repositioning");
                            let _ = app.emit_to(WINDOW_LABEL, "screen-changed", ());
                        }
                    }
                }

                // The session locked, looked at about once a second: nobody
                // sees the island, so the page stops drawing (`screen-locked`)
                // and the mouse is not read. Locked, it is looked at every
                // LOCKED_PERIOD_MS, to come back soon after the unlock.
                if locked || ticks.is_multiple_of(LOCK_EVERY) {
                    let now = platform::screen_locked();
                    if now != locked {
                        locked = now;
                        crate::log::line(if now { "screen locked: the island rests" } else { "screen unlocked" });
                        let _ = app.emit_to(WINDOW_LABEL, "screen-locked", now);
                    }
                    if locked {
                        std::thread::sleep(Duration::from_millis(LOCKED_PERIOD_MS));
                        continue;
                    }
                }

                // A screen capture is open over the island (platform::capturing):
                // the mouse is the capture's, so the island neither opens under
                // it nor hears its clicks.
                if let Some(overlay) = platform::capture_window() {
                    // Under every window of the capture, not only the one
                    // in front: with two displays the Snipping Tool shows an
                    // overlay on each, and the island under the one in front
                    // was still above the overlay of its own display.
                    if let Some(floor) = platform::under_capture(overlay) {
                        stay_under(&app, floor);
                    }
                    // The button is still followed: a capture that ends with
                    // it held (a window picked with a press) is no new press
                    // outside the island, which could close it.
                    was_down = left_button_down();
                    continue;
                }

                let Some(win) = window(&app) else { continue };
                let Ok(origin) = win.outer_position() else { continue };
                // Page pixels: the monitor's scale times the island's zoom.
                let scale = win.scale_factor().unwrap_or(1.0) * zoom();
                let Some((cx, cy)) = cursor_physical() else { continue };
                let x = (cx - origin.x as f64) / scale;
                let y = (cy - origin.y as f64) / scale;
                let size = match win.inner_size() {
                    Ok(s) => (s.width as f64 / scale, s.height as f64 / scale),
                    Err(_) => (PANEL_W, PANEL_H),
                };
                // Click-through: the window only takes the mouse over the island
                // shape. A small entry margin means the flag is already off by the
                // time a moving cursor reaches a button.
                let r = *gate.rect.lock().unwrap();
                let on_island = r.w > 0.0
                    && x >= r.x - HIT_MARGIN
                    && x <= r.x + r.w + HIT_MARGIN
                    && y >= r.y - HIT_MARGIN
                    && y <= r.y + r.h + HIT_MARGIN;
                far = r.w > 0.0
                    && (x < r.x - FAR_FROM_ISLAND
                        || x > r.x + r.w + FAR_FROM_ISLAND
                        || y < r.y - FAR_FROM_ISLAND
                        || y > r.y + r.h + FAR_FROM_ISLAND);

                // A press anywhere else on the screen: the open island may close
                // on it (Settings → Island → "On a click outside the island").
                // Read before the "has the cursor moved" check, since a click
                // often comes without a move. A press may also be the start of a
                // file drag: make sure the drop target is ours before it arrives.
                let down = left_button_down();
                let acting = crate::computer::acting();
                let in_panel = x >= 0.0 && x <= size.0 && y >= 0.0 && y <= size.1;
                // Where the press began: on the panel's empty part, it was meant
                // for the window under it (see `dragging`).
                if down && !was_down {
                    pressed_in_panel = in_panel && !on_island;
                    pressed_at = (x, y);
                    pressed_thread = if pressed_in_panel { platform::thread_under(cx, cy) } else { 0 };
                    came_near = false;
                }
                if down && !was_down && !acting {
                    if !on_island {
                        let _ = win.emit("outside-press", ());
                    }
                    let handle = app.clone();
                    let _ = app.run_on_main_thread(move || platform::unblock_webview_drops(&handle));
                }
                // Let go: a file drag that opened the drop zone has ended, wherever
                // the file went. The page hears nothing of a drag that ends outside
                // the window (cancelled, or dropped somewhere else), so it hears it here.
                if !down && was_down && !acting {
                    let _ = win.emit("left-up", ());
                }
                was_down = down;

                // Whether the window takes the mouse, applied on every tick,
                // the cursor still or not: the island folding away from under
                // a still cursor (OK clicked on a card), or a held button let
                // go where it was, must not leave the window catching the next
                // click over what is under it.
                let apply = |came_near: bool| {
                    let dragging = down && in_panel && (!pressed_in_panel || came_near);
                    let accept = (on_island || dragging) && !acting;
                    if gate.ignoring.load(Ordering::Relaxed) == accept {
                        gate.while_active(|| {
                            gate.ignoring.store(!accept, Ordering::Relaxed);
                            let _ = win.set_ignore_cursor_events(!accept);
                        });
                    }
                };
                apply(came_near);

                if (x - last.0).abs() < 1.0 && (y - last.1).abs() < 1.0 && acting == was_acting {
                    continue;
                }
                last = (x, y);
                was_acting = acting;

                // A file being dragged has to be able to find us. WS_EX_TRANSPARENT
                // — what click-through is on Windows — hides the window from
                // WindowFromPoint, so OLE finds no drop target and shows the "no
                // drop" cursor. So while a button is held anywhere over the panel,
                // the whole panel takes the mouse, which also makes the drop zone
                // forgiving.
                // Not for a press that began on the panel's empty part: that
                // is a click or a drag in the window under it, and taking the
                // mouse half way through left that window without its release.
                // Unless it moved and came near the island as a drag that may
                // carry a file: a file picked up right under the panel (on the
                // desktop, in a maximised File Explorer) opens the island as one
                // picked up anywhere else. Only while the window it was meant
                // for holds the mouse capture, as an OLE drag does, so its
                // release still reaches it; never for a window being moved.
                let near = r.w > 0.0
                    && x >= r.x - DRAG_NEAR
                    && x <= r.x + r.w + DRAG_NEAR
                    && y >= r.y - DRAG_NEAR
                    && y <= r.y + r.h + DRAG_NEAR;
                let moved = (x - pressed_at.0).hypot(y - pressed_at.1) > DRAG_START;
                if down && pressed_in_panel && !came_near && moved && near {
                    came_near = platform::may_carry_file(pressed_thread);
                    if came_near {
                        apply(came_near);
                    }
                }

                // Asked only near the island, where a hover could open it.
                let window_moving = !far && platform::window_moving();
                let _ = win.emit("cursor", CursorPayload { x, y, window_moving });
            }
        }
    });
}

/// Re-applies click-through after the window or the island changed shape: the
/// window takes the mouse again and the cursor poll's next tick decides.
pub fn refresh_click_through(app: &AppHandle, gate: &PollGate) {
    set_ignore_cursor(app, false);
    gate.forget_ignore_state();
}

/// Computer use (computer.rs): while Claude clicks or drags, the island lets
/// the mouse through to what is under it. Let go, the cursor poll decides
/// again (or, while the island is shut, the wake strip takes the mouse as
/// before).
pub fn let_mouse_through(app: &AppHandle, through: bool) {
    let gate = app.try_state::<crate::Shared>().map(|s| s.gate.clone());
    if through {
        if let Some(gate) = &gate {
            gate.ignoring.store(true, Ordering::Relaxed);
        }
        set_ignore_cursor(app, true);
    } else if let Some(gate) = gate.filter(|g| g.collapsed.load(Ordering::Relaxed)) {
        refresh_click_through(app, &gate);
    }
}

pub fn set_ignore_cursor(app: &AppHandle, ignore: bool) {
    if let Some(win) = window(app) {
        let _ = win.set_ignore_cursor_events(ignore);
    }
}
