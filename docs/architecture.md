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
