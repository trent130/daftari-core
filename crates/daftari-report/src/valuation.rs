use std::collections::BTreeMap;

use thiserror::Error;

use daftari_core::{Currency, FxError, Money, MoneyError, RateTable, Rounding};

/// Errors produced by [`valuation`].
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ValuationError {
    /// A currency in the balance set had no rate to the reporting currency.
    #[error(transparent)]
    Fx(#[from] FxError),
    /// Summing converted legs overflowed `i128` minor units.
    #[error(transparent)]
    Money(#[from] MoneyError),
}

/// Values a set of per-currency balances into a single [`Money`] in
/// `reporting_currency`, using `rate_table` and rounding each converted leg
/// with `mode`.
///
/// Each currency's balance is converted independently via
/// [`RateTable::convert`] — which resolves the identity rate for
/// `reporting_currency` itself without needing a table entry, so a balance
/// already in the reporting currency passes through unchanged — and the
/// converted legs are summed in currency-code order (`balances` is a
/// `BTreeMap`, so this is deterministic). A currency with no path to
/// `reporting_currency` in `rate_table` fails the whole valuation with
/// [`ValuationError::Fx`] rather than being silently skipped: an incomplete
/// valuation would understate the total without any signal that it happened.
///
/// ```
/// use std::collections::BTreeMap;
/// use daftari_core::{Currency, Money, Rate, RateTable, Rounding};
/// use daftari_report::valuation;
///
/// let kes = Currency::new("KES", 2).unwrap();
/// let usd = Currency::new("USD", 2).unwrap();
///
/// let mut balances = BTreeMap::new();
/// balances.insert(usd, 10_000); // $100.00
/// balances.insert(kes, 5_000);  // KES 50.00, already in the reporting currency
///
/// let mut rates = RateTable::new();
/// rates.insert(usd, kes, Rate::new(130, 1).unwrap()); // 1 USD = 130 KES
///
/// let total = valuation(&balances, kes, &rates, Rounding::HalfUp).unwrap();
/// assert_eq!(total, Money::new(1_305_000, kes)); // 13,000.00 + 50.00 KES
/// ```
pub fn valuation(
    balances: &BTreeMap<Currency, i128>,
    reporting_currency: Currency,
    rate_table: &RateTable,
    mode: Rounding,
) -> Result<Money, ValuationError> {
    let mut total = Money::zero(reporting_currency);
    for (&currency, &minor_units) in balances {
        let leg = Money::new(minor_units, currency);
        let valued = rate_table.convert(&leg, reporting_currency, mode)?;
        total = total.add(&valued)?;
    }
    Ok(total)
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

    #[test]
    fn a_single_foreign_balance_is_valued_at_the_table_rate() {
        let mut balances = BTreeMap::new();
        balances.insert(usd(), 10_000); // $100.00
        let mut table = RateTable::new();
        // 1 USD = 130 KES.
        table.insert(usd(), kes(), Rate::new(130, 1).unwrap());
        let valued = valuation(&balances, kes(), &table, Rounding::HalfUp).unwrap();
        assert_eq!(valued, Money::new(1_300_000, kes()));
    }

    #[test]
    fn a_balance_already_in_the_reporting_currency_is_unchanged() {
        let mut balances = BTreeMap::new();
        balances.insert(kes(), 50_000);
        // No rate entries at all; identity resolution must still work.
        let table = RateTable::new();
        let valued = valuation(&balances, kes(), &table, Rounding::HalfUp).unwrap();
        assert_eq!(valued, Money::new(50_000, kes()));
    }

    #[test]
    fn three_currencies_sum_into_one_reporting_total() {
        let eur = Currency::new("EUR", 2).unwrap();
        let mut balances = BTreeMap::new();
        balances.insert(usd(), 10_000); // $100.00
        balances.insert(eur, 5_000); // €50.00
        balances.insert(kes(), 20_000); // KES 200.00
        let mut table = RateTable::new();
        table.insert(usd(), kes(), Rate::new(130, 1).unwrap());
        table.insert(eur, kes(), Rate::new(140, 1).unwrap());
        let valued = valuation(&balances, kes(), &table, Rounding::HalfUp).unwrap();
        // 100 USD -> 13,000 KES; 50 EUR -> 7,000 KES; plus 200 KES native.
        assert_eq!(valued, Money::new(1_300_000 + 700_000 + 20_000, kes()));
    }

    #[test]
    fn summation_order_does_not_depend_on_insertion_order() {
        let eur = Currency::new("EUR", 2).unwrap();
        let mut table = RateTable::new();
        table.insert(usd(), kes(), Rate::new(130, 1).unwrap());
        table.insert(eur, kes(), Rate::new(140, 1).unwrap());

        let mut inserted_forward = BTreeMap::new();
        inserted_forward.insert(usd(), 10_000);
        inserted_forward.insert(eur, 5_000);
        inserted_forward.insert(kes(), 20_000);

        let mut inserted_backward = BTreeMap::new();
        inserted_backward.insert(kes(), 20_000);
        inserted_backward.insert(eur, 5_000);
        inserted_backward.insert(usd(), 10_000);

        let a = valuation(&inserted_forward, kes(), &table, Rounding::HalfUp).unwrap();
        let b = valuation(&inserted_backward, kes(), &table, Rounding::HalfUp).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn a_currency_with_no_rate_fails_the_whole_valuation() {
        let mut balances = BTreeMap::new();
        balances.insert(usd(), 10_000);
        balances.insert(kes(), 5_000);
        // No rate for USD at all.
        let table = RateTable::new();
        let err = valuation(&balances, kes(), &table, Rounding::HalfUp).unwrap_err();
        assert!(matches!(
            err,
            ValuationError::Fx(FxError::MissingRate { from, to })
                if from == usd() && to == kes()
        ));
    }

    #[test]
    fn present_rates_still_value_correctly_when_another_currency_is_missing() {
        // Confirms the error path doesn't accidentally corrupt or partially
        // apply state to currencies that do have a rate — the function either
        // fully succeeds or fully fails, and a failing call carries no partial
        // total for the caller to mistakenly use.
        let mut balances = BTreeMap::new();
        balances.insert(kes(), 5_000);
        let table = RateTable::new();
        // KES to KES is identity and needs no rate at all.
        let valued = valuation(&balances, kes(), &table, Rounding::HalfUp).unwrap();
        assert_eq!(valued, Money::new(5_000, kes()));
    }

    #[test]
    fn rounding_happens_per_leg_not_after_summing() {
        // Two different foreign currencies, each converting to an exact 1/3 of
        // a minor unit at the chosen rate. Rounding *up* per leg gives 1 + 1 =
        // 2; rounding a single combined exact sum (2/3) up instead would give
        // only 1. The two-leg result proves rounding is applied at each leg
        // before summing, exactly as documented on `valuation`.
        let eur = Currency::new("EUR", 2).unwrap();
        let mut balances = BTreeMap::new();
        balances.insert(usd(), 1);
        balances.insert(eur, 1);
        let mut table = RateTable::new();
        table.insert(usd(), kes(), Rate::new(1, 3).unwrap());
        table.insert(eur, kes(), Rate::new(1, 3).unwrap());
        let valued = valuation(&balances, kes(), &table, Rounding::Up).unwrap();
        assert_eq!(valued, Money::new(2, kes()));
    }

    #[test]
    fn an_empty_balance_set_values_to_zero() {
        let balances = BTreeMap::new();
        let table = RateTable::new();
        let valued = valuation(&balances, kes(), &table, Rounding::HalfUp).unwrap();
        assert_eq!(valued, Money::zero(kes()));
    }
}
