use serde::{Deserialize, Serialize};

/// Monotonic logical time: a sequence position, not a wall-clock instant.
///
/// Timestamps order postings *within* a value date and are handed out by the
/// store's clock. They are deliberately distinct from [`Date`](crate::Date):
/// `Date` says which business day something belongs to; `Timestamp` says in what
/// order it was recorded. Nothing in the library reads the system clock.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Default,
)]
#[serde(transparent)]
pub struct Timestamp(pub u64);

impl Timestamp {
    /// Returns the timestamp immediately after this one.
    pub fn next(self) -> Timestamp {
        Timestamp(self.0 + 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordering_follows_the_sequence_value() {
        assert!(Timestamp(1) < Timestamp(2));
        assert_eq!(Timestamp(5), Timestamp(5));
    }

    #[test]
    fn next_advances_by_one() {
        assert_eq!(Timestamp(0).next(), Timestamp(1));
        assert_eq!(Timestamp(41).next(), Timestamp(42));
    }
}
