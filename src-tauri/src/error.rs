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
