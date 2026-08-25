use thiserror::Error;

use crate::dsl::token::Span;

/// Errors produced while lexing DSL source text.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum LexError {
    /// An integer literal did not fit in the DSL's signed 128-bit value.
    #[error("integer literal is outside the i128 range at {span:?}")]
    IntegerOutOfRange {
        /// The span of the complete digit run.
        span: Span,
    },
    /// Text matching the `YYYY-MM-DD` shape named a calendar date that
    /// doesn't exist (bad month, bad day, or an otherwise malformed number in
    /// one of the three parts).
    #[error("malformed date literal at {span:?}: {reason}")]
    MalformedDate {
        /// The span of the whole `YYYY-MM-DD`-shaped text.
        span: Span,
        /// Why the date was rejected.
        reason: String,
    },
    /// A string literal's opening quote was never closed before the input
    /// ended.
    #[error("unterminated string literal starting at {span:?}")]
    UnterminatedString {
        /// The span from the opening quote to the end of input.
        span: Span,
    },
    /// A character did not start any recognised token - not an identifier,
    /// digit, quote, or operator.
    #[error("unexpected character {found:?} at {span:?}")]
    UnexpectedChar {
        /// The offending character.
        found: char,
        /// The span of exactly that one character.
        span: Span,
    },
}
