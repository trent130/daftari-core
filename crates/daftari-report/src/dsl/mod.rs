//! The daftari reporting DSL: lex, parse, and evaluate small query
//! expressions like `sum(balance) where account.type == "expense" group by
//! account.parent` against a ledger.

mod aggregate;
mod aggregate_error;
mod ast;
mod context;
mod error;
mod eval;
mod eval_error;
mod filter;
mod group;
mod lexer;
mod parse_error;
mod parser;
mod report;
mod token;
mod value;

pub use aggregate::{count_accounts, net_balances, sum_balances};
pub use aggregate_error::AggregateError;
pub use ast::{BinaryOp, Expr, Literal, Query, UnaryOp};
pub use context::{ContextError, ReportContext};
pub use error::LexError;
pub use eval::eval;
pub use eval_error::EvalError;
pub use filter::filter_accounts;
pub use group::group_accounts;
pub use lexer::{line_col, tokenize};
pub use parse_error::ParseError;
pub use parser::{parse_expr, parse_query};
pub use report::{run_query, Report, ReportRow};
pub use token::{Keyword, Span, Token, TokenKind};
pub use value::Value;
