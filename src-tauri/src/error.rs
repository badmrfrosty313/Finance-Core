use serde::{Serialize, Serializer};

use crate::money::MoneyError;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("database error: {0}")]
    Database(#[from] rusqlite::Error),
    #[error(transparent)]
    Money(#[from] MoneyError),
    #[error("{0}")]
    Validation(String),
    #[error("{0} not found")]
    NotFound(String),
    #[error("database schema version {found} is newer than this application supports ({supported}); update FinanceCore")]
    SchemaTooNew { found: i64, supported: i64 },
    #[error("migration {version} was modified after it was applied; refusing to continue")]
    MigrationChecksumMismatch { version: i64 },
    #[error("file system error: {0}")]
    Io(#[from] std::io::Error),
    #[error("application state is unavailable")]
    StateUnavailable,
    /// A reported figure failed its own reconciliation check. Never expected;
    /// reporting stops rather than showing numbers that do not tie out.
    #[error("integrity check failed: {0}")]
    Integrity(String),
    #[error("{}", migration_failed_message(.reason, *.version, .backup_path.as_deref()))]
    MigrationFailed {
        reason: String,
        version: i64,
        backup_path: Option<String>,
    },
    #[error("the pre-upgrade backup failed verification, so the database was not upgraded: {0}")]
    BackupFailed(String),
    /// The database could not be opened at launch; every command reports why.
    #[error("FinanceCore could not open its database: {0}")]
    Startup(String),
}

fn migration_failed_message(reason: &str, version: i64, backup: Option<&str>) -> String {
    let backup = backup.map_or_else(String::new, |path| {
        format!(" A verified backup taken before the upgrade is at {path}.")
    });
    format!(
        "the database upgrade failed and was rolled back; the database is unchanged at schema version {version}.{backup} Reason: {reason}"
    )
}

impl AppError {
    pub fn validation(message: impl Into<String>) -> AppError {
        AppError::Validation(message.into())
    }

    fn kind(&self) -> &'static str {
        match self {
            AppError::Database(_) => "database",
            AppError::Money(_) => "money",
            AppError::Validation(_) => "validation",
            AppError::NotFound(_) => "not_found",
            AppError::SchemaTooNew { .. } | AppError::MigrationChecksumMismatch { .. } => "schema",
            AppError::Io(_) => "io",
            AppError::StateUnavailable => "state",
            AppError::Integrity(_) => "integrity",
            AppError::MigrationFailed { .. } | AppError::BackupFailed(_) => "schema",
            AppError::Startup(_) => "startup",
        }
    }
}

/// Errors cross the IPC boundary as `{ kind, message }`.
impl Serialize for AppError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Wire<'a> {
            kind: &'a str,
            message: String,
        }
        Wire {
            kind: self.kind(),
            message: self.to_string(),
        }
        .serialize(serializer)
    }
}

pub type AppResult<T> = Result<T, AppError>;
