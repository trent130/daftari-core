use daftari_core::AccountType;
use daftari_store::Clock;

use crate::dsl::ast::{BinaryOp, Expr, Literal, UnaryOp};
use crate::dsl::context::ReportContext;
use crate::dsl::eval_error::EvalError;
use crate::dsl::value::Value;

/// Evaluates `expr` against `ctx`, treating `row` as the account the
/// expression's field accesses (`account.*`) and bare `account` resolve
/// against. A bare `date` field resolves to the context's own reference
/// date, the same for every row.
///
/// ```
/// use daftari_core::{ChartOfAccounts, Date, Timestamp};
/// use daftari_report::{eval, BinaryOp, Expr, Literal, ReportContext, Value};
/// use daftari_store::{FixedClock, IdGenerator, Ledger};
///
/// # let chart_json = r#"[
/// #   {"id": 1, "code": "1000", "name": "Cash", "type": "asset"}
/// # ]"#;
/// let chart = ChartOfAccounts::from_json(chart_json).unwrap();
/// let ledger = Ledger::new(chart, FixedClock(Timestamp(0)), IdGenerator::new(1));
/// let cash = ledger.chart().get_by_code("1000").unwrap().id();
/// let ctx = ReportContext::new(&ledger, Date::new(2024, 6, 30).unwrap(), daftari_core::Currency::new("KES", 2).unwrap());
///
/// // Null semantics: this top-level account has no parent, so
/// // account.parent is Null, and comparing it to anything - even itself -
/// // is always false, never an error.
/// let parent_eq_parent = Expr::Binary {
///     op: BinaryOp::Eq,
///     lhs: Box::new(Expr::Field(vec!["account".into(), "parent".into()])),
///     rhs: Box::new(Expr::Field(vec!["account".into(), "parent".into()])),
/// };
/// assert_eq!(eval(&parent_eq_parent, &ctx, cash).unwrap(), Value::Bool(false));
///
/// // Range inclusivity: both endpoints of an `in [low, high]` range match.
/// let on_boundary = Expr::Binary {
///     op: BinaryOp::In,
///     lhs: Box::new(Expr::Field(vec!["date".into()])),
///     rhs: Box::new(Expr::Range(vec![
///         Expr::Literal(Literal::Date(Date::new(2024, 6, 30).unwrap())),
///         Expr::Literal(Literal::Date(Date::new(2024, 7, 31).unwrap())),
///     ])),
/// };
/// assert_eq!(eval(&on_boundary, &ctx, cash).unwrap(), Value::Bool(true));
/// ```
pub fn eval<C: Clock>(
    expr: &Expr,
    ctx: &ReportContext<C>,
    row: daftari_core::AccountId,
) -> Result<Value, EvalError> {
    match expr {
        Expr::Literal(Literal::Int(v)) => Ok(Value::Int(*v)),
        Expr::Literal(Literal::Date(d)) => Ok(Value::Date(*d)),
        Expr::Literal(Literal::Str(s)) => Ok(Value::Str(s.clone())),
        Expr::Field(path) => resolve_field(ctx, row, path),
        Expr::Binary {
            op:
                op @ (BinaryOp::Eq
                | BinaryOp::NotEq
                | BinaryOp::Lt
                | BinaryOp::Gt
                | BinaryOp::LtEq
                | BinaryOp::GtEq),
            lhs,
            rhs,
        } => {
            let lhs = eval(lhs, ctx, row)?;
            let rhs = eval(rhs, ctx, row)?;
            compare_values(*op, lhs, rhs)
        }
        Expr::Binary {
            op: BinaryOp::And,
            lhs,
            rhs,
        } => {
            // Short-circuit: a false lhs means rhs is never evaluated, so an
            // error rhs would produce (an unknown field, a type mismatch)
            // never surfaces.
            if !as_bool(eval(lhs, ctx, row)?)? {
                return Ok(Value::Bool(false));
            }
            Ok(Value::Bool(as_bool(eval(rhs, ctx, row)?)?))
        }
        Expr::Binary {
            op: BinaryOp::Or,
            lhs,
            rhs,
        } => {
            if as_bool(eval(lhs, ctx, row)?)? {
                return Ok(Value::Bool(true));
            }
            Ok(Value::Bool(as_bool(eval(rhs, ctx, row)?)?))
        }
        Expr::Binary {
            op: BinaryOp::In,
            lhs,
            rhs,
        } => match rhs.as_ref() {
            Expr::Range(bounds) => eval_in(lhs, bounds, ctx, row),
            other => {
                unimplemented!("'in' always parses with a Range on the right; found {other:?}")
            }
        },
        Expr::Unary {
            op: UnaryOp::Not,
            expr: inner,
        } => Ok(Value::Bool(!as_bool(eval(inner, ctx, row)?)?)),
        Expr::Group(inner) => eval(inner, ctx, row),
        // Other expression kinds (calls, range membership) arrive in later
        // subphases of this evaluator.
        _ => unimplemented!("evaluation for this expression kind lands in a later subphase"),
    }
}

