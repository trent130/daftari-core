# Reporting DSL — lexical grammar

The DSL reads queries like:

```
sum(balance) where account.type == "expense" group by account.parent
```

This document covers Phase 15's scope: turning source text into tokens.
Parsing and evaluation are documented separately as later phases land.

## Token kinds

| Kind | Examples | Notes |
|---|---|---|
| `Ident` | `account`, `balance`, `type_2` | ASCII letter or `_` to start, then letters/digits/`_` |
| `Keyword` | `where`, `group`, `by`, `and`, `or`, `not`, `in` | Case-sensitive; `Where` is an `Ident`, not a keyword |
| `Int` | `0`, `42`, `007` | Leading zeros accepted, parsed as the same value (`007` = `7`) |
| `DateLit` | `2024-06-15` | Exactly `YYYY-MM-DD`; validated as a real calendar date |
| `Str` | `"expense"`, `"say \"hi\""` | Double-quoted; `\"` and `\\` are the only escapes |
| operators | `==` `!=` `<` `>` `<=` `>=` | Two-character operators are always checked before their one-character prefix — `<=` never lexes as `<` then an error |
| punctuation | `(` `)` `[` `]` `,` `.` | |
| `Eof` | — | Always the last token in a successful tokenization |

## The date/int boundary

A digit run is a date literal only if it is **exactly** four digits
immediately followed by `-`, then more digits, `-`, then more digits — i.e.
the whole thing has the shape `YYYY-MM-DD`. A bare four-digit number like
`2024` with nothing following it is a plain `Int`. Text matching the shape is
validated as a real calendar date via the same `Date::parse` the rest of the
codebase uses, so `2024-02-30` is a lex error, not a token that fails
somewhere later.

## Errors

`LexError` carries a [`Span`](../crates/daftari-report/src/dsl/token.rs) —
byte offsets, half-open like a slice index — pointing at exactly the source
text responsible:

- `MalformedDate` — text shaped like a date named a day that doesn't exist.
- `UnterminatedString` — a `"` was never closed before the input ended.
- `UnexpectedChar` — a character starts no recognised token at all (a lone
  `=` or `!` not followed by `=`, for instance, or any symbol outside the
  grammar).

`line_col(source, offset)` turns a byte offset into a 1-based `(line,
column)` pair on demand, for error messages — it is computed by scanning the
source up to the offset rather than tracked per-token, since `Span` already
carries enough information to recover it without paying that cost during the
lexing hot loop itself.

See the runnable example on `tokenize`'s own doc comment
(`crates/daftari-report/src/dsl/lexer.rs`) for a complete worked
tokenization, and `fixtures/queries/` plus
`crates/daftari-report/tests/tokenize_samples.rs` for full realistic queries
tokenized end to end with pinned token counts.
