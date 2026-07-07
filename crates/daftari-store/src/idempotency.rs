use serde::{Deserialize, Serialize};

/// Client-supplied key identifying a logical posting attempt, optionally scoped
/// to a namespace.
///
/// A caller retrying a submission reuses the same key; the ledger uses it to
/// recognise the retry and return the original entry instead of recording a
/// duplicate. Keys are compared by exact equality of `(namespace, key)`: two
/// equal key strings in different namespaces are independent, which lets
/// separate sources (e.g. distinct payment providers) share the key
/// vocabulary without colliding. A key with no namespace is its own scope,
/// distinct from any namespaced key of the same string.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct IdempotencyKey {
    namespace: Option<String>,
    key: String,
}

impl IdempotencyKey {
    /// Wraps a key string with no namespace.
    pub fn new(key: impl Into<String>) -> Self {
        Self {
            namespace: None,
            key: key.into(),
        }
    }

    /// Wraps a key string scoped to `namespace`. Two keys with the same string
    /// but different namespaces (including no namespace) never collide.
    pub fn namespaced(namespace: impl Into<String>, key: impl Into<String>) -> Self {
        Self {
            namespace: Some(namespace.into()),
            key: key.into(),
        }
    }

    /// Returns the key string, without its namespace.
    pub fn as_str(&self) -> &str {
        &self.key
    }

    /// Returns the namespace, if any.
    pub fn namespace(&self) -> Option<&str> {
        self.namespace.as_deref()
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
    fn keys_round_trip_through_serde() {
        let key = IdempotencyKey::new("retry-7");
        let json = serde_json::to_string(&key).unwrap();
        let back: IdempotencyKey = serde_json::from_str(&json).unwrap();
        assert_eq!(back, key);
    }

    #[test]
    fn the_same_string_in_different_namespaces_is_a_different_key() {
        let bare = IdempotencyKey::new("retry-7");
        let mpesa = IdempotencyKey::namespaced("mpesa", "retry-7");
        let stripe = IdempotencyKey::namespaced("stripe", "retry-7");
        assert_ne!(bare, mpesa);
        assert_ne!(mpesa, stripe);
        assert_eq!(mpesa.namespace(), Some("mpesa"));
        assert_eq!(bare.namespace(), None);
        assert_eq!(mpesa.as_str(), "retry-7");
    }

    #[test]
    fn the_same_namespace_and_string_are_equal() {
        assert_eq!(
            IdempotencyKey::namespaced("mpesa", "retry-7"),
            IdempotencyKey::namespaced("mpesa", "retry-7")
        );
    }
}
