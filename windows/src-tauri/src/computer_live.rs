// The screen the AI works on, as it happens, for the device that asked for the
// work (Settings → Other devices, remote.rs): that device keeps a few asks
// here, and each gets the next picture as soon as something changed.
//
// Only what changed goes, as a JPEG of that region; the mouse, which a
// picture of the screen leaves out, goes beside it. The screen is looked at
// only while a device asks, once for all that do, and never at a cost for the
// AI's own screenshots: Lumo's windows are left as they are.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use lumo_remote::server::Frame;
use serde_json::{json, Value};

use crate::computer::{self, Sight};
use crate::computer_frames::{changed, crop, Region};
use crate::screen_follow::{joined, Follower};

/// The picture's long edge at most: text stays readable on a phone, near.
const MAX_EDGE: f64 = 1600.0;
const JPEG_QUALITY: f32 = 0.62;
/// From a look at the screen to the next: up to twenty a second.
const GAP: Duration = Duration::from_millis(50);
/// Where each is a screenshot of all of it (screen_follow.rs says where), at a screen that has been still for `STILL`.
const GAP_STILL: Duration = Duration::from_millis(160);
const STILL: Duration = Duration::from_secs(2);
/// A look takes at most this part of the time: one in this many.
const SHARE: u32 = 2;
/// Before trying again to follow a screen that couldn't be.
const RETRY: Duration = Duration::from_secs(2);
/// Nobody has asked for this long: the screen isn't followed any more.
const UNSEEN: Duration = Duration::from_secs(5);
/// How long a device waits for something to change.
const LIMIT: Duration = Duration::from_secs(8);
/// The changes kept, for a device a little behind.
const KEPT: usize = 60;
/// The pages whose place is remembered, at most: a new one takes the place of the one quiet the longest.
const VIEWS: usize = 12;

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
    /// Whether it has a picture of the screen `rect`, of that size.
    fn is_of(&self, rect: Rect, w: u32, h: u32) -> bool {
        !self.bgr.is_empty() && (self.rect, self.w, self.h) == (rect, w, h)
    }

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
            return self.change(region, pointer, Some(bgr));
        }
        (self.bgr, self.pointer) = (bgr, pointer);
        true
    }

    /// The same screen, where `region` changed (`bgr`: the picture it is in now, none: it is in this one already). Whether that, or the mouse, is news.
    fn change(&mut self, region: Option<Region>, pointer: Pointer, bgr: Option<Vec<u8>>) -> bool {
        if region.is_none() && pointer == self.pointer {
            return false;
        }
        self.n += 1;
        self.changes.push_back((self.n, region));
        if self.changes.len() > KEPT {
            self.from = self.changes.pop_front().map_or(self.n, |(n, _)| n);
        }
        self.pointer = pointer;
        if let Some(bgr) = bgr {
            self.bgr = bgr;
        }
        true
    }

    /// No picture: the next one is whole, for whoever asks.
    fn forget(&mut self) {
        *self = Self { n: self.n, ..Self::default() };
    }

    /// What a device that has everything up to `after` misses. One that has more than there is speaks of another Lumo's numbers.
    fn missing(&self, after: u64) -> Missing {
        if after < self.from || after > self.n {
            return Missing::Whole;
        }
        if after == self.n {
            return Missing::Nothing;
        }
        let regions = self.changes.iter().filter(|(n, _)| *n > after).filter_map(|(_, r)| *r);
        regions.reduce(joined).map_or(Missing::Pointer, Missing::Part)
    }

    /// What the page is told with a picture of `region`, or with none, made over the one of number `after` (0: over nothing).
    fn about(&self, after: u64, region: Option<Region>) -> Value {
        json!({
            "n": self.n, "after": after, "w": self.w, "h": self.h,
            "at": region.map(|(l, t, r, b)| [l, t, r - l, b - t]),
            "pointer": self.pointer.0.map(|(x, y)| [x, y]),
            "clicks": self.pointer.1,
        })
    }
}

/// The looks at the screen, one at a time: the devices share each.
struct Looking {
    reel: Reel,
    /// When the last one began, how long it took, and when one last found something new.
    last: Option<(Instant, Duration)>,
    moved: Instant,
    /// Follows the screen, where Windows lets it; without it, when to try again.
    follower: Option<Follower>,
    retry: Option<Instant>,
    /// `rest` is on its way.
    rests: bool,
}

static LOOKING: OnceLock<Mutex<Looking>> = OnceLock::new();

