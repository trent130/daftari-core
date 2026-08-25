use thiserror::Error;

use daftari_core::{Currency, MoneyError};

use crate::dsl::context::ContextError;
use crate::dsl::eval_error::EvalError;

/// Errors produced by aggregation.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum AggregateError {
    /// The accounts being aggregated span more than one currency, and the
    /// query has no `group by` to split them apart first. Blindly adding
    /// minor units across currencies would silently produce a meaningless
    /// number, so this is rejected rather than "helpfully" combined.
    #[error("mixed currencies {first} and {second} in one aggregate; group by currency first")]
    MixedCurrency {
        /// The first currency encountered.
        first: Currency,
        /// A second, different currency encountered in the same set.
        second: Currency,
    },
    /// Evaluating a field or predicate needed for aggregation failed.
    #[error(transparent)]
    Eval(#[from] EvalError),
    /// A balance lookup needed directly by aggregation (not routed through
    /// `eval`) failed.
    #[error(transparent)]
    Context(#[from] ContextError),
    /// Adding same-currency aggregate values exceeded the representable
    /// minor-unit range.
    #[error(transparent)]
    Money(#[from] MoneyError),
    /// The query's aggregate call named a function this evaluator doesn't
    /// know - only `sum`, `net`, `count`, and `balance` are recognised.
    #[error("unknown aggregate function {0:?}")]
    UnknownAggregate(String),
    /// The query AST did not contain a function call in its aggregate slot.
    #[error("query aggregate must be a function call")]
    InvalidAggregateExpression,
    /// A known aggregate was called with an unsupported argument shape.
    #[error("invalid arguments for aggregate {name:?}; expected {expected}")]
    InvalidAggregateArguments {
        /// Aggregate function name.
        name: String,
        /// Human-readable supported signature.
        expected: &'static str,
    },
}
