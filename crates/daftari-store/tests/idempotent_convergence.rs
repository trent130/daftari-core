//! Property-style check: posting the same set of (key, draft) submissions in any
//! order converges to the same final log and balances, as long as every key is
//! eventually submitted at least once. This is the concurrency-free analogue of
//! "retries and reorderings can't corrupt state" - there is no real concurrency
//! here (the store is single-threaded), but submission order is exactly what an
//! unreliable network would scramble.

use daftari_core::{ChartOfAccounts, Currency, Date, Money};
use daftari_store::{IdGenerator, IdempotencyKey, Ledger, VirtualClock};

fn kes() -> Currency {
    Currency::new("KES", 2).unwrap()
}

fn chart() -> ChartOfAccounts {
    ChartOfAccounts::from_json(include_str!("../../../fixtures/chart.json")).unwrap()
}

fn fresh_ledger() -> Ledger<VirtualClock> {
    Ledger::new(
        chart(),
        VirtualClock::new(daftari_core::Timestamp(0)),
        IdGenerator::new(1),
    )
}

/// One logical submission: a key and the amount its (fixed-shape) entry carries.
/// Retries of the same key always carry the same amount here, matching how a
/// real client would replay a request.
struct Submission {
    key: IdempotencyKey,
    amount: i128,
}

fn apply_all(ledger: &mut Ledger<VirtualClock>, submissions: &[&Submission]) {
    let till = ledger.chart().get_by_code("1010").unwrap().id();
    let revenue = ledger.chart().get_by_code("4000").unwrap().id();
    let date = Date::new(2024, 6, 15).unwrap();
    for submission in submissions {
        let draft = ledger
            .draft(date, "fee")
            .debit(till, Money::new(submission.amount, kes()))
            .credit(revenue, Money::new(submission.amount, kes()));
        ledger.post_with_key(draft, submission.key.clone()).unwrap();
    }
}

#[test]
fn any_submission_order_converges_to_the_same_state() {
    let logical = vec![
        Submission {
            key: IdempotencyKey::new("req-1").unwrap(),
            amount: 100,
        },
        Submission {
            key: IdempotencyKey::new("req-2").unwrap(),
            amount: 250,
        },
        Submission {
            key: IdempotencyKey::new("req-3").unwrap(),
            amount: 900,
        },
    ];
    // Order A: each key submitted once, in order, then two of them retried.
    let order_a: Vec<&Submission> = vec![
        &logical[0],
        &logical[1],
        &logical[2],
        &logical[0], // retry
        &logical[2], // retry
    ];
    // Order B: a different interleaving of the same logical submissions, with
    // retries in different positions.
    let order_b: Vec<&Submission> = vec![
        &logical[2],
        &logical[0],
        &logical[0], // retry
        &logical[1],
        &logical[2], // retry
    ];

    let mut ledger_a = fresh_ledger();
    apply_all(&mut ledger_a, &order_a);
    let mut ledger_b = fresh_ledger();
    apply_all(&mut ledger_b, &order_b);

    // Both converge to exactly three committed entries (one per distinct key).
    assert_eq!(ledger_a.log().len(), 3);
    assert_eq!(ledger_b.log().len(), 3);

    let till = ledger_a.chart().get_by_code("1010").unwrap().id();
    assert_eq!(
        ledger_a.raw_balances(till).unwrap().get(&kes()),
        ledger_b.raw_balances(till).unwrap().get(&kes())
    );
    assert_eq!(
        ledger_a.raw_balances(till).unwrap().get(&kes()),
        Some(&1_250)
    );
    assert!(ledger_a.is_zero_sum().unwrap());
    assert!(ledger_b.is_zero_sum().unwrap());

    // Every logical key resolves to a valid id in both ledgers.
    for submission in &logical {
        assert!(ledger_a.resolve_key(&submission.key).is_some());
        assert!(ledger_b.resolve_key(&submission.key).is_some());
    }
}

#[test]
fn a_key_submitted_many_times_in_a_row_never_appends_more_than_once() {
    let mut ledger = fresh_ledger();
    let submission = Submission {
        key: IdempotencyKey::new("hammered").unwrap(),
        amount: 42,
    };
    let submissions: Vec<&Submission> = vec![&submission; 10];
    apply_all(&mut ledger, &submissions);
    assert_eq!(ledger.log().len(), 1);
}
