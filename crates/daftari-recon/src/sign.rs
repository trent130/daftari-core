use daftari_core::{Direction, Money};

/// A statement amount translated into the ledger's direction/magnitude
/// convention: a non-negative amount paired with the debit or credit side it
/// belongs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NormalizedAmount {
    /// The ledger posting direction this statement amount corresponds to.
    pub direction: Direction,
    /// The non-negative magnitude, in the statement's currency.
    pub amount: Money,
}

/// Translates a signed statement amount into a ledger direction and
/// non-negative magnitude, relative to the reconciled account's own normal
/// side.
///
/// **The rule, stated once:** a positive statement amount (an external
/// "credit" — money the source reports as added) is a posting on the
/// account's *normal* side, since that is what increases the account's own
/// balance regardless of whether the account is an asset, liability, or
/// anything else. A negative statement amount (an external "debit" —
/// money reported as removed) is a posting on the *opposite* of the normal
/// side. This is why bank credit maps to a ledger debit for an asset (whose
/// normal side is debit) but would map to a ledger credit for, say, a
/// reconciled liability account (whose normal side is credit) — the mapping
/// is always "increases the account" vs "decreases it," not a fixed
/// debit/credit table. Contra accounts are handled automatically since their
/// `normal_side()` is already flipped.
///
/// ```
/// use daftari_core::{Currency, Direction, Money};
/// use daftari_recon::normalize_sign;
///
/// let kes = Currency::new("KES", 2).unwrap();
///
/// // A deposit (bank credit) into an asset account normalizes to a debit.
/// let deposit = normalize_sign(Money::new(50_000, kes), Direction::Debit);
/// assert_eq!(deposit.direction, Direction::Debit);
/// assert_eq!(deposit.amount, Money::new(50_000, kes));
///
/// // A withdrawal (bank debit) normalizes to a credit on that same asset.
/// let withdrawal = normalize_sign(Money::new(-20_000, kes), Direction::Debit);
/// assert_eq!(withdrawal.direction, Direction::Credit);
/// assert_eq!(withdrawal.amount, Money::new(20_000, kes));
/// ```
pub fn normalize_sign(statement_amount: Money, account_normal_side: Direction) -> NormalizedAmount {
    if statement_amount.minor_units() >= 0 {
        NormalizedAmount {
            direction: account_normal_side,
            amount: statement_amount,
        }
    } else {
        let magnitude = Money::new(-statement_amount.minor_units(), statement_amount.currency());
        NormalizedAmount {
            direction: account_normal_side.opposite(),
            amount: magnitude,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use daftari_core::Currency;

    fn kes() -> Currency {
        Currency::new("KES", 2).unwrap()
    }

    #[test]
    fn a_deposit_on_an_asset_normalizes_to_a_debit() {
        // Bank "credit" (deposit), asset normal side is debit.
        let normalized = normalize_sign(Money::new(50_000, kes()), Direction::Debit);
        assert_eq!(normalized.direction, Direction::Debit);
        assert_eq!(normalized.amount, Money::new(50_000, kes()));
    }

    #[test]
    fn a_withdrawal_on_an_asset_normalizes_to_a_credit() {
        // Bank "debit" (withdrawal), asset normal side is debit -> opposite.
        let normalized = normalize_sign(Money::new(-20_000, kes()), Direction::Debit);
        assert_eq!(normalized.direction, Direction::Credit);
        assert_eq!(normalized.amount, Money::new(20_000, kes()));
    }

    #[test]
    fn a_credit_on_a_liability_stays_a_credit() {
        // Reconciling e.g. a loan statement: a "credit" (new charge/draw)
        // increases the liability, whose normal side is already credit.
        let normalized = normalize_sign(Money::new(10_000, kes()), Direction::Credit);
        assert_eq!(normalized.direction, Direction::Credit);
        assert_eq!(normalized.amount, Money::new(10_000, kes()));
    }

    #[test]
    fn a_debit_on_a_liability_becomes_a_debit_posting() {
        // A repayment reduces the liability: opposite of its normal (credit)
        // side, i.e. a debit posting.
        let normalized = normalize_sign(Money::new(-4_000, kes()), Direction::Credit);
        assert_eq!(normalized.direction, Direction::Debit);
        assert_eq!(normalized.amount, Money::new(4_000, kes()));
    }

    #[test]
    fn a_zero_amount_normalizes_to_the_normal_side_with_zero_magnitude() {
        let normalized = normalize_sign(Money::zero(kes()), Direction::Debit);
        assert_eq!(normalized.direction, Direction::Debit);
        assert!(normalized.amount.is_zero());
    }

    #[test]
    fn the_normalized_magnitude_is_always_non_negative() {
        for raw in [-99_999i128, -1, 0, 1, 99_999] {
            let normalized = normalize_sign(Money::new(raw, kes()), Direction::Debit);
            assert!(normalized.amount.minor_units() >= 0);
        }
    }
}
