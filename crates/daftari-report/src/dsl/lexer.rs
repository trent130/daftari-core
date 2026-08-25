use daftari_core::Date;

use crate::dsl::error::LexError;
use crate::dsl::token::{Keyword, Span, Token, TokenKind};

/// Scans `source` into a flat list of tokens, ending with a single
/// [`TokenKind::Eof`] token so the parser never has to special-case running
/// out of input. Whitespace between tokens is skipped and produces no token
/// of its own. Errors at the first malformed construct, with a span pointing
/// at the offending source text.
///
/// ```
/// use daftari_report::{tokenize, TokenKind};
///
/// let tokens = tokenize(r#"account.type == "expense""#).unwrap();
/// let kinds: Vec<TokenKind> = tokens.into_iter().map(|t| t.kind).collect();
/// assert_eq!(
///     kinds,
///     vec![
///         TokenKind::Ident("account".into()),
///         TokenKind::Dot,
///         TokenKind::Ident("type".into()),
///         TokenKind::EqEq,
///         TokenKind::Str("expense".into()),
///         TokenKind::Eof,
///     ]
/// );
/// ```
pub fn tokenize(source: &str) -> Result<Vec<Token>, LexError> {
    let mut lexer = Lexer::new(source);
    lexer.run()
}

/// Computes the 1-based `(line, column)` of a byte offset into `source`.
/// Lines are separated by `\n`; column counts characters (not bytes) since
/// the start of the line, so multi-byte UTF-8 is measured correctly.
///
/// This is computed on demand from a byte offset rather than tracked
/// per-token: `Span` already carries exact byte offsets, which are enough to
/// recover line/column for an error message without every token paying the
/// cost of tracking it during the hot lexing loop.
pub fn line_col(source: &str, offset: usize) -> (usize, usize) {
    let mut line = 1;
    let mut col = 1;
    for c in source[..offset.min(source.len())].chars() {
        if c == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}

struct Lexer<'a> {
    source: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Lexer<'a> {
    fn new(source: &'a str) -> Self {
        Self {
            source,
            bytes: source.as_bytes(),
            pos: 0,
        }
    }

    fn run(&mut self) -> Result<Vec<Token>, LexError> {
        let mut tokens = Vec::new();
        loop {
            self.skip_whitespace();
            let start = self.pos;
            match self.peek() {
                None => {
                    tokens.push(Token::new(TokenKind::Eof, Span::new(start, start)));
                    break;
                }
                Some(c) if is_ident_start(c) => {
                    tokens.push(self.lex_ident(start));
                }
                Some(c) if c.is_ascii_digit() => {
                    tokens.push(self.lex_number_or_date(start)?);
                }
                Some('"') => {
                    tokens.push(self.lex_string(start)?);
                }
                Some(_) => {
                    if let Some(token) = self.try_lex_operator(start) {
                        tokens.push(token);
                        continue;
                    }
                    // Nothing recognised this character: not an identifier
                    // start, digit, quote, or operator/punctuation. Error at
                    // exactly this one character rather than skipping it
                    // silently or consuming the rest of the input guessing.
                    let found = self.peek().expect("Some(_) guard guarantees a char here");
                    let span = Span::new(start, start + found.len_utf8());
                    return Err(LexError::UnexpectedChar { found, span });
                }
            }
        }
        Ok(tokens)
    }

    fn lex_number_or_date(&mut self, start: usize) -> Result<Token, LexError> {
        let first_run_len = self.consume_digits();
        // A date literal is recognised only by its exact shape: a 4-digit
        // run immediately followed by '-', a digit run, '-', and a digit
        // run. Anything else with digits and no such follow-up is a plain
        // integer - a lone digit run is never ambiguous with a date, since a
        // date always has two internal hyphens.
        if first_run_len == 4 && self.peek() == Some('-') {
            return self.lex_date(start);
        }
        let text = &self.source[start..self.pos];
        // Leading zeros are accepted and simply don't affect the parsed
        // value ("007" lexes the same as "7") - there is no octal-literal
        // ambiguity in this grammar, so there is nothing to warn about.
        let span = Span::new(start, self.pos);
        let value: i128 = text
            .parse()
            .map_err(|_| LexError::IntegerOutOfRange { span })?;
        Ok(Token::new(TokenKind::Int(value), span))
    }

    /// Consumes a `-MM-DD` continuation after a 4-digit year already consumed
    /// up to `self.pos`, then validates the whole `YYYY-MM-DD` span as a real
    /// calendar date via [`Date::parse`].
    fn lex_date(&mut self, start: usize) -> Result<Token, LexError> {
        self.pos += 1; // the '-' after the year
        self.consume_digits();
        if self.peek() == Some('-') {
            self.pos += 1;
            self.consume_digits();
        }
        let span = Span::new(start, self.pos);
        let text = &self.source[start..self.pos];
        Date::parse(text)
            .map(|date| Token::new(TokenKind::DateLit(date), span))
            .map_err(|e| LexError::MalformedDate {
                span,
                reason: e.to_string(),
            })
    }

    /// Attempts to lex a single operator or punctuation token at the current
    /// position. Two-character operators (`==`, `!=`, `<=`, `>=`) are
    /// checked before falling back to a one-character token, so `<=` never
    /// lexes as `<` followed by an unrecognised `=`. Returns `None` (leaving
    /// the position unchanged) for a character that starts no valid
    /// operator - a lone `=` or `!` not followed by `=`, for instance -
    /// rather than panicking or guessing.
    fn try_lex_operator(&mut self, start: usize) -> Option<Token> {
        let two_char = self.source[self.pos..].chars().take(2).collect::<String>();
        let (kind, len) = match two_char.as_str() {
            "==" => (TokenKind::EqEq, 2),
            "!=" => (TokenKind::NotEq, 2),
            "<=" => (TokenKind::LtEq, 2),
            ">=" => (TokenKind::GtEq, 2),
            _ => match self.peek() {
                Some('<') => (TokenKind::Lt, 1),
                Some('>') => (TokenKind::Gt, 1),
                Some('(') => (TokenKind::LParen, 1),
                Some(')') => (TokenKind::RParen, 1),
                Some('[') => (TokenKind::LBracket, 1),
                Some(']') => (TokenKind::RBracket, 1),
                Some(',') => (TokenKind::Comma, 1),
                Some('.') => (TokenKind::Dot, 1),
                _ => return None,
            },
        };
        self.pos += len;
        Some(Token::new(kind, Span::new(start, self.pos)))
    }

    /// at `start`), resolving `\"` and `\\` escapes. Errors with
    /// [`LexError::UnterminatedString`] if the input ends before a closing
    /// quote is found.
    fn lex_string(&mut self, start: usize) -> Result<Token, LexError> {
        self.pos += 1; // opening quote
        let mut value = String::new();
        loop {
            match self.peek() {
                None => {
                    return Err(LexError::UnterminatedString {
                        span: Span::new(start, self.pos),
                    });
                }
                Some('"') => {
                    self.pos += 1;
                    break;
                }
                Some('\\') => {
                    self.pos += 1;
                    match self.peek() {
                        Some('"') => {
                            value.push('"');
                            self.pos += 1;
                        }
                        Some('\\') => {
                            value.push('\\');
                            self.pos += 1;
                        }
                        Some(other) => {
                            // An unrecognised escape keeps the backslash and
                            // the following character literally, rather than
                            // erroring - the grammar only defines two
                            // escapes, and treating anything else literally
                            // is simpler than growing an escape table for
                            // characters this DSL has no use for yet.
                            value.push('\\');
                            value.push(other);
                            self.pos += other.len_utf8();
                        }
                        None => {
                            return Err(LexError::UnterminatedString {
                                span: Span::new(start, self.pos),
                            });
                        }
                    }
                }
                Some(c) => {
                    value.push(c);
                    self.pos += c.len_utf8();
                }
            }
        }
        Ok(Token::new(
            TokenKind::Str(value),
            Span::new(start, self.pos),
        ))
    }

    /// returning how many were consumed.
    fn consume_digits(&mut self) -> usize {
        let start = self.pos;
        while let Some(c) = self.peek() {
            if c.is_ascii_digit() {
                self.pos += 1;
            } else {
                break;
            }
        }
        self.pos - start
    }

    fn peek(&self) -> Option<char> {
        self.source[self.pos..].chars().next()
    }

    fn skip_whitespace(&mut self) {
        while let Some(c) = self.peek() {
            if c.is_whitespace() {
                self.pos += c.len_utf8();
            } else {
                break;
            }
        }
    }

    fn lex_ident(&mut self, start: usize) -> Token {
        while let Some(c) = self.peek() {
            if is_ident_continue(c) {
                self.pos += c.len_utf8();
            } else {
                break;
            }
        }
        let text = &self.bytes[start..self.pos];
        let text = std::str::from_utf8(text).expect("ident bytes are valid utf8 by construction");
        let kind = match text {
            "where" => TokenKind::Keyword(Keyword::Where),
            "group" => TokenKind::Keyword(Keyword::Group),
            "by" => TokenKind::Keyword(Keyword::By),
            "and" => TokenKind::Keyword(Keyword::And),
            "or" => TokenKind::Keyword(Keyword::Or),
            "not" => TokenKind::Keyword(Keyword::Not),
            "in" => TokenKind::Keyword(Keyword::In),
            _ => TokenKind::Ident(text.to_string()),
        };
        Token::new(kind, Span::new(start, self.pos))
    }
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_ident_continue(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(source: &str) -> Vec<TokenKind> {
        tokenize(source)
            .unwrap()
            .into_iter()
            .map(|t| t.kind)
            .collect()
    }

    #[test]
    fn a_plain_identifier_lexes_as_ident() {
        assert_eq!(
            kinds("account"),
            vec![TokenKind::Ident("account".into()), TokenKind::Eof]
        );
    }

    #[test]
    fn recognised_keywords_lex_distinctly_from_identifiers() {
        assert_eq!(
            kinds("where"),
            vec![TokenKind::Keyword(Keyword::Where), TokenKind::Eof]
        );
        assert_eq!(
            kinds("group by"),
            vec![
                TokenKind::Keyword(Keyword::Group),
                TokenKind::Keyword(Keyword::By),
                TokenKind::Eof
            ]
        );
    }

    #[test]
    fn keyword_matching_is_case_sensitive() {
        // "Where" is not the keyword "where"; it's a plain identifier.
        assert_eq!(
            kinds("Where"),
            vec![TokenKind::Ident("Where".into()), TokenKind::Eof]
        );
    }

    #[test]
    fn identifiers_can_contain_underscores_and_digits_after_the_first_char() {
        assert_eq!(
            kinds("account_2"),
            vec![TokenKind::Ident("account_2".into()), TokenKind::Eof]
        );
    }

    #[test]
    fn every_token_stream_ends_with_eof() {
        let tokens = tokenize("account type").unwrap();
        assert_eq!(tokens.last().unwrap().kind, TokenKind::Eof);
    }

    #[test]
    fn zero_lexes_as_int_zero() {
        assert_eq!(kinds("0"), vec![TokenKind::Int(0), TokenKind::Eof]);
    }

    #[test]
    fn a_multi_digit_number_lexes_as_one_token() {
        assert_eq!(kinds("12345"), vec![TokenKind::Int(12_345), TokenKind::Eof]);
    }

    #[test]
    fn leading_zeros_are_accepted_and_do_not_change_the_value() {
        assert_eq!(kinds("007"), vec![TokenKind::Int(7), TokenKind::Eof]);
    }

    #[test]
    fn an_integer_outside_i128_is_a_lex_error() {
        let source = "99999999999999999999999999999999999999999999999999";
        assert_eq!(
            tokenize(source),
            Err(LexError::IntegerOutOfRange {
                span: Span::new(0, source.len()),
            })
        );
    }

    #[test]
    fn an_int_span_covers_exactly_its_digits() {
        let tokens = tokenize("42").unwrap();
        assert_eq!(tokens[0].span, Span::new(0, 2));
    }

    #[test]
    fn a_valid_date_literal_lexes_to_a_date_token() {
        assert_eq!(
            kinds("2024-06-15"),
            vec![
                TokenKind::DateLit(Date::new(2024, 6, 15).unwrap()),
                TokenKind::Eof
            ]
        );
    }

    #[test]
    fn a_date_with_a_nonexistent_day_errors_with_a_span() {
        let err = tokenize("2024-02-30").unwrap_err();
        assert!(matches!(err, LexError::MalformedDate { span, .. } if span == Span::new(0, 10)));
    }

    #[test]
    fn a_bare_four_digit_number_is_still_a_plain_int() {
        // No trailing '-', so this must not be mistaken for a date attempt.
        assert_eq!(kinds("2024"), vec![TokenKind::Int(2024), TokenKind::Eof]);
    }

    #[test]
    fn a_simple_string_literal_lexes_with_quotes_stripped() {
        assert_eq!(
            kinds(r#""hello""#),
            vec![TokenKind::Str("hello".into()), TokenKind::Eof]
        );
    }

    #[test]
    fn an_escaped_quote_is_resolved_to_a_literal_quote() {
        assert_eq!(
            kinds(r#""say \"hi\"""#),
            vec![TokenKind::Str("say \"hi\"".into()), TokenKind::Eof]
        );
    }

    #[test]
    fn an_escaped_backslash_is_resolved_to_a_literal_backslash() {
        assert_eq!(
            kinds(r#""back\\slash""#),
            vec![TokenKind::Str("back\\slash".into()), TokenKind::Eof]
        );
    }

    #[test]
    fn an_unterminated_string_errors_with_a_span() {
        let err = tokenize(r#""never closed"#).unwrap_err();
        assert_eq!(
            err,
            LexError::UnterminatedString {
                span: Span::new(0, 13)
            }
        );
    }

    #[test]
    fn two_character_operators_are_recognised_as_one_token() {
        assert_eq!(
            kinds("== != <= >="),
            vec![
                TokenKind::EqEq,
                TokenKind::NotEq,
                TokenKind::LtEq,
                TokenKind::GtEq,
                TokenKind::Eof,
            ]
        );
    }

    #[test]
    fn two_char_operators_are_checked_before_their_one_char_prefix() {
        // "<=" must not lex as Lt followed by an unrecognised '='.
        assert_eq!(kinds("<="), vec![TokenKind::LtEq, TokenKind::Eof]);
        // But a lone '<' still lexes as Lt on its own.
        assert_eq!(kinds("<"), vec![TokenKind::Lt, TokenKind::Eof]);
    }

    #[test]
    fn single_character_punctuation_lexes_correctly() {
        assert_eq!(
            kinds("(a, b)"),
            vec![
                TokenKind::LParen,
                TokenKind::Ident("a".into()),
                TokenKind::Comma,
                TokenKind::Ident("b".into()),
                TokenKind::RParen,
                TokenKind::Eof,
            ]
        );
    }

    #[test]
    fn brackets_and_dot_lex_correctly() {
        assert_eq!(
            kinds("account.type in [1, 2]"),
            vec![
                TokenKind::Ident("account".into()),
                TokenKind::Dot,
                TokenKind::Ident("type".into()),
                TokenKind::Keyword(Keyword::In),
                TokenKind::LBracket,
                TokenKind::Int(1),
                TokenKind::Comma,
                TokenKind::Int(2),
                TokenKind::RBracket,
                TokenKind::Eof,
            ]
        );
    }

    #[test]
    fn line_col_at_the_very_start_is_one_one() {
        assert_eq!(line_col("account", 0), (1, 1));
    }

    #[test]
    fn line_col_advances_by_column_within_the_first_line() {
        assert_eq!(line_col("abc def", 4), (1, 5));
    }

    #[test]
    fn line_col_resets_column_after_each_newline() {
        let source = "line one\nline two\nline three";
        // Offset 9 is the 'l' at the start of "line two".
        assert_eq!(line_col(source, 9), (2, 1));
        // Offset 14 is five characters into "line two".
        assert_eq!(line_col(source, 14), (2, 6));
        // Offset 18 is the start of "line three".
        assert_eq!(line_col(source, 18), (3, 1));
    }

    #[test]
    fn tokens_after_a_newline_report_the_correct_line_via_their_span() {
        let source = "where\naccount";
        let tokens = tokenize(source).unwrap();
        // tokens[1] is "account" on the second line.
        let (line, col) = line_col(source, tokens[1].span.start);
        assert_eq!((line, col), (2, 1));
    }

    #[test]
    fn a_stray_unrecognised_character_errors_at_its_own_span() {
        let err = tokenize("account @ 5").unwrap_err();
        assert_eq!(
            err,
            LexError::UnexpectedChar {
                found: '@',
                span: Span::new(8, 9),
            }
        );
    }

    #[test]
    fn a_lone_equals_sign_is_an_unexpected_character_not_a_silent_skip() {
        // A single '=' starts no valid operator ("==" is the only one).
        let err = tokenize("x = 5").unwrap_err();
        assert_eq!(
            err,
            LexError::UnexpectedChar {
                found: '=',
                span: Span::new(2, 3),
            }
        );
    }

    #[test]
    fn a_stray_multibyte_character_reports_the_whole_character_span() {
        // '€' is 3 bytes in UTF-8; the span must cover all of them, not just
        // the first byte.
        let err = tokenize("price €").unwrap_err();
        assert_eq!(
            err,
            LexError::UnexpectedChar {
                found: '€',
                span: Span::new(6, 9),
            }
        );
    }
}
