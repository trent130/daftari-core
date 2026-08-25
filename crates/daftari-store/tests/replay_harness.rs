//! Harness proving that "snapshot at any point, then replay the tail" produces
//! the same derived state as a full replay from the beginning, for several
//! different snapshot points over the same history.

use daftari_core::{ChartOfAccounts, Currency, Date, Money};
use daftari_store::{IdGenerator, Ledger, VirtualClock};

fn chart() -> ChartOfAccounts {
    ChartOfAccounts::from_json(include_str!("../../../fixtures/chart.json")).unwrap()
}

fn kes() -> Currency {
    Currency::new("KES", 2).unwrap()
}

/// Builds a ledger and posts `count` fee entries against it, returning it.
fn build_ledger(count: usize) -> Ledger<VirtualClock> {
    let mut ledger = Ledger::new(
        chart(),
        VirtualClock::new(daftari_core::Timestamp(0)),
        IdGenerator::new(1),
    );
    let till = ledger.chart().get_by_code("1010").unwrap().id();
    let revenue = ledger.chart().get_by_code("4000").unwrap().id();
    for i in 0..count {
        let amount = 100 + i as i128 * 17;
        let draft = ledger
            .draft(Date::new(2024, 6, 15).unwrap(), "fee")
            .debit(till, Money::new(amount, kes()))
            .credit(revenue, Money::new(amount, kes()));
        ledger.post(draft).unwrap();
    }
    ledger
}

#[test]
fn snapshot_then_tail_matches_full_replay_at_every_boundary() {
    let total_entries = 8;
    let full = build_ledger(total_entries);
    let till = full.chart().get_by_code("1010").unwrap().id();
    let payable = full.chart().get_by_code("2000").unwrap().id();

    // Try snapshotting after every possible entry count, from none to all.
    for snapshot_at in 0..=total_entries {
        let prefix = build_ledger(snapshot_at);
        let snapshot = prefix.take_snapshot().unwrap();
        assert_eq!(snapshot.at_seq, snapshot_at as u64);

        let mut restored = snapshot.restore_into(
            chart(),
            VirtualClock::new(daftari_core::Timestamp(0)),
            IdGenerator::new((snapshot_at + 1) as u64),
        );
        restored.replay_tail(full.log());

        assert_eq!(
            restored.normal_balances(till).unwrap(),
            full.normal_balances(till).unwrap(),
            "mismatch at snapshot_at = {snapshot_at}"
        );
        assert_eq!(restored.is_zero_sum().unwrap(), full.is_zero_sum().unwrap());
        assert!(
            restored.is_zero_sum().unwrap(),
            "snapshot_at = {snapshot_at}"
        );
        // Payable never received postings; both should agree it's empty.
        assert!(restored.raw_balances(payable).unwrap().is_empty());
        assert!(full.raw_balances(payable).unwrap().is_empty());
    }
}

#[test]
fn a_snapshot_at_the_very_end_needs_no_tail_replay() {
    let full = build_ledger(5);
    let snapshot = full.take_snapshot().unwrap();
    let restored = snapshot.restore_into(
        chart(),
        VirtualClock::new(daftari_core::Timestamp(0)),
        IdGenerator::new(6),
    );
    // No replay_tail call at all: balances must already match.
    let till = full.chart().get_by_code("1010").unwrap().id();
    assert_eq!(
        restored.normal_balances(till).unwrap(),
        full.normal_balances(till).unwrap()
    );
}
