//! Exercises the user-reachable `EvalError` paths through real evaluation,
//! rather than constructing error values by hand.

use daftari_core::{AccountId, ChartOfAccounts, Date, Timestamp};
use daftari_report::{
    eval, parse_query, run_query, tokenize, BinaryOp, EvalError, Expr, Literal, ReportContext,
};
use daftari_store::{FixedClock, IdGenerator, Ledger};

fn chart() -> ChartOfAccounts {
    ChartOfAccounts::from_json(include_str!("../../../fixtures/chart.json")).unwrap()
}

fn ledger() -> Ledger<FixedClock> {
    Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1))
}

#[test]
fn unknown_field_is_reachable_through_eval() {
    let l = ledger();
    let ctx = ReportContext::new(
        &l,
        Date::new(2024, 6, 30).unwrap(),
        daftari_core::Currency::new("KES", 2).unwrap(),
    );
    let till = l.chart().get_by_code("1010").unwrap().id();
    let err = eval(&Expr::Field(vec!["made".into(), "up".into()]), &ctx, till).unwrap_err();
    assert_eq!(
        err,
        EvalError::UnknownField(vec!["made".to_string(), "up".to_string()])
    );
}

#[test]
fn type_mismatch_is_reachable_through_eval() {
    let l = ledger();
    let ctx = ReportContext::new(
        &l,
        Date::new(2024, 6, 30).unwrap(),
        daftari_core::Currency::new("KES", 2).unwrap(),
    );
    let till = l.chart().get_by_code("1010").unwrap().id();
    let expr = Expr::Binary {
        op: BinaryOp::Eq,
        lhs: Box::new(Expr::Literal(Literal::Int(5))),
        rhs: Box::new(Expr::Literal(Literal::Str("5".into()))),
    };
    assert!(matches!(
        eval(&expr, &ctx, till),
        Err(EvalError::TypeMismatch { .. })
    ));
}

#[test]
fn not_boolean_is_reachable_through_eval() {
    let l = ledger();
    let ctx = ReportContext::new(
        &l,
        Date::new(2024, 6, 30).unwrap(),
        daftari_core::Currency::new("KES", 2).unwrap(),
    );
    let till = l.chart().get_by_code("1010").unwrap().id();
    let expr = Expr::Binary {
        op: BinaryOp::And,
        lhs: Box::new(Expr::Literal(Literal::Int(1))),
        rhs: Box::new(Expr::Literal(Literal::Int(2))),
    };
    assert!(matches!(
        eval(&expr, &ctx, till),
        Err(EvalError::NotBoolean(_))
    ));
}

#[test]
fn dangling_account_reference_is_reachable_through_eval() {
    let l = ledger();
    let ctx = ReportContext::new(
        &l,
        Date::new(2024, 6, 30).unwrap(),
        daftari_core::Currency::new("KES", 2).unwrap(),
    );
    // No account 999 exists in the fixture chart.
    let err = eval(
        &Expr::Field(vec!["account".into(), "type".into()]),
        &ctx,
        AccountId(999),
    )
    .unwrap_err();
    assert_eq!(err, EvalError::DanglingAccountReference(AccountId(999)));
}

#[test]
fn an_aggregate_call_in_a_filter_returns_an_error_instead_of_panicking() {
    let l = ledger();
    let ctx = ReportContext::new(
        &l,
        Date::new(2024, 6, 30).unwrap(),
        daftari_core::Currency::new("KES", 2).unwrap(),
    );
    let query = parse_query(&tokenize("count() where count() == 1").unwrap()).unwrap();

    assert!(matches!(
        run_query(&query, &ctx),
        Err(daftari_report::AggregateError::Eval(
            EvalError::FunctionInPredicate(name)
        )) if name == "count"
    ));
}

#[test]
fn an_invalid_in_operand_returns_a_typed_error() {
    let l = ledger();
    let ctx = ReportContext::new(
        &l,
        Date::new(2024, 6, 30).unwrap(),
        daftari_core::Currency::new("KES", 2).unwrap(),
    );
    let till = l.chart().get_by_code("1010").unwrap().id();
    let expr = Expr::Binary {
        op: BinaryOp::In,
        lhs: Box::new(Expr::Literal(Literal::Int(1))),
        rhs: Box::new(Expr::Literal(Literal::Int(1))),
    };
    assert_eq!(eval(&expr, &ctx, till), Err(EvalError::InvalidInOperand));
}

#[test]
fn a_standalone_range_returns_a_typed_error() {
    let l = ledger();
    let ctx = ReportContext::new(
        &l,
        Date::new(2024, 6, 30).unwrap(),
        daftari_core::Currency::new("KES", 2).unwrap(),
    );
    let till = l.chart().get_by_code("1010").unwrap().id();
    let expr = Expr::Range(vec![Expr::Literal(Literal::Int(1))]);
    assert_eq!(eval(&expr, &ctx, till), Err(EvalError::StandaloneRange));
}
