use std::fmt;

use serde::de;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use thiserror::Error;

/// Errors produced when constructing or parsing a [`Date`].
#[derive(Debug, Error, PartialEq, Eq)]
pub enum DateError {
    /// The year, month, or day was outside the valid civil-calendar range.
    #[error("invalid date {year:04}-{month:02}-{day:02}")]
    InvalidDate {
        /// Requested year.
        year: i16,
        /// Requested month.
        month: u8,
        /// Requested day.
        day: u8,
    },
    /// A date string was not in `YYYY-MM-DD` form.
    #[error("invalid date string: {0:?}")]
    InvalidFormat(String),
}

/// A civil date in the proleptic Gregorian calendar, with no time zone.
///
/// Dates are business ("value") dates: they say which day a posting belongs to,
/// never when it was recorded. Ordering is chronological. Leap years follow the
/// Gregorian rule (divisible by 4, except centuries not divisible by 400).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date {
    year: i16,
    month: u8,
    day: u8,
}

impl Date {
    /// Builds a date, validating that the month is 1–12 and the day exists in that
    /// month of that year. Errors with [`DateError::InvalidDate`] otherwise.
    pub fn new(year: i16, month: u8, day: u8) -> Result<Self, DateError> {
        if !(1..=12).contains(&month) || day == 0 || day > days_in_month(year, month) {
            return Err(DateError::InvalidDate { year, month, day });
        }
        Ok(Self { year, month, day })
    }

    /// Parses a `YYYY-MM-DD` string. Errors with [`DateError::InvalidFormat`] on a
    /// malformed string and [`DateError::InvalidDate`] on a well-formed string that
    /// names a nonexistent day.
    pub fn parse(input: &str) -> Result<Self, DateError> {
        let bad = || DateError::InvalidFormat(input.to_owned());
        let mut parts = input.split('-');
        let year = parts.next().ok_or_else(bad)?;
        let month = parts.next().ok_or_else(bad)?;
        let day = parts.next().ok_or_else(bad)?;
        if parts.next().is_some() || year.len() != 4 || month.len() != 2 || day.len() != 2 {
            return Err(bad());
        }
        let year: i16 = year.parse().map_err(|_| bad())?;
        let month: u8 = month.parse().map_err(|_| bad())?;
        let day: u8 = day.parse().map_err(|_| bad())?;
        Date::new(year, month, day)
    }

    /// Returns the calendar year.
    pub fn year(&self) -> i16 {
        self.year
    }

    /// Returns the calendar month, 1–12.
    pub fn month(&self) -> u8 {
        self.month
    }

    /// Returns the day of the month, 1-based.
    pub fn day(&self) -> u8 {
        self.day
    }

    /// Returns the signed number of days from `self` to `other`: positive when
    /// `other` is later. Computed via each date's day number, so it is exact across
    /// month, year, and leap-year boundaries.
    pub fn days_between(&self, other: &Date) -> i64 {
        other.day_number() - self.day_number()
    }

    /// Days since an arbitrary fixed epoch, used only for date arithmetic.
    fn day_number(&self) -> i64 {
        let year = i64::from(self.year);
        let month = i64::from(self.month);
        let day = i64::from(self.day);
        // Standard civil-calendar day count: shift the year to start in March so
        // leap days fall at the end, then count whole years and month offsets.
        let adjusted_year = if month <= 2 { year - 1 } else { year };
        let era_days = adjusted_year * 365 + adjusted_year.div_euclid(4)
            - adjusted_year.div_euclid(100)
            + adjusted_year.div_euclid(400);
        let month_index = if month > 2 { month - 3 } else { month + 9 };
        let month_days = (153 * month_index + 2) / 5;
        era_days + month_days + day
    }
}

/// Number of days in `month` of `year` under the Gregorian leap rule.
fn days_in_month(year: i16, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

fn is_leap_year(year: i16) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

impl Serialize for Date {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for Date {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Date::parse(&s).map_err(de::Error::custom)
    }
}

/// Error produced when constructing an inverted [`DateRange`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("inverted date range: {from} is after {to}")]
pub struct InvertedRange {
    /// The start the caller supplied.
    pub from: Date,
    /// The end the caller supplied.
    pub to: Date,
}

/// An inclusive range of civil dates: `from..=to`, with `from <= to` guaranteed
/// at construction.
///
/// Both ends are inclusive, matching the ledger's single boundary rule (an as-of
/// query at `date` includes postings dated exactly `date`). A one-day range has
/// `from == to` and contains exactly that day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct DateRange {
    from: Date,
    to: Date,
}

impl DateRange {
    /// Builds the range `from..=to`, rejecting `from > to` with
    /// [`InvertedRange`]. `from == to` is a valid one-day range.
    pub fn new(from: Date, to: Date) -> Result<Self, InvertedRange> {
        if from > to {
            return Err(InvertedRange { from, to });
        }
        Ok(Self { from, to })
    }

    /// Returns the inclusive start of the range.
    pub fn from(&self) -> Date {
        self.from
    }

    /// Returns the inclusive end of the range.
    pub fn to(&self) -> Date {
        self.to
    }

    /// Returns true when `date` lies within the range, both ends included.
    pub fn contains(&self, date: Date) -> bool {
        self.from <= date && date <= self.to
    }

