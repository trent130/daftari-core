# Daftari architecture

Design notes for the ledger engine. Each section is added in the phase that
introduces the component it describes.

## Money model

Monetary amounts are exact: `Money` holds an `i128` count of the currency's minor
units and a `Currency` (three-letter code plus decimal exponent). There is no
floating-point representation of money anywhere in the workspace.

Invariants:

- **No implicit conversion.** Arithmetic between two `Money` values requires the
  same currency; a mismatch is an error (`MoneyError::CurrencyMismatch`), never a
  silent cast. Two zero amounts in different currencies are not equal.
- **Checked arithmetic.** Addition, subtraction, and scaling are checked against
  `i128` overflow and return `MoneyError::Overflow` instead of wrapping or
  panicking.
- **Explicit rounding.** Any operation that can produce a fractional minor unit
  takes a `Rounding` mode. `HalfEven` (banker's rounding) is the ledger default
  because it does not drift under repeated application; `HalfUp`, `Down`, and `Up`
  exist for interfaces that mandate them (tax rules, statement matching).
- **Exponent-aware text form.** `Display` renders minor units at the currency's
  exponent (`1500` KES minor units is `"15.00 KES"`; `1500` JPY is `"1500 JPY"`),
  and `Money::parse` accepts exactly that shape back, validating the code and the
  fraction width against the currency it is parsed for.
- **Integer wire form.** Serde carries `minor_units` as an integer. Floats are
  rejected on deserialisation, so a fixture cannot smuggle `15.5` into a ledger.

`round_div(numer, denom, mode)` is the single integer-division-with-rounding
primitive; every rounded operation in the workspace routes through it so rounding
behaviour is defined in exactly one place.

## FX conversion

Exchange rates are exact rationals (`Rate { num, den }`), normalised at
construction: reduced to lowest terms, sign on the numerator, denominator always
positive. Equality compares mathematical value, so `50/100 == 1/2`.

`convert(amount, rate, target, mode)` performs one exact rational multiplication
and one rounded division. The rate is quoted in major units; the minor-unit
exponent difference between source and target is folded into the fraction before
the single division, so exponent scaling never introduces a second rounding step.

`RateTable` resolves pairs in a fixed order: identity (`from == to` is `1/1`
without an entry), then the direct entry, then the inverse of the reverse entry.
`convert_via` adds a pivot fallback: when no pair rate resolves, the two leg rates
are composed exactly (`Rate::compose`) and the result is rounded once.

Two properties worth stating explicitly because they are easy to assume wrongly:

- **Round trips are lossy.** Converting out and back rounds twice; the drift is
  bounded by half a target minor unit (expressed in source minor units) plus half
  a source minor unit. For steep rates (KES→USD at 1/130) that bound is tens of
  source minor units, not one. `tests/fx_round_trip.rs` derives and asserts the
  bound rather than pretending the error is always ≤ 1.
- **Multi-hop is not associative with direct quotes.** A pivoted conversion uses
  the exact product of the leg rates, which is a genuinely different rate from an
  independently quoted direct pair. Pivoted and direct results agree only when the
  quotes themselves are consistent. Where both exist, the direct pair always wins.