fn looking() -> &'static Mutex<Looking> {
    LOOKING.get_or_init(|| {
        // From the clock: a page still open from before Lumo was last closed never takes a new number for an old one.
        let reel = Reel { n: lumo_remote::now_ms(), ..Reel::default() };
        Mutex::new(Looking { reel, last: None, moved: Instant::now(), follower: None, retry: None, rests: false })
    })
}

/// The work is over: its last picture isn't kept.
pub fn forget() {
    if let Some(looking) = LOOKING.get() {
        let mut now = looking.lock().unwrap_or_else(|e| e.into_inner());
        now.reel.forget();
        now.follower = None;
    }
}

/// How long from a look to the next: `took` is what one costs, `still` when each is a screenshot of a screen that doesn't move.
fn gap(took: Duration, still: bool) -> Duration {
    (if still { GAP_STILL } else { GAP }).max(took * SHARE)
}

impl Looking {
    /// How long until the next look.
    fn wait(&self) -> Duration {
        let still = self.follower.is_none() && self.moved.elapsed() > STILL;
        self.last.map_or(Duration::ZERO, |(began, took)| gap(took, still).saturating_sub(began.elapsed()))
    }

    fn look(&mut self, rect: Rect) {
        let began = Instant::now();
        let (w, h) = size((rect.2 - rect.0).max(1) as u32, (rect.3 - rect.1).max(1) as u32);
        if self.see(rect, w, h) {
            self.moved = Instant::now();
        }
        self.last = Some((began, began.elapsed()));
    }

    /// Whether something changed. Not taken (the PC is locked): the same as before, until it is.
    fn see(&mut self, rect: Rect, w: u32, h: u32) -> bool {
        let pointer = || {
            let (at, clicks) = computer::pointer();
            (at.and_then(|p| in_picture(p, rect, w, h)), clicks)
        };
        self.follower = self.follower.take().filter(|f| f.is_of(rect));
        if self.reel.is_of(rect, w, h) {
            if let Some(follower) = &mut self.follower {
                if let Ok(region) = follower.look(&mut self.reel.bgr) {
                    return self.reel.change(region, pointer(), None);
                }
                self.follower = None;
                self.retry = Some(Instant::now() + RETRY);
            }
        }
        // Followed from before the screenshot: nothing is lost between the two.
        if self.follower.is_none() && self.retry.is_none_or(|at| Instant::now() >= at) {
            self.follower = Follower::open(rect, w, h).ok();
            self.retry = Some(Instant::now() + RETRY);
            if self.follower.is_some() && !std::mem::replace(&mut self.rests, true) {
                tauri::async_runtime::spawn(rest());
            }
        }
        match crate::screen::grab_bgr(rect, w, h, false) {
            Ok(bgr) => self.reel.take(rect, w, h, bgr, pointer()),
            Err(_) => false,
        }
    }
}

/// Lets go of the screen once no page asks any more: followed, it costs the graphics card a little.
async fn rest() {
    loop {
        tokio::time::sleep(UNSEEN).await;
        let mut now = looking().lock().unwrap_or_else(|e| e.into_inner());
        if now.last.is_none_or(|(began, _)| began.elapsed() > UNSEEN) {
            now.follower = None;
        }
        if now.follower.is_none() {
            now.rests = false;
            return;
        }
    }
}

/// What came of an ask: a picture, with its number, or how long until there may be one.
enum Step {
    Shown(u64, Frame),
    Wait(Duration),
}

/// A look at the screen when it is time for one, then what a device that has
/// everything up to `after` misses. Blocking.
fn step(rect: Rect, after: u64) -> Step {
    let (n, mut about, region, pixels) = {
        let mut now = looking().lock().unwrap_or_else(|e| e.into_inner());
        if now.wait().is_zero() {
            now.look(rect);
        }
        let reel = &now.reel;
        if reel.bgr.is_empty() {
            return Step::Wait(now.wait());
        }
        let (over, region) = match reel.missing(after) {
            Missing::Nothing => return Step::Wait(now.wait()),
            Missing::Pointer => (after, None),
            Missing::Part(region) => (after, Some(region)),
            Missing::Whole => (0, Some((0, 0, reel.w, reel.h))),
        };
        (reel.n, reel.about(over, region), region, region.map(|r| crop(&reel.bgr, reel.w, r)))
    };
    let mut picture = Vec::new();
    if let (Some(region), Some(pixels)) = (region, pixels) {
        match crate::screen::encode_jpeg(region.2 - region.0, region.3 - region.1, &pixels, JPEG_QUALITY) {
            Ok(jpeg) => picture = jpeg,
            Err(_) => return Step::Wait(GAP),
        }
    }
    // When it leaves: the page tells by it how long the way is.
    about["t"] = json!(lumo_remote::now_ms());
    Step::Shown(n, Frame { about, picture })
}

