use serde::{Deserialize, Serialize};

/// Client-supplied key identifying a logical posting attempt.
///
/// A caller retrying a submission reuses the same key; the ledger uses it to
/// recognise the retry and return the original entry instead of recording a
/// duplicate. Keys are opaque strings compared by exact equality.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct IdempotencyKey(String);

impl IdempotencyKey {
    /// Wraps a key string.
    pub fn new(key: impl Into<String>) -> Self {
        Self(key.into())
    }

    /// Returns the key as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_compare_by_exact_string_equality() {
        assert_eq!(
            IdempotencyKey::new("mpesa-abc"),
            IdempotencyKey::new("mpesa-abc")
        );
        assert_ne!(
            IdempotencyKey::new("mpesa-abc"),
            IdempotencyKey::new("mpesa-ABC")
        );
    }

    #[test]
    fn keys_round_trip_through_serde_transparently() {
        let key = IdempotencyKey::new("retry-7");
        let json = serde_json::to_string(&key).unwrap();
        assert_eq!(json, "\"retry-7\"");
        let back: IdempotencyKey = serde_json::from_str(&json).unwrap();
        assert_eq!(back, key);
    }
}
