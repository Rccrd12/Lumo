// The screenshots computer use sends a model, lighter: a JPEG rather than a
// PNG, and after an action only what changed since the last one it saw (the
// region, or nothing at all), the way freefall streams only the frames where
// the screen changes. A model counting on the 0–999 grid always gets the
// whole screen: its grid is the picture's.

use std::sync::Mutex;

/// The JPEG's quality: small text stays readable.
pub const JPEG_QUALITY: f32 = 0.8;
/// A pixel changed when one of its colours moved by more than this: a
/// screen grabbed twice unchanged is the same to the byte, this only keeps
/// out the faintest flicker.
const TOLERANCE: u8 = 12;
/// Around what changed, this many pixels of what is near it, for context.
const MARGIN: u32 = 24;
/// A region at least this big, so a blinking caret still shows its line.
const MIN_REGION: (u32, u32) = (320, 180);
/// A region is sent only when it is at most this share of the screen:
/// past it, the whole screen says more for little more.
const MAX_SHARE: f64 = 0.4;
/// Regions in a row, at most, before a whole screen again: the model keeps
/// the newest three pictures of a turn (guard.rs KEEP_PICTURES), so the last
/// whole one stays among them.
const MAX_IN_ROW: u32 = 2;

/// A region of the screenshot, in its pixels: left, top, right, bottom (right and bottom outside it).
pub type Region = (u32, u32, u32, u32);

/// The last screen a model was sent, as it now has it in mind.
struct Last {
    chat: String,
    rect: (i32, i32, i32, i32),
    w: u32,
    h: u32,
    bgr: Vec<u8>,
    /// Regions sent since the last whole screen.
    in_row: u32,
}

static LAST: Mutex<Option<Last>> = Mutex::new(None);

/// What goes to the model after an action.
#[derive(Debug, PartialEq)]
pub enum Frame {
    /// The whole screen.
    Whole,
    /// Only this region changed.
    Part(Region),
    /// Nothing changed.
    Same,
}

