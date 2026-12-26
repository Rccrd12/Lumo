// The screen the AI works on, as it happens, for the device that asked for the
// work (Settings → Other devices, remote.rs): that device asks for the next
// picture as soon as it has drawn one, and gets it when something changed.
//
// Only what changed goes, as a JPEG of that region; the mouse, which a
// picture of the screen leaves out, goes beside it. The screen is looked at
// only while a device asks, once for all that do, and never at a cost for the
// AI's own screenshots: Lumo's windows are left as they are.

use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use lumo_remote::server::Frame;
use serde_json::{json, Value};

use crate::computer::{self, Sight};
use crate::computer_frames::{changed, crop, Region};

/// The picture's long edge at most: text stays readable on a phone, near.
const MAX_EDGE: f64 = 1600.0;
const JPEG_QUALITY: f32 = 0.62;
/// Between two looks at a screen that moves, and at one that has been still for `STILL`.
const GAP: Duration = Duration::from_millis(66);
const GAP_STILL: Duration = Duration::from_millis(160);
const STILL: Duration = Duration::from_secs(2);
/// A look takes at most this part of the time: one in this many.
const SHARE: u32 = 2;
/// How long a device waits for something to change.
const LIMIT: Duration = Duration::from_secs(8);
/// The changes kept, for a device a little behind.
const KEPT: usize = 60;

type Rect = (i32, i32, i32, i32);
/// Where the mouse is in the picture, and the clicks so far.
type Pointer = (Option<(u32, u32)>, u64);

/// The size a `w` × `h` screen goes at: the same, or smaller, keeping its shape.
fn size(w: u32, h: u32) -> (u32, u32) {
    let scale = (MAX_EDGE / f64::from(w.max(h).max(1))).min(1.0);
    (((f64::from(w) * scale).round() as u32).max(1), ((f64::from(h) * scale).round() as u32).max(1))
}

/// Where `p` of the desktop is in the picture of `rect`, `w` × `h`; none outside it.
fn in_picture(p: (i32, i32), rect: Rect, w: u32, h: u32) -> Option<(u32, u32)> {
    if p.0 < rect.0 || p.1 < rect.1 || p.0 >= rect.2 || p.1 >= rect.3 {
        return None;
    }
    let at = |v: i32, from: i32, to: i32, size: u32| (i64::from(v - from) * i64::from(size) / i64::from((to - from).max(1))) as u32;
    Some((at(p.0, rect.0, rect.2, w), at(p.1, rect.1, rect.3, h)))
}

/// What a device that has everything up to a number still misses.
#[derive(Debug, PartialEq)]
enum Missing {
    Nothing,
    /// Only the mouse moved.
    Pointer,
    Part(Region),
    Whole,
}

/// The screen as it was last looked at, and what changed on the way to it.
/// Each change has its number, which a device gives back with its next ask.
#[derive(Default)]
struct Reel {
    n: u64,
    rect: Rect,
    w: u32,
    h: u32,
    bgr: Vec<u8>,
    pointer: Pointer,
    /// The newest changes: the number each made, and its region (none: only the mouse).
    changes: VecDeque<(u64, Option<Region>)>,
    /// A device that has less than this number needs the whole picture.
    from: u64,
}

impl Reel {
    /// The screen `rect`, just looked at. Whether something changed.
    fn take(&mut self, rect: Rect, w: u32, h: u32, bgr: Vec<u8>, pointer: Pointer) -> bool {
        if (self.rect, self.w, self.h) != (rect, w, h) || self.bgr.len() != bgr.len() {
            // Another screen, or the first look.
            self.n += 1;
            self.from = self.n;
            self.changes.clear();
            (self.rect, self.w, self.h) = (rect, w, h);
        } else {
            let region = changed(&self.bgr, &bgr, w, h);
            if region.is_none() && pointer == self.pointer {
                return false;
            }
            self.n += 1;
            self.changes.push_back((self.n, region));
            if self.changes.len() > KEPT {
                self.from = self.changes.pop_front().map_or(self.n, |(n, _)| n);
            }
        }
        (self.bgr, self.pointer) = (bgr, pointer);
        true
    }

    /// No picture: the next one is whole, for whoever asks.
    fn forget(&mut self) {
        *self = Self { n: self.n, ..Self::default() };
    }