fn as_bool(value: Value) -> Result<bool, EvalError> {
    match value {
        Value::Bool(b) => Ok(b),
        other => Err(EvalError::NotBoolean(describe_value(&other))),
    }
}

/// Compares `lhs` and `rhs` under `op`. Same-type comparisons are defined
/// for every `Value` variant; anything cross-type (including, for now,
/// anything involving `Null`) is [`EvalError::TypeMismatch`] - `Null`'s
/// special comparison rule is carved out in a later subphase, not here.
fn compare_values(op: BinaryOp, lhs: Value, rhs: Value) -> Result<Value, EvalError> {
    use std::cmp::Ordering;

    // Null's comparison rule, stated once and applied uniformly: a
    // comparison where either side is Null always yields false, for every
    // comparison operator including `==` and `!=` - `null == null` is
    // false, not true. This is a deliberate three-valued-logic
    // simplification (SQL's NULL semantics are more elaborate; this DSL
    // picks the single simplest rule that keeps `where` predicates
    // conservative: a predicate touching a missing value never matches,
    // rather than sometimes matching depending on which operator was used).
    if matches!(lhs, Value::Null) || matches!(rhs, Value::Null) {
        return Ok(Value::Bool(false));
    }

    if let (Value::Bool(a), Value::Bool(b)) = (&lhs, &rhs) {
        // Only equality is meaningful for booleans in this grammar;
        // ordering comparisons (<, >, …) on Bool are a type mismatch.
        return match op {
            BinaryOp::Eq => Ok(Value::Bool(a == b)),
            BinaryOp::NotEq => Ok(Value::Bool(a != b)),
            _ => Err(mismatch(op, &lhs, &rhs)),
        };
    }

    let ordering = value_ordering(&lhs, &rhs)?;
    let result = match op {
        BinaryOp::Eq => ordering == Ordering::Equal,
        BinaryOp::NotEq => ordering != Ordering::Equal,
        BinaryOp::Lt => ordering == Ordering::Less,
        BinaryOp::Gt => ordering == Ordering::Greater,
        BinaryOp::LtEq => ordering != Ordering::Greater,
        BinaryOp::GtEq => ordering != Ordering::Less,
        BinaryOp::And | BinaryOp::Or | BinaryOp::In => {
            unreachable!("caller only routes comparison ops here")
        }
    };
    Ok(Value::Bool(result))
}

/// Orders two same-type, non-`Bool`, non-`Null` values, or errors with
/// [`EvalError::TypeMismatch`] - used both by same-type comparisons and by
/// range membership, so the two share one definition of "comparable."
fn value_ordering(lhs: &Value, rhs: &Value) -> Result<std::cmp::Ordering, EvalError> {
    match (lhs, rhs) {
        (Value::Int(a), Value::Int(b)) => Ok(a.cmp(b)),
        (Value::Date(a), Value::Date(b)) => Ok(a.cmp(b)),
        (Value::Str(a), Value::Str(b)) => Ok(a.cmp(b)),
        (Value::Account(a), Value::Account(b)) => Ok(a.cmp(b)),
        (Value::Money(a), Value::Money(b)) if a.currency() == b.currency() => {
            Ok(a.minor_units().cmp(&b.minor_units()))
        }
        _ => Err(mismatch(BinaryOp::Lt, lhs, rhs)),
    }
}

