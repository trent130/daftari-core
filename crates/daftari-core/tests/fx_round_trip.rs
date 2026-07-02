//! Round-trip properties of FX conversion.
//!
//! Converting an amount out of its currency and back cannot in general reproduce the
//! original value exactly: the first conversion rounds to whole minor units of the
//! target, and any information below half a target minor unit is gone. The honest
//! bound is therefore derived from the rate itself: the first rounding loses at most
//! half a target minor unit, which is worth `den / (2 * num)` source minor units
//! (before exponent scaling), and the second rounding adds at most half a source
//! minor unit on top.

use daftari_core::{convert, Currency, Money, Rate, Rounding};

fn kes() -> Currency {
    Currency::new("KES", 2).unwrap()
}

fn usd() -> Currency {
    Currency::new("USD", 2).unwrap()
}

/// Maximum absolute round-trip error in source minor units for a same-exponent
/// round trip through `rate`: half a target minor unit expressed in source minor
/// units (rounded up), plus half a source minor unit (rounded up to 1).
fn round_trip_bound(rate: &Rate) -> i128 {
    let num = rate.num().unsigned_abs() as i128;
    let den = rate.den();
    // ceil(den / (2 * num)) + 1
    den.div_euclid(2 * num) + i128::from(den % (2 * num) != 0) + 1
}

#[test]
fn round_trip_error_stays_within_the_derived_bound() {
    let rate = Rate::new(1, 130).unwrap();
    let inverse = rate.invert().unwrap();
    let bound = round_trip_bound(&rate);
    for minor in [
        0, 1, 49, 65, 66, 129, 130, 131, 999, 12_345, 130_000, -12_345,
    ] {
        let original = Money::new(minor, kes());
        let out = convert(&original, &rate, usd(), Rounding::HalfEven).unwrap();
        let back = convert(&out, &inverse, kes(), Rounding::HalfEven).unwrap();
        let error = (back.minor_units() - original.minor_units()).abs();
        assert!(
            error <= bound,
            "round trip of {minor} drifted by {error}, bound {bound}"
        );
    }
}

#[test]
fn near_unity_rates_round_trip_within_one_minor_unit() {
    // For rates at or above roughly 1/2, the derived bound collapses to ~1-2 minor
    // units; the classic "within one minor unit" claim only holds in this regime.
    let rate = Rate::new(92, 100).unwrap();
    let inverse = rate.invert().unwrap();
    for minor in [0, 1, 7, 50, 99, 100, 101, 12_345, -777] {
        let original = Money::new(minor, usd());
        let out = convert(&original, &rate, kes(), Rounding::HalfEven).unwrap();
        let back = convert(&out, &inverse, usd(), Rounding::HalfEven).unwrap();
        let error = (back.minor_units() - original.minor_units()).abs();
        assert!(error <= 1, "round trip of {minor} drifted by {error}");
    }
}

#[test]
fn amounts_at_least_one_major_unit_round_trip_with_small_relative_error() {
    let rate = Rate::new(1, 130).unwrap();
    let inverse = rate.invert().unwrap();
    let bound = round_trip_bound(&rate);
    // 100.00 KES and up: absolute drift is still bounded by the same constant, so
    // the relative error shrinks as amounts grow.
    for minor in [10_000i128, 100_000, 1_000_000] {
        let original = Money::new(minor, kes());
        let out = convert(&original, &rate, usd(), Rounding::HalfEven).unwrap();
        let back = convert(&out, &inverse, kes(), Rounding::HalfEven).unwrap();
        let error = (back.minor_units() - original.minor_units()).abs();
        assert!(error <= bound);
        assert!(error * 100 <= minor, "relative error above 1% for {minor}");
    }
}
