//! A moment, in UTC, as a request says it.

use std::time::{SystemTime, UNIX_EPOCH};

use super::lists::{MONTHS, WEEKDAYS};

const SECOND: i64 = 1000;
const DAY: i64 = 24 * 60 * 60 * SECOND;
/// The first moment of the year 0 and the last one of 9999: another is not written with four
/// digits.
const FIRST: i64 = -62_167_219_200_000;
const LAST: i64 = 253_402_300_799_999;

/// How many milliseconds `by` says: `+2d`, `-90m`.
pub(super) fn moved_by(by: &str) -> Option<i64> {
    let (sign, rest) = match by.strip_prefix('+') {
        Some(rest) => (1, rest),
        None => (-1, by.strip_prefix('-')?),
    };
    let unit = match rest.chars().last()? {
        's' => SECOND,
        'm' => 60 * SECOND,
        'h' => 60 * 60 * SECOND,
        'd' => DAY,
        'w' => 7 * DAY,
        _ => return None,
    };
    let many: i64 = super::digits(&rest[..rest.len() - 1])?.parse().ok()?;
    many.checked_mul(unit)?.checked_mul(sign)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Moment {
    /// Since 1970.
    millis: i64,
}

impl Moment {
    pub fn now() -> Self {
        let since = SystemTime::now().duration_since(UNIX_EPOCH);
        let millis = since
            .ok()
            .and_then(|since| i64::try_from(since.as_millis()).ok());
        Self::from_millis(millis.unwrap_or_default())
    }

    pub fn from_millis(millis: i64) -> Self {
        Self {
            millis: millis.clamp(FIRST, LAST),
        }
    }

    pub fn after(self, millis: i64) -> Self {
        Self::from_millis(self.millis.saturating_add(millis))
    }

    /// Moved as `by` says: `+2d`, `-90m`.
    pub fn moved(self, by: &str) -> Option<Self> {
        let millis = self.millis.checked_add(moved_by(by)?)?;
        (FIRST..=LAST).contains(&millis).then_some(Self { millis })
    }

    pub fn seconds(self) -> String {
        self.millis.div_euclid(SECOND).to_string()
    }

    pub fn date(self) -> String {
        let (year, month, day) = self.day();
        format!("{year:04}-{month:02}-{day:02}")
    }

    fn time(self) -> String {
        let seconds = self.millis.rem_euclid(DAY) / SECOND;
        let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
        format!("{hours:02}:{minutes:02}:{:02}", seconds % 60)
    }

    pub fn iso(self) -> String {
        let millis = self.millis.rem_euclid(SECOND);
        format!("{}T{}.{millis:03}Z", self.date(), self.time())
    }

    /// As JavaScript writes one: what Postman sends for the dates that it makes up.
    pub fn as_javascript(self) -> String {
        let (year, month, day) = self.day();
        // The first day of 1970 was a Thursday.
        let weekday = (self.millis.div_euclid(DAY) + 3).rem_euclid(7);
        let short = |all: &[&'static str], at: i64| {
            let whole = usize::try_from(at).ok().and_then(|at| all.get(at));
            whole.and_then(|whole| whole.get(..3)).unwrap_or_default()
        };
        format!(
            "{} {} {day:02} {year:04} {} GMT+0000 (Coordinated Universal Time)",
            short(&WEEKDAYS, weekday),
            short(&MONTHS, month - 1),
            self.time()
        )
    }

    /// The year, the month and the day.
    fn day(self) -> (i64, i64, i64) {
        // Howard Hinnant's `civil_from_days`: a year that starts in March has its leap day last,
        // and 400 of them are always as many days.
        let days = self.millis.div_euclid(DAY) + 719_468;
        let of_era = days.rem_euclid(146_097);
        let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
        let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let from_march = (5 * of_year + 2) / 153;
        let day = of_year - (153 * from_march + 2) / 5 + 1;
        let month = if from_march < 10 {
            from_march + 3
        } else {
            from_march - 9
        };
        let year = year_of_era + days.div_euclid(146_097) * 400 + i64::from(month <= 2);
        (year, month, day)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_day_of_the_calendar_is_the_one_that_it_is() {
        let mut expected = (0, 1, 1);
        let mut at = Moment::from_millis(FIRST);
        loop {
            assert_eq!(at.day(), expected);
            let (year, month, day) = expected;
            let is_leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
            let last = match month {
                2 if is_leap => 29,
                2 => 28,
                4 | 6 | 9 | 11 => 30,
                _ => 31,
            };
            expected = match (month, day) {
                (12, 31) => (year + 1, 1, 1),
                (_, day) if day == last => (year, month + 1, 1),
                (_, day) => (year, month, day + 1),
            };
            match at.millis.checked_add(DAY).filter(|next| *next <= LAST) {
                Some(next) => at = Moment::from_millis(next),
                None => break,
            }
        }
        assert_eq!(expected, (10_000, 1, 1));
        assert_eq!(Moment::from_millis(FIRST).iso(), "0000-01-01T00:00:00.000Z");
        assert_eq!(Moment::from_millis(LAST).iso(), "9999-12-31T23:59:59.999Z");
    }

    #[test]
    fn a_date_is_written_as_javascript_does() {
        for (millis, expected) in [
            (0, "Thu Jan 01 1970 00:00:00"),
            (-1, "Wed Dec 31 1969 23:59:59"),
            (1_798_509_007_042, "Tue Dec 29 2026 01:50:07"),
        ] {
            let expected = format!("{expected} GMT+0000 (Coordinated Universal Time)");
            assert_eq!(Moment::from_millis(millis).as_javascript(), expected);
        }
    }
}
