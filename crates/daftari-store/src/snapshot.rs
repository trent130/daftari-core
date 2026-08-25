use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use thiserror::Error;

use daftari_core::{AccountId, ChartOfAccounts, Currency, EntryId};

use crate::balance::BalanceError;
use crate::clock::Clock;
use crate::idempotency::IdempotencyKey;
use crate::ids::IdGenerator;
use crate::ledger::Ledger;

/// Errors produced when persisting or restoring a [`Snapshot`].
#[derive(Debug, Error)]
pub enum SnapshotError {
    /// The serialized form could not be parsed as a snapshot.
    #[error("malformed snapshot: {0}")]
    Malformed(String),
}

/// A point-in-time capture of derived ledger state: every account's normal
/// balance and the idempotency index, both as of a specific log position.
///
/// A snapshot is never a source of truth by itself - it is always paired with
/// the tail of the log after `at_seq` to reconstruct the live ledger. Its sole
/// purpose is to skip re-folding the entire history from the beginning.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    /// The log sequence number this snapshot was taken at. Events with
    /// `seq <= at_seq` are fully reflected in `balances` and
    /// `idempotency_index`; events with `seq > at_seq` are the tail still to
    /// replay.
    pub at_seq: u64,
    /// Every account's **raw** balance (Σ debits − Σ credits, unsigned by
    /// account type), per currency, at `at_seq`.
    ///
    /// Raw rather than normal-signed: a ledger restored from this snapshot
    /// folds the tail log on top of these numbers via `raw_balances`, and
    /// signing must happen exactly once, at query time, identically for
    /// restored and non-restored ledgers.
    ///
    /// Stored as `(Currency, i128)` pairs rather than a nested map: JSON object
    /// keys must be strings, and `Currency` is a compound type, so a
    /// `BTreeMap<Currency, _>` cannot round-trip through `serde_json` as a map.
    /// The pairs are still produced in deterministic currency-code order.
    pub balances: BTreeMap<AccountId, Vec<(Currency, i128)>>,
    /// The idempotency index at `at_seq`, as `(key, id)` pairs for the same
    /// reason - `IdempotencyKey` is a compound type and cannot serve as a JSON
    /// object key.
    pub idempotency_index: Vec<(IdempotencyKey, EntryId)>,
}

/// Selects the snapshot with the highest `at_seq` that does not exceed
/// `target`, from a set of candidates. Picking the highest such snapshot
/// minimises the tail that must be replayed to reach `target`. Returns `None`
/// when every candidate's `at_seq` exceeds `target` (or `candidates` is
/// empty) - there is nothing usable to restore from.
pub fn best_snapshot_for(candidates: &[Snapshot], target: u64) -> Option<&Snapshot> {
    candidates
        .iter()
        .filter(|snapshot| snapshot.at_seq <= target)
        .max_by_key(|snapshot| snapshot.at_seq)
}

impl Snapshot {
    /// Serializes the snapshot to JSON.
    pub fn save(&self) -> String {
        serde_json::to_string_pretty(self).expect("snapshot always serializes")
    }

    /// Restores a snapshot from [`Snapshot::save`] output.
    pub fn load(json: &str) -> Result<Self, SnapshotError> {
        serde_json::from_str(json).map_err(|e| SnapshotError::Malformed(e.to_string()))
    }

    /// Rebuilds a [`Ledger`] positioned entirely from this snapshot: the log is
    /// empty, but balances and the idempotency index are as they were at
    /// `at_seq`. This is a standalone reconstruction with **no tail** - callers
    /// that also have events after `at_seq` should use snapshot-plus-tail
    /// replay instead (see `Ledger::replay_tail`).
    ///
    /// Balances rebuilt this way are not re-derived from postings; they are the
    /// snapshot's own recorded numbers. `chart`, `clock`, and `ids` must be
    /// supplied fresh, matching the ledger the snapshot was taken from - `ids`
    /// in particular should already be seeded past every id the snapshot's
    /// idempotency index references.
    pub fn restore_into<C: Clock>(
        &self,
        chart: ChartOfAccounts,
        clock: C,
        ids: IdGenerator,
    ) -> Ledger<C> {
        let mut ledger = Ledger::new(chart, clock, ids);
        ledger.seed_from_snapshot(self);
        ledger
    }
}

