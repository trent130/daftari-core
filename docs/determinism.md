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

## Snapshots and replay

A `Snapshot` captures every account's **raw** balance and the idempotency index
at a specific log position (`at_seq`), taken via `Ledger::take_snapshot`.
Balances are stored raw, not normal-signed: signing happens once, at query
time, identically whether or not a ledger was restored from a snapshot.

Restoring (`Snapshot::restore_into`) builds a ledger whose log is empty but
whose balance queries start from the snapshot's numbers rather than zero.
`Ledger::replay_tail` then appends events whose original sequence number is
`>= at_seq` from a source log, bringing the restored ledger to the same
balances, zero-sum state, and idempotency index as a full replay from the
beginning. `replay_tail` is resumable: calling it more than once with
overlapping sources never double-applies an event, because the ledger tracks
the highest original sequence number already folded in.

**What snapshot-plus-tail does *not* preserve:** re-appended tail events get
fresh sequence numbers in the restored log (starting from zero), not their
original ones, and date-scoped temporal queries (`raw_balances_as_of`,
`running_balance`, …) only see postings that are actually present as log
events — which, after a restore, means only the tail. A restored ledger can
correctly answer "what happened in the tail's date range" but cannot answer
as-of questions for dates before the snapshot without the original full log.
Systems that need arbitrary historical as-of queries after a restore should
keep the full log, using snapshots purely as a performance shortcut for
current-state balance queries.

`best_snapshot_for` picks the snapshot with the highest `at_seq` not exceeding
a target sequence from a set of candidates, minimizing the tail a restore has
to replay.
