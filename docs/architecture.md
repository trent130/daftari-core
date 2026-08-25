# Daftari architecture

Design notes for the ledger engine. Each section is added in the phase that
introduces the component it describes.

## Money model

Monetary amounts are exact: `Money` holds an `i128` count of the currency's minor
units and a `Currency` (three-letter code plus decimal exponent). There is no
floating-point representation of money anywhere in the workspace.

Invariants:

- **No implicit conversion.** Arithmetic between two `Money` values requires the
  same currency; a mismatch is an error (`MoneyError::CurrencyMismatch`), never a
  silent cast. Two zero amounts in different currencies are not equal.
- **Checked arithmetic.** Addition, subtraction, and scaling are checked against
  `i128` overflow and return `MoneyError::Overflow` instead of wrapping or
  panicking.
- **Explicit rounding.** Any operation that can produce a fractional minor unit
  takes a `Rounding` mode. `HalfEven` (banker's rounding) is the ledger default
  because it does not drift under repeated application; `HalfUp`, `Down`, and `Up`
  exist for interfaces that mandate them (tax rules, statement matching).
- **Exponent-aware text form.** `Display` renders minor units at the currency's
  exponent (`1500` KES minor units is `"15.00 KES"`; `1500` JPY is `"1500 JPY"`),
  and `Money::parse` accepts exactly that shape back, validating the code and the
  fraction width against the currency it is parsed for.
- **Integer wire form.** Serde carries `minor_units` as an integer. Floats are
  rejected on deserialisation, so a fixture cannot smuggle `15.5` into a ledger.

`round_div(numer, denom, mode)` is the single integer-division-with-rounding
primitive; every rounded operation in the workspace routes through it so rounding
behaviour is defined in exactly one place.

## FX conversion

Exchange rates are exact rationals (`Rate { num, den }`), normalised at
construction: reduced to lowest terms, sign on the numerator, denominator always
positive. Equality compares mathematical value, so `50/100 == 1/2`.

`convert(amount, rate, target, mode)` performs one exact rational multiplication
and one rounded division. The rate is quoted in major units; the minor-unit
exponent difference between source and target is folded into the fraction before
the single division, so exponent scaling never introduces a second rounding step.

`RateTable` resolves pairs in a fixed order: identity (`from == to` is `1/1`
without an entry), then the direct entry, then the inverse of the reverse entry.
`convert_via` adds a pivot fallback: when no pair rate resolves, the two leg rates
are composed exactly (`Rate::compose`) and the result is rounded once.

Two properties worth stating explicitly because they are easy to assume wrongly:

- **Round trips are lossy.** Converting out and back rounds twice; the drift is
  bounded by half a target minor unit (expressed in source minor units) plus half
  a source minor unit. For steep rates (KES→USD at 1/130) that bound is tens of
  source minor units, not one. `tests/fx_round_trip.rs` derives and asserts the
  bound rather than pretending the error is always ≤ 1.
- **Multi-hop is not associative with direct quotes.** A pivoted conversion uses
  the exact product of the leg rates, which is a genuinely different rate from an
  independently quoted direct pair. Pivoted and direct results agree only when the
  quotes themselves are consistent. Where both exist, the direct pair always wins.

## Accounts and sign conventions

Accounts belong to one of the five fundamental categories (asset, liability,
equity, revenue, expense). Each category has a *normal side*: assets and expenses
normally carry debit balances; liabilities, equity, and revenue normally carry
credit balances. A contra account (`is_contra`) offsets its own category -
accumulated depreciation against assets, sales returns against revenue - and
therefore reports the opposite normal side. All sign interpretation downstream
(balance presentation, report signs) derives from `Account::normal_side`, so the
convention is defined in exactly one place.

`ChartOfAccounts` enforces the structural invariants at mutation time:

- account codes are unique; ids are unique;
- a parent must already exist and must share the child's type, because rollups sum
  a subtree into its parent and that is only meaningful within one category;
- the hierarchy is acyclic - insertion cannot create a cycle (a new account is
  nobody's ancestor), so the check lives solely in `set_parent`, which walks from
  the proposed parent to the root;
- traversals (`children_of`, `descendants_of`) sort siblings by code, so every
  walk of the chart is deterministic regardless of insertion order.

Currency policy is per account: `currency: Some(c)` restricts the account to
postings in `c`; `currency: None` declares a multi-currency account that accepts
any denomination. Posting-time validation (Phase 4) consults
`Account::accepts_currency`.

Charts load from JSON fixtures (`fixtures/chart.json`) in array order, so a
fixture lists parents before children; loading re-runs the full invariant set
rather than trusting the file.

## Journal entries

A `JournalEntry` is the unit of recording: an identifier, an entry-level value
date, a narration, and two or more postings. Each `Posting` names an account, a
direction (debit or credit), a non-negative `Money` amount, and its own value
date. Sign lives in the direction, never in the amount - "reduce cash" is a
credit leg, not a negative debit - which keeps every downstream sum a plain
addition.

The double-entry invariant is enforced at construction, in one place
(`EntryBuilder::build`): within each currency, total debit minor units must
equal total credit minor units. Multi-currency entries balance each currency
independently; equal minor-unit counts in different currencies never offset one
another. Entries with fewer than two legs are rejected outright, including a
single zero leg that would balance vacuously.

`build_against` layers chart validation on top: every leg's account must exist
and must accept the leg's currency per the account's currency policy. Structural
errors (balance, arity, sign) are reported before chart errors, so a caller
fixing an entry sees the most fundamental problem first.

Value dates default from the entry to its legs, and any leg may override its own
date (`debit_on`, `credit_on`) for settlements that straddle business days. The
entry-level date is untouched by per-leg overrides.

Serialization is asymmetric by design: entries serialize plainly, but
deserialization routes through a shadow struct that re-runs the full builder
validation. A hand-edited or corrupted fixture cannot introduce an unbalanced
entry; `fixtures/journal.json` demonstrates the wire shape, including a
cheque whose debit leg clears after the entry date.

## Balances

Balances are never stored; they are folds over the event log. Three layers,
each with one job:

1. **Raw balance** - Σ debits − Σ credits in minor units, per account and
   currency. No sign convention: debit-heavy is positive whatever the account's
   type. This is the layer arithmetic identities are stated in.
2. **Normal balance** - the raw balance signed by the account's normal side
   (contra accounts included, via `Account::normal_side`): an account carrying
   value on its natural side reads positive. Assets with net debits and
   liabilities with net credits are both positive.
3. **Typed balance** - `balance()` produces a `Money`. Fixed-currency accounts
   denominate their zero even with no postings; multi-currency accounts resolve
   a single posted currency, and error on several (`MultiCurrency`) or none
   (`NoCurrency`) rather than invent a denomination.

Subtree rollups (`subtree_balances`) sum **raw** balances over the root and its
descendants, applying the root's sign once at the end. That choice is what
makes contra children net rather than inflate: equipment 10,000 debit with
accumulated depreciation 3,000 credit rolls up to 7,000 (net book value), where
summing each account's own normal balance would give 13,000. A parent that is
both posted directly and has children contributes its own postings exactly once.

The whole-ledger identity - Σ raw balances over all accounts is zero in every
currency - is checkable at any time via `is_zero_sum`; it holds by construction
because every committed entry adds equal debits and credits per currency.

## Temporal balances

**The boundary rule, stated once:** an as-of query at `date` counts postings
with `value_date <= date` - the boundary day is *included*. Every temporal API
derives from this single rule:

- `raw_balances_as_of` / `normal_balances_as_of` / `subtree_balances_as_of` /
  `all_balances_as_of` count postings up to and including the boundary date.
- `balance_between(from, to)` is inclusive at **both** ends, which keeps the
  identity `movement(from, to) == as_of(to) − as_of(day before from)`. Windows
  with `from == to` are valid one-day windows; `from > to` is rejected as an
  inverted range rather than silently reading as empty.
- `DateRange` in the core crate carries the same semantics (`contains` is
  inclusive of both ends) so every layer shares one definition.

Ordering within the timeline is `(value_date, seq)`: business date first, log
sequence as the tie-break among postings sharing a date. Running balance series
fold in exactly this order, so intermediate values are stable across replays.

Value dates are independent of recording order. A posting value-dated in the
future (a post-dated cheque) is invisible to every as-of view until its value
date arrives, and two ledgers recording the same postings in different orders
agree on every as-of balance.

## Idempotency contract

`Ledger::post_with_key` accepts a caller-supplied `IdempotencyKey` alongside a
draft. The contract:

- **Identity is the key alone.** A second post with a seen key returns the
  original `EntryId` - no new event, no validation of the new draft - even if
  the draft this time differs from the first. The key means "this logical
  attempt happened once"; payload drift on a retry is not detected here. A
  caller that needs drift detection must compare payloads itself before
  posting.
- **Distinct keys never collide**, even with byte-identical payloads. Two
  submissions are the same attempt only if they share a key.
- **Namespaces scope keys.** `IdempotencyKey::namespaced(source, key)` lets two
  sources reuse the same key vocabulary independently; an unscoped key
  (`IdempotencyKey::new`) is its own scope, distinct from any namespaced key of
  the same string.
- **Dedup is a silent success**, not an error: a repeated key returns `Ok` with
  the original id through the same path as a fresh post. `IdempotencyError`
  exists only for a key that cannot identify anything - currently, an empty key
  string.
- **The index survives persistence.** The idempotency key rides on the
  `EntryPosted` event itself, so saving and loading the log carries it, and
  `Ledger::from_log` rebuilds the in-memory index by scanning the log once.
  Replaying the same log any number of times produces the same index - a key
  is never double-applied.
# Fiscal periods

## Boundary inclusivity

**Stated once:** a `Period`'s end date is inclusive. `start..=end` contains both
endpoints. This matches the convention used throughout `daftari-store` for
as-of balances and date ranges - a date that "belongs to" a period is never
ambiguous at the edges, and the same mental model (`<=` on both sides) applies
everywhere in the codebase.

`FiscalCalendar` holds an ordered, non-overlapping set of periods. Two periods
sharing even one boundary day are rejected as an overlap at insertion time -
there is no arbitrary "first inserted wins" resolution. Gaps between periods
are permitted; a calendar need not cover every date. `is_contiguous` checks
the stronger property that consecutive periods have no gap either, which every
calendar produced by `monthly_periods` or `fiscal_year_periods` satisfies by
construction.

## Generation

- `monthly_periods(year, first_id)` produces twelve calendar-month periods,
  correctly sized for leap years via the standard Gregorian leap rule (`year %
  4 == 0 && year % 100 != 0` or `year % 400 == 0`).
- `fiscal_year_periods(start_year, start_month, first_id)` produces twelve
  periods starting at any calendar month, wrapping into `start_year + 1`
  whenever `start_month != 1`. Each period's label uses its own calendar year,
  not the fiscal year - a March-ending fiscal year that started in April 2024
  labels its last period "March 2025".

## Lookup

`period_for(date)` and its alias `current_period(now)` return the (at most
one, by the non-overlap invariant) period containing a date, or `None` when
the date falls in a gap. `periods_in_range(from, to)` returns every period
whose span intersects an inclusive window, including periods only partially
overlapped at either edge.

`current_period` takes `now: Date` as a plain parameter rather than reading a
clock itself: the period crate has no dependency on how "now" is determined,
so callers resolve today's date from their own clock (e.g.
`daftari-store`'s `Clock` trait) and pass it in. The result is deterministic
for any fixed date.

## Loading

`FiscalCalendar::from_json` parses a JSON array of periods and inserts them in
file order, applying the same overlap and duplicate-id checks as manual
insertion. A malformed or overlapping fixture leaves no partial calendar: the
call either fully succeeds or returns an error.

## Period locking and closing

Locking is a pure set of locked period ids (`LockRegistry`), independent of
the calendar that defines period spans. `check_lock` (and its convenience
wrapper `post_guarded`) rejects a draft if **any** posting's own effective
value date - not just the entry's date - falls in a locked period; a leg
back-dated into a closed period cannot slip through under an open entry date.
A date outside the calendar entirely is never locked, since the calendar is
not required to cover every date.

`closing_entry_for(period, calendar, ledger)` computes (without posting) the
entry that zeroes every revenue and expense account's **movement within that
period** - not its lifetime balance - routing the net to the calendar's
configured retained-earnings account (`FiscalCalendar::set_retained_earnings`;
closing without one configured fails with `ClosingError::MissingRetainedEarnings`
before touching the ledger). Each currency a revenue or expense account moved
in is zeroed and rolled up independently, so a two-currency period produces
balanced legs in each currency without cross-currency leakage. Accounts with
no movement in the period contribute no legs at all.

See the runnable example on `close_period`'s own doc comment
(`crates/daftari-period/src/close.rs`, compiled as part of `cargo test
--workspace`) for a complete worked closing.

`close_period` combines computing and posting the closing entry with locking
the period, in that fixed order - the closing entry is posted *before* the
lock takes effect, so it is never rejected by the very lock it causes.
Closing is **idempotent by lock state**: calling `close_period` again on an
already-locked period returns `Ok(None)` immediately without touching the
ledger - no second closing entry, no second rollup - rather than relying on
the zeroed-movement arithmetic to make a redundant close a harmless no-op
(which would otherwise risk surfacing as an unrelated `TooFewPostings` error
once every account's movement is already zero). Closing one period never
reopens or alters the balances of any other already-closed period; each
close only touches movement within its own period's date window.

## Multi-currency valuation and FX gain/loss

`valuation(balances, reporting_currency, rate_table, mode)` converts a set of
per-currency balances into a single `Money` in one reporting currency. Each
currency is converted independently through `RateTable::convert` - a balance
already in the reporting currency passes through via the identity rate with
no table entry required - and the converted legs are summed in currency-code
order. A currency with no rate path to the reporting currency fails the whole
valuation rather than being silently skipped; an incomplete valuation would
understate the total with no signal that anything was missing. See the
runnable example on `valuation`'s own doc comment
(`crates/daftari-report/src/valuation.rs`) for a worked conversion.

**Rounding happens once per leg, not once after summing.** Two one-third
conversions each rounded up individually can sum to a different total than
rounding a combined two-thirds once - this is documented and tested
explicitly (`rounding_happens_per_leg_not_after_summing`), since it is a real
behavioral choice with a real numeric consequence, not an implementation
accident.

`DatedRateTable` records a `RateTable` per date for valuing as of a specific
day. Selection is exact-date only - there is no "most recent prior date"
fallback; a date with no table recorded errors rather than silently reusing a
stale rate. Callers who want fallback behavior look up the nearest recorded
date themselves and decide that explicitly.

`fx_gain_loss(prev, curr)` is `curr − prev` for two valuations already in the
same reporting currency; mismatched currencies error rather than producing a
meaningless number. The same subtraction has two different accounting
meanings depending on what's being compared, so two named wrappers exist:
`unrealised_fx_gain_loss` (re-valuing the same still-open position at two
dates - a paper number that can reverse) and `realised_fx_gain_loss`
(comparing a booked valuation against what actually settled - permanent,
locked in at settlement). The separate names make the accounting intent
explicit at the call site even though the arithmetic underneath is identical.

`ValuationSnapshot::build` captures a full valuation pass - every leg's
converted amount plus the total - as one stable, serializable record, so a
report can reuse a valuation instead of re-querying rates. Like
`daftari_store::Snapshot`, it stores currency-keyed data as `(Currency,
Money)` pairs rather than a `BTreeMap<Currency, Money>`, since `Currency` is
a compound type and cannot serve as a JSON object key.

**Zero-sum is approximate after valuation, not exact.** A ledger's raw
balances sum to exactly zero per currency by the double-entry invariant, but
valuing each account into a single reporting currency introduces one rounding
step per account per currency - so the valued grand total can drift from zero
by a small, bounded amount. The bound is loose but provable: every rounding
mode's error is strictly less than one minor unit per conversion, so the
total error is strictly less than the number of nonzero account balances
converted. `zero_sum_valuation.rs` asserts exactly this bound rather than
exact equality.

## Reconciliation: statement model

`StatementLine` carries a bank or provider statement line exactly as
reported - `amount` keeps the source's own sign convention untouched, and
`raw` preserves the original line text for audit, separate from `reference`
(the field actually used for matching). `Statement` groups lines for one
ledger account and currency, preserving source order rather than re-sorting:
some sources imply meaning by line position, so `Statement` never assumes
date order the way ledger postings do.

**Sign normalisation, stated once:** `normalize_sign` maps a statement's
signed amount onto the ledger's direction/magnitude convention using a single
rule - a positive statement amount (an external "credit") is a posting on the
reconciled account's own *normal* side; a negative one (a "debit") is a
posting on the *opposite* side. This is why a bank credit becomes a ledger
debit for an asset (normal side debit) but would become a ledger credit for a
reconciled liability (normal side credit): the rule is "increases the
account" vs "decreases it," never a fixed table keyed by account type. Contra
accounts fall out correctly for free, since their `normal_side()` is already
flipped. See the runnable example on `normalize_sign`'s own doc comment.

`normalize_exponent` handles the separate concern of a source using a
different number of decimal places than the ledger's chart for the same
currency code: exact when scaling to more decimal places (always possible),
and only when scaling to fewer if the dropped digits were already zero -
otherwise it errors rather than silently truncating real precision. A
different currency code entirely is always a hard mismatch, never coerced.

`candidate_postings` and `compare_totals` are the two pieces a matcher (Phase
14) builds on: the former is an inclusive-window slice of a `Ledger`'s own
postings for one account; the latter sums a statement's lines against a
signed ledger total (using the same normal-side convention as
`normalize_sign`) to produce a discrepancy figure before any line-level
matching happens. `Statement::from_json` deduplicates by line id
automatically, keeping each id's first occurrence and preserving order -
exposed separately as `Statement::deduplicated` for statements built by hand.

`RcnError` unifies the crate's per-stage errors (`LoadError`,
`ExponentError`, the `MoneyError` from totals comparison) so a caller
orchestrating load → normalise → compare can propagate one error type with
`?` rather than matching each stage separately.

## Reconciliation: matching engine

Matching is layered as independent filters composed by one orchestrator,
rather than one large function: `exact_candidates` (amount, date, and
narration all agree exactly), `tolerance_candidates` (amount within a
minor-unit tolerance, same currency, date and narration not considered),
`date_window_candidates` (value date within ±N days of the statement date),
and `group_candidates` (a many-to-one subset of postings summing exactly to
one statement line, searched in bounded group sizes for a deterministic,
smallest-and-earliest result). Each filter is independently testable and
composable; `match_line` combines them into one per-line attempt - exact,
then tolerance, then grouped, all restricted to the date window first - and
`reconcile` runs that over a whole statement.

**Selection is deterministic in two independent ways.** `pick_best` chooses
among several single-posting candidates by lowest sequence number, so the
result never depends on what order a filter happened to enumerate matches in.
`reconcile` itself processes statement lines in ascending `StatementLineId`
order, not the order given by the caller - so shuffling the input statement
lines (or the order a ledger's postings were originally recorded in) produces
a byte-for-byte identical `ReconResult`. See the runnable example on
`reconcile`'s own doc comment for a complete worked reconciliation, and
`tests/order_independence.rs` for the property proven directly.

**Consumption is tracked across the whole run, not just within one line's
search.** `match_line` takes a shared `used: &mut BTreeSet<u64>` of already-
claimed posting sequence numbers; once a posting is claimed by one match, no
later statement line in the same run can claim it again - a second line
asking for an already-consumed amount is reported as unmatched rather than
double-counting the same posting.

`ReconResult` reports all three outcomes: `matched` (in line-processing
order), `unmatched_statement` (statement lines nothing matched), and
`unmatched_ledger` (postings no match claimed, sorted by sequence number) -
so a caller sees the full picture, not just the successes.

## Persistence boundary

`daftari-persistence` defines `LedgerRepository` and owns no database driver.
Its state unit is the event log plus `LockRegistry` at one optimistic revision.
This keeps accounting, period, reporting, and reconciliation crates independent
of storage and transport. A local CLI selects `daftari-sqlite`; a service can
provide a PostgreSQL adapter against the same contract.

The SQLite adapter stores log and locks in one singleton row. Initialization is
insert-only. Updates execute under `BEGIN IMMEDIATE` and include the revision in
the `WHERE` clause; zero updated rows means another writer won and returns a
typed conflict. This supplies both SQLite locking and explicit lost-update
protection across the read/compute/write command lifecycle. Closing therefore
cannot durably post its entry without its lock, or persist a lock without its
entry.

Schema changes are forward-only numbered migrations recorded in
`schema_migrations` and applied in the same transaction that inspects the
current version. A database newer than the running binary is rejected. WAL,
full synchronous writes, startup integrity checking, and SQLite's recovery
protocol cover process or machine interruption; the online backup API provides
a consistent backup while readers or writers may exist. Backup destinations are
create-only to prevent accidental destruction.

The chart and fiscal calendar are not stored in the repository; they remain
explicit, operator-controlled JSON inputs. The caller must supply the intended
files on each command, and they are validated before use. Deployments should
version and protect those files as configuration, and a future service should
store and authorize their lifecycle as part of its own application model.
