use daftari_core::AccountId;
use daftari_store::Clock;

use crate::dsl::ast::Expr;
use crate::dsl::context::ReportContext;
use crate::dsl::eval::eval;
use crate::dsl::eval_error::EvalError;
use crate::dsl::value::Value;

/// Evaluates `predicate` once per account in `ctx`'s chart, keeping only
/// those for which it evaluates to `Value::Bool(true)` — in ascending
/// account id order, matching `ReportContext::accounts`. A predicate that
/// evaluates to anything other than a boolean for some account is
/// [`EvalError::NotBoolean`], propagated immediately rather than skipping
/// that account.
pub fn filter_accounts<C: Clock>(
    ctx: &ReportContext<C>,
    predicate: &Expr,
) -> Result<Vec<AccountId>, EvalError> {
    let mut kept = Vec::new();
    for account in ctx.accounts() {
        match eval(predicate, ctx, account)? {
            Value::Bool(true) => kept.push(account),
            Value::Bool(false) => {}
            other => return Err(EvalError::NotBoolean(describe(&other))),
        }
    }
    Ok(kept)
}

fn describe(value: &Value) -> String {
    format!("{value:?}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsl::ast::{BinaryOp, Literal};
    use daftari_core::{ChartOfAccounts, Date, Timestamp};
    use daftari_store::{FixedClock, IdGenerator, Ledger};

    fn chart() -> ChartOfAccounts {
        ChartOfAccounts::from_json(include_str!("../../../../fixtures/chart.json")).unwrap()
    }

    fn ledger() -> Ledger<FixedClock> {
        Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1))
    }

    fn eq_field_str(path: &[&str], value: &str) -> Expr {
        Expr::Binary {
            op: BinaryOp::Eq,
            lhs: Box::new(Expr::Field(path.iter().map(|s| s.to_string()).collect())),
            rhs: Box::new(Expr::Literal(Literal::Str(value.to_string()))),
        }
    }

    #[test]
    fn filtering_by_account_type_keeps_only_matching_accounts() {
        let l = ledger();
        let ctx = ReportContext::new(
            &l,
            Date::new(2024, 6, 30).unwrap(),
            daftari_core::Currency::new("KES", 2).unwrap(),
        );
        let predicate = eq_field_str(&["account", "type"], "revenue");
        let kept = filter_accounts(&ctx, &predicate).unwrap();
        // Exactly the fixture's one revenue account (4000).
        assert_eq!(kept.len(), 1);
        assert_eq!(l.chart().get(kept[0]).unwrap().code(), "4000");
    }

    #[test]
    fn filtering_by_date_applies_the_same_context_date_to_every_row() {
        let l = ledger();
        let ctx = ReportContext::new(
            &l,
            Date::new(2024, 6, 30).unwrap(),
            daftari_core::Currency::new("KES", 2).unwrap(),
        );
        let predicate = Expr::Binary {
            op: BinaryOp::Eq,
            lhs: Box::new(Expr::Field(vec!["date".into()])),
            rhs: Box::new(Expr::Literal(Literal::Date(
                Date::new(2024, 6, 30).unwrap(),
            ))),
        };
        let kept = filter_accounts(&ctx, &predicate).unwrap();
        // The date field is context-level, not per-account, so a matching
        // date predicate keeps every account in the chart.
        assert_eq!(kept.len(), l.chart().len());
    }

    #[test]
    fn a_combined_predicate_narrows_further_than_either_alone() {
        let l = ledger();
        let ctx = ReportContext::new(
            &l,
            Date::new(2024, 6, 30).unwrap(),
            daftari_core::Currency::new("KES", 2).unwrap(),
        );
        let is_asset = eq_field_str(&["account", "type"], "asset");
        let has_kes_currency = eq_field_str(&["account", "currency"], "KES");
        let combined = Expr::Binary {
            op: BinaryOp::And,
            lhs: Box::new(is_asset),
            rhs: Box::new(has_kes_currency),
        };
        let kept = filter_accounts(&ctx, &combined).unwrap();
        // Only 1010 (KES till) is both an asset and fixed to KES; 1020 is
        // an asset fixed to USD, and 1000/1500/1510 are multi-currency
        // (Null currency, which never equals "KES").
        assert_eq!(kept.len(), 1);
        assert_eq!(l.chart().get(kept[0]).unwrap().code(), "1010");
    }

    #[test]
    fn a_predicate_that_never_matches_yields_an_empty_set() {
        let l = ledger();
        let ctx = ReportContext::new(
            &l,
            Date::new(2024, 6, 30).unwrap(),
            daftari_core::Currency::new("KES", 2).unwrap(),
        );
        let predicate = eq_field_str(&["account", "type"], "nonexistent-type");
        assert!(filter_accounts(&ctx, &predicate).unwrap().is_empty());
    }
}
