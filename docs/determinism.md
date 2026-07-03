# Determinism guarantees

The store is designed so that the same inputs always produce the same ledger,
bit for bit. Three rules make that hold.

## Time is logical, never physical

No library crate reads the system clock. Every timestamp comes through the
`Clock` trait: `VirtualClock` ticks forward by one per observation from a seed,
`FixedClock` freezes time entirely. A `Timestamp` is a monotonic sequence
position, deliberately distinct from `Date` — the date says which business day a
posting belongs to; the timestamp says in what order it was recorded. Replaying
a log with the same clock seed reproduces every timestamp exactly.

## Identity is generated, never random

Entry ids come from `IdGenerator`, a seeded counter. Two generators with the
same seed emit identical id streams. The ledger draws the id inside `post` only
*after* full validation succeeds, so a rejected draft never burns an id and the
id stream depends only on the sequence of successful posts.

## Ordering is defined once

- **Log order** is `seq`: dense, zero-based, assigned at append. It is the
  primary order of the whole system.
- **Ranged iteration** (`events_between(from, to)`) is inclusive of `from`,
  exclusive of `to`, matching Rust range convention.
- **Per-account views** (`postings_for`) order by `(value_date, seq)`: business
  date first, log order as the tie-break within a date.
- All map-shaped state is `BTreeMap`/`BTreeSet`, so iteration order never
  depends on hasher seeds.

## Persistence preserves all of it

`EventLog::save` writes the raw sequenced events as JSON; `load` re-checks that
sequence numbers are exactly `0, 1, 2, …` and rejects gapped or reordered
files. A saved-then-loaded log is indistinguishable from the original: same
seqs, same timestamps, same events, and therefore the same derived state.
