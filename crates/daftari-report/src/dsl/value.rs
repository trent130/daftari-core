use serde::Serialize;

use daftari_core::{AccountId, Date, Money};

/// A runtime value produced by evaluating a DSL expression.
///
/// `Null` is a genuine value, not the absence of one — an unset optional
/// field (an account with no parent, or no fixed currency) evaluates to
/// `Null` rather than making field access itself fail. See
/// `docs/dsl.md` for how `Null` behaves in comparisons.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum Value {
    /// A monetary amount in a specific currency.
    Money(Money),
    /// An integer.
    Int(i128),
    /// A calendar date.
    Date(Date),
    /// A string.
    Str(String),
    /// A boolean.
    Bool(bool),
    /// A reference to an account, by id.
    Account(AccountId),
    /// The absence of a value.
    Null,
}

#[cfg(test)]
mod tests {
    use super::*;
    use daftari_core::Currency;

    #[test]
    fn values_of_the_same_variant_and_payload_are_equal() {
        assert_eq!(Value::Int(5), Value::Int(5));
        assert_eq!(Value::Str("x".into()), Value::Str("x".into()));
        assert_eq!(Value::Bool(true), Value::Bool(true));
        assert_eq!(Value::Null, Value::Null);
        assert_eq!(Value::Account(AccountId(1)), Value::Account(AccountId(1)));
    }

    #[test]
    fn values_of_different_variants_are_never_equal() {
        assert_ne!(Value::Int(5), Value::Bool(true));
        assert_ne!(Value::Null, Value::Int(0));
    }

    #[test]
    fn money_values_compare_by_currency_and_amount() {
        let kes = Currency::new("KES", 2).unwrap();
        let usd = Currency::new("USD", 2).unwrap();
        assert_eq!(
            Value::Money(Money::new(500, kes)),
            Value::Money(Money::new(500, kes))
        );
        assert_ne!(
            Value::Money(Money::new(500, kes)),
            Value::Money(Money::new(500, usd))
        );
    }

    #[test]
    fn a_date_value_can_be_constructed() {
        let value = Value::Date(Date::new(2024, 6, 15).unwrap());
        assert_eq!(value, Value::Date(Date::new(2024, 6, 15).unwrap()));
    }
}
