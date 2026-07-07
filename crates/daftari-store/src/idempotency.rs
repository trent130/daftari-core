use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Errors specific to idempotency-key handling.
///
/// Deduplication itself is never an error: a repeated key is a **silent
/// success**, returning the original [`EntryId`](daftari_core::EntryId) through
/// the normal `Ok` path, because from the caller's point of view the logical
/// operation did happen exactly once. `IdempotencyError` exists for the one
/// case that *is* a caller mistake: a malformed key that cannot identify
/// anything.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum IdempotencyError {
    /// The key string was empty. An empty key carries no information to
    /// deduplicate against and almost always indicates a caller bug (an unset
    /// variable, a missing field), so it is rejected rather than silently
    /// treated as a valid — if unusual — key.
    #[error("idempotency key must not be empty")]
    EmptyKey,
}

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
    /// Wraps a key string with no namespace. Rejects an empty key with
    /// [`IdempotencyError::EmptyKey`].
    pub fn new(key: impl Into<String>) -> Result<Self, IdempotencyError> {
        Self::build(None, key)
    }

    /// Wraps a key string scoped to `namespace`. Two keys with the same string
    /// but different namespaces (including no namespace) never collide. Rejects
    /// an empty key with [`IdempotencyError::EmptyKey`]; an empty namespace is
    /// permitted, since the namespace is optional in spirit and `None` already
    /// covers the unscoped case.
    pub fn namespaced(
        namespace: impl Into<String>,
        key: impl Into<String>,
    ) -> Result<Self, IdempotencyError> {
        Self::build(Some(namespace.into()), key)
    }

    fn build(namespace: Option<String>, key: impl Into<String>) -> Result<Self, IdempotencyError> {
        let key = key.into();
        if key.is_empty() {
            return Err(IdempotencyError::EmptyKey);
        }
        Ok(Self { namespace, key })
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
            IdempotencyKey::new("mpesa-abc").unwrap(),
            IdempotencyKey::new("mpesa-abc").unwrap()
        );
        assert_ne!(
            IdempotencyKey::new("mpesa-abc").unwrap(),
            IdempotencyKey::new("mpesa-ABC").unwrap()
        );
    }

    #[test]
    fn keys_round_trip_through_serde() {
        let key = IdempotencyKey::new("retry-7").unwrap();
        let json = serde_json::to_string(&key).unwrap();
        let back: IdempotencyKey = serde_json::from_str(&json).unwrap();
        assert_eq!(back, key);
    }

    #[test]
    fn the_same_string_in_different_namespaces_is_a_different_key() {
        let bare = IdempotencyKey::new("retry-7").unwrap();
        let mpesa = IdempotencyKey::namespaced("mpesa", "retry-7").unwrap();
        let stripe = IdempotencyKey::namespaced("stripe", "retry-7").unwrap();
        assert_ne!(bare, mpesa);
        assert_ne!(mpesa, stripe);
        assert_eq!(mpesa.namespace(), Some("mpesa"));
        assert_eq!(bare.namespace(), None);
        assert_eq!(mpesa.as_str(), "retry-7");
    }

    #[test]
    fn the_same_namespace_and_string_are_equal() {
        assert_eq!(
            IdempotencyKey::namespaced("mpesa", "retry-7").unwrap(),
            IdempotencyKey::namespaced("mpesa", "retry-7").unwrap()
        );
    }

    #[test]
    fn an_empty_key_string_is_rejected() {
        assert_eq!(IdempotencyKey::new(""), Err(IdempotencyError::EmptyKey));
        assert_eq!(
            IdempotencyKey::namespaced("mpesa", ""),
            Err(IdempotencyError::EmptyKey)
        );
    }

    #[test]
    fn an_empty_namespace_with_a_nonempty_key_is_permitted() {
        assert!(IdempotencyKey::namespaced("", "retry-7").is_ok());
    }
}
