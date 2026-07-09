use thiserror::Error;

use daftari_core::MoneyError;

use crate::exponent::ExponentError;
use crate::statement::LoadError;

/// Umbrella error for the reconciliation crate's own operations, unifying the
/// module-specific errors ([`LoadError`], [`ExponentError`], and
/// [`MoneyError`] from totals comparison) so a caller orchestrating a full
/// load-normalise-compare pipeline can propagate a single error type with
/// `?` instead of matching on each stage's error separately.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum RcnError {
    /// A statement fixture failed to load.
    #[error(transparent)]
    Load(#[from] LoadError),
    /// An amount failed to normalise to the target currency's exponent.
    #[error(transparent)]
    Exponent(#[from] ExponentError),
    /// A money operation (summation, subtraction) failed, typically a
    /// currency mismatch or overflow while comparing totals.
    #[error(transparent)]
    Money(#[from] MoneyError),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exponent::normalize_exponent;
    use crate::statement::Statement;
    use daftari_core::{Currency, Money};

    fn kes() -> Currency {
        Currency::new("KES", 2).unwrap()
    }

    fn usd() -> Currency {
        Currency::new("USD", 2).unwrap()
    }

    fn kes3() -> Currency {
        Currency::new("KES", 3).unwrap()
    }

    #[test]
    fn a_load_failure_converts_into_rcn_error() {
        let err: RcnError = Statement::from_json("not json").unwrap_err().into();
        assert!(matches!(err, RcnError::Load(_)));
    }

    #[test]
    fn an_exponent_failure_converts_into_rcn_error() {
        let err: RcnError = normalize_exponent(Money::new(12_345, kes3()), kes())
            .unwrap_err()
            .into();
        assert!(matches!(err, RcnError::Exponent(_)));
    }

    #[test]
    fn a_money_failure_converts_into_rcn_error() {
        let mismatch = Money::new(100, kes())
            .add(&Money::new(1, usd()))
            .unwrap_err();
        let err: RcnError = mismatch.into();
        assert!(matches!(err, RcnError::Money(_)));
    }
}
