use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use daftari_core::{AccountId, Currency, EntryId};

use crate::idempotency::IdempotencyKey;

/// A point-in-time capture of derived ledger state: every account's normal
/// balance and the idempotency index, both as of a specific log position.
///
/// A snapshot is never a source of truth by itself — it is always paired with
/// the tail of the log after `at_seq` to reconstruct the live ledger. Its sole
/// purpose is to skip re-folding the entire history from the beginning.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    /// The log sequence number this snapshot was taken at. Events with
    /// `seq <= at_seq` are fully reflected in `balances` and
    /// `idempotency_index`; events with `seq > at_seq` are the tail still to
    /// replay.
    pub at_seq: u64,
    /// Every account's normal balance, per currency, at `at_seq`.
    ///
    /// Stored as `(Currency, i128)` pairs rather than a nested map: JSON object
    /// keys must be strings, and `Currency` is a compound type, so a
    /// `BTreeMap<Currency, _>` cannot round-trip through `serde_json` as a map.
    /// The pairs are still produced in deterministic currency-code order.
    pub balances: BTreeMap<AccountId, Vec<(Currency, i128)>>,
    /// The idempotency index at `at_seq`, as `(key, id)` pairs for the same
    /// reason — `IdempotencyKey` is a compound type and cannot serve as a JSON
    /// object key.
    pub idempotency_index: Vec<(IdempotencyKey, EntryId)>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_snapshot_can_be_constructed_directly() {
        let snapshot = Snapshot {
            at_seq: 5,
            balances: BTreeMap::new(),
            idempotency_index: Vec::new(),
        };
        assert_eq!(snapshot.at_seq, 5);
        assert!(snapshot.balances.is_empty());
        assert!(snapshot.idempotency_index.is_empty());
    }

    #[test]
    fn a_snapshot_round_trips_through_serde() {
        let mut balances = BTreeMap::new();
        balances.insert(
            AccountId(1),
            vec![(daftari_core::Currency::new("KES", 2).unwrap(), 500i128)],
        );
        let idempotency_index = vec![(IdempotencyKey::new("req-1").unwrap(), EntryId(1))];

        let snapshot = Snapshot {
            at_seq: 3,
            balances,
            idempotency_index,
        };
        let json = serde_json::to_string(&snapshot).unwrap();
        let back: Snapshot = serde_json::from_str(&json).unwrap();
        assert_eq!(back, snapshot);
    }
}
