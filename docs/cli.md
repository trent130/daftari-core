# CLI

`daftari` is the command-line entry point tying every crate together:
`daftari-core`, `daftari-store`, `daftari-period`, `daftari-report`, and
`daftari-recon`. Each command prints its result as JSON on stdout and exits
non-zero with a clear message on stderr on failure - never a panic or a raw
debug dump.

## Determinism: seed, as-of, and where real time lives

Two global flags exist specifically so a given invocation's output never
depends on when it happens to run:

- `--seed` (default `1`) seeds the id generator and logical clock when
  `load` creates fresh ledger state. Every other command **resumes** from
  persisted state instead - its next id and timestamp are derived from the
  state itself (the highest entry id and latest timestamp already on the
  log), so `--seed` has no effect on them.
- `--as-of` (`YYYY-MM-DD`) is required by every date-dependent command
  (`balance`, `report`; `close` uses period boundaries instead). **There is
  no wall-clock fallback anywhere in this tool** - a command that needs a
  reference date and isn't given one fails immediately with a clear error
  rather than silently reading the system clock. This is what makes
  `crates/daftari-cli/tests/determinism.rs` able to assert byte-identical
  output across runs: nothing in the whole pipeline, from the CLI down
  through every library crate, ever consults real time.

## Persisted state

`load` is the only command that starts from nothing; every other command
resumes a `Ledger` from a chart fixture plus a persisted event log file
(`--state`). `post` and `close` write the updated log back to that same
path. `close` additionally reads and writes a small persisted lock registry
(`--locks`) - created automatically, with every period unlocked, the first
time a path that doesn't exist yet is given.

## Commands

| Command | Purpose |
|---|---|
| `load` | Read a chart and journal fixture, post every entry, write state |
| `post` | Post one entry (a JSON file) to existing state, with an optional `--key` for idempotent retries |
| `balance` | One account's typed balance as of `--as-of` |
| `report` | Run a DSL query (`crates/daftari-report`) against state as of `--as-of` |
| `close` | Post a period's closing entry and lock it (idempotent - closing twice is a no-op) |
| `reconcile` | Match a bank statement fixture against one account's postings |

Run `daftari <command> --help` for each command's exact flags - the help
text itself is the authoritative reference and is checked by
`crates/daftari-cli/tests/help_and_errors.rs`, so it can't drift from what
the flags actually do.

## Example session

```sh
daftari load \
  --chart fixtures/chart.json \
  --journal fixtures/journal.json \
  --state /tmp/state.json

daftari --as-of 2024-06-30 balance \
  --chart fixtures/chart.json --state /tmp/state.json --account 1010

daftari --as-of 2024-06-30 report \
  --chart fixtures/chart.json --state /tmp/state.json \
  --query 'sum(balance) where account.code == "1010"'
```

## A note on dependency pinning

`clap` and `tempfile` are pinned to older exact versions
(`clap = "=4.4.18"`, `tempfile = "=3.8.1"` as a dev-dependency) because
newer releases of both pull in transitive dependencies that require Cargo's
unstable `edition2024` feature, which this project's pinned Rust 1.75.0
toolchain doesn't support. If the toolchain is ever upgraded, these pins are
the first thing to revisit.
