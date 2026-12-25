//! Timer, stopwatch and pomodoro. `now` is a clock in milliseconds that only goes forward.

/// Counts down to zero.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Countdown {
    total: u64,
    /// What was left when it was started or paused.
    left: u64,
    started: Option<u64>,
}

pub const MINUTE: u64 = 60_000;
const LONGEST: u64 = 24 * 60 * MINUTE;

impl Countdown {
    pub fn minutes(minutes: u32) -> Self {
        let total = (u64::from(minutes) * MINUTE).clamp(MINUTE, LONGEST);
        Countdown { total, left: total, started: None }
    }

    pub fn total(&self) -> u64 {
        self.total
    }

    pub fn left(&self, now: u64) -> u64 {
        self.left.saturating_sub(self.started.map_or(0, |at| now.saturating_sub(at)))
    }

    pub fn counting(&self) -> bool {
        self.started.is_some()
    }

    /// Not started yet, or set back.
    pub fn untouched(&self) -> bool {
        self.started.is_none() && self.left == self.total
    }

    pub fn toggle(&mut self, now: u64) {
        if self.counting() {
            self.left = self.left(now);
            self.started = None;
        } else {
            if self.left == 0 {
                self.left = self.total;
            }
            self.started = Some(now);
        }
    }

    pub fn reset(&mut self) {
        (self.left, self.started) = (self.total, None);
    }

    /// Adds or takes away time, also while it runs. At least a minute stays.
    pub fn add_minutes(&mut self, minutes: i32, now: u64) {
        let change = |ms: u64| {
            ms.saturating_add_signed(i64::from(minutes) * MINUTE as i64).clamp(MINUTE, LONGEST)
        };
        if self.untouched() {
            *self = Countdown { total: change(self.total), left: change(self.total), started: None };
            return;
        }
        self.left = change(self.left(now));
        self.total = self.total.max(self.left);
        self.started = self.started.map(|_| now);
    }

    /// True once, when the time is over. The countdown is then set back.
    pub fn finished(&mut self, now: u64) -> bool {
        let over = self.counting() && self.left(now) == 0;
        if over {
            self.reset();
        }
        over
    }

    /// The part that has passed, 0 to 1.
    pub fn passed(&self, now: u64) -> f32 {
        1.0 - self.left(now) as f32 / self.total.max(1) as f32
    }
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Stopwatch {
    before: u64,
    started: Option<u64>,
    /// Time since the start at the end of each lap.
    laps: Vec<u64>,
}

impl Stopwatch {
    pub const MAX_LAPS: usize = 99;

    pub fn elapsed(&self, now: u64) -> u64 {
        self.before + self.started.map_or(0, |at| now.saturating_sub(at))
    }

    pub fn counting(&self) -> bool {
        self.started.is_some()
    }

    pub fn toggle(&mut self, now: u64) {
        self.before = self.elapsed(now);
        self.started = if self.counting() { None } else { Some(now) };
    }

