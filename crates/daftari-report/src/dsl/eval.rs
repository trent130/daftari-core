use daftari_core::AccountType;
use daftari_store::Clock;

use crate::dsl::ast::{Expr, Literal};
use crate::dsl::context::ReportContext;
use crate::dsl::eval_error::EvalError;
use crate::dsl::value::Value;

/// Evaluates `expr` against `ctx`, treating `row` as the account the
/// expression's field accesses (`account.*`) and bare `account` resolve
/// against. A bare `date` field resolves to the context's own reference
/// date, the same for every row.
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
        // Other expression kinds arrive in later subphases of this evaluator.
        _ => unimplemented!("evaluation for this expression kind lands in a later subphase"),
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
        let ctx = ReportContext::new(&l, Date::new(2024, 6, 30).unwrap());
        let till = l.chart().get_by_code("1010").unwrap().id();
        let value = eval(&Expr::Literal(Literal::Int(42)), &ctx, till).unwrap();
        assert_eq!(value, Value::Int(42));
    }

    #[test]
    fn account_type_resolves_to_a_string() {
        let l = ledger();
        let ctx = ReportContext::new(&l, Date::new(2024, 6, 30).unwrap());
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
        let ctx = ReportContext::new(&l, Date::new(2024, 6, 30).unwrap());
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
        let ctx = ReportContext::new(&l, Date::new(2024, 6, 30).unwrap());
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
        let ctx = ReportContext::new(&l, Date::new(2024, 6, 30).unwrap());
        let till = l.chart().get_by_code("1010").unwrap().id();
        let err = eval(&Expr::Field(vec!["nonsense".into()]), &ctx, till).unwrap_err();
        assert_eq!(err, EvalError::UnknownField(vec!["nonsense".to_string()]));
    }
}
