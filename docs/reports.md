# Standard reports

Three standard reports build on the reporting DSL's underlying `Ledger`
queries: a trial balance, a balance sheet, and an income statement. All
three share the same shape of builder function - `Ledger`, a date (or date
range), a `RateTable`, a reporting `Currency`, and a `Rounding` mode - and
all three value every account's native-currency balance into one reporting
currency via `valuation()` (Phase 12), so a chart mixing KES and USD
accounts still produces one coherent report rather than three separate
per-currency ones.

## Trial balance

`build_trial_balance` lists every account in the chart as of one date, with
its balance placed in the debit or credit column.

**Column placement, stated once:** the column is decided by the sign of the
account's own **raw** balance (Σ debits − Σ credits, unsigned by account
type) - never by the account's type or normal side. This is deliberate and
is what makes a contra account land in the column opposite its siblings: an
accumulated-depreciation account (type asset, but credit-heavy in raw terms)
shows up in the credit column, exactly as a real trial balance presents it,
with no special-casing for "contra-ness" anywhere in the builder - the raw
sign already carries that information after Phase 6 baked it in.

`total_debit` and `total_credit` agree exactly for a well-formed ledger,
including across multi-leg entries - this follows directly from the
double-entry invariant (Phase 6's `is_zero_sum`), not from anything special
in the trial balance builder itself.

## Balance sheet

`build_balance_sheet` produces three sections - assets, liabilities, equity
- each one line per **root** account (no parent) of that type, rolled up
over its whole subtree via `Ledger::subtree_balances_as_of` (Phase 7). Using
the subtree rollup rather than a flat per-account listing is what makes
contra accounts net correctly for free: a contra-asset under an equipment
root reduces that root's line automatically, the same way `subtree_balances`
has always handled it.

**A plain balance sheet does not balance for an open period** - assets
equals liabilities plus equity only once revenue and expense have been
closed into equity via a posted closing entry (Phase 11), since revenue and
expense accounts have no equity-type root to roll under. For a period that
hasn't been formally closed yet, use `build_balance_sheet_with_net_income`
instead: it computes an income statement over a given period and folds the
result in as a **synthetic** equity line (`account: None`, labeled `"Net
income (unposted)"`) - as if closed, without actually posting anything to
the ledger. That is what makes assets = liabilities + equity hold for an
open period's presentation.

## Income statement

`build_income_statement` lists every revenue and expense account
individually (not rolled up by subtree, unlike the balance sheet) with its
movement over an **inclusive** date range - the same both-ends-inclusive
convention `Ledger::balance_between` itself uses throughout this codebase.
`net_income` is `total_revenue − total_expense`.

## Determinism and golden coverage

Every report's rows are sorted by ascending account code, independent of the
chart's internal id ordering, and every report type derives `Serialize` /
`Deserialize` for JSON round-tripping. `fixtures/golden/` holds committed
JSON output for all three reports built from the shared `fixtures/chart.json`
and `fixtures/journal.json`; `crates/daftari-report/tests/golden_reports.rs`
regenerates each report from that same input and asserts byte-for-byte
equality - a change to any report's shape, ordering, or arithmetic shows up
as a diff there, not just as a differently-passing unit test. See the
runnable example on `build_trial_balance`'s own doc comment
(`crates/daftari-report/src/trial_balance_build.rs`) for a minimal worked
report.
