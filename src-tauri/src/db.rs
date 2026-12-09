//! SQLite connection setup and versioned migrations.
//!
//! Migrations are plain SQL files embedded at compile time. Each applied
//! migration is recorded with a checksum; if an applied migration's SQL later
//! changes, startup fails rather than running against an unknown schema.
//! A database written by a newer FinanceCore version is refused.

use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use crate::error::{AppError, AppResult};

pub struct Migration {
    pub version: i64,
    pub name: &'static str,
    pub sql: &'static str,
}

pub const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "core_schema",
        sql: include_str!("../migrations/0001_core_schema.sql"),
    },
    Migration {
        version: 2,
        name: "ledger_integrity",
        sql: include_str!("../migrations/0002_ledger_integrity.sql"),
    },
];

pub fn latest_version() -> i64 {
    MIGRATIONS.last().map_or(0, |m| m.version)
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MigrationReport {
    pub from_version: i64,
    pub to_version: i64,
    pub applied: Vec<i64>,
    pub backup_path: Option<String>,
}

/// Open (or create) a database file and apply connection settings.
pub fn open(path: &Path) -> AppResult<Connection> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let conn = Connection::open(path)?;
    configure(&conn)?;
    Ok(conn)
}

pub fn open_in_memory() -> AppResult<Connection> {
    let conn = Connection::open_in_memory()?;
    configure(&conn)?;
    Ok(conn)
}

fn configure(conn: &Connection) -> AppResult<()> {
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         PRAGMA journal_mode = WAL;
         PRAGMA synchronous = FULL;
         PRAGMA trusted_schema = OFF;",
    )?;
    let fk: i64 = conn.query_row("PRAGMA foreign_keys", [], |r| r.get(0))?;
    if fk != 1 {
        return Err(AppError::validation(
            "SQLite foreign key enforcement is unavailable",
        ));
    }
    Ok(())
}

/// 64-bit FNV-1a; detects accidental edits to applied migrations (not a security control).
pub fn checksum(sql: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in sql.bytes().filter(|b| *b != b'\r') {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn ensure_migrations_table(conn: &Connection) -> AppResult<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version    INTEGER PRIMARY KEY,
            name       TEXT NOT NULL,
            checksum   TEXT NOT NULL,
            applied_at TEXT NOT NULL
        ) STRICT;",
    )?;
    Ok(())
}

pub fn current_version(conn: &Connection) -> AppResult<i64> {
    let exists: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'schema_migrations'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    if exists.is_none() {
        return Ok(0);
    }
    Ok(conn.query_row(
        "SELECT ifnull(max(version), 0) FROM schema_migrations",
        [],
        |r| r.get(0),
    )?)
}

/// Verify applied migrations and return those still pending.
pub fn pending_migrations(conn: &Connection) -> AppResult<Vec<&'static Migration>> {
    ensure_migrations_table(conn)?;
    let mut stmt =
        conn.prepare("SELECT version, checksum FROM schema_migrations ORDER BY version")?;
    let applied: Vec<(i64, String)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    for (version, stored) in &applied {
        match MIGRATIONS.iter().find(|m| m.version == *version) {
            None => {
                return Err(AppError::SchemaTooNew {
                    found: *version,
                    supported: latest_version(),
                })
            }
            Some(m) if checksum(m.sql) != *stored => {
                return Err(AppError::MigrationChecksumMismatch { version: *version })
            }
            Some(_) => {}
        }
    }
    Ok(MIGRATIONS
        .iter()
        .filter(|m| !applied.iter().any(|(v, _)| *v == m.version))
        .collect())
}

/// Apply all pending migrations, each in its own transaction.
pub fn migrate(conn: &mut Connection) -> AppResult<MigrationReport> {
    let from_version = current_version(conn)?;
    let pending = pending_migrations(conn)?;
    let mut applied = Vec::with_capacity(pending.len());
    for migration in pending {
        let tx = conn.transaction()?;
        tx.execute_batch(migration.sql)?;
        tx.execute(
            "INSERT INTO schema_migrations (version, name, checksum, applied_at)
             VALUES (?1, ?2, ?3, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
            params![migration.version, migration.name, checksum(migration.sql)],
        )?;
        tx.commit()?;
        applied.push(migration.version);
    }
    Ok(MigrationReport {
        from_version,
        to_version: current_version(conn)?,
        applied,
        backup_path: None,
    })
}

/// Open a database file, snapshot it if an existing schema is about to be
/// upgraded, then migrate.
pub fn open_and_migrate(path: &Path) -> AppResult<(Connection, MigrationReport)> {
    let mut conn = open(path)?;
    let existing_version = current_version(&conn)?;
    let pending = pending_migrations(&conn)?;
    let mut backup_path = None;
    if existing_version > 0 && !pending.is_empty() {
        let target = backup_file_name(path, existing_version);
        conn.execute("VACUUM INTO ?1", params![target.to_string_lossy()])?;
        backup_path = Some(target.to_string_lossy().into_owned());
    }
    let mut report = migrate(&mut conn)?;
    report.backup_path = backup_path;
    Ok((conn, report))
}

fn backup_file_name(path: &Path, version: i64) -> PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let name = path
        .file_name()
        .map_or_else(|| "financecore.sqlite3".into(), |n| n.to_string_lossy());
    path.with_file_name(format!("{name}.pre-v{version}-{stamp}.bak"))
}

/// UTC timestamp from SQLite, so all stored times share one clock and format.
pub fn now(conn: &Connection) -> AppResult<String> {
    Ok(
        conn.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now')", [], |r| {
            r.get(0)
        })?,
    )
}