/// A new turn, or a screen the model hasn't seen: the next frame is whole.
pub fn forget() {
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// The screen `bgr` of `w` × `h` (the view `rect`) just sent whole to the chat `chat`'s model.
pub fn sent_whole(chat: &str, rect: (i32, i32, i32, i32), w: u32, h: u32, bgr: Vec<u8>) {
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(seen_whole(chat, rect, w, h, bgr));
}

fn seen_whole(chat: &str, rect: (i32, i32, i32, i32), w: u32, h: u32, bgr: Vec<u8>) -> Last {
    Last { chat: chat.to_string(), rect, w, h, bgr, in_row: 0 }
}

/// What to send the chat `chat`'s model of the screen `bgr` (`w` × `h`, the
/// view `rect`) after an action, the last screen it saw kept up to date.
pub fn after_action(chat: &str, rect: (i32, i32, i32, i32), w: u32, h: u32, bgr: Vec<u8>, grid: bool) -> Frame {
    next_frame(&mut LAST.lock().unwrap_or_else(|e| e.into_inner()), chat, rect, w, h, bgr, grid)
}

/// `after_action`, with `last` the last screen the model saw.
fn next_frame(last: &mut Option<Last>, chat: &str, rect: (i32, i32, i32, i32), w: u32, h: u32, bgr: Vec<u8>, grid: bool) -> Frame {
    let frame = match last.as_ref() {
        Some(l) if !grid && l.chat == chat && l.rect == rect && (l.w, l.h) == (w, h) => match changed(&l.bgr, &bgr, w, h) {
            None => Frame::Same,
            Some(b) => {
                let region = widen(b, w, h);
                if l.in_row < MAX_IN_ROW && share(region, w, h) <= MAX_SHARE { Frame::Part(region) } else { Frame::Whole }
            }
        },
        _ => Frame::Whole,
    };
    let in_row = match (&frame, last.as_ref()) {
        (Frame::Whole, _) | (_, None) => 0,
        (Frame::Part(_), Some(l)) => l.in_row + 1,
        (Frame::Same, Some(l)) => l.in_row,
    };
    *last = Some(Last { chat: chat.to_string(), rect, w, h, bgr, in_row });
    frame
}

/// The smallest box holding every pixel that changed between `a` and `b`
/// (BGR, `w` × `h`), or none when nothing did.
pub fn changed(a: &[u8], b: &[u8], w: u32, h: u32) -> Option<Region> {
    let (w, h) = (w as usize, h as usize);
    if a.len() != w * h * 3 || b.len() != a.len() {
        return Some((0, 0, w as u32, h as u32));
    }
    let row = w * 3;
    let differs = |y: usize| -> Option<(usize, usize)> {
        let (ra, rb) = (&a[y * row..(y + 1) * row], &b[y * row..(y + 1) * row]);
        if ra == rb {
            return None;
        }
        let moved = |x: usize| (0..3).any(|c| ra[x * 3 + c].abs_diff(rb[x * 3 + c]) > TOLERANCE);
        let first = (0..w).find(|&x| moved(x))?;
        let last = (first..w).rev().find(|&x| moved(x))?;
        Some((first, last))
    };
    let (mut left, mut right, mut top, mut bottom) = (usize::MAX, 0, usize::MAX, 0);
    for y in 0..h {
        if let Some((l, r)) = differs(y) {
            left = left.min(l);
            right = right.max(r);
            top = top.min(y);
            bottom = y;
        }
    }
    (top != usize::MAX).then(|| (left as u32, top as u32, right as u32 + 1, bottom as u32 + 1))
}

/// `region` with a margin around it, at least MIN_REGION, inside the screen.
pub fn widen(region: Region, w: u32, h: u32) -> Region {
    let grow = |lo: u32, hi: u32, min: u32, max: u32| -> (u32, u32) {
        let (lo, hi) = (lo.saturating_sub(MARGIN).min(max), (hi + MARGIN).min(max));
        let size = (hi - lo).max(min).min(max);
        let lo = lo.saturating_sub((size - (hi - lo)) / 2).min(max - size);
        (lo, lo + size)
    };
    let (l, r) = grow(region.0, region.2, MIN_REGION.0, w);
    let (t, b) = grow(region.1, region.3, MIN_REGION.1, h);
    (l, t, r, b)
}

fn share(region: Region, w: u32, h: u32) -> f64 {
    ((region.2 - region.0) as f64 * (region.3 - region.1) as f64) / (w as f64 * h as f64).max(1.0)
}

/// The pixels of `region` of the BGR screen `bgr`, `w` wide.
pub fn crop(bgr: &[u8], w: u32, region: Region) -> Vec<u8> {
    let (w, (l, t, r, b)) = (w as usize, (region.0 as usize, region.1 as usize, region.2 as usize, region.3 as usize));
    (t..b).flat_map(|y| bgr[(y * w + l) * 3..(y * w + r) * 3].iter().copied()).collect()
}

/// What the model reads with the region it is sent, in the screenshot's pixels.
pub fn part_text(region: Region) -> String {
    format!(
        " Only the region from [{}, {}] to [{}, {}] changed, so the picture shows that region alone, at the screenshot's scale: the rest of the screen is as in the last screenshot, and coordinates stay those of the whole screenshot.",
        region.0, region.1, region.2, region.3
    )
}

/// What the model reads when nothing changed.
pub const SAME_TEXT: &str = " Nothing on the screen changed since the last screenshot, so no picture comes with this answer.";

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(w: u32, h: u32) -> Vec<u8> {
        vec![200; (w * h * 3) as usize]
    }

    fn paint(bgr: &mut [u8], w: u32, region: Region) {
        for y in region.1..region.3 {
            for x in region.0..region.2 {
                let i = ((y * w + x) * 3) as usize;
                bgr[i..i + 3].copy_from_slice(&[10, 20, 30]);
            }
        }
    }

    #[test]
    fn what_changed_is_boxed() {
        let (w, h) = (100, 60);
        let a = screen(w, h);
        assert_eq!(changed(&a, &a, w, h), None, "the same screen");
        let mut faint = a.clone();
        faint[300] += TOLERANCE;
        assert_eq!(changed(&a, &faint, w, h), None, "a flicker is no change");
        let mut b = a.clone();
        paint(&mut b, w, (10, 5, 20, 8));
        paint(&mut b, w, (50, 30, 51, 40));
        assert_eq!(changed(&a, &b, w, h), Some((10, 5, 51, 40)));
        assert_eq!(changed(&a, &b[3..], w, h), Some((0, 0, w, h)), "pictures that don't match: all of it");
    }

    #[test]
    fn a_region_has_room_around_it_and_stays_on_screen() {
        assert_eq!(widen((500, 400, 800, 600), 1456, 819), (476, 376, 824, 624));
        let (l, t, r, b) = widen((700, 400, 702, 402), 1456, 819);
        assert_eq!((r - l, b - t), MIN_REGION, "a caret still shows its line");
        let (l, t, r, b) = widen((0, 0, 2, 2), 1456, 819);
        assert_eq!((l, t, r - l, b - t), (0, 0, MIN_REGION.0, MIN_REGION.1), "at the corner");
        let (l, t, r, b) = widen((1450, 815, 1456, 819), 1456, 819);
        assert_eq!((r, b, r - l, b - t), (1456, 819, MIN_REGION.0, MIN_REGION.1), "at the other corner");
        assert_eq!(widen((0, 0, 10, 10), 100, 60), (0, 0, 100, 60), "never past a small screen");
    }

    #[test]
    fn a_crop_is_its_rows() {
        let w = 4;
        let bgr: Vec<u8> = (0..(w * 3 * 3) as u8).collect();
        assert_eq!(crop(&bgr, w, (1, 1, 3, 2)), vec![15, 16, 17, 18, 19, 20]);
    }

    #[test]
    fn after_an_action_the_whole_screen_a_region_or_nothing() {
        let (w, h, rect) = (1000u32, 600u32, (0, 0, 2000, 1200));
        // A memory of its own: the computer's tests, at the same time, start turns, which forget the shared one.
        let mut last = None;
        let mut after_action = |chat: &str, rect, w, h, bgr, grid| next_frame(&mut last, chat, rect, w, h, bgr, grid);
        let a = screen(w, h);
        assert_eq!(after_action("c", rect, w, h, a.clone(), false), Frame::Whole, "nothing seen yet");
        assert_eq!(after_action("c", rect, w, h, a.clone(), false), Frame::Same);
        let mut b = a.clone();
        paint(&mut b, w, (100, 100, 150, 120));
        assert!(matches!(after_action("c", rect, w, h, b.clone(), false), Frame::Part(_)), "a menu opened");
        let mut c = b.clone();
        paint(&mut c, w, (400, 400, 420, 410));
        assert!(matches!(after_action("c", rect, w, h, c.clone(), false), Frame::Part(_)));
        let mut d = c.clone();
        paint(&mut d, w, (700, 100, 720, 110));
        assert_eq!(after_action("c", rect, w, h, d.clone(), false), Frame::Whole, "two regions in a row, then the whole screen");
        let mut e = d.clone();
        paint(&mut e, w, (0, 0, 900, 500));
        assert_eq!(after_action("c", rect, w, h, e.clone(), false), Frame::Whole, "most of it changed");
        let mut f = e.clone();
        paint(&mut f, w, (950, 550, 960, 560));
        assert_eq!(after_action("other", rect, w, h, f.clone(), false), Frame::Whole, "another chat's model never saw it");
        let mut g = f.clone();
        paint(&mut g, w, (10, 550, 20, 560));
        assert_eq!(after_action("other", rect, w, h, g.clone(), true), Frame::Whole, "a model on the grid");
        assert_eq!(after_action("other", (0, 0, 1000, 600), w, h, g.clone(), false), Frame::Whole, "another screen");
        last = Some(seen_whole("other", rect, w, h, g.clone()));
        assert_eq!(next_frame(&mut last, "other", rect, w, h, g, false), Frame::Same, "sent whole before");
    }

    #[test]
    fn the_model_is_told_where_the_region_is() {
        let t = part_text((476, 376, 624, 524));
        assert!(t.contains("[476, 376]") && t.contains("[624, 524]") && t.contains("coordinates stay"), "{t}");
        assert!(SAME_TEXT.contains("Nothing"));
    }
}
