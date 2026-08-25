//! daftari CLI: ties the daftari-core/store/period/report/recon crates
//! together into one command-line tool.

mod cli;
mod commands;
mod error;
mod state;

pub use cli::{Cli, Command, LoadArgs};
pub use commands::{
    backup, balance, close, load, migrate_json, post, reconcile, report, BackupArgs, BackupSummary,
    BalanceArgs, BalanceSummary, CloseArgs, CloseSummary, LoadSummary, MigrateJsonArgs,
    MigrateJsonSummary, PostArgs, PostSummary, ReconcileArgs, ReportArgs,
};
pub use error::CliError;

use clap::Parser;
use daftari_core::Date;

/// Parses arguments from the process environment, dispatches to the
/// requested command, prints its result as JSON on success, and exits
/// non-zero with the error message on stderr on failure. This is the
/// binary's actual entry point; kept in the library (rather than directly
/// in `main.rs`) so it - and every command's logic - can be exercised by
/// tests without spawning a subprocess.
pub fn run() {
    let cli = Cli::parse();
    if let Err(err) = dispatch(cli) {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}

fn dispatch(cli: Cli) -> Result<(), CliError> {
    match cli.command {
        Command::Load(args) => print_json(&load(&args, cli.seed)?),
        Command::Post(args) => print_json(&post(&args)?),
        Command::Balance(args) => print_json(&balance(&args, require_as_of(&cli.as_of)?)?),
        Command::Report(args) => print_json(&report(&args, require_as_of(&cli.as_of)?)?),
        Command::Close(args) => print_json(&close(&args)?),
        Command::Reconcile(args) => print_json(&reconcile(&args)?),
        Command::Backup(args) => print_json(&backup(&args)?),
        Command::MigrateJson(args) => print_json(&migrate_json(&args)?),
    }
    Ok(())
}

/// Parses `--as-of` as a [`Date`], or fails with [`CliError::MissingAsOf`] -
/// there is no wall-clock fallback (see `Cli::as_of`'s own documentation for
/// why that's the point).
fn require_as_of(as_of: &Option<String>) -> Result<Date, CliError> {
    let text = as_of.as_ref().ok_or(CliError::MissingAsOf)?;
    Ok(Date::parse(text)?)
}

fn print_json<T: serde::Serialize>(value: &T) {
    match serde_json::to_string_pretty(value) {
        Ok(json) => println!("{json}"),
        Err(e) => eprintln!("error: failed to serialize result: {e}"),
    }
}
