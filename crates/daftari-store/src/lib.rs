//! Append-only event store for the daftari ledger.
//!
//! The store is the spine that makes replay reproducible: entries are committed
//! to an append-only log, every id and timestamp comes from injected deterministic
//! sources, and derived state (balances, indexes) is always a pure fold over the
//! log.

mod balance;
mod clock;
mod event;
mod idempotency;
mod ids;
mod ledger;
mod log;
mod snapshot;
mod temporal;

pub use balance::BalanceError;
pub use clock::{Clock, FixedClock, VirtualClock};
pub use event::{Event, Sequenced};
pub use idempotency::{IdempotencyError, IdempotencyKey};
pub use ids::IdGenerator;
pub use ledger::{Draft, Ledger, LedgerError};
pub use log::{EventLog, LogError};
pub use snapshot::{best_snapshot_for, Snapshot, SnapshotError};
pub use temporal::RunningPoint;
