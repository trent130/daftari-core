# Reporting DSL - lexical grammar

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
| operators | `==` `!=` `<` `>` `<=` `>=` | Two-character operators are always checked before their one-character prefix - `<=` never lexes as `<` then an error |
| punctuation | `(` `)` `[` `]` `,` `.` | |
| `Eof` | - | Always the last token in a successful tokenization |

## The date/int boundary

A digit run is a date literal only if it is **exactly** four digits
immediately followed by `-`, then more digits, `-`, then more digits - i.e.
the whole thing has the shape `YYYY-MM-DD`. A bare four-digit number like
`2024` with nothing following it is a plain `Int`. Text matching the shape is
validated as a real calendar date via the same `Date::parse` the rest of the
codebase uses, so `2024-02-30` is a lex error, not a token that fails
somewhere later.

## Errors

`LexError` carries a [`Span`](../crates/daftari-report/src/dsl/token.rs) -
byte offsets, half-open like a slice index - pointing at exactly the source
text responsible:

- `MalformedDate` - text shaped like a date named a day that doesn't exist.
- `IntegerOutOfRange` - a digit run does not fit in signed 128-bit integer semantics.
- `UnterminatedString` - a `"` was never closed before the input ended.
- `UnexpectedChar` - a character starts no recognised token at all (a lone
  `=` or `!` not followed by `=`, for instance, or any symbol outside the
  grammar).

`line_col(source, offset)` turns a byte offset into a 1-based `(line,
column)` pair on demand, for error messages - it is computed by scanning the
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
| 3 | `not` (prefix) | - |
| 4 | `==` `!=` `<` `>` `<=` `>=` `in` | non-chaining |
| 5 (tightest) | literals, field access, calls, `(...)` | - |

**The `not`-vs-comparison interaction is the one precedence rule worth
stating explicitly:** `not` binds *looser* than comparison but *tighter*
than `and`/`or`. `not a == b` parses as `not (a == b)` - `not` wraps the
whole comparison - while `not a and b` parses as `(not a) and b` - `not`
grabs only its immediate operand, leaving `and` to combine the two sides.
Both read the way a person would expect from the English, which is the
actual reason for putting `not` at this specific level rather than, say,
tighter than comparison.

Comparison operators are **non-chaining**: `a == b == c` is not valid
grammar (there is no well-defined meaning for chained comparison in this
DSL, unlike some languages that chain them as an implicit `and`).

`in [...]` is one grammar production regardless of how many elements the
bracketed list holds. A two-element list is evaluated as an inclusive range;
any other count is evaluated as set membership - that decision happens
during evaluation, not parsing, since it depends on the elements' types.
Parsing never validates that a two-element range is in low-to-high order; a
"reversed" range parses successfully and is only a question for evaluation,
if at all.

Every parse error is a single `ParseError::UnexpectedToken`, carrying a
human-readable `expected` description, what was actually `found`, and the
exact `Span` of the offending token - see the runnable example on
`parse_query`'s own doc comment
(`crates/daftari-report/src/dsl/parser.rs`), and
`crates/daftari-report/tests/parse_samples.rs` for every sample query parsed
to a pinned golden AST.

## Evaluation semantics

**Value types.** Evaluation produces one of seven kinds: `Money`, `Int`,
`Date`, `Str`, `Bool`, `Account` (a reference to an account by id), and
`Null`. `Null` is a genuine value an unset optional field evaluates to (an
account with no parent, or no fixed currency) - field access itself never
fails just because the field happens to be unset.

**The null comparison rule, stated once, authoritative:** a comparison where
either side is `Null` always evaluates to `false` - for *every* comparison
operator, including `==` and `!=`. `null == null` is `false`, not `true`.
This is a deliberate simplification of three-valued logic: rather than SQL's
more elaborate `NULL` propagation rules, this DSL picks the single rule that
keeps `where` predicates conservative - a predicate touching a missing value
never matches, regardless of which comparison operator was used, rather than
sometimes matching depending on the operator. A predicate over an account
whose relevant field is `Null` simply filters that account out.

