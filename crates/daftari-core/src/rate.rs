use thiserror::Error;

/// Errors produced when constructing or transforming a [`Rate`].
#[derive(Debug, Error, PartialEq, Eq)]
pub enum RateError {
    /// The denominator was zero.
    #[error("rate denominator must not be zero")]
    ZeroDenominator,
    /// A zero rate was inverted, which would require a zero denominator.
    #[error("cannot invert a zero rate")]
    ZeroNumerator,
    /// Normalisation could not represent the reduced value in `i128` (only possible
    /// when a component is `i128::MIN` and the sign must flip).
    #[error("rate does not fit in i128 after normalisation")]
    Overflow,
}

/// An exact rational exchange rate `num / den`.
///
/// Rates are normalised at construction: the fraction is reduced to lowest terms and
/// the sign lives on the numerator, so the denominator is always positive. Equality
/// therefore compares mathematical value: `Rate::new(50, 100)` equals
/// `Rate::new(1, 2)`. Rates are never represented in floating point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rate {
    num: i128,
    den: i128,
}

impl Rate {
    /// Builds a rate from a numerator and denominator, reducing to lowest terms and
    /// moving the sign onto the numerator. Errors with [`RateError::ZeroDenominator`]
    /// when `den` is zero and [`RateError::Overflow`] when the normalised value does
    /// not fit in `i128`.
    pub fn new(num: i128, den: i128) -> Result<Self, RateError> {
        if den == 0 {
            return Err(RateError::ZeroDenominator);
        }
        let divisor = gcd(num.unsigned_abs(), den.unsigned_abs());
        // gcd is nonzero because den is nonzero.
        let num_abs = num.unsigned_abs() / divisor;
        let den_abs = den.unsigned_abs() / divisor;
        let negative = (num < 0) != (den < 0) && num != 0;
        let num = to_signed(num_abs, negative)?;
        let den = to_signed(den_abs, false)?;
        Ok(Self { num, den })
    }

    /// Returns the identity rate `1/1`.
    pub fn one() -> Self {
        Self { num: 1, den: 1 }
    }

    /// Returns the reciprocal rate `den / num`, preserving the sign convention.
    /// Errors with [`RateError::ZeroNumerator`] when the rate is zero: a zero rate
    /// has no reciprocal.
    pub fn invert(&self) -> Result<Self, RateError> {
        if self.num == 0 {
            return Err(RateError::ZeroNumerator);
        }
        // The stored form is already reduced, so the swapped fraction is reduced too;
        // Rate::new only re-applies the sign convention.
        Rate::new(self.den, self.num)
    }

    /// Returns the exact product of two rates, reduced to lowest terms. Composing
    /// a from->pivot rate with a pivot->to rate yields the from->to rate without any
    /// intermediate rounding. Errors with [`RateError::Overflow`] when the cross
    /// products do not fit in `i128` even after pre-reduction.
    pub fn compose(&self, other: &Rate) -> Result<Self, RateError> {
        // Reduce across the diagonal first so the multiplications stay as small as
        // the final reduced form allows.
        let g1 = gcd(self.num.unsigned_abs(), other.den.unsigned_abs()).max(1);
        let g2 = gcd(other.num.unsigned_abs(), self.den.unsigned_abs()).max(1);
        let num = (self.num / to_signed(g1, false)?)
            .checked_mul(other.num / to_signed(g2, false)?)
            .ok_or(RateError::Overflow)?;
        let den = (self.den / to_signed(g2, false)?)
            .checked_mul(other.den / to_signed(g1, false)?)
            .ok_or(RateError::Overflow)?;
        Rate::new(num, den)
    }

    /// Returns the reduced numerator, carrying the sign of the rate.
    pub fn num(&self) -> i128 {
        self.num
    }

    /// Returns the reduced denominator, always positive.
    pub fn den(&self) -> i128 {
        self.den
    }
}

/// Greatest common divisor by the Euclidean algorithm. Returns the nonzero operand
/// when the other is zero; both zero returns zero.
fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

