use daftari_core::{Money, MoneyError};

/// Computes the unrealised FX gain or loss between two valuations of the same
/// position: `curr_valuation − prev_valuation`, both already expressed in the
/// same reporting currency.
///
/// A positive result is a gain (the position is now worth more in reporting
/// terms — the foreign currency appreciated, or a favorable position grew);
/// negative is a loss. Both `Money` values must share the same currency;
/// otherwise this errors with [`MoneyError::CurrencyMismatch`], since
/// subtracting valuations in different currencies would silently produce a
/// meaningless number rather than a comparable delta.
pub fn fx_gain_loss(prev_valuation: Money, curr_valuation: Money) -> Result<Money, MoneyError> {
    curr_valuation.sub(&prev_valuation)
}

#[cfg(test)]
mod tests {
    use super::*;
    use daftari_core::Currency;

    fn kes() -> Currency {
        Currency::new("KES", 2).unwrap()
    }

    #[test]
    fn an_appreciating_position_shows_a_gain() {
        let prev = Money::new(130_000, kes());
        let curr = Money::new(135_000, kes());
        let delta = fx_gain_loss(prev, curr).unwrap();
        assert_eq!(delta, Money::new(5_000, kes()));
    }

    #[test]
    fn a_depreciating_position_shows_a_loss() {
        let prev = Money::new(130_000, kes());
        let curr = Money::new(120_000, kes());
        let delta = fx_gain_loss(prev, curr).unwrap();
        assert_eq!(delta, Money::new(-10_000, kes()));
    }

    #[test]
    fn no_rate_change_yields_zero() {
        let prev = Money::new(130_000, kes());
        let curr = Money::new(130_000, kes());
        let delta = fx_gain_loss(prev, curr).unwrap();
        assert!(delta.is_zero());
    }

    #[test]
    fn mismatched_currencies_are_rejected() {
        let usd = Currency::new("USD", 2).unwrap();
        let prev = Money::new(130_000, kes());
        let curr = Money::new(1_000, usd);
        assert!(fx_gain_loss(prev, curr).is_err());
    }
}
