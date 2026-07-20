use serde::Deserialize;
use thiserror::Error;

use daftari_core::{AccountId, Date};

use crate::period::{Period, PeriodId};

/// Error produced when inserting into a [`FiscalCalendar`].
#[derive(Debug, Error, PartialEq, Eq)]
pub enum CalendarError {
    /// The new period's span overlaps an existing period's span.
    #[error("period {new:?} overlaps existing period {existing:?}")]
    Overlap {
        /// The id of the period being inserted.
        new: PeriodId,
        /// The id of the existing period it overlaps.
        existing: PeriodId,
    },
    /// A period with this id is already registered.
    #[error("duplicate period id {0:?}")]
    DuplicateId(PeriodId),
    /// A calendar fixture could not be parsed as JSON in the expected shape.
    #[error("malformed calendar fixture: {0}")]
    MalformedFixture(String),
}

/// An ordered, non-overlapping set of fiscal periods.
///
/// Periods are kept sorted by start date. Gaps between periods are permitted -
/// a calendar need not cover every date - but two periods may never share a
/// date; that is checked at insertion, not resolved arbitrarily by whichever
/// is inserted first.
#[derive(Debug, Default)]
pub struct FiscalCalendar {
    periods: Vec<Period>,
    retained_earnings: Option<AccountId>,
}

impl FiscalCalendar {
    /// Returns an empty calendar.
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts `period`, keeping the calendar sorted by start date. Rejects a
    /// duplicate id or any overlap with an existing period's inclusive span.
    pub fn insert(&mut self, period: Period) -> Result<(), CalendarError> {
        if self.periods.iter().any(|p| p.id() == period.id()) {
            return Err(CalendarError::DuplicateId(period.id()));
        }
        if let Some(existing) = self
            .periods
            .iter()
            .find(|p| p.start() <= period.end() && period.start() <= p.end())
        {
            return Err(CalendarError::Overlap {
                new: period.id(),
                existing: existing.id(),
            });
        }
        let insert_at = self.periods.partition_point(|p| p.start() < period.start());
        self.periods.insert(insert_at, period);
        Ok(())
    }

    /// Iterates every period in start-date order.
    pub fn periods(&self) -> impl Iterator<Item = &Period> {
        self.periods.iter()
    }

    /// Returns the number of periods in the calendar.
    pub fn len(&self) -> usize {
        self.periods.len()
    }

    /// Returns true when the calendar has no periods.
    pub fn is_empty(&self) -> bool {
        self.periods.is_empty()
    }

    /// Returns the period containing `date`, if any. Since periods never
    /// overlap, at most one can contain a given date; a date in a gap between
    /// periods returns `None`.
    pub fn period_for(&self, date: Date) -> Option<&Period> {
        self.periods.iter().find(|p| p.contains(date))
    }

    /// Returns every period whose span intersects `from..=to` (inclusive at
    /// both ends), in start-date order. A period is included as soon as it
    /// overlaps the range at all - a partial overlap at either edge still
    /// counts.
    pub fn periods_in_range(&self, from: Date, to: Date) -> Vec<&Period> {
        self.periods
            .iter()
            .filter(|p| p.start() <= to && from <= p.end())
            .collect()
    }

    /// Returns true when every consecutive pair of periods is contiguous: the
    /// start of one is exactly the day after the end of the previous, with no
    /// gap and (guaranteed already by `insert`) no overlap. A calendar with
    /// zero or one periods is trivially contiguous.
    pub fn is_contiguous(&self) -> bool {
        self.periods
            .windows(2)
            .all(|pair| pair[0].end().days_between(&pair[1].start()) == 1)
    }

    /// Loads a calendar from a JSON array of periods, inserting each one in
    /// file order. An overlap or duplicate id anywhere in the fixture is
    /// reported as [`CalendarError`], with no partial calendar left behind -
    /// callers see either a fully valid calendar or an error, never a
    /// half-loaded one.
    /// Returns the period containing the date `now` reports, using a
    /// caller-supplied `now: Date` rather than reading any clock directly -
    /// the period crate has no dependency on `daftari-store`'s `Clock` trait,
    /// so callers resolve "today" themselves (e.g. from a store `Clock`) and
    /// pass the resulting date in. Deterministic for a fixed `now`.
    pub fn current_period(&self, now: Date) -> Option<&Period> {
        self.period_for(now)
    }

    /// Configures the account that closing entries roll net revenue and
    /// expense into. Required before [`crate::closing_entry_for`] can be
    /// called; see [`crate::ClosingError::MissingRetainedEarnings`].
    pub fn set_retained_earnings(&mut self, account: AccountId) {
        self.retained_earnings = Some(account);
    }

    /// Returns the configured retained-earnings account, if any.
    pub fn retained_earnings(&self) -> Option<AccountId> {
        self.retained_earnings
    }

