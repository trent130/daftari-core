//! Reporting support for daftari: multi-currency valuation, FX gain/loss, and
//! (in later phases) reconciliation matching and standard reports.

mod balance_sheet;
mod dated_rates;
mod dsl;
mod fx_change;
mod income_statement;
mod snapshot;
mod trial_balance;
mod trial_balance_build;
mod valuation;

pub use balance_sheet::{
    build_balance_sheet, build_balance_sheet_with_net_income, BalanceSheet, BalanceSheetError,
    BalanceSheetLine, BalanceSheetSection, BalanceSheetWithNetIncomeError,
};
pub use dated_rates::{DatedRateError, DatedRateTable};
pub use dsl::{
    count_accounts, eval, filter_accounts, group_accounts, line_col, net_balances, parse_expr,
    parse_query, run_query, sum_balances, tokenize, AggregateError, BinaryOp, ContextError,
    EvalError, Expr, Keyword, LexError, Literal, ParseError, Query, Report, ReportContext,
    ReportRow, Span, Token, TokenKind, UnaryOp, Value,
};
pub use fx_change::{fx_gain_loss, realised_fx_gain_loss, unrealised_fx_gain_loss};
pub use income_statement::{
    build_income_statement, IncomeStatement, IncomeStatementError, IncomeStatementLine,
};
pub use snapshot::ValuationSnapshot;
pub use trial_balance::{TrialBalance, TrialBalanceRow};
pub use trial_balance_build::{build_trial_balance, TrialBalanceError};
pub use valuation::{valuation, ValuationError};
