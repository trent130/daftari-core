use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use daftari_core::{Currency, Date, Money, RateTable, Rounding};

use crate::valuation::{valuation, ValuationError};

/// A stable, reusable record of a valuation: every currency leg's converted
/// amount alongside the reporting total, captured together so a report can
/// reuse one valuation pass instead of re-querying rates repeatedly.
///
/// Stored as `(Currency, Money)` pairs rather than a `BTreeMap<Currency,
/// Money>`: JSON object keys must be strings, and `Currency` is a compound
/// type, so a map keyed by it cannot round-trip through `serde_json` - the
/// same constraint `daftari_store::Snapshot` works around. The pairs are
/// still produced in deterministic currency-code order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValuationSnapshot {
    /// The date this valuation is as of, when the caller supplied one.
    pub as_of: Option<Date>,
    /// The currency every leg was converted into.
    pub reporting_currency: Currency,
    /// Each source currency's balance and its converted amount, in
    /// currency-code order.
    pub legs: Vec<(Currency, Money)>,
    /// The sum of every leg's converted amount, in `reporting_currency`.
    pub total: Money,
}

impl ValuationSnapshot {
    /// Builds a snapshot by valuing `balances` into `reporting_currency` with
    /// `rate_table`, recording each converted leg alongside the total.
    /// `as_of` is carried through unchanged for the caller's own record-keeping
    /// - this function does not use it to select a rate table itself; pair it
    /// with `DatedRateTable::table_for` first if that's needed.
    pub fn build(
        balances: &BTreeMap<Currency, i128>,
        reporting_currency: Currency,
        rate_table: &RateTable,
        mode: Rounding,
        as_of: Option<Date>,
    ) -> Result<Self, ValuationError> {
        let mut legs = Vec::with_capacity(balances.len());
        for (&currency, &minor_units) in balances {
            let leg = Money::new(minor_units, currency);
            let valued = rate_table.convert(&leg, reporting_currency, mode)?;
            legs.push((currency, valued));
        }
        let total = valuation(balances, reporting_currency, rate_table, mode)?;
        Ok(Self {
            as_of,
            reporting_currency,
            legs,
            total,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use daftari_core::Rate;

    fn kes() -> Currency {
        Currency::new("KES", 2).unwrap()
    }

    fn usd() -> Currency {
        Currency::new("USD", 2).unwrap()
    }

    fn sample_table() -> RateTable {
        let mut table = RateTable::new();
        table.insert(usd(), kes(), Rate::new(130, 1).unwrap());
        table
    }

    #[test]
    fn building_the_same_snapshot_twice_is_stable() {
        let mut balances = BTreeMap::new();
        balances.insert(usd(), 10_000);
        balances.insert(kes(), 5_000);
        let table = sample_table();
        let first =
            ValuationSnapshot::build(&balances, kes(), &table, Rounding::HalfUp, None).unwrap();
        let second =
            ValuationSnapshot::build(&balances, kes(), &table, Rounding::HalfUp, None).unwrap();
        assert_eq!(first, second);
        assert_eq!(
            first.legs,
            vec![
                (kes(), Money::new(5_000, kes())),
                (usd(), Money::new(1_300_000, kes()))
            ]
        );
        assert_eq!(first.total, Money::new(1_305_000, kes()));
    }

    #[test]
    fn a_snapshot_round_trips_through_serde() {
        let mut balances = BTreeMap::new();
        balances.insert(usd(), 10_000);
        let table = sample_table();
        let snapshot = ValuationSnapshot::build(
            &balances,
            kes(),
            &table,
            Rounding::HalfUp,
            Some(Date::new(2024, 6, 30).unwrap()),
        )
        .unwrap();
        let json = serde_json::to_string(&snapshot).unwrap();
        let back: ValuationSnapshot = serde_json::from_str(&json).unwrap();
        assert_eq!(back, snapshot);
    }
}