    pub fn from_json(json: &str) -> Result<Self, CalendarError> {
        let periods: Vec<PeriodRepr> = serde_json::from_str(json)
            .map_err(|e| CalendarError::MalformedFixture(e.to_string()))?;
        let mut calendar = FiscalCalendar::new();
        for repr in periods {
            let period = Period::new(repr.id, repr.start, repr.end, repr.label)
                .map_err(|e| CalendarError::MalformedFixture(e.to_string()))?;
            calendar.insert(period)?;
        }
        Ok(calendar)
    }
}

#[derive(Deserialize)]
struct PeriodRepr {
    id: PeriodId,
    start: Date,
    end: Date,
    label: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use daftari_core::Date;

    fn d(month: u8, day: u8) -> Date {
        Date::new(2024, month, day).unwrap()
    }

    fn period(id: u64, start: (u8, u8), end: (u8, u8)) -> Period {
        Period::new(
            PeriodId(id),
            d(start.0, start.1),
            d(end.0, end.1),
            format!("period-{id}"),
        )
        .unwrap()
    }

    #[test]
    fn periods_are_kept_in_start_date_order_regardless_of_insertion_order() {
        let mut calendar = FiscalCalendar::new();
        calendar.insert(period(2, (7, 1), (7, 31))).unwrap();
        calendar.insert(period(1, (6, 1), (6, 30))).unwrap();
        calendar.insert(period(3, (8, 1), (8, 31))).unwrap();
        let ids: Vec<PeriodId> = calendar.periods().map(|p| p.id()).collect();
        assert_eq!(ids, [PeriodId(1), PeriodId(2), PeriodId(3)]);
    }

    #[test]
    fn overlapping_periods_are_rejected() {
        let mut calendar = FiscalCalendar::new();
        calendar.insert(period(1, (6, 1), (6, 30))).unwrap();
        let err = calendar.insert(period(2, (6, 15), (7, 15))).unwrap_err();
        assert_eq!(
            err,
            CalendarError::Overlap {
                new: PeriodId(2),
                existing: PeriodId(1),
            }
        );
    }

    #[test]
    fn a_shared_boundary_day_counts_as_an_overlap() {
        let mut calendar = FiscalCalendar::new();
        calendar.insert(period(1, (6, 1), (6, 30))).unwrap();
        // Starting exactly on the previous period's end date overlaps by one day.
        let err = calendar.insert(period(2, (6, 30), (7, 31))).unwrap_err();
        assert!(matches!(err, CalendarError::Overlap { .. }));
    }

    #[test]
    fn a_gap_between_periods_is_permitted() {
        let mut calendar = FiscalCalendar::new();
        calendar.insert(period(1, (6, 1), (6, 30))).unwrap();
        // July 1-14 is a gap; the next period starts on the 15th.
        assert!(calendar.insert(period(2, (7, 15), (7, 31))).is_ok());
        assert_eq!(calendar.len(), 2);
    }

    #[test]
    fn a_duplicate_id_is_rejected_even_with_a_disjoint_span() {
        let mut calendar = FiscalCalendar::new();
        calendar.insert(period(1, (6, 1), (6, 30))).unwrap();
        let err = calendar.insert(period(1, (8, 1), (8, 31))).unwrap_err();
        assert_eq!(err, CalendarError::DuplicateId(PeriodId(1)));
    }

    #[test]
    fn period_for_finds_the_period_containing_a_mid_range_date() {
        let mut calendar = FiscalCalendar::new();
        calendar.insert(period(1, (6, 1), (6, 30))).unwrap();
        calendar.insert(period(2, (7, 1), (7, 31))).unwrap();
        let found = calendar.period_for(d(6, 15)).unwrap();
        assert_eq!(found.id(), PeriodId(1));
    }

    #[test]
    fn period_for_is_inclusive_on_both_boundary_days() {
        let mut calendar = FiscalCalendar::new();
        calendar.insert(period(1, (6, 1), (6, 30))).unwrap();
        assert_eq!(calendar.period_for(d(6, 1)).unwrap().id(), PeriodId(1));
        assert_eq!(calendar.period_for(d(6, 30)).unwrap().id(), PeriodId(1));
    }

    #[test]
    fn period_for_a_date_in_a_gap_is_none() {
        let mut calendar = FiscalCalendar::new();
        calendar.insert(period(1, (6, 1), (6, 30))).unwrap();
        calendar.insert(period(2, (7, 15), (7, 31))).unwrap();
        assert!(calendar.period_for(d(7, 5)).is_none());
    }

