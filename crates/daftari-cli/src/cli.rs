use clap::{Parser, Subcommand};

/// daftari: a deterministic double-entry ledger engine.
#[derive(Debug, Parser)]
#[command(name = "daftari", version, about)]
pub struct Cli {
    /// Seed for the deterministic id generator and logical clock, used when
    /// creating new ledger state (see `load`). Ignored by commands that
    /// resume from already-persisted state, since a resumed ledger derives
    /// its next id and timestamp from the state itself.
    #[arg(long, global = true, default_value_t = 1)]
    pub seed: u64,

    /// The reference date commands that need "as of" semantics (balance,
    /// report, close) evaluate against, as `YYYY-MM-DD`. There is no
    /// wall-clock default - every date-dependent command requires this
    /// explicitly, which is what keeps a given invocation's output fully
    /// reproducible regardless of when it's actually run.
    #[arg(long, global = true)]
    pub as_of: Option<String>,

    /// The command to run.
    #[command(subcommand)]
    pub command: Command,
}

/// Every daftari subcommand.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Load a chart of accounts and journal into fresh ledger state.
    Load(LoadArgs),
    /// Post one entry, described by a JSON file, to existing ledger state.
    Post(crate::commands::PostArgs),
    /// Report one account's balance as of `--as-of`.
    Balance(crate::commands::BalanceArgs),
    /// Run a DSL query as of `--as-of`.
    Report(crate::commands::ReportArgs),
    /// Close a fiscal period: post its closing entry and lock it.
    Close(crate::commands::CloseArgs),
    /// Reconcile a statement against one account's postings.
    Reconcile(crate::commands::ReconcileArgs),
    /// Create a consistent online backup of SQLite ledger state.
    Backup(crate::commands::BackupArgs),
    /// Import legacy JSON event-log and lock files into SQLite state.
    MigrateJson(crate::commands::MigrateJsonArgs),
}

/// Arguments for the `load` command.
#[derive(Debug, Parser, PartialEq, Eq)]
pub struct LoadArgs {
    /// Path to a chart-of-accounts JSON fixture.
    #[arg(long)]
    pub chart: String,
    /// Path to a journal-entries JSON fixture.
    #[arg(long)]
    pub journal: String,
    /// Path to initialize with the resulting SQLite ledger state.
    #[arg(long)]
    pub state: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seed_defaults_to_one_when_not_given() {
        let cli = Cli::try_parse_from([
            "daftari",
            "load",
            "--chart",
            "chart.json",
            "--journal",
            "journal.json",
            "--state",
            "state.json",
        ])
        .unwrap();
        assert_eq!(cli.seed, 1);
        assert_eq!(cli.as_of, None);
    }

    #[test]
    fn seed_can_be_overridden() {
        let cli = Cli::try_parse_from([
            "daftari",
            "--seed",
            "42",
            "load",
            "--chart",
            "chart.json",
            "--journal",
            "journal.json",
            "--state",
            "state.json",
        ])
        .unwrap();
        assert_eq!(cli.seed, 42);
    }

    #[test]
    fn as_of_parses_when_given() {
        let cli = Cli::try_parse_from([
            "daftari",
            "--as-of",
            "2024-06-30",
            "load",
            "--chart",
            "chart.json",
            "--journal",
            "journal.json",
            "--state",
            "state.json",
        ])
        .unwrap();
        assert_eq!(cli.as_of, Some("2024-06-30".to_string()));
    }

    #[test]
    fn load_requires_chart_journal_and_state() {
        let err = Cli::try_parse_from(["daftari", "load"]).unwrap_err();
        // clap reports missing required arguments as a parse error, not a
        // panic - this is the arg-parsing contract this test pins.
        assert!(err.to_string().contains("required"));
    }

    #[test]
    fn load_args_parse_into_the_right_fields() {
        let cli = Cli::try_parse_from([
            "daftari",
            "load",
            "--chart",
            "my_chart.json",
            "--journal",
            "my_journal.json",
            "--state",
            "my_state.json",
        ])
        .unwrap();
        match cli.command {
            Command::Load(args) => {
                assert_eq!(args.chart, "my_chart.json");
                assert_eq!(args.journal, "my_journal.json");
                assert_eq!(args.state, "my_state.json");
            }
            Command::Post(_) => panic!("expected Load"),
            Command::Balance(_) => panic!("expected Load"),
            Command::Report(_) => panic!("expected Load"),
            Command::Close(_) => panic!("expected Load"),
            Command::Reconcile(_) => panic!("expected Load"),
            Command::Backup(_) => panic!("expected Load"),
            Command::MigrateJson(_) => panic!("expected Load"),
        }
    }
}