impl<C: Clock> Ledger<C> {
    /// Captures the current state - every account's normal balance and the
    /// idempotency index - as a [`Snapshot`] positioned at the log's head
    /// sequence. Taking a snapshot of an empty ledger yields `at_seq: 0` with
    /// empty balances, matching the convention that a fresh log's "head" is
    /// position zero before anything has been appended.
    pub fn take_snapshot(&self) -> Result<Snapshot, BalanceError> {
        let at_seq = self.log().head_seq().map_or(0, |seq| seq + 1);
        // Raw balances, not normal-signed ones: the offset that a restored
        // ledger folds the tail log on top of must be in the same "raw" terms
        // as every other posting, so signing happens once, at query time, the
        // same way for restored and non-restored ledgers alike.
        let balances = self
            .chart()
            .account_ids()
            .map(|id| Ok((id, self.raw_balances(id)?.into_iter().collect())))
            .collect::<Result<_, BalanceError>>()?;
        let idempotency_index = self.idempotency_index_entries();
        Ok(Snapshot {
            at_seq,
            balances,
            idempotency_index,
        })
    }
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
    fn restore_into_reproduces_the_snapshotted_balances() {
        use crate::clock::VirtualClock;
        use crate::ids::IdGenerator;
        use daftari_core::{ChartOfAccounts, Date, Money, Timestamp};

        let chart =
            ChartOfAccounts::from_json(include_str!("../../../fixtures/chart.json")).unwrap();
        let mut original = Ledger::new(chart, VirtualClock::new(Timestamp(0)), IdGenerator::new(1));
        let till = original.chart().get_by_code("1010").unwrap().id();
        let revenue = original.chart().get_by_code("4000").unwrap().id();
        let kes = Currency::new("KES", 2).unwrap();
        let draft = original
            .draft(Date::new(2024, 6, 15).unwrap(), "fee")
            .debit(till, Money::new(750, kes))
            .credit(revenue, Money::new(750, kes));
        original
            .post_with_key(draft, IdempotencyKey::new("req-1").unwrap())
            .unwrap();

        let snapshot = original.take_snapshot().unwrap();
        let fresh_chart =
            ChartOfAccounts::from_json(include_str!("../../../fixtures/chart.json")).unwrap();
        let restored = snapshot.restore_into(
            fresh_chart,
            VirtualClock::new(Timestamp(0)),
            IdGenerator::new(2),
        );

        // The restored ledger's log is empty (no tail applied yet), but its
        // balances match the snapshot exactly.
        assert!(restored.log().is_empty());
        assert_eq!(
            restored.normal_balances(till).unwrap(),
            original.normal_balances(till).unwrap()
        );
        assert_eq!(
            restored.resolve_key(&IdempotencyKey::new("req-1").unwrap()),
            Some(EntryId(1))
        );
        assert_eq!(restored.restored_at_seq(), 1);
    }

    #[test]
    fn snapshot_plus_tail_matches_a_full_replay() {
        use crate::clock::VirtualClock;
        use crate::ids::IdGenerator;
        use daftari_core::{ChartOfAccounts, Date, Money, Timestamp};

        let kes = Currency::new("KES", 2).unwrap();
        let chart_for =
            || ChartOfAccounts::from_json(include_str!("../../../fixtures/chart.json")).unwrap();

        // Build the full history in one ledger.
        let mut full = Ledger::new(
            chart_for(),
            VirtualClock::new(Timestamp(0)),
            IdGenerator::new(1),
        );
        let till = full.chart().get_by_code("1010").unwrap().id();
        let revenue = full.chart().get_by_code("4000").unwrap().id();
        for amount in [100, 200, 300, 400] {
            let draft = full
                .draft(Date::new(2024, 6, 15).unwrap(), "fee")
                .debit(till, Money::new(amount, kes))
                .credit(revenue, Money::new(amount, kes));
            full.post(draft).unwrap();
        }

        // Snapshot after the first two entries, using a second ledger built the
        // same way up to that point.
        let mut prefix = Ledger::new(
            chart_for(),
            VirtualClock::new(Timestamp(0)),
            IdGenerator::new(1),
        );
        for amount in [100, 200] {
            let draft = prefix
                .draft(Date::new(2024, 6, 15).unwrap(), "fee")
                .debit(till, Money::new(amount, kes))
                .credit(revenue, Money::new(amount, kes));
            prefix.post(draft).unwrap();
        }
        let snapshot = prefix.take_snapshot().unwrap();

        let mut restored = snapshot.restore_into(
            chart_for(),
            VirtualClock::new(Timestamp(0)),
            IdGenerator::new(3),
        );
        restored.replay_tail(full.log());

        assert_eq!(
            restored.normal_balances(till).unwrap(),
            full.normal_balances(till).unwrap()
        );
        assert_eq!(restored.is_zero_sum().unwrap(), full.is_zero_sum().unwrap());
        assert!(restored.is_zero_sum().unwrap());
    }

