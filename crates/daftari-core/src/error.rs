use thiserror::Error;

use crate::currency::Currency;

/// Errors produced by [`Money`](crate::Money) arithmetic and parsing.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum MoneyError {
    /// Arithmetic was attempted between two amounts in different currencies.
    /// Mixed-currency arithmetic always errors; there is no implicit conversion.
    #[error("currency mismatch: {left} vs {right}")]
    CurrencyMismatch {
        /// Currency of the left-hand operand.
        left: Currency,
        /// Currency of the right-hand operand.
        right: Currency,
    },
    /// An arithmetic result did not fit in `i128` minor units.
    #[error("money arithmetic overflowed i128 minor units")]
    Overflow,
    /// A division was attempted with a zero denominator.
    #[error("division by zero")]
    DivisionByZero,
    /// A money string did not match the expected `[-]digits[.digits] CODE` form for
    /// the currency it was parsed against.
    #[error("invalid money string: {0}")]
    InvalidFormat(String),
}
