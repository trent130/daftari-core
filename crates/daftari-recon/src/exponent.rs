use thiserror::Error;

use daftari_core::{Currency, Money};

/// Error produced by [`normalize_exponent`].
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ExponentError {
    /// The amount's currency code does not match the target currency at all;
    /// this is a genuine currency mismatch, not a minor-unit scaling
    /// question, and is never silently coerced.
    #[error("currency mismatch: statement amount is in {found}, expected {expected}")]
    CurrencyMismatch {
        /// The currency the amount was actually denominated in.
        found: Currency,
        /// The currency the caller expected.
        expected: Currency,
    },
    /// The amount's minor units could not be rescaled to the target exponent
    /// without losing precision (the target exponent has fewer decimal
    /// places and the amount does not divide evenly).
    #[error("amount {amount} at exponent {source_exponent} does not scale exactly to exponent {target_exponent}")]
    LossyScale {
        /// The original amount's minor units.
        amount: i128,
        /// The source exponent.
        source_exponent: u8,
        /// The target exponent that would lose precision.
        target_exponent: u8,
    },
    /// Scaling to a larger exponent exceeded the minor-unit range.
    #[error("amount {amount} overflows when scaling from exponent {source_exponent} to {target_exponent}")]
    Overflow {
        /// The original amount's minor units.
        amount: i128,
        /// The source exponent.
        source_exponent: u8,
        /// The target exponent.
        target_exponent: u8,
    },
}

/// Rescales `amount`'s minor units to `target_currency`'s exponent, when the
/// two share the same currency code but were recorded with different numbers
/// of decimal places - a defensive normalisation for statement sources that
/// use a different minor-unit convention than the ledger's chart.
///
/// Same currency code, same exponent: returned unchanged (as `target_currency`
/// itself, in case the two `Currency` values differ only in identity, not in
/// meaning). A different currency code entirely is
/// [`ExponentError::CurrencyMismatch`] - this function never reinterprets one
/// currency as another. When the target has *more* decimal places than the
/// source, scaling is exact (multiplying by a power of ten always divides
/// evenly). When the target has *fewer*, scaling only succeeds if the extra
/// decimal places in the source were all zero; otherwise this errors with
/// [`ExponentError::LossyScale`] rather than silently truncating real
/// precision.
pub fn normalize_exponent(
    amount: Money,
    target_currency: Currency,
) -> Result<Money, ExponentError> {
    let source = amount.currency();
    if source.code() != target_currency.code() {
        return Err(ExponentError::CurrencyMismatch {
            found: source,
            expected: target_currency,
        });
    }
    let source_exp = source.exponent();
    let target_exp = target_currency.exponent();
    if source_exp == target_exp {
        return Ok(Money::new(amount.minor_units(), target_currency));
    }
    if target_exp > source_exp {
        let scale = 10i128.pow(u32::from(target_exp - source_exp));
        let scaled = amount
            .minor_units()
            .checked_mul(scale)
            .ok_or(ExponentError::Overflow {
                amount: amount.minor_units(),
                source_exponent: source_exp,
                target_exponent: target_exp,
            })?;
        return Ok(Money::new(scaled, target_currency));
    }
    let scale = 10i128.pow(u32::from(source_exp - target_exp));
    if amount.minor_units() % scale != 0 {
        return Err(ExponentError::LossyScale {
            amount: amount.minor_units(),
            source_exponent: source_exp,
            target_exponent: target_exp,
        });
    }
    Ok(Money::new(amount.minor_units() / scale, target_currency))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kes2() -> Currency {
        Currency::new("KES", 2).unwrap()
    }

    fn kes3() -> Currency {
        Currency::new("KES", 3).unwrap()
    }

    fn usd() -> Currency {
        Currency::new("USD", 2).unwrap()
    }

    #[test]
    fn matching_exponents_pass_through_unchanged() {
        let result = normalize_exponent(Money::new(1_234, kes2()), kes2()).unwrap();
        assert_eq!(result, Money::new(1_234, kes2()));
    }

    #[test]
    fn scaling_to_more_decimal_places_is_always_exact() {
        // 12.34 KES at exponent 2 (1234 minor units) becomes 12.340 at
        // exponent 3 (12340 minor units).
        let result = normalize_exponent(Money::new(1_234, kes2()), kes3()).unwrap();
        assert_eq!(result, Money::new(12_340, kes3()));
    }

    #[test]
    fn scaling_to_more_decimal_places_reports_overflow() {
        let source = Currency::new("KES", 0).unwrap();
        let target = Currency::new("KES", 6).unwrap();
        assert_eq!(
            normalize_exponent(Money::new(i128::MAX, source), target),
            Err(ExponentError::Overflow {
                amount: i128::MAX,
                source_exponent: 0,
                target_exponent: 6,
            })
        );
    }

    #[test]
    fn scaling_to_fewer_decimal_places_succeeds_when_exact() {
        // 12.340 at exponent 3 (12340) scales down to 12.34 at exponent 2
        // (1234) exactly, since the extra digit was zero.
        let result = normalize_exponent(Money::new(12_340, kes3()), kes2()).unwrap();
        assert_eq!(result, Money::new(1_234, kes2()));
    }

    #[test]
    fn scaling_to_fewer_decimal_places_errors_when_lossy() {
        // 12.345 at exponent 3 cannot scale down to exponent 2 without losing
        // the trailing 5.
        let err = normalize_exponent(Money::new(12_345, kes3()), kes2()).unwrap_err();
        assert_eq!(
            err,
            ExponentError::LossyScale {
                amount: 12_345,
                source_exponent: 3,
                target_exponent: 2,
            }
        );
    }

    #[test]
    fn a_different_currency_code_is_a_mismatch_not_a_scale() {
        let err = normalize_exponent(Money::new(1_000, usd()), kes2()).unwrap_err();
        assert_eq!(
            err,
            ExponentError::CurrencyMismatch {
                found: usd(),
                expected: kes2(),
            }
        );
    }
}
