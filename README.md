# Daftari

A deterministic double-entry ledger engine with a reporting query language, written in Rust.

Daftari ("ledger" in Swahili) models money as exact integer minor units, enforces the
double-entry balancing invariant at construction time, and keeps every computation
deterministic: no floating point, no wall-clock time in library code, no randomness in
core paths, and stable output ordering everywhere.

## Workspace

- `daftari-core` — money, currencies, FX, accounts, journal entries, balances
