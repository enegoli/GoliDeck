//! Dates of the Gregorian calendar, without a clock: the caller says what time it is.

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Hash)]
pub struct Day {
    pub year: i32,
    /// 1 to 12.
    pub month: u32,
    /// 1 to 31.
    pub day: u32,
}

/// What the progress widgets measure.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Span {
    Day,
    Month,
    Year,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Hash)]
pub struct Moment {
    pub day: Day,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

impl Day {
    pub fn new(year: i32, month: u32, day: u32) -> Self {
        Day { year, month, day }
    }

    /// Days since 1970-01-01.
    pub fn number(self) -> i64 {
        // Howard Hinnant, "chrono-Compatible Low-Level Date Algorithms": years start in
        // March, so that the leap day is the last one.
        let y = i64::from(self.year) - i64::from(self.month <= 2);
        let era = y.div_euclid(400);
        let year_of_era = y.rem_euclid(400);
        let month = (i64::from(self.month) + 9) % 12;
        let day_of_year = (153 * month + 2) / 5 + i64::from(self.day) - 1;
        let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
        era * 146_097 + day_of_era - 719_468
    }

    pub fn from_number(n: i64) -> Self {
        let n = n + 719_468;
        let era = n.div_euclid(146_097);
        let doe = n.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        let year = (yoe + era * 400 + i64::from(month <= 2)) as i32;
        Day { year, month, day }
    }

    pub fn plus(self, days: i64) -> Self {
        Self::from_number(self.number() + days)
    }

    /// 0 = Sunday.
    pub fn weekday(self) -> usize {
        (self.number() + 4).rem_euclid(7) as usize
    }

    /// The first day of the month that lies `months` after this one.
    pub fn month_start(self, months: i32) -> Self {
        let n = self.year * 12 + self.month as i32 - 1 + months;
        Day::new(n.div_euclid(12), n.rem_euclid(12) as u32 + 1, 1)
    }

    pub fn month_len(self) -> u32 {
        (self.month_start(1).number() - self.month_start(0).number()) as u32
    }

    /// The first day of the week of this day. `first`: the weekday that weeks start with.
    pub fn week_start(self, first: usize) -> Self {
        self.plus(-(((self.weekday() + 7 - first % 7) % 7) as i64))
    }

    /// Week of the year as in ISO 8601: week 1 has the first Thursday.
    pub fn iso_week(self) -> u32 {
        let thursday = self.week_start(1).plus(3);
        let first = Day::new(thursday.year, 1, 1);
        ((thursday.number() - first.number()) / 7 + 1) as u32
    }
}

impl Moment {
    pub fn seconds_of_day(self) -> u32 {
        self.hour * 3600 + self.minute * 60 + self.second
    }

    /// Minutes between two moments, whatever the days are.
    pub fn minutes_from(self, other: Moment) -> i64 {
        let minutes = |m: Moment| m.day.number() * 1440 + i64::from(m.hour * 60 + m.minute);
        minutes(self) - minutes(other)
    }

    /// The part of the day, month or year that has passed, 0 to 1.
    pub fn passed(self, span: Span) -> f32 {
        let today = f64::from(self.seconds_of_day()) / 86_400.0;
        let start = match span {
            Span::Day => return today as f32,
            Span::Month => self.day.month_start(0),
            Span::Year => Day::new(self.day.year, 1, 1),
        };
        let end = match span {
            Span::Year => Day::new(self.day.year + 1, 1, 1),
            _ => self.day.month_start(1),
        };
        let days = (self.day.number() - start.number()) as f64 + today;
        (days / (end.number() - start.number()) as f64) as f32
    }

    /// Days that are left after today.
    pub fn days_left(self, span: Span) -> i64 {
        let end = match span {
            Span::Day => return 0,
            Span::Month => self.day.month_start(1),
            Span::Year => Day::new(self.day.year + 1, 1, 1),
        };
        end.number() - self.day.number() - 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_and_numbers_match_the_calendar() {
        assert_eq!(Day::new(1970, 1, 1).number(), 0);
        assert_eq!(Day::new(2000, 3, 1).number(), 11_017);
        // Thursday, 1 January 1970; Saturday, 26 December 2026.
        assert_eq!(Day::new(1970, 1, 1).weekday(), 4);
        assert_eq!(Day::new(2026, 12, 26).weekday(), 6);
        let mut day = Day::new(1896, 12, 31);
        for _ in 0..90_000 {
            let next = day.plus(1);
            assert_eq!(Day::from_number(next.number()), next);
            assert_eq!(next.weekday(), (day.weekday() + 1) % 7);
            assert!(next > day);
            day = next;
        }
    }

    #[test]
    fn months_and_weeks_have_the_right_length() {
        for (y, m, len) in [(2024, 2, 29), (2023, 2, 28), (1900, 2, 28), (2000, 2, 29), (2026, 12, 31), (2026, 4, 30)] {
            assert_eq!(Day::new(y, m, 5).month_len(), len, "{y}-{m}");
        }
        let day = Day::new(2026, 1, 31);
        assert_eq!(day.month_start(-1), Day::new(2025, 12, 1));
        assert_eq!(day.month_start(1), Day::new(2026, 2, 1));
        assert_eq!(day.month_start(-13), Day::new(2024, 12, 1));
        // Saturday: weeks that start on Sunday and on Monday.
        assert_eq!(day.week_start(0), Day::new(2026, 1, 25));
        assert_eq!(day.week_start(1), Day::new(2026, 1, 26));
        assert_eq!(Day::new(2026, 1, 25).week_start(1), Day::new(2026, 1, 19));
        for (y, m, d, week) in [(2026, 12, 26, 52), (2027, 1, 1, 53), (2024, 12, 30, 1), (2021, 1, 4, 1)] {
            assert_eq!(Day::new(y, m, d).iso_week(), week, "{y}-{m}-{d}");
        }
    }

    #[test]
    fn progress_runs_from_nothing_to_all() {
        let at = |m, d, hour| Moment { day: Day::new(2026, m, d), hour, minute: 0, second: 0 };
        assert_eq!(at(1, 1, 0).passed(Span::Year), 0.0);
        assert_eq!(at(5, 5, 12).passed(Span::Day), 0.5);
        assert!((at(4, 16, 0).passed(Span::Month) - 0.5).abs() < 1e-6);
        let last = Moment { day: Day::new(2026, 12, 31), hour: 23, minute: 59, second: 59 };
        for span in [Span::Day, Span::Month, Span::Year] {
            assert!((0.999..1.0).contains(&last.passed(span)), "{span:?}");
            assert_eq!(last.days_left(span), 0);
        }
        assert_eq!(at(12, 26, 0).days_left(Span::Year), 5);
        assert_eq!(at(1, 2, 1).minutes_from(at(1, 1, 23)), 120);
    }
}
