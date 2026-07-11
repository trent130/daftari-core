use daftari_core::Date;

/// A byte-offset range into the source text: `start..end`, half-open like a
/// Rust slice index (end is exclusive). Used to point every token and every
/// lexer/parser error back at exactly the source text that produced it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    /// Byte offset of the first byte in the span.
    pub start: usize,
    /// Byte offset one past the last byte in the span.
    pub end: usize,
}

impl Span {
    /// Builds a span `start..end`. Does not validate `start <= end`; callers
    /// construct spans directly from lexer positions, which are always
    /// non-decreasing by construction.
    pub fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }

    /// Returns the span's length in bytes.
    pub fn len(&self) -> usize {
        self.end - self.start
    }

    /// Returns true when the span covers zero bytes.
    pub fn is_empty(&self) -> bool {
        self.start == self.end
    }
}

/// Recognised keywords. Kept distinct from `Ident` at the token level so the
/// parser never has to re-check identifier text against a keyword list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keyword {
    Where,
    Group,
    By,
    And,
    Or,
    Not,
    In,
}

/// The kind of a lexed token, independent of its source position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenKind {
    /// An identifier that is not a recognised keyword.
    Ident(String),
    /// A recognised keyword.
    Keyword(Keyword),
    /// An integer literal.
    Int(i128),
    /// A date literal, `YYYY-MM-DD`.
    DateLit(Date),
    /// A string literal, with escapes already resolved.
    Str(String),
    /// `==`
    EqEq,
    /// `!=`
    NotEq,
    /// `<`
    Lt,
    /// `>`
    Gt,
    /// `<=`
    LtEq,
    /// `>=`
    GtEq,
    /// `(`
    LParen,
    /// `)`
    RParen,
    /// `[`
    LBracket,
    /// `]`
    RBracket,
    /// `,`
    Comma,
    /// `.`
    Dot,
    /// End of input, emitted once after the last real token so the parser
    /// never has to special-case "ran out of tokens."
    Eof,
}

/// A lexed token: its kind and the source span it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    /// The token's kind.
    pub kind: TokenKind,
    /// The source span the token was lexed from.
    pub span: Span,
}

impl Token {
    /// Builds a token from a kind and span.
    pub fn new(kind: TokenKind, span: Span) -> Self {
        Self { kind, span }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_span_can_be_constructed_and_read_back() {
        let span = Span::new(3, 7);
        assert_eq!(span.start, 3);
        assert_eq!(span.end, 7);
        assert_eq!(span.len(), 4);
        assert!(!span.is_empty());
    }

    #[test]
    fn an_empty_span_has_zero_length() {
        let span = Span::new(5, 5);
        assert!(span.is_empty());
        assert_eq!(span.len(), 0);
    }

    #[test]
    fn a_token_carries_its_kind_and_span() {
        let token = Token::new(TokenKind::Int(42), Span::new(0, 2));
        assert_eq!(token.kind, TokenKind::Int(42));
        assert_eq!(token.span, Span::new(0, 2));
    }

    #[test]
    fn distinct_token_kinds_are_not_equal() {
        assert_ne!(TokenKind::EqEq, TokenKind::NotEq);
        assert_ne!(
            TokenKind::Ident("x".into()),
            TokenKind::Keyword(Keyword::Where)
        );
    }
}
