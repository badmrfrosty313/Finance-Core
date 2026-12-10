//! Strict Gregorian calendar dates in ISO-8601 `YYYY-MM-DD` form.
//!
//! FinanceCore stores dates as text. A date is accepted only if it is exactly
//! ten characters, zero-padded, in the supported year range, and names a real
//! day: month 1-12 and a day that exists in that month, with Gregorian leap
//! years (divisible by 4, except centuries not divisible by 400). There is no
//! normalization: `2026-02-30` is rejected, never turned into March 2.
//!
//! The database enforces the same rule independently (`date(x) IS x` plus the
//! year floor in migration 0003).

use std::fmt;

use crate::error::{AppError, AppResult};

pub const MIN_YEAR: i32 = 1900;
pub const MAX_YEAR: i32 = 9999;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date {
    year: i32,
    month: u32,
    day: u32,
}

pub fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

/// Days in `month` (1-12) of `year`; 0 for an invalid month.
pub fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

impl Date {
    pub fn new(year: i32, month: u32, day: u32) -> AppResult<Date> {
        if !(MIN_YEAR..=MAX_YEAR).contains(&year) {
            return Err(AppError::validation(format!(
                "year {year} is outside the supported range {MIN_YEAR}-{MAX_YEAR}"
            )));
        }
        if !(1..=12).contains(&month) {
            return Err(AppError::validation(format!(
                "month {month} does not exist"
            )));
        }
        let last = days_in_month(year, month);
        if day == 0 || day > last {
            return Err(AppError::validation(format!(
                "{year:04}-{month:02} has no day {day} (it has {last} days)"
            )));
        }
        Ok(Date { year, month, day })
    }

    /// Parse `YYYY-MM-DD` exactly. Anything else is a validation error.
    pub fn parse(text: &str) -> AppResult<Date> {
        let shape_error =
            || AppError::validation(format!("'{text}' is not a date in YYYY-MM-DD form"));
        let bytes = text.as_bytes();
        let shaped = bytes.len() == 10
            && bytes[4] == b'-'
            && bytes[7] == b'-'
            && bytes
                .iter()
                .enumerate()
                .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit());
        if !shaped {
            return Err(shape_error());
        }
        let number = |range: std::ops::Range<usize>| -> AppResult<u32> {
            text.get(range)
                .and_then(|part| part.parse::<u32>().ok())
                .ok_or_else(shape_error)
        };
        let year = i32::try_from(number(0..4)?).map_err(|_| shape_error())?;
        Date::new(year, number(5..7)?, number(8..10)?).map_err(|err| {
            AppError::validation(format!("'{text}' is not a valid calendar date: {err}"))
        })
    }

    pub fn year(&self) -> i32 {
        self.year
    }

    pub fn month(&self) -> u32 {
        self.month
    }

    pub fn day(&self) -> u32 {
        self.day
    }

    /// The last day of this date's month.
    pub fn end_of_month(&self) -> Date {
        Date {
            day: days_in_month(self.year, self.month),
            ..*self
        }
    }
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leap_year_rules() {
        assert!(is_leap_year(2024));
        assert!(is_leap_year(2000), "divisible by 400");
        assert!(!is_leap_year(1900), "century not divisible by 400");
        assert!(!is_leap_year(2100));
        assert!(!is_leap_year(2026));
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2026, 2), 28);
        assert_eq!(days_in_month(2000, 2), 29);
        assert_eq!(days_in_month(1900, 2), 28);
        assert_eq!(days_in_month(2026, 13), 0);
    }

    #[test]
    fn accepts_real_dates() {
        for ok in [
            "2024-02-29",
            "2000-02-29",
            "1900-01-01",
            "9999-12-31",
            "2026-04-30",
            "2026-12-31",
            "2026-01-31",
        ] {
            assert_eq!(Date::parse(ok).unwrap().to_string(), ok);
        }
    }

    #[test]
    fn rejects_impossible_and_malformed_dates() {
        for bad in [
            "2023-02-29",
            "1900-02-29",
            "2100-02-29",
            "2026-02-30",
            "2026-04-31",
            "2026-06-31",
            "2026-09-31",
            "2026-11-31",
            "2026-01-32",
            "2026-13-01",
            "2026-00-10",
            "2026-01-00",
            "1899-12-31",
            "0000-01-01",
            "2026-1-01",
            "2026-01-1",
            "26-01-01",
            "2026/01/01",
            "2026-01-01 ",
            " 2026-01-01",
            "2026-01-01T00:00",
            "+2026-01-01",
            "２０２６-01-01",
            "",
        ] {
            assert!(Date::parse(bad).is_err(), "{bad:?} should be rejected");
        }
    }

    #[test]
    fn end_of_month_respects_leap_years() {
        assert_eq!(
            Date::parse("2024-02-10")
                .unwrap()
                .end_of_month()
                .to_string(),
            "2024-02-29"
        );
        assert_eq!(
            Date::parse("2026-02-10")
                .unwrap()
                .end_of_month()
                .to_string(),
            "2026-02-28"
        );
        assert_eq!(
            Date::parse("2026-07-04")
                .unwrap()
                .end_of_month()
                .to_string(),
            "2026-07-31"
        );
    }
}