/// Where a page is: the number up to which it was sent everything, none before the first picture. Its asks wait here in a line.
type Place = Arc<tokio::sync::Mutex<Option<u64>>>;

/// The places of the pages, by the name each gave itself.
#[derive(Default)]
struct Places(VecDeque<(String, Place)>);

impl Places {
    fn of(&mut self, view: &str) -> Place {
        let known = self.0.iter().position(|(v, _)| v == view && !view.is_empty()).and_then(|i| self.0.remove(i));
        let (view, place) = known.unwrap_or_else(|| (view.to_string(), Place::default()));
        self.0.push_back((view, place.clone()));
        if self.0.len() > VIEWS {
            self.0.pop_front();
        }
        place
    }
}

static PLACES: Mutex<Places> = Mutex::new(Places(VecDeque::new()));

/// The next picture of the work `sight` lets a device see: as soon as
/// something changed, or a word on why there is none ("off", "paused"), or
/// neither when nothing did in `LIMIT`. `view` is the page that asks, which had
/// everything up to `after` when it began: it asks for more than one at a time,
/// and each is made over the one before it, wherever that is by now.
pub async fn next(sight: impl Fn() -> Sight, view: String, after: u64) -> Frame {
    let word = |about: Value| Frame { about, picture: Vec::new() };
    let until = Instant::now() + LIMIT;
    let place = PLACES.lock().unwrap_or_else(|e| e.into_inner()).of(&view);
    let mut sent = place.lock().await;
    let after = sent.unwrap_or(after);
    loop {
        let rect = match sight() {
            Sight::Off => return word(json!({ "state": "off" })),
            Sight::Paused => return word(json!({ "state": "paused" })),
            Sight::On(rect) => rect,
        };
        let step = tauri::async_runtime::spawn_blocking(move || step(rect, after)).await.unwrap_or(Step::Wait(GAP));
        match step {
            // Paused, or over, while it was taken: it may show what the user does.
            Step::Shown(n, frame) if matches!(sight(), Sight::On(_)) => {
                *sent = Some(n);
                return frame;
            }
            Step::Shown(..) => {}
            Step::Wait(_) if Instant::now() >= until => return word(json!({})),
            Step::Wait(time) => tokio::time::sleep(time.max(Duration::from_millis(5))).await,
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
    }

    #[test]
    fn the_mouse_moves_without_a_picture() {
        let mut reel = reel();
        let n = reel.n;
        assert!(reel.take(RECT, 40, 20, screen(&[]), (Some((3, 4)), 0)));
        assert_eq!(reel.missing(n), Missing::Pointer);
        assert!(reel.take(RECT, 40, 20, screen(&[]), (Some((3, 4)), 1)), "a click");
        assert_eq!(reel.about(n, None)["pointer"], json!([3, 4]));
        let about = reel.about(n, Some((1, 2, 5, 9)));
        assert_eq!((&about["at"], &about["n"], &about["after"]), (&json!([1, 2, 4, 7]), &json!(n + 2), &json!(n)));
    }

    #[test]
    fn a_followed_screen_says_itself_what_changed() {
        let mut reel = reel();
        let n = reel.n;
        assert!(reel.is_of(RECT, 40, 20) && !reel.is_of((0, 0, 400, 200), 40, 20));
        assert!(!reel.change(None, NOWHERE, None));
        assert!(reel.change(Some((3, 4, 9, 9)), NOWHERE, None));
        assert!(reel.change(None, (Some((1, 1)), 0), None));
        assert_eq!(reel.missing(n), Missing::Part((3, 4, 9, 9)));
        assert_eq!(reel.missing(n + 1), Missing::Pointer);
        reel.forget();
        assert!(!reel.is_of(RECT, 40, 20));
    }

    #[test]
    fn the_asks_of_a_page_share_a_place_and_one_without_a_name_has_its_own() {
        let mut places = Places::default();
        let first = places.of("a");
        assert!(Arc::ptr_eq(&first, &places.of("a")));
        assert!(!Arc::ptr_eq(&first, &places.of("b")));
        assert!(!Arc::ptr_eq(&places.of(""), &places.of("")));
        for i in 0..VIEWS - 1 {
            places.of(&format!("c{i}"));
            places.of("a");
        }
        assert!(Arc::ptr_eq(&first, &places.of("a")), "it asks all the time");
        assert_eq!(places.0.len(), VIEWS);
        for i in 0..VIEWS {
            places.of(&format!("d{i}"));
        }
        assert!(!Arc::ptr_eq(&first, &places.of("a")));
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