    pub fn lap(&mut self, now: u64) {
        if self.counting() && self.laps.len() < Self::MAX_LAPS {
            self.laps.push(self.elapsed(now));
        }
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Number, length and end of every lap, the newest first.
    pub fn laps(&self) -> impl Iterator<Item = (usize, u64, u64)> {
        self.laps.iter().enumerate().rev().map(|(i, &end)| {
            let start = i.checked_sub(1).map_or(0, |i| self.laps[i]);
            (i + 1, end - start, end)
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Work,
    Break,
    LongBreak,
}

/// 25 minutes of work and 5 of rest; every fourth rest is 15 minutes long.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Pomodoro {
    pub phase: Phase,
    /// The round of four that is running, 0 to 3.
    pub round: u32,
    pub clock: Countdown,
}

impl Phase {
    pub fn minutes(self) -> u32 {
        match self {
            Phase::Work => 25,
            Phase::Break => 5,
            Phase::LongBreak => 15,
        }
    }
}

impl Default for Pomodoro {
    fn default() -> Self {
        Pomodoro { phase: Phase::Work, round: 0, clock: Countdown::minutes(Phase::Work.minutes()) }
    }
}

impl Pomodoro {
    pub const ROUNDS: u32 = 4;

    /// Goes to the next part. It runs on if the current one ran.
    pub fn skip(&mut self, now: u64) {
        let running = self.clock.counting();
        (self.phase, self.round) = match self.phase {
            Phase::Work if self.round + 1 >= Self::ROUNDS => (Phase::LongBreak, self.round),
            Phase::Work => (Phase::Break, self.round),
            Phase::Break => (Phase::Work, self.round + 1),
            Phase::LongBreak => (Phase::Work, 0),
        };
        self.clock = Countdown::minutes(self.phase.minutes());
        if running {
            self.clock.toggle(now);
        }
    }

    /// True once, when a part is over. The next part then starts by itself.
    pub fn finished(&mut self, now: u64) -> bool {
        if !self.clock.counting() || self.clock.left(now) > 0 {
            return false;
        }
        self.skip(now);
        true
    }
}

/// `1:05:09`, or `05:09` below an hour. `up`: a started second counts as a whole one, so
/// that a countdown shows its full time first and 0 only at the end.
pub fn clock_text(ms: u64, up: bool) -> String {
    let s = if up { ms.div_ceil(1000) } else { ms / 1000 };
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m:02}:{s:02}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_countdown_pauses_goes_on_and_ends_once() {
        let mut c = Countdown::minutes(2);
        assert!(c.untouched() && c.left(9_999) == 120_000);
        c.toggle(1_000);
        assert_eq!(c.left(31_000), 90_000);
        assert_eq!(c.passed(31_000), 0.25);
        c.toggle(31_000);
        assert!(!c.counting() && !c.untouched());
        // Nothing passes while it is paused.
        assert_eq!(c.left(500_000), 90_000);
        assert!(!c.finished(500_000));
        c.toggle(500_000);
        assert!(!c.finished(589_999));
        assert!(c.finished(590_000));
        assert!(!c.finished(900_000) && c.untouched());
    }

    #[test]
    fn time_can_be_added_and_taken_away() {
        let mut c = Countdown::minutes(5);
        c.add_minutes(-1, 0);
        assert_eq!((c.total(), c.left(0)), (4 * MINUTE, 4 * MINUTE));
        c.add_minutes(-99, 0);
        assert_eq!(c.total(), MINUTE);
        c.toggle(0);
        c.add_minutes(5, 30_000);
        assert_eq!((c.left(30_000), c.total()), (330_000, 330_000));
        assert!(c.counting());
        c.add_minutes(i32::MAX, 30_000);
        assert_eq!(c.left(30_000), LONGEST);
        assert_eq!(Countdown::minutes(0).total(), MINUTE);
    }

    #[test]
    fn a_stopwatch_counts_laps() {
        let mut s = Stopwatch::default();
        s.lap(5);
        assert_eq!(s.laps().count(), 0);
        s.toggle(1_000);
        s.lap(3_000);
        s.lap(8_000);
        s.toggle(9_000);
        assert_eq!(s.elapsed(99_000), 8_000);
        assert_eq!(s.laps().collect::<Vec<_>>(), [(2, 5_000, 7_000), (1, 2_000, 2_000)]);
        for i in 0..200 {
            s.toggle(i);
            s.lap(i);
        }
        assert_eq!(s.laps().count(), Stopwatch::MAX_LAPS);
        s.reset();
        assert_eq!(s, Stopwatch::default());
    }

    #[test]
    fn work_and_rest_alternate_with_a_long_rest_after_four_rounds() {
        let mut p = Pomodoro::default();
        assert!(!p.finished(u64::MAX));
        p.clock.toggle(0);
        let mut now = 0;
        let mut phases = Vec::new();
        for _ in 0..9 {
            phases.push((p.phase, p.round));
            now += p.clock.total();
            assert!(!p.finished(now - 1) && p.finished(now));
            assert!(p.clock.counting());
        }
        use Phase::*;
        let expected = [
            (Work, 0), (Break, 0), (Work, 1), (Break, 1), (Work, 2), (Break, 2), (Work, 3), (LongBreak, 3), (Work, 0),
        ];
        assert_eq!(phases, expected);
        // Skipping while it is paused does not start it.
        let mut p = Pomodoro::default();
        p.skip(5);
        assert!(p.phase == Break && !p.clock.counting());
    }

    #[test]
    fn a_countdown_shows_zero_only_at_the_end() {
        assert_eq!(clock_text(300_000, true), "05:00");
        assert_eq!(clock_text(299_999, true), "05:00");
        assert_eq!(clock_text(1, true), "00:01");
        assert_eq!(clock_text(0, true), "00:00");
        assert_eq!(clock_text(999, false), "00:00");
        assert_eq!(clock_text(3_909_000, false), "1:05:09");
    }
}
