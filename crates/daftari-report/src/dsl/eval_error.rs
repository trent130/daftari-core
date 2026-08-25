use thiserror::Error;

use daftari_core::AccountId;

use crate::dsl::context::ContextError;

/// Errors produced while evaluating a DSL expression.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum EvalError {
    /// A field path does not name anything the evaluator knows how to
    /// resolve.
    #[error("unknown field {0:?}")]
    UnknownField(Vec<String>),
    /// A comparison or operation was attempted between values whose types
    /// cannot be compared or combined (e.g. `Money` against `Int`).
    #[error("type mismatch: cannot apply {op} to {lhs} and {rhs}")]
    TypeMismatch {
        /// A short description of the operation attempted.
        op: String,
        /// A description of the left operand's type.
        lhs: String,
        /// A description of the right operand's type.
        rhs: String,
    },
    /// `not`, `and`, or `or` was applied to a non-boolean value.
    #[error("expected a boolean, found {0}")]
    NotBoolean(String),
    /// A function call appeared in a row predicate. Aggregate calls are
    /// only valid in the query's aggregate position.
    #[error("function {0:?} is not valid in a row predicate")]
    FunctionInPredicate(String),
    /// The right-hand side of `in` was not a bracketed range/list.
    #[error("the right-hand side of 'in' must be a bracketed list")]
    InvalidInOperand,
    /// A range/list appeared outside the right-hand side of `in`.
    #[error("a bracketed list is only valid on the right-hand side of 'in'")]
    StandaloneRange,
    /// A field path referenced an account id that does not exist. Reachable
    /// today only if `eval` is called directly with an id outside the
    /// chart; `filter_accounts` always supplies ids drawn from the chart
    /// itself, so this never fires through that path.
    #[error("account {0:?} referenced in evaluation does not exist")]
    DanglingAccountReference(AccountId),
    /// A balance lookup needed for aggregation failed - introduced once
    /// aggregation started calling [`crate::dsl::ReportContext::balance`]
    /// and [`crate::dsl::ReportContext::raw_balance`] (Phase 18); unused
    /// before then.
    #[error(transparent)]
    Context(#[from] ContextError),
}
