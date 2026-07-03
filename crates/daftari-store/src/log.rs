use thiserror::Error;

use daftari_core::Timestamp;

use crate::clock::Clock;
use crate::event::{Event, Sequenced};

/// Errors produced when persisting or restoring an [`EventLog`].
#[derive(Debug, Error)]
pub enum LogError {
    /// The serialized form could not be parsed, or the parsed events violated the
    /// log's structural invariants (dense, zero-based, increasing sequence).
    #[error("malformed event log: {0}")]
    Malformed(String),
}

/// Append-only sequence of ledger events.
///
/// The log is the single source of truth: events enter through [`EventLog::append`]
/// and are never mutated or removed. Sequence numbers are dense (0, 1, 2, …) and
/// assigned by the log itself.
#[derive(Debug, Default)]
pub struct EventLog {
    events: Vec<Sequenced>,
}

impl EventLog {
    /// Returns an empty log.
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends `event`, assigning the next sequence number and stamping it with
    /// `clock`'s current logical time. Returns the assigned sequence number.
    pub fn append(&mut self, event: Event, clock: &dyn Clock) -> u64 {
        let seq = self.events.len() as u64;
        self.events.push(Sequenced {
            seq,
            timestamp: clock.now(),
            event,
        });
        seq
    }

    /// Iterates every event in sequence order.
    pub fn iter(&self) -> impl Iterator<Item = &Sequenced> {
        self.events.iter()
    }

    /// Returns the number of events in the log.
    pub fn len(&self) -> usize {
        self.events.len()
    }

    /// Returns true when the log holds no events.
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// Iterates events with `from_seq <= seq < to_seq`: inclusive lower bound,
    /// exclusive upper bound, matching Rust range convention. An empty or inverted
    /// range yields nothing.
    pub fn events_between(&self, from_seq: u64, to_seq: u64) -> impl Iterator<Item = &Sequenced> {
        // Sequence numbers are dense and zero-based, so seq doubles as the index.
        self.events
            .iter()
            .skip(from_seq as usize)
            .take(to_seq.saturating_sub(from_seq) as usize)
    }

    /// Serializes the raw log to JSON. The output preserves every assigned
    /// sequence number and timestamp exactly, so a load reproduces the log
    /// byte-for-byte in meaning.
    pub fn save(&self) -> String {
        serde_json::to_string_pretty(&self.events).expect("log events always serialize")
    }

    /// Restores a log from [`EventLog::save`] output. Errors with
    /// [`LogError::Malformed`] when the JSON does not parse or the sequence
    /// numbers are not exactly `0, 1, 2, …` in order — a gap or reordering means
    /// the file was tampered with or truncated.
    pub fn load(json: &str) -> Result<Self, LogError> {
        let events: Vec<Sequenced> =
            serde_json::from_str(json).map_err(|e| LogError::Malformed(e.to_string()))?;
        for (index, sequenced) in events.iter().enumerate() {
            if sequenced.seq != index as u64 {
                return Err(LogError::Malformed(format!(
                    "expected seq {index} at position {index}, found {}",
                    sequenced.seq
                )));
            }
        }
        Ok(Self { events })
    }

    /// Returns the sequence number of the most recent event, or `None` for an
    /// empty log.
    pub fn head_seq(&self) -> Option<u64> {
        self.events.last().map(|s| s.seq)
    }