    #[test]
    fn calling_replay_tail_twice_does_not_double_apply_events() {
        use crate::clock::VirtualClock;
        use crate::ids::IdGenerator;
        use daftari_core::{ChartOfAccounts, Date, Money, Timestamp};

        let kes = Currency::new("KES", 2).unwrap();
        let chart_for =
            || ChartOfAccounts::from_json(include_str!("../../../fixtures/chart.json")).unwrap();
        let mut full = Ledger::new(
            chart_for(),
            VirtualClock::new(Timestamp(0)),
            IdGenerator::new(1),
        );
        let till = full.chart().get_by_code("1010").unwrap().id();
        let revenue = full.chart().get_by_code("4000").unwrap().id();
        for amount in [100, 200, 300] {
            let draft = full
                .draft(Date::new(2024, 6, 15).unwrap(), "fee")
                .debit(till, Money::new(amount, kes))
                .credit(revenue, Money::new(amount, kes));
            full.post(draft).unwrap();
        }
        let snapshot_of_nothing = Snapshot {
            at_seq: 0,
            balances: BTreeMap::new(),
            idempotency_index: Vec::new(),
        };
        let mut restored = snapshot_of_nothing.restore_into(
            chart_for(),
            VirtualClock::new(Timestamp(0)),
            IdGenerator::new(1),
        );
        restored.replay_tail(full.log());
        let after_first = restored.normal_balances(till).unwrap();
        assert_eq!(restored.log().len(), 3);
        // A second call with the same source must be a no-op.
        restored.replay_tail(full.log());
        assert_eq!(restored.log().len(), 3);
        assert_eq!(restored.normal_balances(till).unwrap(), after_first);
    }

    #[test]
    fn as_of_queries_agree_with_the_full_ledger_over_the_tail_window() {
        use crate::clock::VirtualClock;
        use crate::ids::IdGenerator;
        use daftari_core::{ChartOfAccounts, Date, Money, Timestamp};

        let kes = Currency::new("KES", 2).unwrap();
        let chart_for =
            || ChartOfAccounts::from_json(include_str!("../../../fixtures/chart.json")).unwrap();

        let mut full = Ledger::new(
            chart_for(),
            VirtualClock::new(Timestamp(0)),
            IdGenerator::new(1),
        );
        let till = full.chart().get_by_code("1010").unwrap().id();
        let revenue = full.chart().get_by_code("4000").unwrap().id();
        // Two entries before the snapshot, three after - each on its own date.
        for (day, amount) in [(1, 100), (2, 200), (10, 300), (11, 400), (12, 500)] {
            let draft = full
                .draft(Date::new(2024, 6, day).unwrap(), "fee")
                .debit(till, Money::new(amount, kes))
                .credit(revenue, Money::new(amount, kes));
            full.post(draft).unwrap();
        }

        let mut prefix = Ledger::new(
            chart_for(),
            VirtualClock::new(Timestamp(0)),
            IdGenerator::new(1),
        );
        for (day, amount) in [(1, 100), (2, 200)] {
            let draft = prefix
                .draft(Date::new(2024, 6, day).unwrap(), "fee")
                .debit(till, Money::new(amount, kes))
                .credit(revenue, Money::new(amount, kes));
            prefix.post(draft).unwrap();
        }
        let snapshot = prefix.take_snapshot().unwrap();
        let mut restored = snapshot.restore_into(
            chart_for(),
            VirtualClock::new(Timestamp(0)),
            IdGenerator::new(3),
        );
        restored.replay_tail(full.log());

        // Over the window covered entirely by the tail (days 10-12), movement
        // must agree exactly between the restored ledger and the full one.
        let window_start = Date::new(2024, 6, 10).unwrap();
        let window_end = Date::new(2024, 6, 12).unwrap();
        assert_eq!(
            restored
                .balance_between(till, window_start, window_end)
                .unwrap(),
            full.balance_between(till, window_start, window_end)
                .unwrap()
        );
        // And the tail's own running balance is internally consistent: it
        // still starts from zero within the tail-only log, then the final
        // point plus the restored opening balance equals the true as-of.
        let tail_running = restored.running_balance(till, kes, window_end).unwrap();
        let tail_only_total = tail_running.last().unwrap().balance;
        let opening = *prefix.raw_balances(till).unwrap().get(&kes).unwrap_or(&0);
        assert_eq!(
            opening + tail_only_total,
            *full
                .raw_balances_as_of(till, window_end)
                .unwrap()
                .get(&kes)
                .unwrap()
        );
    }

