use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::period::PeriodId;

/// Tracks which periods are locked against further postings.
///
/// Locking is a pure set-membership operation, independent of the calendar
/// that defines the periods themselves: a registry can be queried or updated
/// without needing the periods' dates at hand.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockRegistry {
    locked: BTreeSet<PeriodId>,
}

impl LockRegistry {
    /// Returns an empty registry - every period unlocked.
    pub fn new() -> Self {
        Self::default()
    }

    /// Locks `period_id`. Locking an already-locked period is a no-op: the
    /// registry's state afterward is identical either way.
    pub fn lock(&mut self, period_id: PeriodId) {
        self.locked.insert(period_id);
    }

    /// Unlocks `period_id`. Unlocking a period that was never locked is a
    /// no-op.
    pub fn unlock(&mut self, period_id: PeriodId) {
        self.locked.remove(&period_id);
    }

    /// Returns true when `period_id` is currently locked.
    pub fn is_locked(&self, period_id: PeriodId) -> bool {
        self.locked.contains(&period_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_registry_has_nothing_locked() {
        let registry = LockRegistry::new();
        assert!(!registry.is_locked(PeriodId(1)));
    }

    #[test]
    fn locking_a_period_makes_it_report_locked() {
        let mut registry = LockRegistry::new();
        registry.lock(PeriodId(1));
        assert!(registry.is_locked(PeriodId(1)));
        assert!(!registry.is_locked(PeriodId(2)));
    }

    #[test]
    fn locking_an_already_locked_period_is_a_no_op() {
        let mut registry = LockRegistry::new();
        registry.lock(PeriodId(1));
        registry.lock(PeriodId(1));
        assert!(registry.is_locked(PeriodId(1)));
    }

    #[test]
    fn unlocking_reverses_a_lock() {
        let mut registry = LockRegistry::new();
        registry.lock(PeriodId(1));
        registry.unlock(PeriodId(1));
        assert!(!registry.is_locked(PeriodId(1)));
    }

    #[test]
    fn unlocking_a_never_locked_period_is_a_no_op() {
        let mut registry = LockRegistry::new();
        registry.unlock(PeriodId(1));
        assert!(!registry.is_locked(PeriodId(1)));
    }
}
