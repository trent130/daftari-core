use std::collections::BTreeMap;

use thiserror::Error;

use crate::currency::Currency;
use crate::error::MoneyError;
use crate::money::Money;
use crate::rate::{Rate, RateError};
use crate::rounding::{round_div, Rounding};

/// Errors produced by FX lookups and conversions through a [`RateTable`].
#[derive(Debug, Error, PartialEq, Eq)]
pub enum FxError {
    /// No rate is available for the requested pair, in either direction.
    #[error("no rate available from {from} to {to}")]
    MissingRate {
        /// Currency being converted from.
        from: Currency,
        /// Currency being converted to.
        to: Currency,
    },
    /// A rate transformation failed (for example inverting a zero rate).
    #[error(transparent)]
    Rate(#[from] RateError),
    /// The underlying money arithmetic failed.
    #[error(transparent)]
    Money(#[from] MoneyError),
}

/// Converts `amount` into `target` currency by applying `rate` (units of `target`
/// per unit of `amount`'s currency) and rounding the result to whole minor units of
/// `target` according to `mode`.
///
/// The rate is expressed in major units, so the minor units are re-scaled by
/// `10^(target exponent - source exponent)`: converting KES (exponent 2) into JPY
/// (exponent 0) at rate 1/1 turns 1500 minor units (15.00 KES) into 15 minor units
/// (15 JPY). The computation is a single exact rational multiplication followed by
/// one rounded division, so no intermediate rounding occurs. Errors with
/// [`MoneyError::Overflow`] when an intermediate product does not fit in `i128`.
pub fn convert(
    amount: &Money,
    rate: &Rate,
    target: Currency,
    mode: Rounding,
) -> Result<Money, MoneyError> {
    let source_exp = u32::from(amount.currency().exponent());
    let target_exp = u32::from(target.exponent());
    let mut numer = amount
        .minor_units()
        .checked_mul(rate.num())
        .ok_or(MoneyError::Overflow)?;
    let mut denom = rate.den();
    // Fold the exponent difference into whichever side of the fraction keeps the
    // scale factor an integer, so the division below is the only rounding point.
    match target_exp.cmp(&source_exp) {
        std::cmp::Ordering::Greater => {
            let scale = 10i128.pow(target_exp - source_exp);
            numer = numer.checked_mul(scale).ok_or(MoneyError::Overflow)?;
        }
        std::cmp::Ordering::Less => {
            let scale = 10i128.pow(source_exp - target_exp);
            denom = denom.checked_mul(scale).ok_or(MoneyError::Overflow)?;
        }
        std::cmp::Ordering::Equal => {}
    }
    let minor = round_div(numer, denom, mode)?;
    Ok(Money::new(minor, target))
}

/// A table of exchange rates keyed by ordered currency pair.
///
/// Lookups try the exact pair first, then fall back to inverting the reverse pair.
/// The identity pair always resolves to `1/1` without an entry. Storage is a
/// `BTreeMap`, so iteration and any derived output are deterministically ordered.
#[derive(Debug, Clone, Default)]
pub struct RateTable {
    rates: BTreeMap<(Currency, Currency), Rate>,
}

impl RateTable {
    /// Returns an empty table.
    pub fn new() -> Self {
        Self::default()
    }

    /// Records `rate` for converting `from` into `to`, replacing any previous entry
    /// for that ordered pair. The reverse pair is not written; reverse lookups derive
    /// it by inversion.
    pub fn insert(&mut self, from: Currency, to: Currency, rate: Rate) {
        self.rates.insert((from, to), rate);
    }

    /// Resolves the rate for converting `from` into `to`.
    ///
    /// Resolution order: identity (`from == to` is always `1/1`), then the direct
    /// entry, then the inverse of the reverse entry. Errors with
    /// [`FxError::MissingRate`] when neither direction is present, and propagates
    /// [`RateError::ZeroNumerator`] when only a zero reverse rate exists.
    pub fn lookup(&self, from: Currency, to: Currency) -> Result<Rate, FxError> {
        if from == to {
            return Ok(Rate::one());
        }
        if let Some(rate) = self.rates.get(&(from, to)) {
            return Ok(*rate);
        }
        if let Some(reverse) = self.rates.get(&(to, from)) {
            return Ok(reverse.invert()?);
        }
        Err(FxError::MissingRate { from, to })
    }

    /// Converts `amount` into `to` using the resolved rate for the pair, rounding
    /// with `mode`. Errors as [`RateTable::lookup`] and [`convert`] do.
    pub fn convert(&self, amount: &Money, to: Currency, mode: Rounding) -> Result<Money, FxError> {
        let rate = self.lookup(amount.currency(), to)?;
        Ok(convert(amount, &rate, to, mode)?)
    }

    /// Converts `amount` into `to`, routing through `pivot` when no rate exists for
    /// the pair itself.
    ///
    /// A direct (or inverse-derived) pair rate is always preferred; the pivot path is
    /// a fallback only. The pivot path composes the two leg rates exactly and rounds
    /// once at the end, so it does not accumulate per-leg rounding error — but the
    /// composed rate is still a different rate than a direct quote would be, so
    /// pivoted results are not guaranteed to match direct ones. Errors with
    /// [`FxError::MissingRate`] naming the missing leg when the pivot route is
    /// incomplete.
    pub fn convert_via(
        &self,
        amount: &Money,
        to: Currency,
        pivot: Currency,
        mode: Rounding,
    ) -> Result<Money, FxError> {
        let from = amount.currency();
        let rate = match self.lookup(from, to) {
            Ok(direct) => direct,
            Err(FxError::MissingRate { .. }) => {
                let first_leg = self.lookup(from, pivot)?;
                let second_leg = self.lookup(pivot, to)?;
                first_leg.compose(&second_leg)?
            }
            Err(other) => return Err(other),
        };
        Ok(convert(amount, &rate, to, mode)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kes() -> Currency {
        Currency::new("KES", 2).unwrap()
    }

    fn usd() -> Currency {
        Currency::new("USD", 2).unwrap()
    }

    #[test]
    fn convert_applies_the_rate_exactly() {
        // 130 KES buys 1 USD, so the KES->USD rate is 1/130.
        let rate = Rate::new(1, 130).unwrap();
        let amount = Money::new(130_000, kes());
        let converted = convert(&amount, &rate, usd(), Rounding::HalfEven).unwrap();
        assert_eq!(converted, Money::new(1000, usd()));
    }

    #[test]
    fn convert_rounds_the_final_minor_unit() {
        let rate = Rate::new(1, 130).unwrap();
        // 100.65 KES / 130 = 0.774230... USD; nearest cent is 0.77.
        let amount = Money::new(10_065, kes());
        let converted = convert(&amount, &rate, usd(), Rounding::HalfEven).unwrap();
        assert_eq!(converted.minor_units(), 77);
        // Up forces the next cent.
        let up = convert(&amount, &rate, usd(), Rounding::Up).unwrap();
        assert_eq!(up.minor_units(), 78);
    }

    #[test]
    fn convert_zero_is_zero_in_the_target_currency() {
        let rate = Rate::new(1, 130).unwrap();
        let converted = convert(&Money::zero(kes()), &rate, usd(), Rounding::HalfEven).unwrap();
        assert_eq!(converted, Money::zero(usd()));
    }

    #[test]
    fn convert_scales_down_into_a_smaller_exponent() {
        let jpy = Currency::new("JPY", 0).unwrap();
        // 1 KES = 1.15 JPY expressed exactly as 115/100.
        let rate = Rate::new(115, 100).unwrap();
        // 200.00 KES -> 230 JPY.
        let amount = Money::new(20_000, kes());
        let converted = convert(&amount, &rate, jpy, Rounding::HalfEven).unwrap();
        assert_eq!(converted, Money::new(230, jpy));
    }

    #[test]
    fn convert_rounds_sub_unit_amounts_in_the_target_exponent() {
        let jpy = Currency::new("JPY", 0).unwrap();
        let rate = Rate::one();
        // 0.49 KES is below half a yen and rounds to zero; 0.50 KES ties to even 0;
        // 1.50 KES ties to even 2.
        assert_eq!(
            convert(&Money::new(49, kes()), &rate, jpy, Rounding::HalfEven)
                .unwrap()
                .minor_units(),
            0
        );
        assert_eq!(
            convert(&Money::new(50, kes()), &rate, jpy, Rounding::HalfEven)
                .unwrap()
                .minor_units(),
            0
        );
        assert_eq!(
            convert(&Money::new(150, kes()), &rate, jpy, Rounding::HalfEven)
                .unwrap()
                .minor_units(),
            2
        );
    }

    #[test]
    fn convert_scales_up_into_a_larger_exponent_without_loss() {
        let jpy = Currency::new("JPY", 0).unwrap();
        let rate = Rate::one();
        // 230 JPY -> 230.00 KES: every minor unit gains two decimal places.
        let amount = Money::new(230, jpy);
        let converted = convert(&amount, &rate, kes(), Rounding::HalfEven).unwrap();
        assert_eq!(converted, Money::new(23_000, kes()));
    }

    #[test]
    fn table_lookup_finds_the_direct_rate() {
        let mut table = RateTable::new();
        table.insert(kes(), usd(), Rate::new(1, 130).unwrap());
        assert_eq!(
            table.lookup(kes(), usd()).unwrap(),
            Rate::new(1, 130).unwrap()
        );
    }

    #[test]
    fn table_lookup_falls_back_to_the_inverted_reverse_rate() {
        let mut table = RateTable::new();
        table.insert(kes(), usd(), Rate::new(1, 130).unwrap());
        assert_eq!(
            table.lookup(usd(), kes()).unwrap(),
            Rate::new(130, 1).unwrap()
        );
    }

    #[test]
    fn table_lookup_prefers_the_direct_entry_over_inversion() {
        let mut table = RateTable::new();
        // Asymmetric quotes: the direct entry must win over inverting the reverse.
        table.insert(kes(), usd(), Rate::new(1, 130).unwrap());
        table.insert(usd(), kes(), Rate::new(128, 1).unwrap());
        assert_eq!(
            table.lookup(usd(), kes()).unwrap(),
            Rate::new(128, 1).unwrap()
        );
    }

    #[test]
    fn table_lookup_identity_needs_no_entry() {
        let table = RateTable::new();
        assert_eq!(table.lookup(kes(), kes()).unwrap(), Rate::one());
    }

    #[test]
    fn table_lookup_missing_pair_errors() {
        let table = RateTable::new();
        assert_eq!(
            table.lookup(kes(), usd()),
            Err(FxError::MissingRate {
                from: kes(),
                to: usd()
            })
        );
    }

    #[test]
    fn table_convert_uses_the_resolved_rate() {
        let mut table = RateTable::new();
        table.insert(kes(), usd(), Rate::new(1, 130).unwrap());
        let amount = Money::new(130_000, kes());
        assert_eq!(
            table.convert(&amount, usd(), Rounding::HalfEven).unwrap(),
            Money::new(1000, usd())
        );
    }

    fn eur() -> Currency {
        Currency::new("EUR", 2).unwrap()
    }

    #[test]
    fn convert_via_routes_through_the_pivot_when_no_pair_rate_exists() {
        let mut table = RateTable::new();
        table.insert(kes(), usd(), Rate::new(1, 130).unwrap());
        table.insert(usd(), eur(), Rate::new(92, 100).unwrap());
        // 13000.00 KES -> 100 USD -> 92.00 EUR, composed exactly.
        let amount = Money::new(1_300_000, kes());
        let converted = table
            .convert_via(&amount, eur(), usd(), Rounding::HalfEven)
            .unwrap();
        assert_eq!(converted, Money::new(9_200, eur()));
    }

    #[test]
    fn convert_via_prefers_a_single_hop_over_the_pivot() {
        let mut table = RateTable::new();
        // The direct KES->EUR quote deliberately disagrees with the pivot path so
        // the test can observe which one was used.
        table.insert(kes(), eur(), Rate::new(1, 100).unwrap());
        table.insert(kes(), usd(), Rate::new(1, 130).unwrap());
        table.insert(usd(), eur(), Rate::new(92, 100).unwrap());
        let amount = Money::new(1_300_000, kes());
        let converted = table
            .convert_via(&amount, eur(), usd(), Rounding::HalfEven)
            .unwrap();
        assert_eq!(converted, Money::new(13_000, eur()));
    }

    #[test]
    fn convert_via_missing_leg_names_the_leg() {
        let mut table = RateTable::new();
        table.insert(kes(), usd(), Rate::new(1, 130).unwrap());
        let amount = Money::new(100, kes());
        assert_eq!(
            table.convert_via(&amount, eur(), usd(), Rounding::HalfEven),
            Err(FxError::MissingRate {
                from: usd(),
                to: eur()
            })
        );
    }

    #[test]
    fn convert_overflow_errors() {
        let rate = Rate::new(i128::MAX, 1).unwrap();
        let amount = Money::new(2, kes());
        assert_eq!(
            convert(&amount, &rate, usd(), Rounding::HalfEven),
            Err(MoneyError::Overflow)
        );
    }
}