fn to_signed(magnitude: u128, negative: bool) -> Result<i128, RateError> {
    if negative {
        // i128::MIN's magnitude is representable only as a negative value.
        if magnitude == i128::MIN.unsigned_abs() {
            return Ok(i128::MIN);
        }
        let value: i128 = magnitude.try_into().map_err(|_| RateError::Overflow)?;
        Ok(-value)
    } else {
        magnitude.try_into().map_err(|_| RateError::Overflow)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_reduces_to_lowest_terms() {
        let r = Rate::new(50, 100).unwrap();
        assert_eq!((r.num(), r.den()), (1, 2));
        let r = Rate::new(130, 1).unwrap();
        assert_eq!((r.num(), r.den()), (130, 1));
    }

    #[test]
    fn zero_denominator_errors() {
        assert_eq!(Rate::new(1, 0), Err(RateError::ZeroDenominator));
    }

    #[test]
    fn sign_normalises_onto_the_numerator() {
        let r = Rate::new(1, -2).unwrap();
        assert_eq!((r.num(), r.den()), (-1, 2));
        let r = Rate::new(-1, -2).unwrap();
        assert_eq!((r.num(), r.den()), (1, 2));
        let r = Rate::new(-3, 6).unwrap();
        assert_eq!((r.num(), r.den()), (-1, 2));
    }

    #[test]
    fn zero_numerator_normalises_without_a_sign() {
        let r = Rate::new(0, -5).unwrap();
        assert_eq!((r.num(), r.den()), (0, 1));
    }

    #[test]
    fn invert_swaps_numerator_and_denominator() {
        let r = Rate::new(1, 3).unwrap();
        let inv = r.invert().unwrap();
        assert_eq!((inv.num(), inv.den()), (3, 1));
    }

    #[test]
    fn invert_round_trips() {
        for (num, den) in [(1, 3), (130, 1), (-7, 5), (25, 100)] {
            let r = Rate::new(num, den).unwrap();
            assert_eq!(r.invert().unwrap().invert().unwrap(), r);
        }
    }

    #[test]
    fn invert_keeps_the_sign_on_the_numerator() {
        let r = Rate::new(-1, 2).unwrap();
        let inv = r.invert().unwrap();
        assert_eq!((inv.num(), inv.den()), (-2, 1));
    }

    #[test]
    fn invert_of_zero_errors() {
        let zero = Rate::new(0, 7).unwrap();
        assert_eq!(zero.invert(), Err(RateError::ZeroNumerator));
    }

    #[test]
    fn equality_compares_reduced_form() {
        assert_eq!(Rate::new(50, 100).unwrap(), Rate::new(1, 2).unwrap());
        assert_eq!(Rate::new(-50, 100).unwrap(), Rate::new(1, -2).unwrap());
        assert_ne!(Rate::new(1, 2).unwrap(), Rate::new(2, 1).unwrap());
    }

    #[test]
    fn compose_multiplies_rates_exactly() {
        // KES->USD at 1/130 composed with USD->EUR at 92/100.
        let a = Rate::new(1, 130).unwrap();
        let b = Rate::new(92, 100).unwrap();
        assert_eq!(a.compose(&b).unwrap(), Rate::new(92, 13_000).unwrap());
    }

    #[test]
    fn compose_with_the_inverse_is_the_identity() {
        let r = Rate::new(92, 100).unwrap();
        assert_eq!(r.compose(&r.invert().unwrap()).unwrap(), Rate::one());
    }

    #[test]
    fn compose_reduces_before_multiplying_to_avoid_needless_overflow() {
        let big = Rate::new(i128::MAX, 3).unwrap();
        let shrink = Rate::new(3, i128::MAX).unwrap();
        assert_eq!(big.compose(&shrink).unwrap(), Rate::one());
    }

    #[test]
    fn extreme_magnitudes_that_cannot_normalise_error() {
        // |i128::MIN| does not fit in a positive i128, so it cannot become a
        // denominator, and gcd 1 leaves it unreduced.
        assert_eq!(Rate::new(1, i128::MIN), Err(RateError::Overflow));
        // As a numerator the negative form is representable.
        assert!(Rate::new(i128::MIN, 1).is_ok());
    }
}
