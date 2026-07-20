use std::collections::BTreeMap;

use thiserror::Error;

use daftari_core::{Date, RateTable};

/// Error produced by [`DatedRateTable::table_for`].
#[derive(Debug, Error, PartialEq, Eq)]
pub enum DatedRateError {
    /// No rate table is recorded for the requested date.
    #[error("no rate table recorded for {0}")]
    MissingDate(Date),
}

/// A [`RateTable`] recorded per date, for valuing balances as of a specific
/// day rather than at a single fixed rate.
///
/// Selection is **exact-date only**: there is no "most recent prior date"
/// fallback. A date with no table recorded errors rather than silently
/// reusing a stale rate - callers that want prior-date fallback behavior
/// should look up the nearest recorded date themselves and decide that
/// explicitly, rather than have it happen implicitly here.
#[derive(Debug, Default)]
pub struct DatedRateTable {
    tables: BTreeMap<Date, RateTable>,
}

impl DatedRateTable {
    /// Returns an empty dated rate table.
    pub fn new() -> Self {
        Self::default()
    }

    /// Records `table` as the rate table effective on `date`, replacing any
    /// previous table for that exact date.
    pub fn insert(&mut self, date: Date, table: RateTable) {
        self.tables.insert(date, table);
    }

    /// Returns the rate table recorded for `date`, or
    /// [`DatedRateError::MissingDate`] if none was recorded for that exact
    /// date.
    pub fn table_for(&self, date: Date) -> Result<&RateTable, DatedRateError> {
        self.tables
            .get(&date)
            .ok_or(DatedRateError::MissingDate(date))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use daftari_core::{Currency, Rate};

    fn kes() -> Currency {
        Currency::new("KES", 2).unwrap()
    }

    fn usd() -> Currency {
        Currency::new("USD", 2).unwrap()
    }

    fn d(month: u8, day: u8) -> Date {
        Date::new(2024, month, day).unwrap()
    }

    #[test]
    fn a_recorded_date_resolves_its_own_table() {
        let mut dated = DatedRateTable::new();
        let mut june15_rates = RateTable::new();
        june15_rates.insert(usd(), kes(), Rate::new(130, 1).unwrap());
        dated.insert(d(6, 15), june15_rates);

        let mut june16_rates = RateTable::new();
        june16_rates.insert(usd(), kes(), Rate::new(131, 1).unwrap());
        dated.insert(d(6, 16), june16_rates);

        let table = dated.table_for(d(6, 15)).unwrap();
        assert_eq!(
            table.lookup(usd(), kes()).unwrap(),
            Rate::new(130, 1).unwrap()
        );
        let next_day = dated.table_for(d(6, 16)).unwrap();
        assert_eq!(
            next_day.lookup(usd(), kes()).unwrap(),
            Rate::new(131, 1).unwrap()
        );
    }

    #[test]
    fn a_date_with_no_recorded_table_errors_rather_than_falling_back() {
        let mut dated = DatedRateTable::new();
        dated.insert(d(6, 15), RateTable::new());
        // The 16th has no table of its own; there is no implicit fallback to
        // the 15th's table even though it exists.
        let err = dated.table_for(d(6, 16)).unwrap_err();
        assert_eq!(err, DatedRateError::MissingDate(d(6, 16)));
    }
}
