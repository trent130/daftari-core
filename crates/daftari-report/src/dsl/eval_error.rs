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
    /// Resolving a field required a context lookup that failed.
    #[error(transparent)]
    Context(#[from] ContextError),
    /// A field path referenced an account id that does not exist — distinct
    /// from [`ContextError::UnknownAccount`], which is a lookup failure
    /// during context construction rather than a broken field reference
    /// discovered mid-evaluation.
    #[error("account {0:?} referenced in evaluation does not exist")]
    DanglingAccountReference(AccountId),
}
