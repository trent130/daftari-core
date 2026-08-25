use daftari_core::{
    Account, AccountId, AccountType, ChartOfAccounts, Currency, Date, Money, MoneyError, RateTable,
    Rounding, Timestamp,
};
use daftari_report::{
    build_balance_sheet, build_income_statement, build_trial_balance, BalanceSheetError,
    IncomeStatementError, TrialBalanceError,
};
use daftari_store::{FixedClock, IdGenerator, Ledger};

fn kes() -> Currency {
    Currency::new("KES", 2).unwrap()
}

fn overflowing_ledger() -> Ledger<FixedClock> {
    let mut chart =
        ChartOfAccounts::from_json(include_str!("../../../fixtures/chart.json")).unwrap();
    chart
        .insert(Account::new(
            AccountId(95),
            "4010",
            "Other revenue",
            AccountType::Revenue,
            None,
            None,
        ))
        .unwrap();

    let mut ledger = Ledger::new(chart, FixedClock(Timestamp(0)), IdGenerator::new(1));
    let till = ledger.chart().get_by_code("1010").unwrap().id();
    let equipment = ledger.chart().get_by_code("1500").unwrap().id();
    let revenue = ledger.chart().get_by_code("4000").unwrap().id();
    let other_revenue = ledger.chart().get_by_code("4010").unwrap().id();

    let maximum = ledger
        .draft(Date::new(2024, 6, 15).unwrap(), "maximum")
        .debit(till, Money::new(i128::MAX, kes()))
        .credit(revenue, Money::new(i128::MAX, kes()));
    ledger.post(maximum).unwrap();
    let one_more = ledger
        .draft(Date::new(2024, 6, 16).unwrap(), "one more")
        .debit(equipment, Money::new(1, kes()))
        .credit(other_revenue, Money::new(1, kes()));
    ledger.post(one_more).unwrap();
    ledger
}

#[test]
fn income_statement_total_overflow_is_typed() {
    let ledger = overflowing_ledger();
    let result = build_income_statement(
        &ledger,
        Date::new(2024, 6, 1).unwrap(),
        Date::new(2024, 6, 30).unwrap(),
        &RateTable::new(),
        kes(),
        Rounding::HalfUp,
    );
    assert_eq!(
        result,
        Err(IncomeStatementError::Money(MoneyError::Overflow))
    );
}

#[test]
fn balance_sheet_section_overflow_is_typed() {
    let ledger = overflowing_ledger();
    let result = build_balance_sheet(
        &ledger,
        Date::new(2024, 6, 30).unwrap(),
        &RateTable::new(),
        kes(),
        Rounding::HalfUp,
    );
    assert_eq!(result, Err(BalanceSheetError::Money(MoneyError::Overflow)));
}

#[test]
fn trial_balance_column_overflow_is_typed() {
    let ledger = overflowing_ledger();
    let result = build_trial_balance(
        &ledger,
        Date::new(2024, 6, 30).unwrap(),
        &RateTable::new(),
        kes(),
        Rounding::HalfUp,
    );
    assert_eq!(result, Err(TrialBalanceError::Money(MoneyError::Overflow)));
}
