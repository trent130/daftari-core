use std::cell::Cell;

use daftari_core::EntryId;

/// Seeded, monotonic source of [`EntryId`]s.
///
/// Ids are a plain counter from the seed: the sequence is fully determined by the
/// seed and the number of ids drawn, never by randomness or wall time. Two
/// generators with the same seed produce identical id streams.
#[derive(Debug)]
pub struct IdGenerator {
    next: Cell<u64>,
}

impl IdGenerator {
    /// Builds a generator whose first id will be `seed`.
    pub fn new(seed: u64) -> Self {
        Self {
            next: Cell::new(seed),
        }
    }

    /// Returns the next id and advances the generator.
    pub fn next_entry_id(&self) -> EntryId {
        let current = self.next.get();
        self.next.set(current + 1);
        EntryId(current)
    }

    /// Returns the id the next call to [`IdGenerator::next_entry_id`] will hand
    /// out, without advancing. Used when restoring a store to position the
    /// generator after the highest persisted id.
    pub fn peek(&self) -> EntryId {
        EntryId(self.next.get())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_strictly_monotonic() {
        let gen = IdGenerator::new(1);
        let a = gen.next_entry_id();
        let b = gen.next_entry_id();
        let c = gen.next_entry_id();
        assert!(a < b && b < c);
    }

    #[test]
    fn the_stream_is_determined_by_the_seed() {
        let first = IdGenerator::new(10);
        let second = IdGenerator::new(10);
        for _ in 0..5 {
            assert_eq!(first.next_entry_id(), second.next_entry_id());
        }
    }

    #[test]
    fn distinct_draws_are_distinct_ids() {
        let gen = IdGenerator::new(0);
        let drawn: Vec<EntryId> = (0..10).map(|_| gen.next_entry_id()).collect();
        let mut deduped = drawn.clone();
        deduped.dedup();
        assert_eq!(drawn, deduped);
        assert_eq!(drawn.first(), Some(&EntryId(0)));
        assert_eq!(drawn.last(), Some(&EntryId(9)));
    }

    #[test]
    fn peek_does_not_advance() {
        let gen = IdGenerator::new(5);
        assert_eq!(gen.peek(), EntryId(5));
        assert_eq!(gen.peek(), EntryId(5));
        assert_eq!(gen.next_entry_id(), EntryId(5));
        assert_eq!(gen.peek(), EntryId(6));
    }
}