    #[test]
    fn take_snapshot_matches_live_balances_at_the_head_sequence() {
        use crate::clock::VirtualClock;
        use crate::ids::IdGenerator;
        use daftari_core::{ChartOfAccounts, Date, Money, Timestamp};

        let chart =
            ChartOfAccounts::from_json(include_str!("../../../fixtures/chart.json")).unwrap();
        let mut ledger = Ledger::new(chart, VirtualClock::new(Timestamp(0)), IdGenerator::new(1));
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let draft = ledger
            .draft(Date::new(2024, 6, 15).unwrap(), "fee")
            .debit(till, Money::new(500, Currency::new("KES", 2).unwrap()))
            .credit(revenue, Money::new(500, Currency::new("KES", 2).unwrap()));
        ledger.post(draft).unwrap();

        let snapshot = ledger.take_snapshot().unwrap();
        assert_eq!(snapshot.at_seq, 1);
        let till_balance: BTreeMap<Currency, i128> = snapshot
            .balances
            .get(&till)
            .unwrap()
            .iter()
            .cloned()
            .collect();
        assert_eq!(till_balance, ledger.normal_balances(till).unwrap());
    }

    #[test]
    fn take_snapshot_of_an_empty_ledger_is_at_seq_zero() {
        use crate::clock::VirtualClock;
        use crate::ids::IdGenerator;
        use daftari_core::{ChartOfAccounts, Timestamp};

        let chart =
            ChartOfAccounts::from_json(include_str!("../../../fixtures/chart.json")).unwrap();
        let ledger = Ledger::new(chart, VirtualClock::new(Timestamp(0)), IdGenerator::new(1));
        let snapshot = ledger.take_snapshot().unwrap();
        assert_eq!(snapshot.at_seq, 0);
        assert!(snapshot.idempotency_index.is_empty());
    }

    #[test]
    fn save_then_load_reproduces_the_snapshot_exactly() {
        let mut balances = BTreeMap::new();
        balances.insert(
            AccountId(2),
            vec![(daftari_core::Currency::new("USD", 2).unwrap(), -1_200i128)],
        );
        let idempotency_index = vec![(IdempotencyKey::new("req-9").unwrap(), EntryId(9))];
        let original = Snapshot {
            at_seq: 12,
            balances,
            idempotency_index,
        };
        let restored = Snapshot::load(&original.save()).unwrap();
        assert_eq!(restored, original);
    }

    #[test]
    fn best_snapshot_picks_the_highest_at_seq_not_exceeding_the_target() {
        let low = Snapshot {
            at_seq: 2,
            balances: BTreeMap::new(),
            idempotency_index: Vec::new(),
        };
        let mid = Snapshot {
            at_seq: 5,
            balances: BTreeMap::new(),
            idempotency_index: Vec::new(),
        };
        let high = Snapshot {
            at_seq: 9,
            balances: BTreeMap::new(),
            idempotency_index: Vec::new(),
        };
        let candidates = [low.clone(), high.clone(), mid.clone()];
        assert_eq!(best_snapshot_for(&candidates, 5), Some(&mid));
        assert_eq!(best_snapshot_for(&candidates, 8), Some(&mid));
        assert_eq!(best_snapshot_for(&candidates, 100), Some(&high));
        assert_eq!(best_snapshot_for(&candidates, 1), None);
    }

    #[test]
    fn best_snapshot_of_an_empty_candidate_set_is_none() {
        assert_eq!(best_snapshot_for(&[], 100), None);
    }

    #[test]
    fn load_rejects_json_that_is_not_a_snapshot() {
        assert!(Snapshot::load("not json").is_err());
        assert!(Snapshot::load("42").is_err());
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
