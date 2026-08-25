use serde::Serialize;

use daftari_core::AccountId;
use daftari_store::Clock;

use crate::dsl::aggregate::{count_accounts, net_balances, sum_balances};
use crate::dsl::aggregate_error::AggregateError;
use crate::dsl::ast::{Expr, Query};
use crate::dsl::context::ReportContext;
use crate::dsl::filter::filter_accounts;
use crate::dsl::group::group_accounts;
use crate::dsl::value::Value;

/// One row of a [`Report`]: a group key (absent when the query had no
/// `group by`) and the aggregate value computed over that group.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReportRow {
    /// The rendered group key this row belongs to, or `None` for an
    /// ungrouped query's single row.
    pub group_key: Option<String>,
    /// The aggregate result: `Value::Money` for `sum`/`net`/`balance`,
    /// `Value::Int` for `count`.
    pub value: Value,
}

/// The result of running a full report [`Query`]: zero or more rows, one per
/// group (or exactly one, ungrouped). An empty account set after filtering
/// produces an explicit empty `Report` when grouped - there is nothing to
/// group, so there are no rows - never an error; an *ungrouped* empty set
/// still produces one row, whose aggregate is the identity value (zero, or
/// a count of zero) for that aggregate kind.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    /// Every row, in group-key order (or the single ungrouped row).
    pub rows: Vec<ReportRow>,
}

/// Runs `query` against `ctx`: filters accounts by the predicate (or keeps
/// every account if there is none), then aggregates - either as one
/// ungrouped total or as one row per group.
///
/// ```
/// use daftari_core::{ChartOfAccounts, Currency, Date, Money, Timestamp};
/// use daftari_report::{parse_query, run_query, tokenize, ReportContext, Value};
/// use daftari_store::{FixedClock, IdGenerator, Ledger};
///
/// # let chart_json = r#"[
/// #   {"id": 1, "code": "1010", "name": "Cash", "type": "asset"},
/// #   {"id": 2, "code": "4000", "name": "Revenue", "type": "revenue"}
/// # ]"#;
/// let chart = ChartOfAccounts::from_json(chart_json).unwrap();
/// let mut ledger = Ledger::new(chart, FixedClock(Timestamp(0)), IdGenerator::new(1));
/// let till = ledger.chart().get_by_code("1010").unwrap().id();
/// let revenue = ledger.chart().get_by_code("4000").unwrap().id();
/// let kes = Currency::new("KES", 2).unwrap();
/// let draft = ledger
///     .draft(Date::new(2024, 6, 15).unwrap(), "fee")
///     .debit(till, Money::new(50_000, kes))
///     .credit(revenue, Money::new(50_000, kes));
/// ledger.post(draft).unwrap();
///
/// let ctx = ReportContext::new(&ledger, Date::new(2024, 6, 30).unwrap(), kes);
/// let tokens = tokenize(r#"sum(balance) where account.code == "1010""#).unwrap();
/// let query = parse_query(&tokens).unwrap();
/// let report = run_query(&query, &ctx).unwrap();
///
/// assert_eq!(report.rows.len(), 1);
/// assert_eq!(report.rows[0].value, Value::Money(Money::new(50_000, kes)));
/// ```
pub fn run_query<C: Clock>(
    query: &Query,
    ctx: &ReportContext<C>,
) -> Result<Report, AggregateError> {
    let filtered: Vec<AccountId> = match &query.predicate {
        Some(predicate) => filter_accounts(ctx, predicate)?,
        None => ctx.accounts().collect(),
    };

    let aggregate_name = match &query.aggregate {
        Expr::Call { name, args } => {
            validate_aggregate(name, args)?;
            name.as_str()
        }
        _ => return Err(AggregateError::InvalidAggregateExpression),
    };

    let rows = match &query.group_by {
        Some(path) => {
            let groups = group_accounts(ctx, &filtered, path)?;
            groups
                .into_iter()
                .map(|(key, accounts)| {
                    let value = apply_aggregate(aggregate_name, ctx, &accounts)?;
                    Ok(ReportRow {
                        group_key: Some(key),
                        value,
                    })
                })
                .collect::<Result<Vec<_>, AggregateError>>()?
        }
        None => {
            let value = apply_aggregate(aggregate_name, ctx, &filtered)?;
            vec![ReportRow {
                group_key: None,
                value,
            }]
        }
    };

    Ok(Report { rows })
}

fn validate_aggregate(name: &str, args: &[Expr]) -> Result<(), AggregateError> {
    let is_field =
        |expected: &str| matches!(args, [Expr::Field(path)] if path.as_slice() == [expected]);
    let valid = match name {
        "sum" => is_field("balance"),
        "net" => args.is_empty() || is_field("balance"),
        "balance" => args.is_empty(),
        "count" => args.is_empty() || is_field("entry") || is_field("account"),
        other => return Err(AggregateError::UnknownAggregate(other.to_string())),
    };
    if valid {
        return Ok(());
    }
    let expected = match name {
        "sum" => "sum(balance)",
        "net" => "net() or net(balance)",
        "balance" => "balance()",
        "count" => "count(), count(account), or count(entry)",
        _ => return Err(AggregateError::UnknownAggregate(name.to_string())),
    };
    Err(AggregateError::InvalidAggregateArguments {
        name: name.to_string(),
        expected,
    })
}

