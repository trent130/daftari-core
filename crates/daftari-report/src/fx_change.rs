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

/// **Realised vs unrealised, in one place:** both kinds of FX gain/loss are the
/// same subtraction — a later valuation minus an earlier one — but what they
/// *mean* differs, and downstream reporting (P&L vs equity) treats them
/// differently:
///
/// - **Unrealised** gain/loss belongs to a position still open on the books —
///   a foreign-currency balance that has not settled. It is a paper number:
///   it can reverse entirely if the rate moves back before settlement. Use
///   [`unrealised_fx_gain_loss`], re-valuing the same open balance at two
///   different dates.
/// - **Realised** gain/loss is locked in at settlement: the difference
///   between the rate a foreign-currency amount was originally booked at and
///   the rate it actually converted at when it left the books. It cannot
///   reverse — the transaction is closed. Use [`realised_fx_gain_loss`],
///   comparing the booked valuation against the settled valuation.
///
/// Both functions delegate to the same underlying subtraction as
/// [`fx_gain_loss`]; the separate names exist so call sites read as a
/// deliberate accounting choice rather than an arithmetic detail.
pub fn unrealised_fx_gain_loss(
    prev_valuation: Money,
    curr_valuation: Money,
) -> Result<Money, MoneyError> {
    fx_gain_loss(prev_valuation, curr_valuation)
}

/// See [`unrealised_fx_gain_loss`] for the realised/unrealised distinction.
/// `booked_valuation` is the amount as originally recorded (valued at the
/// booking-date rate); `settled_valuation` is what was actually received or
/// paid (valued at the settlement-date rate, or the settlement amount
/// itself if it was already in the reporting currency).
pub fn realised_fx_gain_loss(
    booked_valuation: Money,
    settled_valuation: Money,
) -> Result<Money, MoneyError> {
    fx_gain_loss(booked_valuation, settled_valuation)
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

    #[test]
    fn unrealised_gain_tracks_an_open_position_across_two_valuation_dates() {
        // A USD receivable still open on the books, re-valued as the rate
        // moves. Nothing settled; this is a paper gain that could reverse.
        let valued_on_booking = Money::new(130_000, kes());
        let valued_on_period_end = Money::new(135_000, kes());
        let gain = unrealised_fx_gain_loss(valued_on_booking, valued_on_period_end).unwrap();
        assert_eq!(gain, Money::new(5_000, kes()));
    }

    #[test]
    fn realised_gain_is_fixed_at_settlement_and_does_not_depend_on_later_rates() {
        // The same USD receivable, but this time it actually settles: the
        // difference between the booked and settled valuations is realised
        // and permanent, regardless of what the rate does afterward.
        let booked = Money::new(130_000, kes());
        let settled = Money::new(132_500, kes());
        let realised = realised_fx_gain_loss(booked, settled).unwrap();
        assert_eq!(realised, Money::new(2_500, kes()));
    }
}
