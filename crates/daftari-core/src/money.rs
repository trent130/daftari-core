use crate::currency::Currency;
use crate::error::MoneyError;
use crate::rounding::{round_div, Rounding};

/// An exact monetary amount: an integer count of the currency's minor units.
///
/// `1500` minor units of KES (exponent 2) is 15.00 KES; `1500` minor units of JPY
/// (exponent 0) is 1500 JPY. There is no floating-point representation anywhere in
/// this type. Two amounts are equal only when both the minor units and the currency
/// match; amounts in different currencies are never equal, including two zeros.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Money {
    minor_units: i128,
    currency: Currency,
}

impl Money {
    /// Builds an amount from a signed count of minor units in `currency`.
    pub fn new(minor_units: i128, currency: Currency) -> Self {
        Self {
            minor_units,
            currency,
        }
    }

    /// Returns the zero amount in `currency`.
    pub fn zero(currency: Currency) -> Self {
        Self::new(0, currency)
    }

    /// Returns the signed count of minor units.
    pub fn minor_units(&self) -> i128 {
        self.minor_units
    }

    /// Returns the currency this amount is denominated in.
    pub fn currency(&self) -> Currency {
        self.currency
    }

    /// Returns true when the amount is exactly zero minor units.
    pub fn is_zero(&self) -> bool {
        self.minor_units == 0
    }

    /// Returns the sum of `self` and `other`. Errors with
    /// [`MoneyError::CurrencyMismatch`] when the currencies differ (amounts are never
    /// silently converted) and with [`MoneyError::Overflow`] when the sum does not
    /// fit in `i128` minor units.
    pub fn add(&self, other: &Money) -> Result<Money, MoneyError> {
        self.require_same_currency(other)?;
        let sum = self
            .minor_units
            .checked_add(other.minor_units)
            .ok_or(MoneyError::Overflow)?;
        Ok(Money::new(sum, self.currency))
    }

    /// Returns `self` minus `other`. Errors with [`MoneyError::CurrencyMismatch`]
    /// when the currencies differ and with [`MoneyError::Overflow`] when the
    /// difference does not fit in `i128` minor units.
    pub fn sub(&self, other: &Money) -> Result<Money, MoneyError> {
        self.require_same_currency(other)?;
        let diff = self
            .minor_units
            .checked_sub(other.minor_units)
            .ok_or(MoneyError::Overflow)?;
        Ok(Money::new(diff, self.currency))
    }

    /// Scales the amount by the rational `num / den`, rounding the result to whole
    /// minor units according to `mode`. The currency is unchanged. Errors with
    /// [`MoneyError::DivisionByZero`] when `den` is zero and
    /// [`MoneyError::Overflow`] when the intermediate product or the rounded result
    /// does not fit in `i128`.
    pub fn mul_ratio(&self, num: i128, den: i128, mode: Rounding) -> Result<Money, MoneyError> {
        let scaled = self
            .minor_units
            .checked_mul(num)
            .ok_or(MoneyError::Overflow)?;
        let rounded = round_div(scaled, den, mode)?;
        Ok(Money::new(rounded, self.currency))
    }

