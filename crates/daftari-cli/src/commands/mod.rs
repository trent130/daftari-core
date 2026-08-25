//! Implementations of each CLI command's actual logic, kept separate from
//! argument parsing (`crate::cli`) so they can be exercised directly by
//! tests without spawning a subprocess.

pub mod backup;
pub mod balance;
pub mod close;
pub mod load;
pub mod migrate_json;
pub mod post;
pub mod reconcile;
pub mod report;

pub use backup::{backup, BackupArgs, BackupSummary};
pub use balance::{balance, BalanceArgs, BalanceSummary};
pub use close::{close, CloseArgs, CloseSummary};
pub use load::{load, LoadSummary};
pub use migrate_json::{migrate_json, MigrateJsonArgs, MigrateJsonSummary};
pub use post::{post, PostArgs, PostSummary};
pub use reconcile::{reconcile, ReconcileArgs};
pub use report::{report, ReportArgs};