/// Evaluates `lhs in [bounds...]`. Exactly two bounds are treated as an
/// **inclusive** range - `lo..=hi` after sorting the two evaluated bounds,
/// so a range written backwards (`[high, low]`, which the parser accepts
/// without judgment) still behaves as the range a reader would expect,
/// rather than silently matching nothing. Any other bound count is set
/// membership: true if `lhs` equals any bound exactly (via the same
/// equality `==` uses, so `Null` never matches anything, per the null
/// comparison rule).
fn eval_in<C: Clock>(
    lhs: &Expr,
    bounds: &[Expr],
    ctx: &ReportContext<C>,
    row: daftari_core::AccountId,
) -> Result<Value, EvalError> {
    let lhs_value = eval(lhs, ctx, row)?;
    let bound_values: Vec<Value> = bounds
        .iter()
        .map(|b| eval(b, ctx, row))
        .collect::<Result<_, _>>()?;

    if bound_values.len() == 2 {
        let ord = value_ordering(&bound_values[0], &bound_values[1])?;
        let (lo, hi) = if ord == std::cmp::Ordering::Greater {
            (&bound_values[1], &bound_values[0])
        } else {
            (&bound_values[0], &bound_values[1])
        };
        let not_below = compare_values(BinaryOp::GtEq, lhs_value.clone(), lo.clone())?;
        let not_above = compare_values(BinaryOp::LtEq, lhs_value, hi.clone())?;
        return Ok(Value::Bool(as_bool(not_below)? && as_bool(not_above)?));
    }

    for bound in &bound_values {
        if as_bool(compare_values(
            BinaryOp::Eq,
            lhs_value.clone(),
            bound.clone(),
        )?)? {
            return Ok(Value::Bool(true));
        }
    }
    Ok(Value::Bool(false))
}

fn mismatch(op: BinaryOp, lhs: &Value, rhs: &Value) -> EvalError {
    EvalError::TypeMismatch {
        op: format!("{op:?}"),
        lhs: describe_value(lhs),
        rhs: describe_value(rhs),
    }
}

fn describe_value(value: &Value) -> String {
    match value {
        Value::Money(m) => format!("Money({})", m.currency()),
        Value::Int(_) => "Int".to_string(),
        Value::Date(_) => "Date".to_string(),
        Value::Str(_) => "Str".to_string(),
        Value::Bool(_) => "Bool".to_string(),
        Value::Account(_) => "Account".to_string(),
        Value::Null => "Null".to_string(),
    }
}

fn resolve_field<C: Clock>(
    ctx: &ReportContext<C>,
    row: daftari_core::AccountId,
    path: &[String],
) -> Result<Value, EvalError> {
    let segments: Vec<&str> = path.iter().map(String::as_str).collect();
    match segments.as_slice() {
        ["date"] => Ok(Value::Date(ctx.as_of())),
        ["account"] => Ok(Value::Account(row)),
        ["account", "type"] => {
            let account = ctx
                .ledger()
                .chart()
                .get(row)
                .ok_or(EvalError::DanglingAccountReference(row))?;
            Ok(Value::Str(
                account_type_str(account.account_type()).to_string(),
            ))
        }
        ["account", "code"] => {
            let account = ctx
                .ledger()
                .chart()
                .get(row)
                .ok_or(EvalError::DanglingAccountReference(row))?;
            Ok(Value::Str(account.code().to_string()))
        }
        ["account", "name"] => {
            let account = ctx
                .ledger()
                .chart()
                .get(row)
                .ok_or(EvalError::DanglingAccountReference(row))?;
            Ok(Value::Str(account.name().to_string()))
        }
        ["account", "parent"] => {
            let account = ctx
                .ledger()
                .chart()
                .get(row)
                .ok_or(EvalError::DanglingAccountReference(row))?;
            Ok(account.parent().map_or(Value::Null, Value::Account))
        }
        ["account", "currency"] => {
            let account = ctx
                .ledger()
                .chart()
                .get(row)
                .ok_or(EvalError::DanglingAccountReference(row))?;
            Ok(account
                .currency()
                .map_or(Value::Null, |c| Value::Str(c.code().to_string())))
        }
        _ => Err(EvalError::UnknownField(path.to_vec())),
    }
}

