use std::collections::BTreeMap;

use crate::currency::Currency;

/// A lookup table of known currencies keyed by their three-letter code.
///
/// The registry is the single authority for what a code means: every fixture load
/// and posting validation resolves codes through it, so two components cannot
/// disagree about a currency's exponent.
#[derive(Debug, Clone, Default)]
pub struct CurrencyRegistry {
    by_code: BTreeMap<[u8; 3], Currency>,
}

impl CurrencyRegistry {
    /// Returns an empty registry with no currencies.
    pub fn empty() -> Self {
        Self::default()
    }

    /// Returns a registry pre-populated with the default set: KES, USD, EUR, and GBP
    /// at exponent 2, and JPY at exponent 0.
    pub fn with_defaults() -> Self {
        let mut registry = Self::empty();
        for (code, exponent) in [("KES", 2), ("USD", 2), ("EUR", 2), ("GBP", 2), ("JPY", 0)] {
            let currency =
                Currency::new(code, exponent).expect("default currency definitions are valid");
            registry.by_code.insert(key(&currency), currency);
        }
        registry
    }

    /// Looks up a currency by code. Returns `None` when the code is unknown; codes
    /// are matched exactly, so lookups are case-sensitive.
    pub fn get(&self, code: &str) -> Option<Currency> {
        let bytes = code.as_bytes();
        if bytes.len() != 3 {
            return None;
        }
        self.by_code.get(&[bytes[0], bytes[1], bytes[2]]).copied()
    }

    /// Returns the number of registered currencies.
    pub fn len(&self) -> usize {
        self.by_code.len()
    }

    /// Returns true when no currencies are registered.
    pub fn is_empty(&self) -> bool {
        self.by_code.is_empty()
    }
}

fn key(currency: &Currency) -> [u8; 3] {
    let bytes = currency.code().as_bytes();
    [bytes[0], bytes[1], bytes[2]]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_contain_expected_codes_and_exponents() {
        let registry = CurrencyRegistry::with_defaults();
        assert_eq!(registry.len(), 5);
        assert_eq!(registry.get("KES").unwrap().exponent(), 2);
        assert_eq!(registry.get("USD").unwrap().exponent(), 2);
        assert_eq!(registry.get("EUR").unwrap().exponent(), 2);
        assert_eq!(registry.get("GBP").unwrap().exponent(), 2);
        assert_eq!(registry.get("JPY").unwrap().exponent(), 0);
    }

    #[test]
    fn lookup_misses_return_none() {
        let registry = CurrencyRegistry::with_defaults();
        assert_eq!(registry.get("XXX"), None);
        assert_eq!(registry.get("kes"), None);
        assert_eq!(registry.get(""), None);
        assert_eq!(registry.get("KESH"), None);
    }

    #[test]
    fn empty_registry_has_no_currencies() {
        let registry = CurrencyRegistry::empty();
        assert!(registry.is_empty());
        assert_eq!(registry.get("KES"), None);
    }
}
