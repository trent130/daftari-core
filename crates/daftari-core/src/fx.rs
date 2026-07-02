use crate::currency::Currency;
use crate::error::MoneyError;
use crate::money::Money;
use crate::rate::Rate;
use crate::rounding::{round_div, Rounding};

/// Converts `amount` into `target` currency by applying `rate` (units of `target`
/// per unit of `amount`'s currency) and rounding the result to whole minor units of
/// `target` according to `mode`.
///
/// The rate is expressed in major units, so the minor units are re-scaled by
/// `10^(target exponent - source exponent)`: converting KES (exponent 2) into JPY
/// (exponent 0) at rate 1/1 turns 1500 minor units (15.00 KES) into 15 minor units
/// (15 JPY). The computation is a single exact rational multiplication followed by
/// one rounded division, so no intermediate rounding occurs. Errors with
/// [`MoneyError::Overflow`] when an intermediate product does not fit in `i128`.
pub fn convert(
    amount: &Money,
    rate: &Rate,
    target: Currency,
    mode: Rounding,
) -> Result<Money, MoneyError> {
    let source_exp = u32::from(amount.currency().exponent());
    let target_exp = u32::from(target.exponent());
    let mut numer = amount
        .minor_units()
        .checked_mul(rate.num())
        .ok_or(MoneyError::Overflow)?;
    let mut denom = rate.den();
    // Fold the exponent difference into whichever side of the fraction keeps the
    // scale factor an integer, so the division below is the only rounding point.
    match target_exp.cmp(&source_exp) {
        std::cmp::Ordering::Greater => {
            let scale = 10i128.pow(target_exp - source_exp);
            numer = numer.checked_mul(scale).ok_or(MoneyError::Overflow)?;
        }
        std::cmp::Ordering::Less => {
            let scale = 10i128.pow(source_exp - target_exp);
            denom = denom.checked_mul(scale).ok_or(MoneyError::Overflow)?;
        }
        std::cmp::Ordering::Equal => {}
    }
    let minor = round_div(numer, denom, mode)?;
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
    fn convert_scales_down_into_a_smaller_exponent() {
        let jpy = Currency::new("JPY", 0).unwrap();
        // 1 KES = 1.15 JPY expressed exactly as 115/100.
        let rate = Rate::new(115, 100).unwrap();
        // 200.00 KES -> 230 JPY.
        let amount = Money::new(20_000, kes());
        let converted = convert(&amount, &rate, jpy, Rounding::HalfEven).unwrap();
        assert_eq!(converted, Money::new(230, jpy));
    }

    #[test]
    fn convert_rounds_sub_unit_amounts_in_the_target_exponent() {
        let jpy = Currency::new("JPY", 0).unwrap();
        let rate = Rate::one();
        // 0.49 KES is below half a yen and rounds to zero; 0.50 KES ties to even 0;
        // 1.50 KES ties to even 2.
        assert_eq!(
            convert(&Money::new(49, kes()), &rate, jpy, Rounding::HalfEven)
                .unwrap()
                .minor_units(),
            0
        );
        assert_eq!(
            convert(&Money::new(50, kes()), &rate, jpy, Rounding::HalfEven)
                .unwrap()
                .minor_units(),
            0
        );
        assert_eq!(
            convert(&Money::new(150, kes()), &rate, jpy, Rounding::HalfEven)
                .unwrap()
                .minor_units(),
            2
        );
    }

    #[test]
    fn convert_scales_up_into_a_larger_exponent_without_loss() {
        let jpy = Currency::new("JPY", 0).unwrap();
        let rate = Rate::one();
        // 230 JPY -> 230.00 KES: every minor unit gains two decimal places.
        let amount = Money::new(230, jpy);
        let converted = convert(&amount, &rate, kes(), Rounding::HalfEven).unwrap();
        assert_eq!(converted, Money::new(23_000, kes()));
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
