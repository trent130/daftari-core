use crate::dsl::token::{Keyword, Span, Token, TokenKind};

/// Scans `source` into a flat list of tokens, ending with a single
/// [`TokenKind::Eof`] token so the parser never has to special-case running
/// out of input. Whitespace between tokens is skipped and produces no token
/// of its own.
pub fn tokenize(source: &str) -> Vec<Token> {
    let mut lexer = Lexer::new(source);
    lexer.run()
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

    fn run(&mut self) -> Vec<Token> {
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
                    tokens.push(self.lex_int(start));
                }
                Some(_) => {
                    // Unrecognised bytes are skipped for now; later subphases
                    // (operators, literals, error reporting) will claim them.
                    // Consuming exactly one byte keeps this loop terminating
                    // without misinterpreting multi-byte UTF-8 sequences as
                    // several unknown characters.
                    let ch_len = self.peek_char_len();
                    self.pos += ch_len;
                }
            }
        }
        tokens
    }

    fn lex_int(&mut self, start: usize) -> Token {
        while let Some(c) = self.peek() {
            if c.is_ascii_digit() {
                self.pos += 1;
            } else {
                break;
            }
        }
        let text = &self.source[start..self.pos];
        // Leading zeros are accepted and simply don't affect the parsed
        // value ("007" lexes the same as "7") — there is no octal-literal
        // ambiguity in this grammar, so there is nothing to warn about.
        let value: i128 = text.parse().expect("digit-only text always parses as i128");
        Token::new(TokenKind::Int(value), Span::new(start, self.pos))
    }

    fn peek(&self) -> Option<char> {
        self.source[self.pos..].chars().next()
    }

    fn peek_char_len(&self) -> usize {
        self.peek().map_or(1, |c| c.len_utf8())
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
        tokenize(source).into_iter().map(|t| t.kind).collect()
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
        let tokens = tokenize("account type");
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
    fn an_int_span_covers_exactly_its_digits() {
        let tokens = tokenize("42");
        assert_eq!(tokens[0].span, Span::new(0, 2));
    }
}
