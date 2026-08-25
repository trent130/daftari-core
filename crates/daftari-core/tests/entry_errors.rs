//! Exercises every `EntryError` variant end to end: each rejection path must be
//! reachable, carry the right payload, and render a message a caller can log.

use daftari_core::{
    AccountId, ChartOfAccounts, Currency, Date, EntryError, EntryId, JournalEntry, Money,
};

fn kes() -> Currency {
    Currency::new("KES", 2).unwrap()
}

fn usd() -> Currency {
    Currency::new("USD", 2).unwrap()
}

fn date() -> Date {
    Date::new(2024, 6, 15).unwrap()
}

fn chart() -> ChartOfAccounts {
    ChartOfAccounts::from_json(include_str!("../../../fixtures/chart.json")).unwrap()
}

#[test]
fn too_few_postings_counts_the_legs_it_saw() {
    let zero = JournalEntry::builder(EntryId(1), date(), "none")
        .build()
        .unwrap_err();
    assert_eq!(zero, EntryError::TooFewPostings(0));

    let one = JournalEntry::builder(EntryId(1), date(), "one")
        .debit(AccountId(1), Money::zero(kes()))
        .build()
        .unwrap_err();
    assert_eq!(one, EntryError::TooFewPostings(1));
    assert_eq!(
        one.to_string(),
        "a journal entry requires at least two postings, got 1"
    );
}

#[test]
fn unbalanced_names_the_currency_and_both_totals() {
    let err = JournalEntry::builder(EntryId(1), date(), "off")
        .debit(AccountId(1), Money::new(500, kes()))
        .credit(AccountId(2), Money::new(300, kes()))
        .build()
        .unwrap_err();
    assert_eq!(
        err,
        EntryError::Unbalanced {
            currency: kes(),
            debits: 500,
            credits: 300,
        }
    );
    assert_eq!(
        err.to_string(),
        "entry does not balance in KES: debits 500 vs credits 300"
    );
}

#[test]
fn unbalanced_reports_the_first_failing_currency_in_code_order() {
    // Both KES and USD are unbalanced; KES sorts first, so it is the one named.
    let err = JournalEntry::builder(EntryId(1), date(), "both off")
        .debit(AccountId(1), Money::new(10, usd()))
        .debit(AccountId(2), Money::new(10, kes()))
        .build()
        .unwrap_err();
    assert!(matches!(
        err,
        EntryError::Unbalanced { currency, .. } if currency == kes()
    ));
}

#[test]
fn negative_amount_is_rejected_before_balancing_can_hide_it() {
    // -100 debit and -100 credit would "balance"; the negative legs must still be
    // rejected.
    let err = JournalEntry::builder(EntryId(1), date(), "negatives")
        .debit(AccountId(1), Money::new(-100, kes()))
        .credit(AccountId(2), Money::new(-100, kes()))
        .build()
        .unwrap_err();
    assert_eq!(err, EntryError::NegativeAmount);
    assert_eq!(err.to_string(), "posting amounts must be non-negative");
}

#[test]
fn side_total_overflow_is_rejected_instead_of_wrapping() {
    let err = JournalEntry::builder(EntryId(1), date(), "overflow")
        .debit(AccountId(1), Money::new(i128::MAX, kes()))
        .debit(AccountId(1), Money::new(1, kes()))
        .credit(AccountId(2), Money::new(i128::MAX, kes()))
        .credit(AccountId(2), Money::new(1, kes()))
        .build()
        .unwrap_err();

    assert_eq!(
        err,
        EntryError::TotalOverflow {
            currency: kes(),
            side: daftari_core::Direction::Debit,
        }
    );
    assert_eq!(err.to_string(), "Debit total overflowed in KES");
}

#[test]
fn unknown_account_carries_the_offending_id() {
    let err = JournalEntry::builder(EntryId(1), date(), "ghost")
        .debit(AccountId(404), Money::new(100, kes()))
        .credit(AccountId(8), Money::new(100, kes()))
        .build_against(&chart())
        .unwrap_err();
    assert_eq!(err, EntryError::UnknownAccount(AccountId(404)));
    assert_eq!(
        err.to_string(),
        "posting references unknown account AccountId(404)"
    );
}

#[test]
fn currency_not_accepted_names_account_and_currency() {
    let chart = chart();
    let till = chart.get_by_code("1010").unwrap().id();
    let revenue = chart.get_by_code("4000").unwrap().id();
    let err = JournalEntry::builder(EntryId(1), date(), "wrong denomination")
        .debit(till, Money::new(100, usd()))
        .credit(revenue, Money::new(100, usd()))
        .build_against(&chart)
        .unwrap_err();
    assert_eq!(
        err,
        EntryError::CurrencyNotAccepted {
            account: till,
            currency: usd(),
        }
    );
    assert!(err.to_string().contains("does not accept postings in USD"));
}

#[test]
fn a_valid_entry_hits_no_error_path() {
    let chart = chart();
    let till = chart.get_by_code("1010").unwrap().id();
    let revenue = chart.get_by_code("4000").unwrap().id();
    let entry = JournalEntry::builder(EntryId(1), date(), "clean")
        .debit(till, Money::new(100, kes()))
        .credit(revenue, Money::new(100, kes()))
        .build_against(&chart)
        .unwrap();
    assert_eq!(entry.postings().len(), 2);
}
