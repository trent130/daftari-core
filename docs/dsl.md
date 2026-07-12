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

## Grammar and precedence

```
query      := aggregate (WHERE expr)? (GROUP BY field_path)?
aggregate  := IDENT '(' (expr (',' expr)*)? ')'
expr       := or_expr
or_expr    := and_expr ('or' and_expr)*
and_expr   := not_expr ('and' not_expr)*
not_expr   := 'not' not_expr | comparison
comparison := primary (comp_op primary | 'in' range)?
comp_op    := '==' | '!=' | '<' | '>' | '<=' | '>='
range      := '[' expr (',' expr)* ']'
primary    := literal | field_path | call | '(' expr ')'
field_path := IDENT ('.' IDENT)*
call       := IDENT '(' (expr (',' expr)*)? ')'
literal    := INT | DATE | STRING
```

Precedence, loosest to tightest:

| Level | Operator | Associativity |
|---|---|---|
| 1 (loosest) | `or` | left |
| 2 | `and` | left |
| 3 | `not` (prefix) | — |
| 4 | `==` `!=` `<` `>` `<=` `>=` `in` | non-chaining |
| 5 (tightest) | literals, field access, calls, `(...)` | — |

**The `not`-vs-comparison interaction is the one precedence rule worth
stating explicitly:** `not` binds *looser* than comparison but *tighter*
than `and`/`or`. `not a == b` parses as `not (a == b)` — `not` wraps the
whole comparison — while `not a and b` parses as `(not a) and b` — `not`
grabs only its immediate operand, leaving `and` to combine the two sides.
Both read the way a person would expect from the English, which is the
actual reason for putting `not` at this specific level rather than, say,
tighter than comparison.

Comparison operators are **non-chaining**: `a == b == c` is not valid
grammar (there is no well-defined meaning for chained comparison in this
DSL, unlike some languages that chain them as an implicit `and`).

`in [...]` is one grammar production regardless of how many elements the
bracketed list holds. A two-element list is evaluated as an inclusive range;
any other count is evaluated as set membership — that decision happens
during evaluation, not parsing, since it depends on the elements' types.
Parsing never validates that a two-element range is in low-to-high order; a
"reversed" range parses successfully and is only a question for evaluation,
if at all.

Every parse error is a single `ParseError::UnexpectedToken`, carrying a
human-readable `expected` description, what was actually `found`, and the
exact `Span` of the offending token — see the runnable example on
`parse_query`'s own doc comment
(`crates/daftari-report/src/dsl/parser.rs`), and
`crates/daftari-report/tests/parse_samples.rs` for every sample query parsed
to a pinned golden AST.
