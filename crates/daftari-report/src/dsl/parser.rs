use crate::dsl::ast::{BinaryOp, Expr, Literal, Query, UnaryOp};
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

/// Parses `tokens` as a full report query: `<aggregate> [where <predicate>]
/// [group by <field>]`. The aggregate must be a function call
/// (`sum(balance)`, `count(entry)`, `balance()`, …); `where` and `group by`
/// are each optional, independently, but if present must appear in that
/// order.
///
/// ```
/// use daftari_report::{parse_query, tokenize, Expr};
///
/// let tokens = tokenize(r#"sum(balance) where account.type == "expense""#).unwrap();
/// let query = parse_query(&tokens).unwrap();
/// assert!(matches!(query.aggregate, Expr::Call { ref name, .. } if name == "sum"));
/// assert!(query.predicate.is_some());
/// assert!(query.group_by.is_none());
/// ```
pub fn parse_query(tokens: &[Token]) -> Result<Query, ParseError> {
    let mut parser = Parser::new(tokens);
    let first_token = parser.peek().clone();
    let aggregate = parser.parse_primary()?;
    if !matches!(aggregate, Expr::Call { .. }) {
        return Err(ParseError::UnexpectedToken {
            expected: "an aggregate function call".to_string(),
            found: describe(&first_token.kind),
            span: first_token.span,
        });
    }

    let predicate = if parser.peek().kind == TokenKind::Keyword(Keyword::Where) {
        parser.advance();
        Some(parser.parse_or()?)
    } else {
        None
    };

    let group_by = if parser.peek().kind == TokenKind::Keyword(Keyword::Group) {
        parser.advance();
        parser.expect(TokenKind::Keyword(Keyword::By), "'by' after 'group'")?;
        Some(parser.parse_field_path()?)
    } else {
        None
    };

    parser.expect_eof()?;
    Ok(Query {
        aggregate,
        predicate,
        group_by,
    })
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
        let mut lhs = self.parse_not()?;
        while self.peek().kind == TokenKind::Keyword(Keyword::And) {
            self.advance();
            let rhs = self.parse_not()?;
            lhs = Expr::Binary {
                op: BinaryOp::And,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    /// `not`: a prefix operator binding tighter than `and`/`or` but looser
    /// than comparison — `not a == b` parses as `not (a == b)`, since `not`
    /// recurses into `parse_not` (picking up a possible chain of `not not
    /// x`) which bottoms out at `parse_comparison`, consuming the whole
    /// comparison before `not` wraps it.
    fn parse_not(&mut self) -> Result<Expr, ParseError> {
        if self.peek().kind == TokenKind::Keyword(Keyword::Not) {
            self.advance();
            let operand = self.parse_not()?;
            return Ok(Expr::Unary {
                op: UnaryOp::Not,
                expr: Box::new(operand),
            });
        }
        self.parse_comparison()
    }

    /// Comparison operators: `==`, `!=`, `<`, `>`, `<=`, `>=`, `in`.
    /// Non-chaining — at most one comparison operator per level, since
    /// `a == b == c` has no well-defined meaning in this grammar.
    fn parse_comparison(&mut self) -> Result<Expr, ParseError> {
        let lhs = self.parse_primary()?;
        if self.peek().kind == TokenKind::Keyword(Keyword::In) {
            self.advance();
            let rhs = self.parse_range_literal()?;
            return Ok(Expr::Binary {
                op: BinaryOp::In,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            });
        }
        let op = match self.peek().kind {
            TokenKind::EqEq => BinaryOp::Eq,
            TokenKind::NotEq => BinaryOp::NotEq,
            TokenKind::Lt => BinaryOp::Lt,
            TokenKind::Gt => BinaryOp::Gt,
            TokenKind::LtEq => BinaryOp::LtEq,
            TokenKind::GtEq => BinaryOp::GtEq,
            _ => return Ok(lhs),
        };
        self.advance();
        let rhs = self.parse_primary()?;
        Ok(Expr::Binary {
            op,
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        })
    }

    /// Parses the bracketed list following `in`: `[expr (, expr)*]`, with at
    /// least one element required. Element order and count are recorded
    /// exactly as written — whether a two-element list means an inclusive
    /// range or a general list is an evaluation-time decision (see
    /// [`Expr::Range`]); the parser never reorders or validates bounds, so a
    /// "reversed" two-element range (`[high, low]`) parses successfully and
    /// is only caught, if at all, during evaluation.
    fn parse_range_literal(&mut self) -> Result<Expr, ParseError> {
        self.expect(TokenKind::LBracket, "'[' to start a list")?;
        let mut items = vec![self.parse_or()?];
        while self.peek().kind == TokenKind::Comma {
            self.advance();
            items.push(self.parse_or()?);
        }
        self.expect(TokenKind::RBracket, "']' to close the list")?;
        Ok(Expr::Range(items))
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
                if self.peek().kind == TokenKind::LParen {
                    return self.parse_call(name);
                }
                let mut path = vec![name];
                while self.peek().kind == TokenKind::Dot {
                    self.advance();
                    match self.peek().kind.clone() {
                        TokenKind::Ident(segment) => {
                            self.advance();
                            path.push(segment);
                        }
                        other => {
                            return Err(ParseError::UnexpectedToken {
                                expected: "a field name after '.'".to_string(),
                                found: describe(&other),
                                span: self.peek().span,
                            });
                        }
                    }
                }
                Ok(Expr::Field(path))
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

    /// Parses a function call's argument list, having already consumed the
    /// name and confirmed the next token is `(`. Supports zero or more
    /// comma-separated arguments (`sum(balance)` is one-arg; `balance()` and
    /// `net()` are typically zero-arg aggregate calls, though the grammar
    /// itself does not special-case which names take how many arguments —
    /// that validation belongs to evaluation).
    fn parse_call(&mut self, name: String) -> Result<Expr, ParseError> {
        self.advance(); // '('
        let mut args = Vec::new();
        if self.peek().kind != TokenKind::RParen {
            args.push(self.parse_or()?);
            while self.peek().kind == TokenKind::Comma {
                self.advance();
                args.push(self.parse_or()?);
            }
        }
        self.expect(TokenKind::RParen, "')' to close the argument list")?;
        Ok(Expr::Call { name, args })
    }

    /// Parses a dotted field path outside of expression context — used for
    /// `group by <field>`, which names a field directly rather than
    /// embedding it in a larger expression.
    fn parse_field_path(&mut self) -> Result<Vec<String>, ParseError> {
        let mut path = match self.peek().kind.clone() {
            TokenKind::Ident(name) => {
                self.advance();
                vec![name]
            }
            other => {
                return Err(ParseError::UnexpectedToken {
                    expected: "a field name".to_string(),
                    found: describe(&other),
                    span: self.peek().span,
                });
            }
        };
        while self.peek().kind == TokenKind::Dot {
            self.advance();
            match self.peek().kind.clone() {
                TokenKind::Ident(segment) => {
                    self.advance();
                    path.push(segment);
                }
                other => {
                    return Err(ParseError::UnexpectedToken {
                        expected: "a field name after '.'".to_string(),
                        found: describe(&other),
                        span: self.peek().span,
                    });
                }
            }
        }
        Ok(path)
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
    use crate::dsl::token::Span;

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

    #[test]
    fn a_simple_comparison_parses_as_binary() {
        let expr = parse("a == b");
        assert_eq!(
            expr,
            Expr::Binary {
                op: BinaryOp::Eq,
                lhs: Box::new(Expr::Field(vec!["a".into()])),
                rhs: Box::new(Expr::Field(vec!["b".into()])),
            }
        );
    }

    #[test]
    fn not_wraps_the_whole_comparison_not_just_the_left_operand() {
        // "not a == b" must parse as "not (a == b)", since not binds looser
        // than comparison.
        let expr = parse("not a == b");
        match expr {
            Expr::Unary {
                op: UnaryOp::Not,
                expr: inner,
            } => {
                assert_eq!(
                    *inner,
                    Expr::Binary {
                        op: BinaryOp::Eq,
                        lhs: Box::new(Expr::Field(vec!["a".into()])),
                        rhs: Box::new(Expr::Field(vec!["b".into()])),
                    }
                );
            }
            other => panic!("expected top-level Unary Not, got {other:?}"),
        }
    }

    #[test]
    fn not_binds_tighter_than_and() {
        // "not a and b" parses as "(not a) and b", since not binds tighter
        // than and.
        let expr = parse("not a and b");
        match expr {
            Expr::Binary {
                op: BinaryOp::And,
                lhs,
                rhs,
            } => {
                assert_eq!(
                    *lhs,
                    Expr::Unary {
                        op: UnaryOp::Not,
                        expr: Box::new(Expr::Field(vec!["a".into()])),
                    }
                );
                assert_eq!(*rhs, Expr::Field(vec!["b".into()]));
            }
            other => panic!("expected top-level And, got {other:?}"),
        }
    }

    #[test]
    fn double_not_is_permitted() {
        let expr = parse("not not a");
        assert_eq!(
            expr,
            Expr::Unary {
                op: UnaryOp::Not,
                expr: Box::new(Expr::Unary {
                    op: UnaryOp::Not,
                    expr: Box::new(Expr::Field(vec!["a".into()])),
                }),
            }
        );
    }

    #[test]
    fn a_two_segment_field_path_parses() {
        assert_eq!(
            parse("account.type"),
            Expr::Field(vec!["account".into(), "type".into()])
        );
    }

    #[test]
    fn a_deeply_nested_field_path_parses() {
        assert_eq!(
            parse("account.parent.parent.code"),
            Expr::Field(vec![
                "account".into(),
                "parent".into(),
                "parent".into(),
                "code".into()
            ])
        );
    }

    #[test]
    fn a_single_segment_field_still_parses_as_before() {
        assert_eq!(parse("date"), Expr::Field(vec!["date".into()]));
    }

    #[test]
    fn an_unknown_looking_field_name_still_parses_structurally() {
        // The parser has no concept of which field names are valid — that is
        // deferred entirely to evaluation. Any dotted identifier chain
        // parses, however meaningless the names.
        assert_eq!(
            parse("foo.bar.baz"),
            Expr::Field(vec!["foo".into(), "bar".into(), "baz".into()])
        );
    }

    #[test]
    fn a_dot_not_followed_by_an_identifier_is_a_parse_error() {
        let tokens = tokenize("account.").unwrap();
        assert!(parse_expr(&tokens).is_err());
    }

    #[test]
    fn a_one_arg_call_parses_with_its_argument() {
        assert_eq!(
            parse("sum(balance)"),
            Expr::Call {
                name: "sum".into(),
                args: vec![Expr::Field(vec!["balance".into()])],
            }
        );
    }

    #[test]
    fn a_zero_arg_call_parses_with_an_empty_argument_list() {
        assert_eq!(
            parse("balance()"),
            Expr::Call {
                name: "balance".into(),
                args: vec![],
            }
        );
        assert_eq!(
            parse("net()"),
            Expr::Call {
                name: "net".into(),
                args: vec![],
            }
        );
    }

    #[test]
    fn a_call_argument_can_itself_be_a_dotted_field() {
        assert_eq!(
            parse("count(account.code)"),
            Expr::Call {
                name: "count".into(),
                args: vec![Expr::Field(vec!["account".into(), "code".into()])],
            }
        );
    }

    #[test]
    fn a_call_missing_its_closing_paren_is_a_parse_error() {
        let tokens = tokenize("sum(balance").unwrap();
        assert!(parse_expr(&tokens).is_err());
    }

    #[test]
    fn a_bare_identifier_is_not_mistaken_for_a_call() {
        // No parens follow, so this is still a plain Field.
        assert_eq!(parse("balance"), Expr::Field(vec!["balance".into()]));
    }

    #[test]
    fn a_well_formed_in_list_parses_as_range() {
        assert_eq!(
            parse("account.code in [1000, 1010, 1020]"),
            Expr::Binary {
                op: BinaryOp::In,
                lhs: Box::new(Expr::Field(vec!["account".into(), "code".into()])),
                rhs: Box::new(Expr::Range(vec![
                    Expr::Literal(Literal::Int(1000)),
                    Expr::Literal(Literal::Int(1010)),
                    Expr::Literal(Literal::Int(1020)),
                ])),
            }
        );
    }

    #[test]
    fn a_two_element_date_range_parses_as_range() {
        let expr = parse("date in [2024-06-01, 2024-06-30]");
        match expr {
            Expr::Binary {
                op: BinaryOp::In,
                rhs,
                ..
            } => {
                assert!(matches!(*rhs, Expr::Range(bounds) if bounds.len() == 2));
            }
            other => panic!("expected top-level In binary, got {other:?}"),
        }
    }

    #[test]
    fn a_reversed_range_still_parses_validation_is_deferred() {
        // high before low: the parser records exactly what was written and
        // does not judge whether it makes sense as a range.
        let expr = parse("date in [2024-06-30, 2024-06-01]");
        assert!(matches!(
            expr,
            Expr::Binary {
                op: BinaryOp::In,
                ..
            }
        ));
    }

    #[test]
    fn a_missing_comma_in_a_list_is_a_parse_error() {
        let tokens = tokenize("x in [1 2]").unwrap();
        assert!(parse_expr(&tokens).is_err());
    }

    #[test]
    fn an_empty_list_is_a_parse_error() {
        // At least one element is required.
        let tokens = tokenize("x in []").unwrap();
        assert!(parse_expr(&tokens).is_err());
    }

    fn query(source: &str) -> Query {
        let tokens = tokenize(source).unwrap();
        parse_query(&tokens).unwrap()
    }

    #[test]
    fn a_full_query_parses_with_where_and_group_by() {
        let q = query(r#"sum(balance) where account.type == "expense" group by account.parent"#);
        assert!(matches!(q.aggregate, Expr::Call { ref name, .. } if name == "sum"));
        assert!(q.predicate.is_some());
        assert_eq!(
            q.group_by,
            Some(vec!["account".to_string(), "parent".to_string()])
        );
    }

    #[test]
    fn an_aggregate_only_query_has_no_predicate_or_group_by() {
        let q = query("count(entry)");
        assert!(matches!(q.aggregate, Expr::Call { ref name, .. } if name == "count"));
        assert!(q.predicate.is_none());
        assert!(q.group_by.is_none());
    }

    #[test]
    fn where_without_group_by_is_valid() {
        let q = query(r#"sum(balance) where account.type == "asset""#);
        assert!(q.predicate.is_some());
        assert!(q.group_by.is_none());
    }

    #[test]
    fn group_by_without_a_preceding_by_keyword_is_a_parse_error() {
        let tokens = tokenize("sum(balance) group account.parent").unwrap();
        assert!(parse_query(&tokens).is_err());
    }

    #[test]
    fn a_query_whose_aggregate_is_not_a_call_is_a_parse_error() {
        let tokens = tokenize("balance where account.type == \"asset\"").unwrap();
        assert!(parse_query(&tokens).is_err());
    }

    #[test]
    fn zero_arg_aggregates_parse_in_a_full_query() {
        let q = query(r#"balance() where account.code == "1010""#);
        assert!(
            matches!(q.aggregate, Expr::Call { ref name, ref args } if name == "balance" && args.is_empty())
        );
    }

    #[test]
    fn a_missing_closing_paren_points_at_the_offending_token() {
        // "sum(balance" with nothing after: the error should point at EOF,
        // where the parser ran out of input still expecting ')'.
        let tokens = tokenize("sum(balance").unwrap();
        let err = parse_expr(&tokens).unwrap_err();
        let ParseError::UnexpectedToken { span, expected, .. } = err;
        assert_eq!(span, Span::new(11, 11));
        assert!(expected.contains(')'));
    }

    #[test]
    fn a_missing_comma_points_at_the_unexpected_second_item() {
        let tokens = tokenize("x in [1 2]").unwrap();
        let err = parse_expr(&tokens).unwrap_err();
        let ParseError::UnexpectedToken { span, .. } = err;
        // "2" starts at byte 8 in "x in [1 2]".
        assert_eq!(span, Span::new(8, 9));
    }

    #[test]
    fn a_missing_by_keyword_points_at_what_followed_group() {
        let tokens = tokenize("sum(balance) group account.parent").unwrap();
        let err = parse_query(&tokens).unwrap_err();
        let ParseError::UnexpectedToken { span, expected, .. } = err;
        // "account" starts at byte 19.
        assert_eq!(span, Span::new(19, 26));
        assert!(expected.contains("by"));
    }

    #[test]
    fn a_dot_without_a_following_field_points_at_the_token_after_the_dot() {
        let tokens = tokenize("account. == 1").unwrap();
        let err = parse_expr(&tokens).unwrap_err();
        let ParseError::UnexpectedToken { span, .. } = err;
        // "==" starts at byte 9, right after "account.".
        assert_eq!(span, Span::new(9, 11));
    }
}