    /// What a device that has everything up to `after` misses. The page asks for
    /// one ahead of what it has; further ahead, it speaks of another Lumo's numbers.
    fn missing(&self, after: u64) -> Missing {
        if after < self.from || after > self.n + 1 {
            return Missing::Whole;
        }
        if after >= self.n {
            return Missing::Nothing;
        }
        let regions = self.changes.iter().filter(|(n, _)| *n > after).filter_map(|(_, r)| *r);
        regions.reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))).map_or(Missing::Pointer, Missing::Part)
    }

    /// What the page is told with a picture of `region`, or with none.
    fn about(&self, region: Option<Region>) -> Value {
        json!({
            "n": self.n, "w": self.w, "h": self.h,
            "at": region.map(|(l, t, r, b)| [l, t, r - l, b - t]),
            "pointer": self.pointer.0.map(|(x, y)| [x, y]),
            "clicks": self.pointer.1,
        })
    }
}

/// The looks at the screen, one at a time: the devices share each.
struct Looking {
    reel: Reel,
    /// When the last one ended, how long it took, and when one last found something new.
    last: Option<(Instant, Duration)>,
    moved: Instant,
}

static LOOKING: OnceLock<Mutex<Looking>> = OnceLock::new();

fn looking() -> &'static Mutex<Looking> {
    LOOKING.get_or_init(|| {
        // From the clock: a page still open from before Lumo was last closed never takes a new number for an old one.
        let reel = Reel { n: lumo_remote::now_ms(), ..Reel::default() };
        Mutex::new(Looking { reel, last: None, moved: Instant::now() })
    })
}

/// The work is over: its last picture isn't kept.
pub fn forget() {
    if let Some(looking) = LOOKING.get() {
        looking.lock().unwrap_or_else(|e| e.into_inner()).reel.forget();
    }
}

/// How long to leave between two looks.
fn gap(took: Duration, still: bool) -> Duration {
    (if still { GAP_STILL } else { GAP }).max(took * SHARE)
}

/// A look at the screen when it is time for one, then what a device that has
/// everything up to `after` misses; none when it misses nothing. Blocking.
fn step(rect: Rect, after: u64) -> Option<Frame> {
    let (about, region, pixels) = {
        let mut now = looking().lock().unwrap_or_else(|e| e.into_inner());
        if now.last.is_none_or(|(at, took)| at.elapsed() >= gap(took, now.moved.elapsed() > STILL)) {
            let began = Instant::now();
            let (w, h) = size((rect.2 - rect.0).max(1) as u32, (rect.3 - rect.1).max(1) as u32);
            // Not taken (the PC is locked): the same as before, until it is.
            if let Ok(bgr) = crate::screen::grab_bgr(rect, w, h, false) {
                let (at, clicks) = computer::pointer();
                let pointer = (at.and_then(|p| in_picture(p, rect, w, h)), clicks);
                if now.reel.take(rect, w, h, bgr, pointer) {
                    now.moved = Instant::now();
                }
            }
            now.last = Some((Instant::now(), began.elapsed()));
        }
        let reel = &now.reel;
        if reel.bgr.is_empty() {
            return None;
        }
        let region = match reel.missing(after) {
            Missing::Nothing => return None,
            Missing::Pointer => return Some(Frame { about: reel.about(None), picture: Vec::new() }),
            Missing::Part(region) => region,
            Missing::Whole => (0, 0, reel.w, reel.h),
        };
        (reel.about(Some(region)), region, crop(&reel.bgr, reel.w, region))
    };
    let picture = crate::screen::encode_jpeg(region.2 - region.0, region.3 - region.1, &pixels, JPEG_QUALITY).ok()?;
    Some(Frame { about, picture })
}

