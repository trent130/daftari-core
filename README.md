# Daftari

Daftari ("ledger" in Swahili) is a deterministic double-entry accounting
engine and local SQLite CLI written in Rust. Money is stored as exact integer
minor units; entries balance per currency; derived balances and reports use
checked arithmetic; and event replay is deterministic.

## Supported deployment boundary

The current operational target is an embedded or single-host CLI deployment.
SQLite state is transactional, crash-recoverable, revision-checked for
concurrent writers, and supports consistent online backups. The CLI has no
network listener, users, authentication, or authorization; protect the state,
chart, calendar, entries, statements, and backups with operating-system file
permissions.

Do not share the SQLite file over a network filesystem or use the CLI itself as
a multi-user service. A future ChamaAI deployment should consume the ledger
engine behind a separate authenticated API and implement `LedgerRepository`
with PostgreSQL/Supabase. Accounting crates do not depend on SQLite or a
transport, so that adapter does not require rewriting the ledger core.

## Workspace

- `daftari-core` — money, currencies, FX, accounts, and journal invariants
- `daftari-store` — event log, replay, snapshots, idempotency, and balances
- `daftari-period` — fiscal calendars, locks, and period closing
- `daftari-persistence` — backend-neutral durable-state interface
- `daftari-sqlite` — migrated SQLite adapter, concurrency, and backups
- `daftari-report` — standard reports, valuation, and reporting DSL
- `daftari-recon` — statement normalization and deterministic matching
- `daftari-cli` — local command-line application

Dependency direction is inward: domain and accounting crates do not depend on
persistence or the CLI. The SQLite adapter depends on the persistence contract;
the CLI selects that adapter.

## Setup

Install Rust through rustup, then install the repository's pinned toolchain:

```sh
rustup toolchain install 1.75.0
cargo build --workspace
```

SQLite is compiled from the pinned bundled source through `rusqlite`, so no
system SQLite development package is required.

## Verification

```sh
# focused package test
cargo test -p daftari-store

# full unit and integration tests for all targets
cargo test --workspace --all-targets

# documentation tests
cargo test --workspace --doc

# compilation
cargo build --workspace

# formatting
cargo fmt --all -- --check

# strict linting on the current stable compiler
RUSTUP_TOOLCHAIN=stable cargo clippy --workspace --all-targets --all-features -- -D warnings
```

The same gates run in GitHub Actions. See [CLI operations](docs/cli.md),
[architecture](docs/architecture.md), and [reporting DSL](docs/dsl.md) for
usage and contracts.
