//! daftari CLI: ties the daftari-core/store/period/report/recon crates
//! together into one command-line tool.

mod cli;

pub use cli::{Cli, Command, LoadArgs};

use clap::Parser;

/// Parses arguments from the process environment and runs the requested
/// command. This is the binary's actual entry point; kept in the library so
/// it — and every command's logic — can be exercised by tests without
/// spawning a subprocess.
pub fn run() {
    let cli = Cli::parse();
    println!("{cli:?}");
}