fn account_type_str(t: AccountType) -> &'static str {
    match t {
        AccountType::Asset => "asset",
        AccountType::Liability => "liability",
        AccountType::Equity => "equity",
        AccountType::Revenue => "revenue",
        AccountType::Expense => "expense",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use daftari_core::{ChartOfAccounts, Date, Timestamp};
    use daftari_store::{FixedClock, IdGenerator, Ledger};

    fn chart() -> ChartOfAccounts {
        ChartOfAccounts::from_json(include_str!("../../../../fixtures/chart.json")).unwrap()
    }

    fn ledger() -> Ledger<FixedClock> {
        Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1))
    }

    #[test]
    fn an_int_literal_evaluates_to_itself() {
        let l = ledger();
        let ctx = ReportContext::new(
            &l,
            Date::new(2024, 6, 30).unwrap(),
            daftari_core::Currency::new("KES", 2).unwrap(),
        );
        let till = l.chart().get_by_code("1010").unwrap().id();
        let value = eval(&Expr::Literal(Literal::Int(42)), &ctx, till).unwrap();
        assert_eq!(value, Value::Int(42));
    }

    #[test]
    fn account_type_resolves_to_a_string() {
        let l = ledger();
        let ctx = ReportContext::new(
            &l,
            Date::new(2024, 6, 30).unwrap(),
            daftari_core::Currency::new("KES", 2).unwrap(),
        );
        let till = l.chart().get_by_code("1010").unwrap().id();
        let value = eval(
            &Expr::Field(vec!["account".into(), "type".into()]),
            &ctx,
            till,
        )
        .unwrap();
        assert_eq!(value, Value::Str("asset".into()));
    }

    #[test]
    fn account_parent_is_null_when_there_is_none() {
        let l = ledger();
        let ctx = ReportContext::new(
            &l,
            Date::new(2024, 6, 30).unwrap(),
            daftari_core::Currency::new("KES", 2).unwrap(),
        );
        // 1000 "Cash and bank" is a top-level account with no parent.
        let cash = l.chart().get_by_code("1000").unwrap().id();
        let value = eval(
            &Expr::Field(vec!["account".into(), "parent".into()]),
            &ctx,
            cash,
        )
        .unwrap();
        assert_eq!(value, Value::Null);
    }

    #[test]
    fn account_currency_is_null_for_a_multi_currency_account() {
        let l = ledger();
        let ctx = ReportContext::new(
            &l,
            Date::new(2024, 6, 30).unwrap(),
            daftari_core::Currency::new("KES", 2).unwrap(),
        );
        // 4000 revenue has no fixed currency.
        let revenue = l.chart().get_by_code("4000").unwrap().id();
        let value = eval(
            &Expr::Field(vec!["account".into(), "currency".into()]),
            &ctx,
            revenue,
        )
        .unwrap();
        assert_eq!(value, Value::Null);
    }

    #[test]
    fn an_unknown_field_path_errors() {
        let l = ledger();
        let ctx = ReportContext::new(
            &l,
            Date::new(2024, 6, 30).unwrap(),
            daftari_core::Currency::new("KES", 2).unwrap(),
        );
        let till = l.chart().get_by_code("1010").unwrap().id();
        let err = eval(&Expr::Field(vec!["nonsense".into()]), &ctx, till).unwrap_err();
        assert_eq!(err, EvalError::UnknownField(vec!["nonsense".to_string()]));
    }

    #[test]
    fn same_type_comparisons_evaluate_correctly() {
        let l = ledger();
        let ctx = ReportContext::new(
            &l,
            Date::new(2024, 6, 30).unwrap(),
            daftari_core::Currency::new("KES", 2).unwrap(),
        );
        let till = l.chart().get_by_code("1010").unwrap().id();
        let five_eq_five = Expr::Binary {
            op: BinaryOp::Eq,
            lhs: Box::new(Expr::Literal(Literal::Int(5))),
            rhs: Box::new(Expr::Literal(Literal::Int(5))),
        };
        assert_eq!(eval(&five_eq_five, &ctx, till).unwrap(), Value::Bool(true));

        let three_lt_five = Expr::Binary {
            op: BinaryOp::Lt,
            lhs: Box::new(Expr::Literal(Literal::Int(3))),
            rhs: Box::new(Expr::Literal(Literal::Int(5))),
        };
        assert_eq!(eval(&three_lt_five, &ctx, till).unwrap(), Value::Bool(true));

        let type_eq_expense = Expr::Binary {
            op: BinaryOp::Eq,
            lhs: Box::new(Expr::Field(vec!["account".into(), "type".into()])),
            rhs: Box::new(Expr::Literal(Literal::Str("asset".into()))),
        };
        assert_eq!(
            eval(&type_eq_expense, &ctx, till).unwrap(),
            Value::Bool(true)
        );
    }

    #[test]
    fn a_cross_type_comparison_is_a_type_mismatch() {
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
    fn money_in_different_currencies_is_a_type_mismatch() {
        let kes = daftari_core::Currency::new("KES", 2).unwrap();
        let usd = daftari_core::Currency::new("USD", 2).unwrap();
        let lhs = Value::Money(daftari_core::Money::new(100, kes));
        let rhs = Value::Money(daftari_core::Money::new(100, usd));
        let err = compare_values(BinaryOp::Eq, lhs, rhs).unwrap_err();
        assert!(matches!(err, EvalError::TypeMismatch { .. }));
    }

    fn bool_lit(b: bool) -> Expr {
        // The grammar has no boolean literal syntax; tests build Bool values
        // via a trivial self-comparison instead (5 == 5 is true, 5 == 6 is
        // false), keeping this test file independent of any future literal
        // syntax change.
        if b {
            Expr::Binary {
                op: BinaryOp::Eq,
                lhs: Box::new(Expr::Literal(Literal::Int(1))),
                rhs: Box::new(Expr::Literal(Literal::Int(1))),
            }
        } else {
            Expr::Binary {
                op: BinaryOp::Eq,
                lhs: Box::new(Expr::Literal(Literal::Int(1))),
                rhs: Box::new(Expr::Literal(Literal::Int(2))),
            }
        }
    }

    #[test]
    fn and_short_circuits_and_never_evaluates_an_erroring_rhs() {
        let l = ledger();
        let ctx = ReportContext::new(
            &l,
            Date::new(2024, 6, 30).unwrap(),
            daftari_core::Currency::new("KES", 2).unwrap(),
        );
        let till = l.chart().get_by_code("1010").unwrap().id();
        let expr = Expr::Binary {
            op: BinaryOp::And,
            lhs: Box::new(bool_lit(false)),
            rhs: Box::new(Expr::Field(vec!["nonexistent".into()])),
        };
        // If rhs were evaluated it would error with UnknownField; since lhs
        // is false, and short-circuits to Ok(false) instead.
        assert_eq!(eval(&expr, &ctx, till).unwrap(), Value::Bool(false));
    }

    #[test]
    fn or_short_circuits_and_never_evaluates_an_erroring_rhs() {
        let l = ledger();
        let ctx = ReportContext::new(
            &l,
            Date::new(2024, 6, 30).unwrap(),
            daftari_core::Currency::new("KES", 2).unwrap(),
        );
        let till = l.chart().get_by_code("1010").unwrap().id();
        let expr = Expr::Binary {
            op: BinaryOp::Or,
            lhs: Box::new(bool_lit(true)),
            rhs: Box::new(Expr::Field(vec!["nonexistent".into()])),
        };
        assert_eq!(eval(&expr, &ctx, till).unwrap(), Value::Bool(true));
    }

    #[test]
    fn and_evaluates_rhs_when_lhs_is_true() {
        let l = ledger();
        let ctx = ReportContext::new(
            &l,
            Date::new(2024, 6, 30).unwrap(),
            daftari_core::Currency::new("KES", 2).unwrap(),
        );
        let till = l.chart().get_by_code("1010").unwrap().id();
        let expr = Expr::Binary {
            op: BinaryOp::And,
            lhs: Box::new(bool_lit(true)),
            rhs: Box::new(bool_lit(false)),
        };
        assert_eq!(eval(&expr, &ctx, till).unwrap(), Value::Bool(false));
    }

    #[test]
    fn not_inverts_a_boolean() {
        let l = ledger();
        let ctx = ReportContext::new(
            &l,
            Date::new(2024, 6, 30).unwrap(),
            daftari_core::Currency::new("KES", 2).unwrap(),
        );
        let till = l.chart().get_by_code("1010").unwrap().id();
        let expr = Expr::Unary {
            op: UnaryOp::Not,
            expr: Box::new(bool_lit(true)),
        };
        assert_eq!(eval(&expr, &ctx, till).unwrap(), Value::Bool(false));
    }

    #[test]
    fn not_on_a_non_boolean_errors() {
        let l = ledger();
        let ctx = ReportContext::new(
            &l,
            Date::new(2024, 6, 30).unwrap(),
            daftari_core::Currency::new("KES", 2).unwrap(),
        );
        let till = l.chart().get_by_code("1010").unwrap().id();
        let expr = Expr::Unary {
            op: UnaryOp::Not,
            expr: Box::new(Expr::Literal(Literal::Int(5))),
        };
        assert!(matches!(
            eval(&expr, &ctx, till),
            Err(EvalError::NotBoolean(_))
        ));
    }

    #[test]
    fn null_equals_null_is_false_not_true() {
        let result = compare_values(BinaryOp::Eq, Value::Null, Value::Null).unwrap();
        assert_eq!(result, Value::Bool(false));
    }

    #[test]
    fn null_not_equal_null_is_also_false() {
        // The rule is "any comparison with Null is false," including !=,
        // not "Null is only unequal to itself."
        let result = compare_values(BinaryOp::NotEq, Value::Null, Value::Null).unwrap();
        assert_eq!(result, Value::Bool(false));
    }

    #[test]
    fn null_compared_against_a_real_value_is_false_in_either_position() {
        assert_eq!(
            compare_values(BinaryOp::Eq, Value::Null, Value::Int(5)).unwrap(),
            Value::Bool(false)
        );
        assert_eq!(
            compare_values(BinaryOp::Eq, Value::Int(5), Value::Null).unwrap(),
            Value::Bool(false)
        );
        assert_eq!(
            compare_values(BinaryOp::Lt, Value::Null, Value::Int(5)).unwrap(),
            Value::Bool(false)
        );
    }

    #[test]
    fn a_predicate_touching_a_null_field_evaluates_false_and_filters_out() {
        let l = ledger();
        let ctx = ReportContext::new(
            &l,
            Date::new(2024, 6, 30).unwrap(),
            daftari_core::Currency::new("KES", 2).unwrap(),
        );
        // 1000 "Cash and bank" has no parent: account.parent is Null.
        let cash = l.chart().get_by_code("1000").unwrap().id();
        let predicate = Expr::Binary {
            op: BinaryOp::Eq,
            lhs: Box::new(Expr::Field(vec!["account".into(), "parent".into()])),
            rhs: Box::new(Expr::Field(vec!["account".into()])),
        };
        assert_eq!(eval(&predicate, &ctx, cash).unwrap(), Value::Bool(false));
    }

    fn in_range(field: Expr, low: Expr, high: Expr) -> Expr {
        Expr::Binary {
            op: BinaryOp::In,
            lhs: Box::new(field),
            rhs: Box::new(Expr::Range(vec![low, high])),
        }
    }

    #[test]
    fn a_date_on_the_low_edge_of_the_range_is_in() {
        let l = ledger();
        let till = l.chart().get_by_code("1010").unwrap().id();
        let expr = in_range(
            Expr::Field(vec!["date".into()]),
            Expr::Literal(Literal::Date(Date::new(2024, 6, 1).unwrap())),
            Expr::Literal(Literal::Date(Date::new(2024, 6, 30).unwrap())),
        );
        let ctx_low = ReportContext::new(
            &l,
            Date::new(2024, 6, 1).unwrap(),
            daftari_core::Currency::new("KES", 2).unwrap(),
        );
        assert_eq!(eval(&expr, &ctx_low, till).unwrap(), Value::Bool(true));
    }

    #[test]
    fn a_date_on_the_high_edge_of_the_range_is_in() {
        let l = ledger();
        let ctx = ReportContext::new(
            &l,
            Date::new(2024, 6, 30).unwrap(),
            daftari_core::Currency::new("KES", 2).unwrap(),
        );
        let till = l.chart().get_by_code("1010").unwrap().id();
        let expr = in_range(
            Expr::Field(vec!["date".into()]),
            Expr::Literal(Literal::Date(Date::new(2024, 6, 1).unwrap())),
            Expr::Literal(Literal::Date(Date::new(2024, 6, 30).unwrap())),
        );
        assert_eq!(eval(&expr, &ctx, till).unwrap(), Value::Bool(true));
    }

    #[test]
    fn a_date_just_outside_the_range_is_out() {
        let l = ledger();
        let ctx = ReportContext::new(
            &l,
            Date::new(2024, 7, 1).unwrap(),
            daftari_core::Currency::new("KES", 2).unwrap(),
        );
        let till = l.chart().get_by_code("1010").unwrap().id();
        let expr = in_range(
            Expr::Field(vec!["date".into()]),
            Expr::Literal(Literal::Date(Date::new(2024, 6, 1).unwrap())),
            Expr::Literal(Literal::Date(Date::new(2024, 6, 30).unwrap())),
        );
        assert_eq!(eval(&expr, &ctx, till).unwrap(), Value::Bool(false));
    }

    #[test]
    fn a_reversed_range_still_behaves_as_expected() {
        let l = ledger();
        let ctx = ReportContext::new(
            &l,
            Date::new(2024, 6, 15).unwrap(),
            daftari_core::Currency::new("KES", 2).unwrap(),
        );
        let till = l.chart().get_by_code("1010").unwrap().id();
        // Written backwards: high bound first. Evaluation still treats it as
        // the range [low, high].
        let expr = in_range(
            Expr::Field(vec!["date".into()]),
            Expr::Literal(Literal::Date(Date::new(2024, 6, 30).unwrap())),
            Expr::Literal(Literal::Date(Date::new(2024, 6, 1).unwrap())),
        );
        assert_eq!(eval(&expr, &ctx, till).unwrap(), Value::Bool(true));
    }

    #[test]
    fn a_many_element_list_is_set_membership() {
        let l = ledger();
        let ctx = ReportContext::new(
            &l,
            Date::new(2024, 6, 30).unwrap(),
            daftari_core::Currency::new("KES", 2).unwrap(),
        );
        let till = l.chart().get_by_code("1010").unwrap().id();
        let expr = Expr::Binary {
            op: BinaryOp::In,
            lhs: Box::new(Expr::Field(vec!["account".into(), "code".into()])),
            rhs: Box::new(Expr::Range(vec![
                Expr::Literal(Literal::Str("1010".into())),
                Expr::Literal(Literal::Str("1020".into())),
                Expr::Literal(Literal::Str("2000".into())),
            ])),
        };
        assert_eq!(eval(&expr, &ctx, till).unwrap(), Value::Bool(true));
    }

    #[test]
    fn a_value_not_in_the_set_is_false() {
        let l = ledger();
        let ctx = ReportContext::new(
            &l,
            Date::new(2024, 6, 30).unwrap(),
            daftari_core::Currency::new("KES", 2).unwrap(),
        );
        let till = l.chart().get_by_code("1010").unwrap().id();
        let expr = Expr::Binary {
            op: BinaryOp::In,
            lhs: Box::new(Expr::Field(vec!["account".into(), "code".into()])),
            rhs: Box::new(Expr::Range(vec![
                Expr::Literal(Literal::Str("2000".into())),
                Expr::Literal(Literal::Str("3000".into())),
                Expr::Literal(Literal::Str("4000".into())),
            ])),
        };
        assert_eq!(eval(&expr, &ctx, till).unwrap(), Value::Bool(false));
    }
}
