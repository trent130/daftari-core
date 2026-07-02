use crate::currency::Currency;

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
}
