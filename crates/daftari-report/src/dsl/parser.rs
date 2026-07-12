use crate::dsl::ast::{BinaryOp, Expr, Literal};
use crate::dsl::parse_error::ParseError;
use crate::dsl::token::{Keyword, Token, TokenKind};

/// Parses `tokens` as a single expression (an `or`-level boolean expression),
/// requiring the whole token stream to be consumed up to the trailing
/// [`TokenKind::Eof`].
pub fn parse_expr(tokens: &[Token]) -> Result<Expr, ParseError> {
    let mut parser = Parser::new(tokens);
    let expr = parser.parse_or()?;
    parser.expect_eof()?;
    Ok(expr)
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(tokens: &'a [Token]) -> Self {
        Self { tokens, pos: 0 }
    }

    fn peek(&self) -> &Token {
        &self.tokens[self.pos]
    }

    fn advance(&mut self) -> &Token {
        let token = &self.tokens[self.pos];
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        token
    }

    fn expect_eof(&self) -> Result<(), ParseError> {
        if self.peek().kind == TokenKind::Eof {
            Ok(())
        } else {
            Err(ParseError::UnexpectedToken {
                expected: "end of input".to_string(),
                found: describe(&self.peek().kind),
                span: self.peek().span,
            })
        }
    }

    /// `or`: lowest precedence, left-associative.
    fn parse_or(&mut self) -> Result<Expr, ParseError> {
        let mut lhs = self.parse_and()?;
        while self.peek().kind == TokenKind::Keyword(Keyword::Or) {
            self.advance();
            let rhs = self.parse_and()?;
            lhs = Expr::Binary {
                op: BinaryOp::Or,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    /// `and`: binds tighter than `or`, left-associative.
    fn parse_and(&mut self) -> Result<Expr, ParseError> {
        let mut lhs = self.parse_primary()?;
        while self.peek().kind == TokenKind::Keyword(Keyword::And) {
            self.advance();
            let rhs = self.parse_primary()?;
            lhs = Expr::Binary {
                op: BinaryOp::And,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    /// The innermost level parsed so far: literals, a single-segment field
    /// (dotted paths arrive in a later subphase), and parenthesized groups.
    fn parse_primary(&mut self) -> Result<Expr, ParseError> {
        let token = self.peek().clone();
        match token.kind {
            TokenKind::Int(v) => {
                self.advance();
                Ok(Expr::Literal(Literal::Int(v)))
            }
            TokenKind::DateLit(d) => {
                self.advance();
                Ok(Expr::Literal(Literal::Date(d)))
            }
            TokenKind::Str(s) => {
                self.advance();
                Ok(Expr::Literal(Literal::Str(s)))
            }
            TokenKind::Ident(name) => {
                self.advance();
                Ok(Expr::Field(vec![name]))
            }
            TokenKind::LParen => {
                self.advance();
                let inner = self.parse_or()?;
                self.expect(TokenKind::RParen, "')'")?;
                Ok(Expr::Group(Box::new(inner)))
            }
            other => Err(ParseError::UnexpectedToken {
                expected: "an expression".to_string(),
                found: describe(&other),
                span: token.span,
            }),
        }
    }

    fn expect(&mut self, kind: TokenKind, description: &str) -> Result<(), ParseError> {
        if self.peek().kind == kind {
            self.advance();
            Ok(())
        } else {
            Err(ParseError::UnexpectedToken {
                expected: description.to_string(),
                found: describe(&self.peek().kind),
                span: self.peek().span,
            })
        }
    }
}

fn describe(kind: &TokenKind) -> String {
    match kind {
        TokenKind::Ident(s) => format!("identifier {s:?}"),
        TokenKind::Keyword(_) => "keyword".to_string(),
        TokenKind::Int(v) => format!("integer {v}"),
        TokenKind::DateLit(d) => format!("date {d}"),
        TokenKind::Str(s) => format!("string {s:?}"),
        TokenKind::Eof => "end of input".to_string(),
        _ => format!("{kind:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsl::lexer::tokenize;

    fn parse(source: &str) -> Expr {
        let tokens = tokenize(source).unwrap();
        parse_expr(&tokens).unwrap()
    }

    #[test]
    fn and_binds_tighter_than_or() {
        // "a or b and c" must parse as "a or (b and c)", not "(a or b) and c".
        let expr = parse("a or b and c");
        match expr {
            Expr::Binary {
                op: BinaryOp::Or,
                lhs,
                rhs,
            } => {
                assert_eq!(*lhs, Expr::Field(vec!["a".into()]));
                assert!(matches!(
                    *rhs,
                    Expr::Binary {
                        op: BinaryOp::And,
                        ..
                    }
                ));
            }
            other => panic!("expected top-level Or, got {other:?}"),
        }
    }

    #[test]
    fn or_is_left_associative() {
        // "a or b or c" parses as "(a or b) or c".
        let expr = parse("a or b or c");
        match expr {
            Expr::Binary {
                op: BinaryOp::Or,
                lhs,
                rhs,
            } => {
                assert!(matches!(
                    *lhs,
                    Expr::Binary {
                        op: BinaryOp::Or,
                        ..
                    }
                ));
                assert_eq!(*rhs, Expr::Field(vec!["c".into()]));
            }
            other => panic!("expected top-level Or, got {other:?}"),
        }
    }

    #[test]
    fn and_is_left_associative() {
        let expr = parse("a and b and c");
        match expr {
            Expr::Binary {
                op: BinaryOp::And,
                lhs,
                rhs,
            } => {
                assert!(matches!(
                    *lhs,
                    Expr::Binary {
                        op: BinaryOp::And,
                        ..
                    }
                ));
                assert_eq!(*rhs, Expr::Field(vec!["c".into()]));
            }
            other => panic!("expected top-level And, got {other:?}"),
        }
    }

    #[test]
    fn parentheses_override_precedence() {
        // "(a or b) and c" must keep the Or grouped as the left operand.
        let expr = parse("(a or b) and c");
        match expr {
            Expr::Binary {
                op: BinaryOp::And,
                lhs,
                rhs,
            } => {
                assert!(matches!(*lhs, Expr::Group(_)));
                assert_eq!(*rhs, Expr::Field(vec!["c".into()]));
            }
            other => panic!("expected top-level And, got {other:?}"),
        }
    }
}
