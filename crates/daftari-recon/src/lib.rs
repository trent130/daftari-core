//! Bank statement reconciliation for daftari: ingesting external statement
//! lines, normalising them, and matching them against ledger postings.

mod candidates;
mod engine;
mod error;
mod exponent;
mod line;
mod match_result;
mod result;
mod run;
mod sign;
mod statement;
mod totals;

pub use candidates::candidate_postings;
pub use engine::{
    build_candidates, build_candidates_for_statement, date_window_candidates, exact_candidates,
    group_candidates, pick_best, tolerance_candidates, MatchCandidate,
};
pub use error::RcnError;
pub use exponent::{normalize_exponent, ExponentError};
pub use line::{StatementLine, StatementLineId};
pub use match_result::{Match, MatchKind, PostingRef};
pub use result::{reconcile, ReconResult};
pub use run::{match_line, MatchConfig};
pub use sign::{normalize_sign, NormalizedAmount};
pub use statement::{LoadError, Statement};
pub use totals::{compare_totals, TotalsComparison};
