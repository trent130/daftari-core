use crate::error::MoneyError;

/// How to resolve a division that does not come out exact.
///
/// `HalfEven` (banker's rounding) is the ledger default: it removes the systematic
/// upward drift that `HalfUp` accumulates over many postings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rounding {
    /// Round ties away from zero: 0.5 becomes 1, -0.5 becomes -1.
    HalfUp,
    /// Round ties to the nearest even quotient: 0.5 becomes 0, 1.5 becomes 2.
    HalfEven,
    /// Truncate toward zero: 0.9 becomes 0, -0.9 becomes 0.
    Down,
    /// Round away from zero: 0.1 becomes 1, -0.1 becomes -1.
    Up,
}

/// Divides `numer` by `denom` and rounds the quotient according to `mode`.
///
/// The result is exact when the division is exact; otherwise the quotient is rounded
/// as if the true rational result were being rounded to an integer. Errors with
/// [`MoneyError::DivisionByZero`] when `denom` is zero and [`MoneyError::Overflow`]
/// when the rounded quotient does not fit in `i128` (only possible for
/// `i128::MIN / -1` and quotients adjacent to the `i128` bounds).
pub fn round_div(numer: i128, denom: i128, mode: Rounding) -> Result<i128, MoneyError> {
    if denom == 0 {
        return Err(MoneyError::DivisionByZero);
    }
    if numer == i128::MIN && denom == -1 {
        return Err(MoneyError::Overflow);
    }
    let quotient = numer / denom;
    let remainder = numer % denom;
    if remainder == 0 {
        return Ok(quotient);
    }
    // The rounded result differs from the truncated quotient by at most one step in
    // the direction of the true rational value's sign.
    let step: i128 = if (numer < 0) != (denom < 0) { -1 } else { 1 };
    let rem_abs = remainder.unsigned_abs();
    // Compare |remainder| with |denom| - |remainder| instead of 2*|remainder| with
    // |denom| so the comparison cannot overflow u128.
    let complement = denom.unsigned_abs() - rem_abs;
    let away_from_zero = match mode {
        Rounding::Down => false,
        Rounding::Up => true,
        Rounding::HalfUp => rem_abs >= complement,
        Rounding::HalfEven => {
            if rem_abs != complement {
                rem_abs > complement
            } else {
                // Exact tie: step away from zero only when the truncated quotient is
                // odd, so the result lands on the even neighbour.
                quotient % 2 != 0
            }
        }
    };
    if away_from_zero {
        quotient.checked_add(step).ok_or(MoneyError::Overflow)
    } else {
        Ok(quotient)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_division_ignores_mode() {
        for mode in [
            Rounding::HalfUp,
            Rounding::HalfEven,
            Rounding::Down,
            Rounding::Up,
        ] {
            assert_eq!(round_div(10, 2, mode).unwrap(), 5);
            assert_eq!(round_div(-10, 2, mode).unwrap(), -5);
            assert_eq!(round_div(0, 7, mode).unwrap(), 0);
        }
    }

    #[test]
    fn half_up_rounds_ties_away_from_zero() {
        assert_eq!(round_div(5, 10, Rounding::HalfUp).unwrap(), 1);
        assert_eq!(round_div(-5, 10, Rounding::HalfUp).unwrap(), -1);
        assert_eq!(round_div(4, 10, Rounding::HalfUp).unwrap(), 0);
        assert_eq!(round_div(15, 10, Rounding::HalfUp).unwrap(), 2);
    }

    #[test]
    fn half_even_rounds_ties_to_even() {
        assert_eq!(round_div(5, 10, Rounding::HalfEven).unwrap(), 0);
        assert_eq!(round_div(15, 10, Rounding::HalfEven).unwrap(), 2);
        assert_eq!(round_div(25, 10, Rounding::HalfEven).unwrap(), 2);
        assert_eq!(round_div(-5, 10, Rounding::HalfEven).unwrap(), 0);
        assert_eq!(round_div(-15, 10, Rounding::HalfEven).unwrap(), -2);
        // Off the tie, HalfEven behaves like ordinary nearest rounding.
        assert_eq!(round_div(26, 10, Rounding::HalfEven).unwrap(), 3);
    }

    #[test]
    fn down_truncates_toward_zero() {
        assert_eq!(round_div(9, 10, Rounding::Down).unwrap(), 0);
        assert_eq!(round_div(-9, 10, Rounding::Down).unwrap(), 0);
        assert_eq!(round_div(19, 10, Rounding::Down).unwrap(), 1);
        assert_eq!(round_div(-19, 10, Rounding::Down).unwrap(), -1);
    }

    #[test]
    fn up_rounds_away_from_zero() {
        assert_eq!(round_div(1, 10, Rounding::Up).unwrap(), 1);
        assert_eq!(round_div(-1, 10, Rounding::Up).unwrap(), -1);
        assert_eq!(round_div(11, 10, Rounding::Up).unwrap(), 2);
    }

    #[test]
    fn negative_denominator_follows_the_sign_of_the_true_quotient() {
        assert_eq!(round_div(5, -10, Rounding::HalfUp).unwrap(), -1);
        assert_eq!(round_div(-5, -10, Rounding::HalfUp).unwrap(), 1);
        assert_eq!(round_div(9, -10, Rounding::Up).unwrap(), -1);
    }

    #[test]
    fn zero_denominator_errors() {
        assert_eq!(
            round_div(1, 0, Rounding::HalfEven),
            Err(MoneyError::DivisionByZero)
        );
    }

    #[test]
    fn i128_min_over_minus_one_errors_instead_of_panicking() {
        assert_eq!(
            round_div(i128::MIN, -1, Rounding::Down),
            Err(MoneyError::Overflow)
        );
    }
}