fn apply_aggregate<C: Clock>(
    name: &str,
    ctx: &ReportContext<C>,
    accounts: &[AccountId],
) -> Result<Value, AggregateError> {
    match name {
        "sum" => Ok(Value::Money(sum_balances(ctx, accounts)?)),
        "net" => Ok(Value::Money(net_balances(ctx, accounts)?)),
        // `balance()` reads as "the account's (ending) balance" - the
        // normal-signed figure a balance sheet would show - so it shares
        // net's normal-signed semantics rather than sum's raw one.
        "balance" => Ok(Value::Money(net_balances(ctx, accounts)?)),
        "count" => Ok(Value::Int(count_accounts(accounts) as i128)),
        other => Err(AggregateError::UnknownAggregate(other.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsl::ast::{BinaryOp, Literal};
    use daftari_core::{ChartOfAccounts, Currency, Date, Timestamp};
    use daftari_store::{FixedClock, IdGenerator, Ledger};

    fn kes() -> Currency {
        Currency::new("KES", 2).unwrap()
    }

    fn chart() -> ChartOfAccounts {
        ChartOfAccounts::from_json(include_str!("../../../../fixtures/chart.json")).unwrap()
    }

    fn ledger() -> Ledger<FixedClock> {
        Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1))
    }

    fn never_matches() -> Expr {
        Expr::Binary {
            op: BinaryOp::Eq,
            lhs: Box::new(Expr::Field(vec!["account".into(), "type".into()])),
            rhs: Box::new(Expr::Literal(Literal::Str("nonexistent-type".into()))),
        }
    }

    #[test]
    fn an_ungrouped_query_with_no_matches_still_produces_one_zero_row() {
        let l = ledger();
        let ctx = ReportContext::new(&l, Date::new(2024, 6, 30).unwrap(), kes());
        let query = Query {
            aggregate: Expr::Call {
                name: "sum".into(),
                args: vec![Expr::Field(vec!["balance".into()])],
            },
            predicate: Some(never_matches()),
            group_by: None,
        };
        let report = run_query(&query, &ctx).unwrap();
        assert_eq!(report.rows.len(), 1);
        assert_eq!(report.rows[0].group_key, None);
        assert_eq!(
            report.rows[0].value,
            Value::Money(daftari_core::Money::zero(kes()))
        );
    }

    #[test]
    fn a_grouped_query_with_no_matches_produces_an_empty_report() {
        let l = ledger();
        let ctx = ReportContext::new(&l, Date::new(2024, 6, 30).unwrap(), kes());
        let query = Query {
            aggregate: Expr::Call {
                name: "sum".into(),
                args: vec![Expr::Field(vec!["balance".into()])],
            },
            predicate: Some(never_matches()),
            group_by: Some(vec!["account".into(), "type".into()]),
        };
        let report = run_query(&query, &ctx).unwrap();
        assert!(report.rows.is_empty());
    }

    #[test]
    fn an_unknown_aggregate_name_errors() {
        let l = ledger();
        let ctx = ReportContext::new(&l, Date::new(2024, 6, 30).unwrap(), kes());
        let query = Query {
            aggregate: Expr::Call {
                name: "average".into(),
                args: vec![],
            },
            predicate: None,
            group_by: None,
        };
        let err = run_query(&query, &ctx).unwrap_err();
        assert!(matches!(err, AggregateError::UnknownAggregate(_)));
    }

    #[test]
    fn a_non_call_aggregate_ast_errors() {
        let l = ledger();
        let ctx = ReportContext::new(&l, Date::new(2024, 6, 30).unwrap(), kes());
        let query = Query {
            aggregate: Expr::Literal(Literal::Int(1)),
            predicate: None,
            group_by: None,
        };
        assert_eq!(
            run_query(&query, &ctx),
            Err(AggregateError::InvalidAggregateExpression)
        );
    }

    #[test]
    fn aggregate_arguments_are_validated_instead_of_ignored() {
        let l = ledger();
        let ctx = ReportContext::new(&l, Date::new(2024, 6, 30).unwrap(), kes());
        for aggregate in [
            Expr::Call {
                name: "sum".into(),
                args: vec![Expr::Field(vec!["not_balance".into()])],
            },
            Expr::Call {
                name: "balance".into(),
                args: vec![Expr::Literal(Literal::Int(1))],
            },
        ] {
            let query = Query {
                aggregate,
                predicate: None,
                group_by: None,
            };
            assert!(matches!(
                run_query(&query, &ctx),
                Err(AggregateError::InvalidAggregateArguments { .. })
            ));
        }
    }
}
