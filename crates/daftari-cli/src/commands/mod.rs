//! Implementations of each CLI command's actual logic, kept separate from
//! argument parsing (`crate::cli`) so they can be exercised directly by
//! tests without spawning a subprocess.

pub mod balance;
pub mod close;
pub mod load;
pub mod post;
pub mod reconcile;
pub mod report;

pub use balance::{balance, BalanceArgs, BalanceSummary};
pub use close::{close, CloseArgs, CloseSummary};
pub use load::{load, LoadSummary};
pub use post::{post, PostArgs, PostSummary};
pub use reconcile::{reconcile, ReconcileArgs};
pub use report::{report, ReportArgs};
