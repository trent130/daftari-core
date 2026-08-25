use thiserror::Error;

/// Errors produced while running a daftari CLI command.
#[derive(Debug, Error)]
pub enum CliError {
    /// Durable state could not be loaded or committed.
    #[error(transparent)]
    Repository(#[from] daftari_persistence::RepositoryError),
    /// Reading or writing a file failed.
    #[error("io error on {path}: {source}")]
    Io {
        /// The path that failed.
        path: String,
        /// The underlying io error.
        #[source]
        source: std::io::Error,
    },
    /// A JSON file was well-formed as a file but not in the shape a command
    /// expected (e.g. `post --entry`'s posted-entry shape).
    #[error("malformed json in {path}: {source}")]
    Json {
        /// The path that failed to parse.
        path: String,
        /// The underlying JSON error.
        #[source]
        source: serde_json::Error,
    },
    /// The chart-of-accounts fixture was malformed.
    #[error(transparent)]
    Chart(#[from] daftari_core::ChartError),
    /// The journal fixture was malformed.
    #[error(transparent)]
    Journal(#[from] daftari_core::EntryError),
    /// The persisted event log was malformed.
    #[error(transparent)]
    Log(#[from] daftari_store::LogError),
    /// A date string (e.g. `--as-of`) was not valid `YYYY-MM-DD`.
    #[error(transparent)]
    Date(#[from] daftari_core::DateError),
    /// Posting an entry to the ledger failed.
    #[error(transparent)]
    Ledger(#[from] daftari_store::LedgerError),
    /// A posting targeted a locked fiscal period.
    #[error(transparent)]
    Guard(#[from] daftari_period::GuardError),
    /// A balance query failed (no postings and no fixed currency to
    /// denominate a zero in, or postings spanning more than one currency
    /// with nothing to resolve a single figure from).
    #[error(transparent)]
    Balance(#[from] daftari_store::BalanceError),
    /// A required `--as-of` date was not supplied.
    #[error("this command requires --as-of")]
    MissingAsOf,
    /// An `--account <code>` flag named a code not present in the chart.
    #[error("no account with code {0:?} in the chart")]
    UnknownAccountCode(String),
    /// A single-currency balance was requested for an account whose history
    /// spans more than one currency.
    #[error("account {0:?} has balances in more than one currency; use `report` instead")]
    AmbiguousCurrency(String),
    /// The `--key` flag's value was not a valid idempotency key (currently,
    /// only an empty string is invalid).
    #[error(transparent)]
    IdempotencyKey(#[from] daftari_store::IdempotencyError),
    /// A `--currency` code was not a valid currency.
    #[error(transparent)]
    Currency(#[from] daftari_core::CurrencyError),
    /// A `--query` string failed to lex, parse, or evaluate.
    #[error("query error: {0}")]
    Query(String),
    /// A command-line option had a value outside its accepted domain.
    #[error("invalid value for {argument}: {message}")]
    InvalidArgument {
        /// The option name.
        argument: &'static str,
        /// Why the value is invalid.
        message: String,
    },
    /// A persisted or requested deterministic counter has no next value.
    #[error("{0} counter is exhausted")]
    StateExhausted(&'static str),
}

impl CliError {
    /// Wraps an io error with the path that produced it, for a clearer
    /// message than a bare `std::io::Error` gives on its own.
    pub fn io(path: impl Into<String>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }

    /// Wraps a JSON parse error with the path that produced it.
    pub fn json(path: impl Into<String>, source: serde_json::Error) -> Self {
        Self::Json {
            path: path.into(),
            source,
        }
    }
}
