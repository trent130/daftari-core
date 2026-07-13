//! End-to-end: lex → parse → filter → group → aggregate, against a real
//! ledger, for representative queries.

use daftari_core::{ChartOfAccounts, Currency, Date, Money, Timestamp};
use daftari_report::{parse_query, run_query, tokenize, ReportContext, Value};
use daftari_store::{FixedClock, IdGenerator, Ledger};

fn kes() -> Currency {
    Currency::new("KES", 2).unwrap()
}

fn chart() -> ChartOfAccounts {
    ChartOfAccounts::from_json(include_str!("../../../fixtures/chart.json")).unwrap()
}

fn built_ledger() -> Ledger<FixedClock> {
    let mut ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
    let till = ledger.chart().get_by_code("1010").unwrap().id();
    let usd_account = ledger.chart().get_by_code("1020").unwrap().id();
    let revenue = ledger.chart().get_by_code("4000").unwrap().id();
    let payable = ledger.chart().get_by_code("2000").unwrap().id();
    let usd = Currency::new("USD", 2).unwrap();

    let kes_fee = ledger
        .draft(Date::new(2024, 6, 10).unwrap(), "consulting fee")
        .debit(till, Money::new(50_000, kes()))
        .credit(revenue, Money::new(50_000, kes()));
    ledger.post(kes_fee).unwrap();

    let usd_fee = ledger
        .draft(Date::new(2024, 6, 12).unwrap(), "usd consulting fee")
        .debit(usd_account, Money::new(30_000, usd))
        .credit(revenue, Money::new(30_000, usd));
    ledger.post(usd_fee).unwrap();

    let purchase = ledger
        .draft(Date::new(2024, 6, 20).unwrap(), "equipment on credit")
        .debit(till, Money::new(5_000, kes()))
        .credit(payable, Money::new(5_000, kes()));
    ledger.post(purchase).unwrap();

    ledger
}

#[test]
fn a_simple_where_query_sums_the_matching_asset_balance() {
    let ledger = built_ledger();
    let ctx = ReportContext::new(&ledger, Date::new(2024, 6, 30).unwrap(), kes());

    let source = r#"sum(balance) where account.code == "1010""#;
    let tokens = tokenize(source).unwrap();
    let query = parse_query(&tokens).unwrap();
    let report = run_query(&query, &ctx).unwrap();

    assert_eq!(report.rows.len(), 1);
    assert_eq!(report.rows[0].group_key, None);
    // 50,000 KES fee debit + 5,000 KES purchase debit = 55,000 KES raw on
    // the till, matching its normal (debit) side, so sum == net here.
    assert_eq!(
        report.rows[0].value,
        Value::Money(Money::new(55_000, kes()))
    );
}

#[test]
fn a_grouped_query_produces_one_row_per_account_type() {
    let ledger = built_ledger();
    let ctx = ReportContext::new(&ledger, Date::new(2024, 6, 30).unwrap(), kes());

    // Group by type; count each group rather than sum, since types span
    // both KES and USD accounts and sum would hit the mixed-currency guard.
    let source = "count(entry) group by account.type";
    let tokens = tokenize(source).unwrap();
    let query = parse_query(&tokens).unwrap();
    let report = run_query(&query, &ctx).unwrap();

    let mut rows: Vec<(String, i128)> = report
        .rows
        .iter()
        .map(|row| {
            let count = match row.value {
                Value::Int(n) => n,
                _ => panic!("count aggregate should produce Int"),
            };
            (row.group_key.clone().unwrap(), count)
        })
        .collect();
    rows.sort();

    // asset: 1000, 1010, 1020, 1500, 1510 (5); equity: 3000 (1);
    // liability: 2000 (1); revenue: 4000 (1).
    assert_eq!(
        rows,
        vec![
            ("asset".to_string(), 5),
            ("equity".to_string(), 1),
            ("liability".to_string(), 1),
            ("revenue".to_string(), 1),
        ]
    );
}

#[test]
fn a_query_grouped_by_currency_sums_each_currency_bucket_independently() {
    let ledger = built_ledger();
    let ctx = ReportContext::new(&ledger, Date::new(2024, 6, 30).unwrap(), kes());

    let source = r#"sum(balance) where account.code in ["1010", "1020"] group by account.currency"#;
    let tokens = tokenize(source).unwrap();
    let query = parse_query(&tokens).unwrap();
    let report = run_query(&query, &ctx).unwrap();

    let mut rows: Vec<(String, Value)> = report
        .rows
        .into_iter()
        .map(|row| (row.group_key.unwrap(), row.value))
        .collect();
    rows.sort_by(|a, b| a.0.cmp(&b.0));

    let usd = Currency::new("USD", 2).unwrap();
    assert_eq!(
        rows,
        vec![
            ("KES".to_string(), Value::Money(Money::new(55_000, kes()))),
            ("USD".to_string(), Value::Money(Money::new(30_000, usd))),
        ]
    );
}
