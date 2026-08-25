# CLI operations

`daftari` is the single-host command-line application. Every command writes
JSON to stdout on success and a clear error to stderr with a non-zero exit code
on failure.

## Determinism

`--seed` (default `1`) seeds entry ids only when `load` creates state; the
logical clock starts at zero. Resumed commands derive both next values from the
event log.
`--as-of YYYY-MM-DD` is mandatory for `balance` and `report`; there is no
wall-clock fallback in library or CLI code.

## SQLite state and durability

`--state` is a SQLite database, not a JSON event-log file. The database stores
the deterministic event log and fiscal-period locks in the same versioned row.
Every `post` and `close` update commits both values in one `BEGIN IMMEDIATE`
transaction. A stale writer receives a revision-conflict error instead of
overwriting another command's work.

The adapter enables WAL mode, `synchronous=FULL`, a five-second busy timeout,
foreign keys, startup `quick_check`, and transactional schema migrations. SQLite
performs journal/WAL crash recovery when the next command opens the database.
Do not copy the live database file directly; use `backup`.

`load` initializes new state and refuses to replace an existing ledger:

```sh
daftari load \
  --chart fixtures/chart.json \
  --journal fixtures/journal.json \
  --state ./daftari.sqlite3
```

## Commands

| Command | Purpose |
|---|---|
| `load` | Validate a chart and journal and initialize SQLite state |
| `post` | Post one entry with optional idempotency key and mandatory period-lock checking |
| `balance` | Return one typed account balance as of `--as-of` |
| `report` | Evaluate a reporting DSL query as of `--as-of` |
| `close` | Atomically post a closing entry and lock its period |
| `reconcile` | Match a bank statement against account postings |
| `backup` | Create a consistent online SQLite backup without overwriting |
| `migrate-json` | Import pre-SQLite event-log and lock JSON files |

Posting requires the same fiscal calendar used for closing, so persisted locks
cannot be bypassed by the CLI:

```sh
daftari post \
  --chart fixtures/chart.json \
  --calendar fixtures/calendar.json \
  --state ./daftari.sqlite3 \
  --entry ./entry.json \
  --key bank-import:2024-06-20:17
```

Closing no longer uses a separate lock file; log and lock changes are one
transaction:

```sh
daftari close \
  --chart fixtures/chart.json \
  --calendar fixtures/calendar.json \
  --state ./daftari.sqlite3 \
  --period 6 \
  --retained-earnings 3000
```

Run `daftari <command> --help` for exact flags.

## Backups, restore, and upgrades

Create backups on an operator-defined schedule and before installing a binary
that may apply a newer schema migration:

```sh
daftari backup \
  --state ./daftari.sqlite3 \
  --output ./backups/daftari-2024-06-30.sqlite3
```

The output path must not exist. Test restoration periodically by treating the
backup as a source and making another verified copy:

```sh
daftari backup \
  --state ./backups/daftari-2024-06-30.sqlite3 \
  --output ./restore-test.sqlite3

daftari --as-of 2024-06-30 balance \
  --chart fixtures/chart.json \
  --state ./restore-test.sqlite3 \
  --account 1010
```

To restore operational state, stop all writers, preserve the failed database
for investigation, and point commands at a verified backup (or a copy produced
as above). Schema migrations run automatically and transactionally on open.
Downgrading to a binary that supports an older schema is rejected; restore the
pre-upgrade backup instead.

For state created by the earlier JSON CLI:

```sh
daftari migrate-json \
  --event-log ./state.json \
  --locks ./locks.json \
  --state ./daftari.sqlite3
```

Omit `--locks` if no period was closed. Migration validates the event log and
lock JSON, initializes schema version 1, and refuses to overwrite initialized
SQLite state.

## Security and deployment

The CLI deliberately has no authentication or network API. Restrict filesystem
access to the operating-system identity running Daftari, encrypt disks and
off-host backups as required, and keep chart/calendar changes under change
control. For multi-user applications such as ChamaAI, put the accounting engine
behind an authenticated service with authorization and audit policy and use a
server database repository adapter. Never expose or network-share the SQLite
file.
