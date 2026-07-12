use thiserror::Error;

use crate::dsl::token::Span;

/// Errors produced while parsing a token stream into an [`crate::dsl::Expr`].
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ParseError {
    /// The parser expected one of a set of token kinds (described by
    /// `expected`) but found something else.
    #[error("expected {expected} at {span:?}, found {found}")]
    UnexpectedToken {
        /// A human-readable description of what was expected.
        expected: String,
        /// A human-readable description of what was actually found.
        found: String,
        /// The span of the unexpected token.
        span: Span,
    },
}