    fn require_same_currency(&self, other: &Money) -> Result<(), MoneyError> {
        if self.currency != other.currency {
            return Err(MoneyError::CurrencyMismatch {
                left: self.currency,
                right: other.currency,
            });
        }
        Ok(())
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
    fn new_preserves_minor_units_and_currency() {
        let m = Money::new(1500, kes());
        assert_eq!(m.minor_units(), 1500);
        assert_eq!(m.currency(), kes());
    }

    #[test]
    fn zero_is_zero_minor_units() {
        let z = Money::zero(kes());
        assert!(z.is_zero());
        assert_eq!(z.minor_units(), 0);
        assert!(!Money::new(-1, kes()).is_zero());
    }

    #[test]
    fn equality_requires_matching_currency() {
        assert_eq!(Money::new(100, kes()), Money::new(100, kes()));
        assert_ne!(Money::new(100, kes()), Money::new(100, usd()));
        // Zero in one currency is not zero in another.
        assert_ne!(Money::zero(kes()), Money::zero(usd()));
    }

    #[test]
    fn negative_amounts_are_representable() {
        let m = Money::new(-250, kes());
        assert_eq!(m.minor_units(), -250);
    }

    #[test]
    fn add_and_sub_work_within_one_currency() {
        let a = Money::new(1500, kes());
        let b = Money::new(250, kes());
        assert_eq!(a.add(&b).unwrap(), Money::new(1750, kes()));
        assert_eq!(a.sub(&b).unwrap(), Money::new(1250, kes()));
        assert_eq!(b.sub(&a).unwrap(), Money::new(-1250, kes()));
    }

    #[test]
    fn zero_is_the_additive_identity() {
        let a = Money::new(1500, kes());
        assert_eq!(a.add(&Money::zero(kes())).unwrap(), a);
        assert_eq!(a.sub(&Money::zero(kes())).unwrap(), a);
    }

    #[test]
    fn add_overflow_near_i128_max_errors() {
        let a = Money::new(i128::MAX, kes());
        let one = Money::new(1, kes());
        assert_eq!(a.add(&one), Err(MoneyError::Overflow));
        // One below the ceiling still succeeds.
        let b = Money::new(i128::MAX - 1, kes());
        assert_eq!(b.add(&one).unwrap().minor_units(), i128::MAX);
    }

    #[test]
    fn sub_underflow_near_i128_min_errors() {
        let a = Money::new(i128::MIN, kes());
        let one = Money::new(1, kes());
        assert_eq!(a.sub(&one), Err(MoneyError::Overflow));
        assert_eq!(a.sub(&Money::zero(kes())).unwrap(), a);
    }

    #[test]
    fn mul_ratio_scales_and_rounds_half_even_by_default_choice() {
        // 15.00 KES * 1/3 = 5.00 KES exactly.
        let m = Money::new(1500, kes());
        assert_eq!(
            m.mul_ratio(1, 3, Rounding::HalfEven).unwrap(),
            Money::new(500, kes())
        );
    }

    #[test]
    fn mul_ratio_half_even_and_half_up_diverge_on_the_tie() {
        // 0.25 KES * 1/2 = 0.125 KES: the tie lands between 12 and 13 minor units.
        let m = Money::new(25, kes());
        assert_eq!(
            m.mul_ratio(1, 2, Rounding::HalfEven).unwrap().minor_units(),
            12
        );
        assert_eq!(
            m.mul_ratio(1, 2, Rounding::HalfUp).unwrap().minor_units(),
            13
        );
    }

    #[test]
    fn mul_ratio_handles_negative_amounts() {
        let m = Money::new(-25, kes());
        assert_eq!(
            m.mul_ratio(1, 2, Rounding::HalfUp).unwrap().minor_units(),
            -13
        );
        assert_eq!(
            m.mul_ratio(1, 2, Rounding::Down).unwrap().minor_units(),
            -12
        );
    }

    #[test]
    fn mul_ratio_errors_on_zero_denominator_and_overflow() {
        let m = Money::new(100, kes());
        assert_eq!(
            m.mul_ratio(1, 0, Rounding::HalfEven),
            Err(MoneyError::DivisionByZero)
        );
        let big = Money::new(i128::MAX, kes());
        assert_eq!(
            big.mul_ratio(2, 1, Rounding::HalfEven),
            Err(MoneyError::Overflow)
        );
    }

    #[test]
    fn mixed_currency_arithmetic_errors() {
        let a = Money::new(100, kes());
        let b = Money::new(100, usd());
        assert_eq!(
            a.add(&b),
            Err(MoneyError::CurrencyMismatch {
                left: kes(),
                right: usd()
            })
        );
        assert_eq!(
            b.sub(&a),
            Err(MoneyError::CurrencyMismatch {
                left: usd(),
                right: kes()
            })
        );
    }
}
