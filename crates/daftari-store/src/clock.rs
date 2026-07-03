use std::cell::Cell;

use daftari_core::Timestamp;

/// Source of logical time for the store.
///
/// The library never reads the system clock; every timestamp comes through this
/// trait, so replays and tests are exactly reproducible. Implementations must be
/// non-decreasing: successive calls to [`Clock::now`] never go backwards.
pub trait Clock {
    /// Returns the current logical time. May advance internal state.
    fn now(&self) -> Timestamp;
}

/// A clock frozen at one instant. Every call returns the same timestamp.
#[derive(Debug, Clone, Copy)]
pub struct FixedClock(pub Timestamp);

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        self.0
    }
}

/// A clock that ticks forward by one on every observation, starting from a seed.
///
/// The first call returns the seed, the second returns seed + 1, and so on:
/// strictly monotonic, fully determined by the seed and the number of calls.
#[derive(Debug)]
pub struct VirtualClock {
    next: Cell<u64>,
}

impl VirtualClock {
    /// Builds a virtual clock whose first observation will be `seed`.
    pub fn new(seed: Timestamp) -> Self {
        Self {
            next: Cell::new(seed.0),
        }
    }
}

impl Clock for VirtualClock {
    fn now(&self) -> Timestamp {
        let current = self.next.get();
        self.next.set(current + 1);
        Timestamp(current)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_clock_returns_the_same_instant_forever() {
        let clock = FixedClock(Timestamp(7));
        assert_eq!(clock.now(), Timestamp(7));
        assert_eq!(clock.now(), Timestamp(7));
        assert_eq!(clock.now(), Timestamp(7));
    }

    #[test]
    fn virtual_clock_ticks_strictly_monotonically() {
        let clock = VirtualClock::new(Timestamp(0));
        let a = clock.now();
        let b = clock.now();
        let c = clock.now();
        assert!(a < b && b < c);
        assert_eq!((a, b, c), (Timestamp(0), Timestamp(1), Timestamp(2)));
    }

    #[test]
    fn virtual_clock_is_determined_by_its_seed() {
        let first = VirtualClock::new(Timestamp(100));
        let second = VirtualClock::new(Timestamp(100));
        for _ in 0..5 {
            assert_eq!(first.now(), second.now());
        }
    }
}
