use serde::{Deserialize, Serialize};
use thiserror::Error;

use daftari_core::Date;

/// Opaque identifier for a fiscal period.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PeriodId(pub u64);

/// Error produced when constructing a [`Period`] with `start > end`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("period start {start} is after its end {end}")]
pub struct InvertedPeriod {
    /// The start the caller supplied.
    pub start: Date,
    /// The end the caller supplied.
    pub end: Date,
}

/// A named span of calendar days: a month, quarter, or fiscal year.
///
/// **The end is inclusive.** A period `start..=end` contains both its start and
/// end date. This is the same convention the store crate uses for as-of
/// boundaries and date ranges, kept consistent so a date that "belongs to" a
/// period is never ambiguous at the edges.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Period {
    id: PeriodId,
    start: Date,
    end: Date,
    label: String,
}

impl Period {
    /// Builds a period `start..=end` labeled `label`. Rejects `start > end`
    /// with [`InvertedPeriod`]; `start == end` is a valid one-day period.
    pub fn new(
        id: PeriodId,
        start: Date,
        end: Date,
        label: impl Into<String>,
    ) -> Result<Self, InvertedPeriod> {
        if start > end {
            return Err(InvertedPeriod { start, end });
        }
        Ok(Self {
            id,
            start,
            end,
            label: label.into(),
        })
    }

    /// Returns the period's id.
    pub fn id(&self) -> PeriodId {
        self.id
    }

    /// Returns the inclusive start date.
    pub fn start(&self) -> Date {
        self.start
    }

    /// Returns the inclusive end date.
    pub fn end(&self) -> Date {
        self.end
    }

    /// Returns the period's human-readable label.
    pub fn label(&self) -> &str {
        &self.label
    }

    /// Returns true when `date` falls within `start..=end`, both ends
    /// included.
    pub fn contains(&self, date: Date) -> bool {
        self.start <= date && date <= self.end
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(month: u8, day: u8) -> Date {
        Date::new(2024, month, day).unwrap()
    }

    #[test]
    fn a_period_can_be_constructed_with_start_before_end() {
        let period = Period::new(PeriodId(1), d(6, 1), d(6, 30), "June 2024").unwrap();
        assert_eq!(period.start(), d(6, 1));
        assert_eq!(period.end(), d(6, 30));
        assert_eq!(period.label(), "June 2024");
    }

    #[test]
    fn a_one_day_period_is_valid() {
        let day = d(6, 15);
        let period = Period::new(PeriodId(1), day, day, "one day").unwrap();
        assert!(period.contains(day));
    }

    #[test]
    fn start_after_end_is_rejected() {
        let err = Period::new(PeriodId(1), d(7, 1), d(6, 30), "backwards").unwrap_err();
        assert_eq!(
            err,
            InvertedPeriod {
                start: d(7, 1),
                end: d(6, 30)
            }
        );
    }

    #[test]
    fn contains_is_inclusive_of_both_ends() {
        let period = Period::new(PeriodId(1), d(6, 1), d(6, 30), "June 2024").unwrap();
        assert!(period.contains(d(6, 1)));
        assert!(period.contains(d(6, 30)));
        assert!(period.contains(d(6, 15)));
        assert!(!period.contains(d(5, 31)));
        assert!(!period.contains(d(7, 1)));
    }
}
