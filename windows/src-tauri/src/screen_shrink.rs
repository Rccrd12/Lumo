// The screen made smaller for the device that watches it (screen_follow.rs):
// each pixel of the picture is the average of the screen's under it, so small
// text stays readable, and only the part that changed is drawn again.

use crate::computer_frames::Region;

/// A pixel of the picture is another when one of its colours moved by more
/// than this: less is not seen, and would send a picture for nothing.
const TOLERANCE: u8 = 6;

/// One side of the picture over the same side of the screen.
struct Side {
    /// The first pixel of the screen under each of the picture's.
    from: Vec<u32>,
    /// How much it and the next ones count, `span` for each: 256 in all.
    shares: Vec<u16>,
    span: usize,
}

impl Side {
    fn new(screen: u32, picture: u32) -> Self {
        let step = f64::from(screen) / f64::from(picture);
        let span = (step.ceil() as u32 + u32::from(!screen.is_multiple_of(picture))).min(screen);
        let mut side = Self { from: Vec::new(), shares: Vec::new(), span: span as usize };
        for i in 0..picture {
            let begin = f64::from(i) * step;
            let from = (begin as u32).min(screen - span);
            // What is covered up to each one's end: the differences always make 256.
            let upto = |pixels: u32| ((f64::from(from + pixels) - begin).clamp(0.0, step) / step * 256.0).round() as u16;
            side.from.push(from);
            side.shares.extend((0..span).map(|k| if k + 1 == span { 256 - upto(k) } else { upto(k + 1) - upto(k) }));
        }
        side
    }
}

/// How a screen becomes its picture.
pub struct Shrink {
    screen: (u32, u32),
    picture: (u32, u32),
    across: Side,
    down: Side,
}

/// The three colours of a pixel (blue, red, green), each with room for its sums.
#[inline(always)]
fn apart(pixel: [u8; 4]) -> u64 {
    let p = u64::from(u32::from_le_bytes(pixel));
    p & 0xFF_00FF | (p & 0xFF00) << 24
}

/// A sum of colours by their shares, back to colours.
#[inline(always)]
fn whole(sum: u64) -> u64 {
    (sum + 0x0080_0080_0080) >> 8 & 0x00FF_00FF_00FF
}

impl Shrink {
    /// None when the picture would be larger, or empty.
    pub fn new(screen: (u32, u32), picture: (u32, u32)) -> Option<Self> {
        let fits = |s: u32, p: u32| p > 0 && p <= s;
        (fits(screen.0, picture.0) && fits(screen.1, picture.1)).then(|| Self { screen, picture, across: Side::new(screen.0, picture.0), down: Side::new(screen.1, picture.1) })
    }

    pub fn screen(&self) -> (u32, u32) {
        self.screen
    }

    /// The part of the picture that `part` of the screen is under; none when it is empty.
    pub fn touched(&self, part: Region) -> Option<Region> {
        let side = |lo: u32, hi: u32, screen: u32, picture: u32| {
            let (lo, hi) = (u64::from(lo), u64::from(hi.min(screen)));
            (lo < hi).then(|| ((lo * u64::from(picture) / u64::from(screen)) as u32, (hi * u64::from(picture)).div_ceil(u64::from(screen)) as u32))
        };
        let (l, r) = side(part.0, part.2, self.screen.0, self.picture.0)?;
        let (t, b) = side(part.1, part.3, self.screen.1, self.picture.1)?;
        Some((l, t, r, b))
    }

    /// The part of the screen that `part` of the picture is made of.
    pub fn needs(&self, part: Region) -> Region {
        let end = |side: &Side, last: u32| side.from[last as usize - 1] + side.span as u32;
        (self.across.from[part.0 as usize], self.down.from[part.1 as usize], end(&self.across, part.2), end(&self.down, part.3))
    }

    /// Draws `part` of the picture `bgr` again from `screen` (BGRA, a row every
    /// `pitch` bytes), and says which part of it is another now.
    pub fn draw(&self, screen: &[u8], pitch: usize, part: Region, bgr: &mut [u8]) -> Option<Region> {
        let (left, right) = (part.0 as usize, part.2 as usize);
        let (width, across, down) = (self.picture.0 as usize, &self.across, &self.down);
        // The rows of the screen under a row of the picture, already as narrow as it: the next one shares some.
        let mut rows = vec![(u32::MAX, vec![0u64; right - left]); down.span];
        let mut changed: Option<Region> = None;
        for y in part.1..part.3 {
            let first = down.from[y as usize];
            for row in first..first + down.span as u32 {
                let (of, narrow) = &mut rows[row as usize % down.span];
                if *of != row {
                    *of = row;
                    across.narrow(&screen[row as usize * pitch..], left, narrow);
                }
            }
            let shares = &down.shares[y as usize * down.span..][..down.span];
            let under: Vec<(&[u64], u64)> = shares.iter().enumerate().map(|(k, share)| (rows[(first as usize + k) % down.span].1.as_slice(), u64::from(*share))).collect();
            let line = &mut bgr[(y as usize * width + left) * 3..(y as usize * width + right) * 3];
            let mut ends: Option<(u32, u32)> = None;
            for (x, pixel) in line.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                let sum = whole(under.iter().map(|(row, share)| row[x] * share).sum());
                let new = [sum as u8, (sum >> 32) as u8, (sum >> 16) as u8];
                if new.iter().zip(&*pixel).any(|(a, b)| a.abs_diff(*b) > TOLERANCE) {
                    *pixel = new;
                    let at = (left + x) as u32;
                    ends = Some((ends.map_or(at, |e| e.0), at + 1));
                }
            }
            if let Some((l, r)) = ends {
                changed = Some(changed.map_or((l, y, r, y + 1), |c| (c.0.min(l), c.1, c.2.max(r), y + 1)));
            }
        }
        changed
    }
}

