//! Implementations of each CLI command's actual logic, kept separate from
//! argument parsing (`crate::cli`) so they can be exercised directly by
//! tests without spawning a subprocess.

pub mod load;
pub mod post;

pub use load::{load, LoadSummary};
pub use post::{post, PostArgs, PostSummary};