/// The next picture for a device that has everything up to `after` of the
/// work `sight` lets it see: as soon as something changed, or a word on why
/// there is none ("off", "paused"), or neither when nothing did in `LIMIT`.
pub async fn next(sight: impl Fn() -> Sight, after: u64) -> Frame {
    let word = |about: Value| Frame { about, picture: Vec::new() };
    let until = Instant::now() + LIMIT;
    loop {
        let rect = match sight() {
            Sight::Off => return word(json!({ "state": "off" })),
            Sight::Paused => return word(json!({ "state": "paused" })),
            Sight::On(rect) => rect,
        };
        let frame = tauri::async_runtime::spawn_blocking(move || step(rect, after)).await.ok().flatten();
        // Paused, or over, while it was taken: it may show what the user does.
        match frame {
            Some(frame) if matches!(sight(), Sight::On(_)) => return frame,
            Some(_) => continue,
            None if Instant::now() >= until => return word(json!({})),
            None => tokio::time::sleep(GAP / 2).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECT: Rect = (100, 0, 500, 200);
    const NOWHERE: Pointer = (None, 0);

    fn screen(dots: &[(usize, usize)]) -> Vec<u8> {
        let mut bgr = vec![10u8; 40 * 20 * 3];
        for (x, y) in dots {
            bgr[(y * 40 + x) * 3] = 250;
        }
        bgr
    }

    fn reel() -> Reel {
        let mut reel = Reel { n: 1000, ..Reel::default() };
        assert!(reel.take(RECT, 40, 20, screen(&[]), NOWHERE));
        reel
    }

    #[test]
    fn a_device_gets_the_whole_screen_then_what_changed() {
        let mut reel = reel();
        assert_eq!(reel.missing(0), Missing::Whole);
        let n = reel.n;
        assert_eq!(reel.missing(n), Missing::Nothing);
        assert!(!reel.take(RECT, 40, 20, screen(&[]), NOWHERE), "nothing changed");
        assert!(reel.take(RECT, 40, 20, screen(&[(5, 6)]), NOWHERE));
        assert_eq!(reel.missing(n), Missing::Part((5, 6, 6, 7)));
        // One that is two changes behind gets both in one.
        assert!(reel.take(RECT, 40, 20, screen(&[(5, 6), (30, 12)]), NOWHERE));
        assert_eq!(reel.missing(n), Missing::Part((5, 6, 31, 13)));
        assert_eq!(reel.missing(n + 1), Missing::Part((30, 12, 31, 13)));
        // The one asked for ahead waits for the next change.
        assert_eq!(reel.missing(n + 3), Missing::Nothing);
    }

    #[test]
    fn the_mouse_moves_without_a_picture() {
        let mut reel = reel();
        let n = reel.n;
        assert!(reel.take(RECT, 40, 20, screen(&[]), (Some((3, 4)), 0)));
        assert_eq!(reel.missing(n), Missing::Pointer);
        assert!(reel.take(RECT, 40, 20, screen(&[]), (Some((3, 4)), 1)), "a click");
        assert_eq!(reel.about(None)["pointer"], json!([3, 4]));
        assert_eq!(reel.about(Some((1, 2, 5, 9)))["at"], json!([1, 2, 4, 7]));
    }

    #[test]
    fn a_device_too_far_behind_or_from_another_time_starts_again() {
        let mut reel = reel();
        let first = reel.n;
        for i in 0..KEPT + 5 {
            reel.take(RECT, 40, 20, screen(&[(i % 40, i / 40)]), NOWHERE);
        }
        assert_eq!(reel.missing(first), Missing::Whole);
        assert!(matches!(reel.missing(reel.n - 1), Missing::Part(_)));
        assert_eq!(reel.missing(reel.n + 1000), Missing::Whole, "another Lumo's numbers");
        // Another screen.
        let n = reel.n;
        assert!(reel.take((0, 0, 400, 200), 40, 20, screen(&[]), NOWHERE));
        assert_eq!(reel.missing(n), Missing::Whole);
    }

    #[test]
    fn once_forgotten_the_next_picture_is_whole() {
        let mut reel = reel();
        let n = reel.n;
        reel.forget();
        assert!(reel.bgr.is_empty());
        assert!(reel.take(RECT, 40, 20, screen(&[]), NOWHERE));
        assert!(reel.n > n, "never a number twice");
        assert_eq!(reel.missing(n), Missing::Whole);
    }

    #[test]
    fn a_big_screen_is_made_smaller_and_the_mouse_goes_where_it_is_in_it() {
        assert_eq!(size(3840, 2160), (1600, 900));
        assert_eq!(size(1366, 768), (1366, 768));
        assert_eq!(size(1080, 1920), (900, 1600));
        assert_eq!(in_picture((100, 0), RECT, 40, 20), Some((0, 0)));
        assert_eq!(in_picture((499, 199), RECT, 40, 20), Some((39, 19)));
        assert_eq!(in_picture((500, 10), RECT, 40, 20), None);
    }

    #[test]
    fn a_slow_look_leaves_the_computer_its_time() {
        assert_eq!(gap(Duration::from_millis(10), false), GAP);
        assert_eq!(gap(Duration::from_millis(10), true), GAP_STILL);
        assert_eq!(gap(Duration::from_millis(90), false), Duration::from_millis(180));
    }
}