    /// Returns the number of civil days the range spans; a one-day range spans 1.
    pub fn span_days(&self) -> i64 {
        self.from.days_between(&self.to) + 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i16, m: u8, day: u8) -> Date {
        Date::new(y, m, day).unwrap()
    }

    #[test]
    fn new_accepts_valid_civil_dates() {
        assert_eq!(d(2024, 2, 29).day(), 29);
        assert_eq!(d(2024, 12, 31).month(), 12);
    }

    #[test]
    fn new_rejects_nonexistent_days() {
        assert!(Date::new(2023, 2, 29).is_err());
        assert!(Date::new(2100, 2, 29).is_err());
        assert!(Date::new(2000, 2, 29).is_ok());
        assert!(Date::new(2024, 4, 31).is_err());
        assert!(Date::new(2024, 13, 1).is_err());
        assert!(Date::new(2024, 0, 1).is_err());
        assert!(Date::new(2024, 1, 0).is_err());
    }

    #[test]
    fn ordering_is_chronological() {
        assert!(d(2023, 12, 31) < d(2024, 1, 1));
        assert!(d(2024, 1, 31) < d(2024, 2, 1));
        assert!(d(2024, 6, 15) == d(2024, 6, 15));
    }

    #[test]
    fn days_between_is_exact_across_boundaries() {
        assert_eq!(d(2024, 1, 1).days_between(&d(2024, 1, 2)), 1);
        assert_eq!(d(2024, 1, 2).days_between(&d(2024, 1, 1)), -1);
        // 2024 is a leap year: February contributes 29 days.
        assert_eq!(d(2024, 2, 1).days_between(&d(2024, 3, 1)), 29);
        assert_eq!(d(2023, 2, 1).days_between(&d(2023, 3, 1)), 28);
        assert_eq!(d(2023, 1, 1).days_between(&d(2024, 1, 1)), 365);
        assert_eq!(d(2024, 1, 1).days_between(&d(2025, 1, 1)), 366);
    }

    #[test]
    fn display_and_parse_round_trip() {
        for date in [d(2024, 1, 5), d(1999, 12, 31), d(2000, 2, 29)] {
            assert_eq!(Date::parse(&date.to_string()).unwrap(), date);
        }
        assert_eq!(d(2024, 1, 5).to_string(), "2024-01-05");
    }

    #[test]
    fn parse_rejects_malformed_strings() {
        for input in [
            "2024/01/05",
            "2024-1-5",
            "24-01-05",
            "2024-01",
            "abcd-ef-gh",
            "",
        ] {
            assert!(
                matches!(Date::parse(input), Err(DateError::InvalidFormat(_))),
                "{input:?}"
            );
        }
        assert!(matches!(
            Date::parse("2023-02-29"),
            Err(DateError::InvalidDate { .. })
        ));
    }

    #[test]
    fn serde_round_trips_as_an_iso_string() {
        let date = d(2024, 6, 15);
        let json = serde_json::to_string(&date).unwrap();
        assert_eq!(json, r#""2024-06-15""#);
        assert_eq!(serde_json::from_str::<Date>(&json).unwrap(), date);
        assert!(serde_json::from_str::<Date>(r#""2024-13-01""#).is_err());
    }

    #[test]
    fn a_range_contains_both_of_its_ends() {
        let range = DateRange::new(
            Date::new(2024, 6, 10).unwrap(),
            Date::new(2024, 6, 20).unwrap(),
        )
        .unwrap();
        assert!(range.contains(Date::new(2024, 6, 10).unwrap()));
        assert!(range.contains(Date::new(2024, 6, 15).unwrap()));
        assert!(range.contains(Date::new(2024, 6, 20).unwrap()));
        assert!(!range.contains(Date::new(2024, 6, 9).unwrap()));
        assert!(!range.contains(Date::new(2024, 6, 21).unwrap()));
    }

    #[test]
    fn a_one_day_range_is_valid_and_spans_one_day() {
        let day = Date::new(2024, 2, 29).unwrap();
        let range = DateRange::new(day, day).unwrap();
        assert!(range.contains(day));
        assert_eq!(range.span_days(), 1);
    }

    #[test]
    fn an_inverted_range_is_rejected_with_both_ends_reported() {
        let from = Date::new(2024, 7, 1).unwrap();
        let to = Date::new(2024, 6, 30).unwrap();
        let err = DateRange::new(from, to).unwrap_err();
        assert_eq!(err, InvertedRange { from, to });
        assert_eq!(
            err.to_string(),
            "inverted date range: 2024-07-01 is after 2024-06-30"
        );
    }

    #[test]
    fn span_crosses_month_year_and_leap_boundaries_correctly() {
        // 2024 is a leap year: Feb 28 -> Mar 1 spans 3 civil days (28, 29, 1).
        let leap = DateRange::new(
            Date::new(2024, 2, 28).unwrap(),
            Date::new(2024, 3, 1).unwrap(),
        )
        .unwrap();
        assert_eq!(leap.span_days(), 3);
        // 2023 is not: the same endpoints span 2 days.
        let common = DateRange::new(
            Date::new(2023, 2, 28).unwrap(),
            Date::new(2023, 3, 1).unwrap(),
        )
        .unwrap();
        assert_eq!(common.span_days(), 2);
        let year_end = DateRange::new(
            Date::new(2024, 12, 31).unwrap(),
            Date::new(2025, 1, 1).unwrap(),
        )
        .unwrap();
        assert_eq!(year_end.span_days(), 2);
    }
}