impl Side {
    /// A row of the screen, as the pixels of the picture from `left` on see it.
    fn narrow(&self, row: &[u8], left: usize, out: &mut [u64]) {
        for (i, out) in out.iter_mut().enumerate() {
            let at = left + i;
            let pixels = &row[self.from[at] as usize * 4..][..self.span * 4];
            let shares = &self.shares[at * self.span..][..self.span];
            let sum = pixels.as_chunks::<4>().0.iter().zip(shares).map(|(pixel, share)| apart(*pixel) * u64::from(*share)).sum();
            *out = whole(sum);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A screen of `w` × `h` with a colour for each pixel, its rows a little apart as a graphics card leaves them.
    fn screen(w: usize, h: usize, color: impl Fn(usize, usize) -> [u8; 3]) -> (Vec<u8>, usize) {
        let pitch = w * 4 + 20;
        let mut bytes = vec![0xEE; pitch * h];
        for (y, row) in bytes.chunks_mut(pitch).enumerate() {
            for (x, pixel) in row.chunks_mut(4).take(w).enumerate() {
                pixel[..3].copy_from_slice(&color(x, y));
            }
        }
        (bytes, pitch)
    }

    #[test]
    fn a_pixel_is_the_average_of_the_screen_under_it() {
        let (halves, pitch) = screen(8, 4, |x, y| if (x + y) % 2 == 0 { [0, 100, 200] } else { [100, 200, 0] });
        let shrink = Shrink::new((8, 4), (4, 2)).unwrap();
        let mut bgr = vec![255; 4 * 2 * 3];
        assert_eq!(shrink.draw(&halves, pitch, (0, 0, 4, 2), &mut bgr), Some((0, 0, 4, 2)));
        assert_eq!(bgr, [50, 150, 100].repeat(8));
    }

    #[test]
    fn at_any_size_white_stays_white_and_a_screen_of_the_same_size_stays_as_it_is() {
        for (w, h, pw, ph) in [(2880, 9, 1600, 5), (1920, 7, 1600, 6), (17, 11, 5, 3), (3, 3, 1, 1), (1601, 4, 1600, 4)] {
            let (white, pitch) = screen(w, h, |_, _| [255; 3]);
            let mut bgr = vec![0; pw * ph * 3];
            Shrink::new((w as u32, h as u32), (pw as u32, ph as u32)).unwrap().draw(&white, pitch, (0, 0, pw as u32, ph as u32), &mut bgr);
            assert!(bgr.iter().all(|v| *v == 255), "{w} × {h}");
        }
        let color = |x: usize, y: usize| [(x * 9) as u8, (y * 11) as u8, (x * y) as u8];
        let (same, pitch) = screen(20, 20, color);
        let mut bgr = vec![128; 20 * 20 * 3];
        Shrink::new((20, 20), (20, 20)).unwrap().draw(&same, pitch, (0, 0, 20, 20), &mut bgr);
        // Up to what isn't seen.
        assert!((0..400).all(|i| color(i % 20, i / 20).iter().zip(&bgr[i * 3..]).all(|(a, b)| a.abs_diff(*b) <= TOLERANCE)));
        assert!(Shrink::new((10, 10), (11, 10)).is_none());
        assert!(Shrink::new((10, 10), (0, 10)).is_none());
    }

    #[test]
    fn only_what_changed_is_drawn_and_a_part_is_drawn_as_in_the_whole() {
        let before = |x: usize, y: usize| [(x * 3) as u8, (y * 5) as u8, 90];
        let after = |x: usize, y: usize| if (30..45).contains(&x) && (20..28).contains(&y) { [250, 0, 0] } else { before(x, y) };
        let shrink = Shrink::new((90, 60), (50, 33)).unwrap();
        let ((was, pitch), (is, _)) = (screen(90, 60, before), screen(90, 60, after));
        let mut bgr = vec![0; 50 * 33 * 3];
        shrink.draw(&was, pitch, (0, 0, 50, 33), &mut bgr);
        assert_eq!(shrink.draw(&was, pitch, (0, 0, 50, 33), &mut bgr), None);

        let part = shrink.touched((30, 20, 45, 28)).unwrap();
        assert_eq!(part, (16, 11, 25, 16));
        // Of the screen, only what that part needs is there.
        let (l, t, r, b) = shrink.needs(part);
        let (some, _) = screen(90, 60, |x, y| if (l..r).contains(&(x as u32)) && (t..b).contains(&(y as u32)) { after(x, y) } else { [1, 2, 3] });
        let mut whole = bgr.clone();
        assert_eq!(shrink.draw(&some, pitch, part, &mut bgr), Some((16, 11, 25, 16)));
        shrink.draw(&is, pitch, (0, 0, 50, 33), &mut whole);
        assert_eq!(bgr, whole);
    }

    #[test]
    fn a_part_stays_within_the_picture() {
        let shrink = Shrink::new((2880, 1800), (1600, 1000)).unwrap();
        assert_eq!(shrink.touched((0, 0, 2880, 1800)), Some((0, 0, 1600, 1000)));
        assert_eq!(shrink.touched((2879, 1799, 4000, 4000)), Some((1599, 999, 1600, 1000)));
        assert_eq!(shrink.touched((10, 10, 10, 40)), None);
        assert_eq!(shrink.touched((3000, 0, 3100, 40)), None);
        let (l, t, r, b) = shrink.needs((1599, 999, 1600, 1000));
        assert!(l < r && t < b && (r, b) == (2880, 1800));
    }
}
