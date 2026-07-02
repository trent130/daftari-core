use std::fmt;

use serde::de;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use thiserror::Error;

/// Largest supported currency exponent. ISO 4217 defines exponents up to 4; the extra
/// headroom accommodates sub-unit accounting (e.g. fuel priced in thousandths).
pub const MAX_EXPONENT: u8 = 6;

/// Errors produced when constructing a [`Currency`].
#[derive(Debug, Error, PartialEq, Eq)]
pub enum CurrencyError {
    /// The code was not exactly three ASCII uppercase letters.
    #[error("currency code must be exactly three ASCII uppercase letters")]
    InvalidCode,
    /// The exponent exceeded [`MAX_EXPONENT`].
    #[error("currency exponent {0} exceeds the supported maximum of {MAX_EXPONENT}")]
    ExponentOutOfRange(u8),
}

/// An ISO-style currency: a three-letter code plus the number of decimal places its
/// minor unit carries (KES has exponent 2, JPY has exponent 0).
///
/// A `Currency` is a value object: two currencies are equal when both code and
/// exponent match. The code is validated at construction and is always valid ASCII.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Currency {
    code: [u8; 3],
    exponent: u8,
}

impl Currency {
    /// Builds a currency from a three-letter uppercase ASCII code and a minor-unit
    /// exponent. Errors with [`CurrencyError::InvalidCode`] on a malformed code and
    /// [`CurrencyError::ExponentOutOfRange`] when `exponent` exceeds [`MAX_EXPONENT`].
    pub fn new(code: &str, exponent: u8) -> Result<Self, CurrencyError> {
        let bytes = code.as_bytes();
        if bytes.len() != 3 || !bytes.iter().all(u8::is_ascii_uppercase) {
            return Err(CurrencyError::InvalidCode);
        }
        if exponent > MAX_EXPONENT {
            return Err(CurrencyError::ExponentOutOfRange(exponent));
        }
        Ok(Self {
            code: [bytes[0], bytes[1], bytes[2]],
            exponent,
        })
    }

    /// Returns the three-letter code as a string slice.
    pub fn code(&self) -> &str {
        // The constructor only accepts ASCII uppercase, so the bytes are valid UTF-8.
        std::str::from_utf8(&self.code).expect("code validated at construction")
    }

    /// Returns the number of decimal places in this currency's minor unit.
    pub fn exponent(&self) -> u8 {
        self.exponent
    }
}

/// Wire form of [`Currency`]: the code as a string plus the exponent. Serialising
/// through this shape keeps fixtures human-readable while re-running full validation
/// on the way back in.
#[derive(Serialize, Deserialize)]
struct CurrencyRepr {
    code: String,
    exponent: u8,
}

impl Serialize for Currency {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        CurrencyRepr {
            code: self.code().to_owned(),
            exponent: self.exponent,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Currency {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let repr = CurrencyRepr::deserialize(deserializer)?;
        Currency::new(&repr.code, repr.exponent).map_err(de::Error::custom)
    }
}

impl fmt::Display for Currency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_accepts_three_uppercase_ascii_letters() {
        let kes = Currency::new("KES", 2).unwrap();
        assert_eq!(kes.code(), "KES");
        assert_eq!(kes.exponent(), 2);
    }

    #[test]
    fn new_rejects_lowercase_short_long_and_non_ascii_codes() {
        for code in ["kes", "KE", "KESH", "K3S", "K€S", ""] {
            assert_eq!(
                Currency::new(code, 2),
                Err(CurrencyError::InvalidCode),
                "{code:?}"
            );
        }
    }

    #[test]
    fn new_rejects_exponent_above_maximum() {
        assert_eq!(
            Currency::new("KES", MAX_EXPONENT + 1),
            Err(CurrencyError::ExponentOutOfRange(MAX_EXPONENT + 1))
        );
        assert!(Currency::new("KES", MAX_EXPONENT).is_ok());
        assert!(Currency::new("JPY", 0).is_ok());
    }

    #[test]
    fn equality_covers_code_and_exponent() {
        assert_eq!(
            Currency::new("USD", 2).unwrap(),
            Currency::new("USD", 2).unwrap()
        );
        assert_ne!(
            Currency::new("USD", 2).unwrap(),
            Currency::new("USD", 3).unwrap()
        );
        assert_ne!(
            Currency::new("USD", 2).unwrap(),
            Currency::new("EUR", 2).unwrap()
        );
    }

    #[test]
    fn display_prints_the_code() {
        assert_eq!(Currency::new("JPY", 0).unwrap().to_string(), "JPY");
    }
}
