use crate::currency::Currency;
use crate::error::MoneyError;
use crate::money::Money;
use crate::rate::Rate;
use crate::rounding::{round_div, Rounding};

/// Converts `amount` into `target` currency by applying `rate` (units of `target`
/// per unit of `amount`'s currency) and rounding the result to whole minor units of
/// `target` according to `mode`.
///
/// The computation is a single exact rational multiplication followed by one rounded
/// division, so no intermediate rounding occurs. Errors with [`MoneyError::Overflow`]
/// when the intermediate product does not fit in `i128`.
pub fn convert(
    amount: &Money,
    rate: &Rate,
    target: Currency,
    mode: Rounding,
) -> Result<Money, MoneyError> {
    let numer = amount
        .minor_units()
        .checked_mul(rate.num())
        .ok_or(MoneyError::Overflow)?;
    let minor = round_div(numer, rate.den(), mode)?;
    Ok(Money::new(minor, target))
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
    fn convert_applies_the_rate_exactly() {
        // 130 KES buys 1 USD, so the KES->USD rate is 1/130.
        let rate = Rate::new(1, 130).unwrap();
        let amount = Money::new(130_000, kes());
        let converted = convert(&amount, &rate, usd(), Rounding::HalfEven).unwrap();
        assert_eq!(converted, Money::new(1000, usd()));
    }

    #[test]
    fn convert_rounds_the_final_minor_unit() {
        let rate = Rate::new(1, 130).unwrap();
        // 100.65 KES / 130 = 0.774230... USD; nearest cent is 0.77.
        let amount = Money::new(10_065, kes());
        let converted = convert(&amount, &rate, usd(), Rounding::HalfEven).unwrap();
        assert_eq!(converted.minor_units(), 77);
        // Up forces the next cent.
        let up = convert(&amount, &rate, usd(), Rounding::Up).unwrap();
        assert_eq!(up.minor_units(), 78);
    }

    #[test]
    fn convert_zero_is_zero_in_the_target_currency() {
        let rate = Rate::new(1, 130).unwrap();
        let converted = convert(&Money::zero(kes()), &rate, usd(), Rounding::HalfEven).unwrap();
        assert_eq!(converted, Money::zero(usd()));
    }

    #[test]
    fn convert_overflow_errors() {
        let rate = Rate::new(i128::MAX, 1).unwrap();
        let amount = Money::new(2, kes());
        assert_eq!(
            convert(&amount, &rate, usd(), Rounding::HalfEven),
            Err(MoneyError::Overflow)
        );
    }
}
