use serde::{Deserialize, Serialize};

use daftari_core::{JournalEntry, Timestamp};

use crate::idempotency::IdempotencyKey;

/// Something that happened to the ledger. The log records only events; all other
/// state is derived by folding them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Event {
    /// A validated journal entry was committed. The idempotency key, when the
    /// caller supplied one, is recorded here so the log alone is enough to
    /// re-derive the deduplication index.
    EntryPosted {
        /// The committed entry.
        entry: JournalEntry,
        /// The caller's idempotency key, if any.
        idempotency_key: Option<IdempotencyKey>,
    },
}

/// An event with its position in the log.
///
/// `seq` is the event's index in append order and is the primary ordering of the
/// whole system; `timestamp` is the logical time the store's clock reported at
/// append. Both are assigned by the log, never by callers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sequenced {
    /// Zero-based position in the log, dense and strictly increasing.
    pub seq: u64,
    /// Logical time at append.
    pub timestamp: Timestamp,
    /// The event itself.
    pub event: Event,
}

impl PartialOrd for Sequenced {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Sequenced {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.seq.cmp(&other.seq)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use daftari_core::{AccountId, Currency, Date, EntryId, JournalEntry, Money};

    fn entry(id: u64) -> JournalEntry {
        let kes = Currency::new("KES", 2).unwrap();
        JournalEntry::builder(EntryId(id), Date::new(2024, 6, 15).unwrap(), "test")
            .debit(AccountId(1), Money::new(100, kes))
            .credit(AccountId(8), Money::new(100, kes))
            .build()
            .unwrap()
    }

    #[test]
    fn sequenced_events_order_by_seq() {
        let earlier = Sequenced {
            seq: 1,
            timestamp: Timestamp(50),
            event: Event::EntryPosted {
                entry: entry(1),
                idempotency_key: None,
            },
        };
        // A later seq with a smaller timestamp still orders later: seq wins.
        let later = Sequenced {
            seq: 2,
            timestamp: Timestamp(10),
            event: Event::EntryPosted {
                entry: entry(2),
                idempotency_key: None,
            },
        };
        assert!(earlier < later);
    }

    #[test]
    fn sequenced_round_trips_through_serde() {
        let original = Sequenced {
            seq: 3,
            timestamp: Timestamp(3),
            event: Event::EntryPosted {
                entry: entry(9),
                idempotency_key: None,
            },
        };
        let json = serde_json::to_string(&original).unwrap();
        let back: Sequenced = serde_json::from_str(&json).unwrap();
        assert_eq!(back, original);
    }
}
