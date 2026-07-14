//! Standard reports built from the shared `fixtures/chart.json` and
//! `fixtures/journal.json` must match committed golden JSON exactly — a
//! change to any report's shape, ordering, or arithmetic shows up as a diff
//! here, not just as a passing-but-different unit test.

use daftari_core::{ChartOfAccounts, Currency, Date, Direction, RateTable, Rounding, Timestamp};
use daftari_report::{build_balance_sheet, build_income_statement, build_trial_balance};
use daftari_store::{FixedClock, IdGenerator, Ledger};

fn kes() -> Currency {
    Currency::new("KES", 2).unwrap()
}

fn built_ledger() -> Ledger<FixedClock> {
    let chart = ChartOfAccounts::from_json(include_str!("../../../fixtures/chart.json")).unwrap();
    let mut ledger = Ledger::new(chart, FixedClock(Timestamp(0)), IdGenerator::new(1));
    let entries =
        daftari_core::entries_from_json(include_str!("../../../fixtures/journal.json")).unwrap();
    for entry in entries {
        let mut draft = ledger.draft(entry.value_date(), entry.narration().to_string());
        for posting in entry.postings() {
            draft = match posting.direction() {
                Direction::Debit => {
                    draft.debit_on(posting.account(), *posting.amount(), posting.value_date())
                }
                Direction::Credit => {
                    draft.credit_on(posting.account(), *posting.amount(), posting.value_date())
                }
            };
        }
        ledger.post(draft).unwrap();
    }
    ledger
}

#[test]
fn trial_balance_matches_golden_output() {
    let ledger = built_ledger();
    let tb = build_trial_balance(
        &ledger,
        Date::new(2024, 6, 30).unwrap(),
        &RateTable::new(),
        kes(),
        Rounding::HalfUp,
    )
    .unwrap();
    let got = serde_json::to_string_pretty(&tb).unwrap();
    let golden = include_str!("../../../fixtures/golden/trial_balance.json");
    assert_eq!(got.trim(), golden.trim());
}

#[test]
fn balance_sheet_matches_golden_output() {
    let ledger = built_ledger();
    let bs = build_balance_sheet(
        &ledger,
        Date::new(2024, 6, 30).unwrap(),
        &RateTable::new(),
        kes(),
        Rounding::HalfUp,
    )
    .unwrap();
    let got = serde_json::to_string_pretty(&bs).unwrap();
    let golden = include_str!("../../../fixtures/golden/balance_sheet.json");
    assert_eq!(got.trim(), golden.trim());
}

#[test]
fn income_statement_matches_golden_output() {
    let ledger = built_ledger();
    let is = build_income_statement(
        &ledger,
        Date::new(2024, 6, 1).unwrap(),
        Date::new(2024, 6, 30).unwrap(),
        &RateTable::new(),
        kes(),
        Rounding::HalfUp,
    )
    .unwrap();
    let got = serde_json::to_string_pretty(&is).unwrap();
    let golden = include_str!("../../../fixtures/golden/income_statement.json");
    assert_eq!(got.trim(), golden.trim());
}