    #[test]
    fn periods_in_range_returns_a_single_fully_contained_period() {
        let mut calendar = FiscalCalendar::new();
        calendar.insert(period(1, (6, 1), (6, 30))).unwrap();
        calendar.insert(period(2, (7, 1), (7, 31))).unwrap();
        let found = calendar.periods_in_range(d(6, 10), d(6, 20));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id(), PeriodId(1));
    }

    #[test]
    fn periods_in_range_returns_every_period_the_window_spans() {
        let mut calendar = FiscalCalendar::new();
        calendar.insert(period(1, (6, 1), (6, 30))).unwrap();
        calendar.insert(period(2, (7, 1), (7, 31))).unwrap();
        calendar.insert(period(3, (8, 1), (8, 31))).unwrap();
        let found = calendar.periods_in_range(d(6, 15), d(8, 15));
        let ids: Vec<PeriodId> = found.iter().map(|p| p.id()).collect();
        assert_eq!(ids, [PeriodId(1), PeriodId(2), PeriodId(3)]);
    }

    #[test]
    fn periods_in_range_includes_a_period_only_partially_overlapped_at_the_edge() {
        let mut calendar = FiscalCalendar::new();
        calendar.insert(period(1, (6, 1), (6, 30))).unwrap();
        calendar.insert(period(2, (7, 1), (7, 31))).unwrap();
        // Window starts mid-June, ends mid-July: both periods partially
        // overlap and both must be returned.
        let found = calendar.periods_in_range(d(6, 20), d(7, 10));
        let ids: Vec<PeriodId> = found.iter().map(|p| p.id()).collect();
        assert_eq!(ids, [PeriodId(1), PeriodId(2)]);
    }

    #[test]
    fn periods_in_range_over_a_gap_with_no_periods_is_empty() {
        let mut calendar = FiscalCalendar::new();
        calendar.insert(period(1, (6, 1), (6, 30))).unwrap();
        calendar.insert(period(2, (8, 1), (8, 31))).unwrap();
        assert!(calendar.periods_in_range(d(7, 1), d(7, 31)).is_empty());
    }

    #[test]
    fn a_calendar_generated_from_monthly_periods_is_contiguous() {
        let mut calendar = FiscalCalendar::new();
        for period in crate::generate::monthly_periods(2024, 1) {
            calendar.insert(period).unwrap();
        }
        assert!(calendar.is_contiguous());
    }

    #[test]
    fn a_calendar_with_a_gap_is_not_contiguous() {
        let mut calendar = FiscalCalendar::new();
        calendar.insert(period(1, (6, 1), (6, 30))).unwrap();
        calendar.insert(period(2, (7, 15), (7, 31))).unwrap();
        assert!(!calendar.is_contiguous());
    }

    #[test]
    fn a_calendar_with_zero_or_one_periods_is_trivially_contiguous() {
        let empty = FiscalCalendar::new();
        assert!(empty.is_contiguous());
        let mut single = FiscalCalendar::new();
        single.insert(period(1, (6, 1), (6, 30))).unwrap();
        assert!(single.is_contiguous());
    }

    #[test]
    fn current_period_is_deterministic_for_a_fixed_date() {
        let mut calendar = FiscalCalendar::new();
        calendar.insert(period(1, (6, 1), (6, 30))).unwrap();
        assert_eq!(calendar.current_period(d(6, 15)).unwrap().id(), PeriodId(1));
        // Calling again with the same date gives the same answer.
        assert_eq!(calendar.current_period(d(6, 15)).unwrap().id(), PeriodId(1));
    }

    #[test]
    fn current_period_outside_the_calendar_is_none() {
        let mut calendar = FiscalCalendar::new();
        calendar.insert(period(1, (6, 1), (6, 30))).unwrap();
        assert!(calendar.current_period(d(12, 25)).is_none());
    }

    #[test]
    fn a_fresh_calendar_has_no_retained_earnings_account() {
        let calendar = FiscalCalendar::new();
        assert_eq!(calendar.retained_earnings(), None);
    }

    #[test]
    fn set_retained_earnings_is_readable_back() {
        let mut calendar = FiscalCalendar::new();
        calendar.set_retained_earnings(daftari_core::AccountId(42));
        assert_eq!(
            calendar.retained_earnings(),
            Some(daftari_core::AccountId(42))
        );
    }

    #[test]
    fn a_calendar_loads_from_a_valid_fixture() {
        let json = include_str!("../../../fixtures/calendar.json");
        let calendar = FiscalCalendar::from_json(json).unwrap();
        assert_eq!(calendar.len(), 12);
        assert!(calendar.is_contiguous());
    }

    #[test]
    fn an_overlapping_fixture_is_rejected() {
        let json = r#"[
            {"id": 1, "start": "2024-06-01", "end": "2024-06-30", "label": "June"},
            {"id": 2, "start": "2024-06-15", "end": "2024-07-15", "label": "Overlap"}
        ]"#;
        let err = FiscalCalendar::from_json(json).unwrap_err();
        assert!(matches!(err, CalendarError::Overlap { .. }));
    }

    #[test]
    fn a_new_calendar_is_empty() {
        let calendar = FiscalCalendar::new();
        assert!(calendar.is_empty());
        assert_eq!(calendar.len(), 0);
    }
}
