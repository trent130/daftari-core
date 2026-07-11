//! The daftari reporting DSL: lex, parse, and evaluate small query
//! expressions like `sum(balance) where account.type == "expense" group by
//! account.parent` against a ledger.

mod lexer;
mod token;

pub use lexer::tokenize;
pub use token::{Keyword, Span, Token, TokenKind};
