// The number that connects a new device: six digits Settings shows on this PC
// and the user types on the device. Good once, for two minutes; after five
// wrong ones it is gone, and only a click on the PC makes another.

use std::time::{Duration, Instant};

use crate::{random, same_secret};

/// How long a number is good for.
pub const VALID_FOR: Duration = Duration::from_secs(120);
/// How many wrong numbers end it.
pub const MAX_WRONG: u32 = 5;

/// What the number typed on a device came to.
#[derive(Debug, PartialEq, Eq)]
pub enum Tried {
    /// The right one: used up, the device may be connected.
    Right,
    /// Not the number; how many tries are left.
    Wrong(u32),
    /// Too many wrong ones: the user has to ask this PC for another.
    Locked,
    /// No number is waiting on this PC, or its time ran out.
    None,
}

struct Code {
    digits: String,
    until: Instant,
    wrong: u32,
}

#[derive(Default)]
pub struct Pairing {
    code: Option<Code>,
    /// Ended by wrong numbers, not by its time: Settings says so.
    locked: bool,
}

/// Six digits, each as likely as any other.
fn digits() -> String {
    loop {
        // The top of the range that doesn't divide evenly is drawn again.
        let n = u32::from_le_bytes(random());
        if n < u32::MAX - u32::MAX % 1_000_000 {
            return format!("{:06}", n % 1_000_000);
        }
    }
}

impl Pairing {
    /// A new number, in place of any other.
    pub fn start(&mut self, now: Instant) {
        self.locked = false;
        self.code = Some(Code { digits: digits(), until: now + VALID_FOR, wrong: 0 });
    }

    /// No number any more (the feature was turned off).
    pub fn stop(&mut self) {
        self.code = None;
        self.locked = false;
    }

    /// The number that is good now, and for how long still.
    pub fn current(&self, now: Instant) -> Option<(&str, Duration)> {
        self.code.as_ref().filter(|c| c.until > now).map(|c| (c.digits.as_str(), c.until - now))
    }

    pub fn is_locked(&self) -> bool {
        self.locked
    }

    /// A number typed on a device.
    pub fn attempt(&mut self, typed: &str, now: Instant) -> Tried {
        if self.locked {
            return Tried::Locked;
        }
        let Some(code) = self.code.as_mut().filter(|c| c.until > now) else {
            self.code = None;
            return Tried::None;
        };
        if same_secret(&code.digits, typed) {
            self.code = None;
            return Tried::Right;
        }
        code.wrong += 1;
        if code.wrong >= MAX_WRONG {
            self.code = None;
            self.locked = true;
            return Tried::Locked;
        }
        Tried::Wrong(MAX_WRONG - code.wrong)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wrong_for(p: &Pairing, now: Instant) -> String {
        if p.current(now).unwrap().0 == "000000" { "111111".into() } else { "000000".into() }
    }

    #[test]
    fn a_number_is_good_once() {
        let now = Instant::now();
        let mut p = Pairing::default();
        assert_eq!(p.attempt("123456", now), Tried::None);
        p.start(now);
        let (code, left) = p.current(now).unwrap();
        let code = code.to_string();
        assert!(code.len() == 6 && code.bytes().all(|c| c.is_ascii_digit()));
        assert_eq!(left, VALID_FOR);
        assert_eq!(p.attempt(&code, now), Tried::Right);
        assert_eq!(p.attempt(&code, now), Tried::None);
        assert!(p.current(now).is_none());
    }

    #[test]
    fn a_number_ends_with_its_time() {
        let now = Instant::now();
        let mut p = Pairing::default();
        p.start(now);
        let code = p.current(now).unwrap().0.to_string();
        let late = now + VALID_FOR;
        assert!(p.current(late).is_none());
        assert_eq!(p.attempt(&code, late), Tried::None);
    }

    #[test]
    fn five_wrong_numbers_end_it_until_the_pc_makes_another() {
        let now = Instant::now();
        let mut p = Pairing::default();
        p.start(now);
        let right = p.current(now).unwrap().0.to_string();
        let wrong = wrong_for(&p, now);
        for left in (1..MAX_WRONG).rev() {
            assert_eq!(p.attempt(&wrong, now), Tried::Wrong(left));
        }
        assert_eq!(p.attempt(&wrong, now), Tried::Locked);
        // The right one no longer opens, however long one waits.
        assert_eq!(p.attempt(&right, now), Tried::Locked);
        assert_eq!(p.attempt(&right, now + VALID_FOR * 100), Tried::Locked);
        assert!(p.is_locked() && p.current(now).is_none());
        p.start(now);
        assert!(!p.is_locked() && p.current(now).is_some());
    }

    #[test]
    fn a_number_of_another_length_is_wrong() {
        let now = Instant::now();
        let mut p = Pairing::default();
        p.start(now);
        assert_eq!(p.attempt("", now), Tried::Wrong(4));
        let longer = format!("{}0", p.current(now).unwrap().0);
        assert_eq!(p.attempt(&longer, now), Tried::Wrong(3));
    }
}
