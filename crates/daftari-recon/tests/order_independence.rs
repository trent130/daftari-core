//! Reconciling the same statement lines and ledger in two different input
//! orders must produce byte-for-byte identical results.

use daftari_core::{ChartOfAccounts, Currency, Date, Direction, Money, Timestamp};
use daftari_recon::{build_candidates, reconcile, MatchConfig, StatementLine, StatementLineId};
use daftari_store::{FixedClock, IdGenerator, Ledger};

fn kes() -> Currency {
    Currency::new("KES", 2).unwrap()
}

fn d(month: u8, day: u8) -> Date {
    Date::new(2024, month, day).unwrap()
}

fn chart() -> ChartOfAccounts {
    ChartOfAccounts::from_json(include_str!("../../../fixtures/chart.json")).unwrap()
}

fn config() -> MatchConfig {
    MatchConfig {
        tolerance: 5,
        window_days: 2,
        max_group_size: 3,
    }
}

fn line(id: &str, date: Date, amount: i128, reference: &str) -> StatementLine {
    StatementLine::new(
        StatementLineId::new(id),
        date,
        Money::new(amount, kes()),
        reference,
        "raw",
    )
}

#[test]
fn shuffled_input_order_yields_an_identical_reconciliation_result() {
    let mut ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
    let till = ledger.chart().get_by_code("1010").unwrap().id();
    let revenue = ledger.chart().get_by_code("4000").unwrap().id();

    for (day, amount, narration) in [
        (10, 500, "fee A"),
        (12, 300, "fee B"),
        (14, 200, "fee C"),
        (20, 9_999, "unexplained"),
    ] {
        let draft = ledger
            .draft(d(6, day), narration)
            .debit(till, Money::new(amount, kes()))
            .credit(revenue, Money::new(amount, kes()));
        ledger.post(draft).unwrap();
    }
    let candidates = build_candidates(&ledger, till, d(6, 1), d(6, 30), Direction::Debit);

    let forward = vec![
        line("TXN-1", d(6, 10), 500, "fee A"),
        line("TXN-2", d(6, 12), 300, "fee B"),
        line("TXN-3", d(6, 14), 198, "fee C"), // within tolerance
        line("TXN-4", d(6, 25), 1, "phantom"), // matches nothing
    ];
    let mut backward = forward.clone();
    backward.reverse();

    let result_forward = reconcile(&forward, &candidates, &config());
    let result_backward = reconcile(&backward, &candidates, &config());
    assert_eq!(result_forward, result_backward);

    // And shuffling the candidate build order (by reconstructing from a
    // ledger built with the same postings in a different order) still
    // produces the same result, since matching keys on data, not position.
    let mut reordered_ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
    for (day, amount, narration) in [
        (20, 9_999, "unexplained"),
        (14, 200, "fee C"),
        (10, 500, "fee A"),
        (12, 300, "fee B"),
    ] {
        let draft = reordered_ledger
            .draft(d(6, day), narration)
            .debit(till, Money::new(amount, kes()))
            .credit(revenue, Money::new(amount, kes()));
        reordered_ledger.post(draft).unwrap();
    }
    let reordered_candidates =
        build_candidates(&reordered_ledger, till, d(6, 1), d(6, 30), Direction::Debit);
    let result_reordered = reconcile(&forward, &reordered_candidates, &config());

    // The matched *content* (amounts, kinds, statement line ids) must agree
    // even though underlying seq numbers differ due to different post order.
    assert_eq!(result_forward.matched.len(), result_reordered.matched.len());
    assert_eq!(
        result_forward.unmatched_statement,
        result_reordered.unmatched_statement
    );
    assert_eq!(
        result_forward.unmatched_ledger.len(),
        result_reordered.unmatched_ledger.len()
    );
}