**Range inclusivity, stated once, authoritative:** `in [low, high]` (exactly
two elements) is an inclusive range - both `low` and `high` themselves match,
matching the boundary convention used everywhere else in this codebase
(dates, periods, balance windows). This must match what the parser already
records: the parser makes no distinction based on arity at parse time (see
the parser docs above), so the inclusive-both-ends behavior lives entirely
in evaluation. A range written backwards (`[high, low]`, which the parser
accepts without complaint) is still evaluated as the range a reader would
expect - the two bounds are sorted before the containment check, so a
backwards range doesn't silently match nothing. Any arity other than two is
evaluated as set membership: `true` if the value equals *any* one of the
listed elements exactly (via the same equality `==` uses, so a `Null` value
never matches any set, per the null rule above).

**Cross-type comparisons are always an error**, never a coercion - comparing
`Money` to `Int`, or two `Money` values in different currencies, is
`EvalError::TypeMismatch`. There is no implicit numeric promotion anywhere in
this DSL.

**`and`/`or` short-circuit.** A `false` left-hand side of `and` (or a `true`
left-hand side of `or`) means the right-hand side is never evaluated at
all - including never surfacing whatever error it might otherwise have
produced (an unknown field, a type mismatch). `not` requires a boolean
operand; applying it to anything else is `EvalError::NotBoolean`.

See the runnable example on `eval`'s own doc comment
(`crates/daftari-report/src/dsl/eval.rs`) for both the null rule and range
inclusivity demonstrated together, and
`crates/daftari-report/tests/eval_errors.rs` for every `EvalError` variant
reached through a real evaluation rather than constructed by hand.

## Aggregation and group-by

Four aggregate functions are recognised: `sum`, `net`, `balance`, and
`count`. All four operate over a **filtered set of accounts** (the `where`
predicate, or every account in the chart if there is none) - this DSL
aggregates per-account, not per-posting or per-entry.

**`sum` vs `net`, the one distinction worth remembering:** `sum` totals each
account's **raw** balance (Σ debits − Σ credits, unsigned by account type);
`net` totals the **normal-signed** balance (the same figure
`ReportContext::balance` and a balance sheet would show). The two agree for
every ordinary account, and differ by construction for a **contra** account:
a contra-asset sitting net-credit reads negative under `sum` but positive
under `net`. Use `net` (or `balance`, which shares `net`'s semantics) when
contra accounts might be in the aggregated set and the correctly-signed
total matters; use `sum` for raw magnitudes regardless of type. `count`
simply counts accounts and never touches a balance or a currency.

Supported signatures are `sum(balance)`, `net()` (or `net(balance)`),
`balance()`, and `count()` (with `count(account)` and the historical
`count(entry)` spelling accepted as row-count markers). Arguments are validated;
extra expressions or other fields return `AggregateError::InvalidAggregateArguments`
instead of being silently ignored.

**Mixed currencies are rejected, never silently combined.** `sum` and `net`
error with `AggregateError::MixedCurrency` if the accounts being aggregated
together span more than one currency - there is no implicit conversion.
`group by account.currency` is the standard way to split a mixed-currency
set into buckets that are each internally consistent before aggregating.

**Grouping renders every value to a string key**, because `Value` has no
total order of its own (there's no meaningful way to order a `Str` against
an `Account` against `Null` in general) but every value renders
deterministically to a string, and strings sort naturally - so group order
is always ascending by rendered key, with no further configuration needed.
`Null` (an account with no parent, no fixed currency, …) renders to the
stable bucket `"(none)"` - grouping by `account.parent` never drops a root
account, it puts every one of them in the same `"(none)"` group.

**Empty results are explicit, never an error.** A `where` clause that
matches nothing produces, for an ungrouped query, one row whose aggregate is
the identity value for that kind (zero for `sum`/`net`/`balance`, zero for
`count`) - not an error, not a missing row. A *grouped* query with nothing
to group produces a `Report` with zero rows - an empty `Vec`, not a panic
and not a sentinel error either.

See the runnable example on `run_query`'s own doc comment
(`crates/daftari-report/src/dsl/report.rs`) for the complete pipeline -
tokenize, parse, filter, aggregate - in one place, and
`crates/daftari-report/tests/full_pipeline.rs` for grouped and
currency-bucketed queries run against a real ledger end to end.