    /// Returns the timestamp of the most recent event, or `None` for an empty log.
    pub fn head_timestamp(&self) -> Option<Timestamp> {
        self.events.last().map(|s| s.timestamp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::VirtualClock;
    use daftari_core::{AccountId, Currency, Date, EntryId, JournalEntry, Money};

    fn entry(id: u64) -> Event {
        let kes = Currency::new("KES", 2).unwrap();
        Event::EntryPosted {
            entry: JournalEntry::builder(EntryId(id), Date::new(2024, 6, 15).unwrap(), "test")
                .debit(AccountId(1), Money::new(100, kes))
                .credit(AccountId(8), Money::new(100, kes))
                .build()
                .unwrap(),
            idempotency_key: None,
        }
    }

    #[test]
    fn append_assigns_dense_increasing_sequence_numbers() {
        let clock = VirtualClock::new(Timestamp(0));
        let mut log = EventLog::new();
        assert_eq!(log.append(entry(1), &clock), 0);
        assert_eq!(log.append(entry(2), &clock), 1);
        assert_eq!(log.append(entry(3), &clock), 2);
        assert_eq!(log.head_seq(), Some(2));
    }

    #[test]
    fn iter_yields_events_in_sequence_order_with_their_timestamps() {
        let clock = VirtualClock::new(Timestamp(10));
        let mut log = EventLog::new();
        log.append(entry(1), &clock);
        log.append(entry(2), &clock);
        let seen: Vec<(u64, Timestamp)> = log.iter().map(|s| (s.seq, s.timestamp)).collect();
        assert_eq!(seen, [(0, Timestamp(10)), (1, Timestamp(11))]);
    }

    #[test]
    fn events_between_is_inclusive_exclusive() {
        let clock = VirtualClock::new(Timestamp(0));
        let mut log = EventLog::new();
        for id in 1..=5 {
            log.append(entry(id), &clock);
        }
        let full: Vec<u64> = log.events_between(0, 5).map(|s| s.seq).collect();
        assert_eq!(full, [0, 1, 2, 3, 4]);
        let middle: Vec<u64> = log.events_between(1, 4).map(|s| s.seq).collect();
        assert_eq!(middle, [1, 2, 3]);
        // The lower bound is included, the upper bound is not.
        let single: Vec<u64> = log.events_between(2, 3).map(|s| s.seq).collect();
        assert_eq!(single, [2]);
    }

    #[test]
    fn events_between_handles_empty_and_out_of_range_windows() {
        let clock = VirtualClock::new(Timestamp(0));
        let mut log = EventLog::new();
        for id in 1..=3 {
            log.append(entry(id), &clock);
        }
        assert_eq!(log.events_between(1, 1).count(), 0);
        assert_eq!(log.events_between(2, 1).count(), 0);
        // A window past the head is clamped by the underlying iterator.
        assert_eq!(log.events_between(2, 100).count(), 1);
        assert_eq!(log.events_between(50, 100).count(), 0);
    }

    #[test]
    fn save_then_load_reproduces_seqs_timestamps_and_events_exactly() {
        let clock = VirtualClock::new(Timestamp(40));
        let mut log = EventLog::new();
        for id in 1..=4 {
            log.append(entry(id), &clock);
        }
        let restored = EventLog::load(&log.save()).unwrap();
        let original: Vec<&Sequenced> = log.iter().collect();
        let loaded: Vec<&Sequenced> = restored.iter().collect();
        assert_eq!(original, loaded);
        assert_eq!(restored.head_seq(), Some(3));
        assert_eq!(restored.head_timestamp(), Some(Timestamp(43)));
    }

    #[test]
    fn load_rejects_json_that_is_not_a_log() {
        assert!(EventLog::load("not json").is_err());
        assert!(EventLog::load("{}").is_err());
    }

    #[test]
    fn load_rejects_gapped_or_reordered_sequences() {
        let clock = VirtualClock::new(Timestamp(0));
        let mut log = EventLog::new();
        log.append(entry(1), &clock);
        log.append(entry(2), &clock);
        let tampered = log.save().replace("\"seq\": 1", "\"seq\": 5");
        assert!(matches!(
            EventLog::load(&tampered),
            Err(LogError::Malformed(_))
        ));
    }

    #[test]
    fn an_empty_log_round_trips() {
        let restored = EventLog::load(&EventLog::new().save()).unwrap();
        assert!(restored.is_empty());
    }

    #[test]
    fn an_empty_log_reports_itself_as_such() {
        let log = EventLog::new();
        assert!(log.is_empty());
        assert_eq!(log.len(), 0);
        assert_eq!(log.head_seq(), None);
        assert_eq!(log.head_timestamp(), None);
        assert_eq!(log.iter().count(), 0);
    }
}
