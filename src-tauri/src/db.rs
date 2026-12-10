//! SQLite connection setup and versioned migrations.
//!
//! Migrations are plain SQL files embedded at compile time. Each applied
//! migration is recorded with a checksum; if an applied migration's SQL later
//! changes, startup fails rather than running against an unknown schema.
//! A database written by a newer FinanceCore version is refused.
//!
//! Upgrades are all-or-nothing: every pending migration and the audit event
//! that records the upgrade run in one transaction. Before an existing file is
//! upgraded it is copied with `VACUUM INTO`, and the copy is verified
//! (integrity check, foreign keys, schema version, row counts) before the
//! upgrade starts.

use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OpenFlags, OptionalExtension, Transaction};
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
    Migration {
        version: 3,
        name: "integrity_hardening",
        sql: include_str!("../migrations/0003_integrity_hardening.sql"),
    },
    Migration {
        version: 4,
        name: "final_review_hardening",
        sql: include_str!("../migrations/0004_final_review_hardening.sql"),
    },
    Migration {
        version: 5,
        name: "audit_hash_chain",
        sql: include_str!("../migrations/0005_audit_hash_chain.sql"),
    },
];

pub fn latest_version() -> i64 {
    latest_in(MIGRATIONS)
}

fn latest_in(migrations: &[Migration]) -> i64 {
    migrations.last().map_or(0, |m| m.version)
}

/// Tables whose row counts must match between a database and its backup.
const VERIFIED_TABLES: &[&str] = &[
    "organizations",
    "fiscal_periods",
    "accounts",
    "journal_entries",
    "journal_lines",
    "budget_versions",
    "budget_lines",
    "audit_events",
    "audit_chain",
    "imported_files",
    "import_batches",
    "source_rows",
    "app_settings",
];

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
         PRAGMA trusted_schema = OFF;
         PRAGMA recursive_triggers = ON;",
    )?;
    // Defense in depth: with recursive triggers on, rows deleted by REPLACE
    // conflict resolution also run DELETE triggers. Migration 0003 blocks
    // REPLACE at the schema level for every writer regardless.
    for pragma in ["foreign_keys", "recursive_triggers"] {
        let on: i64 = conn.query_row(&format!("PRAGMA {pragma}"), [], |r| r.get(0))?;
        if on != 1 {
            return Err(AppError::validation(format!(
                "SQLite setting {pragma} could not be enabled"
            )));
        }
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
    pending_in(conn, MIGRATIONS)
}

fn pending_in<'m>(conn: &Connection, migrations: &'m [Migration]) -> AppResult<Vec<&'m Migration>> {
    ensure_migrations_table(conn)?;
    let mut stmt =
        conn.prepare("SELECT version, checksum FROM schema_migrations ORDER BY version")?;
    let applied: Vec<(i64, String)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    for (version, stored) in &applied {
        match migrations.iter().find(|m| m.version == *version) {
            None => {
                return Err(AppError::SchemaTooNew {
                    found: *version,
                    supported: latest_in(migrations),
                })
            }
            Some(m) if checksum(m.sql) != *stored => {
                return Err(AppError::MigrationChecksumMismatch { version: *version })
            }
            Some(_) => {}
        }
    }
    Ok(migrations
        .iter()
        .filter(|m| !applied.iter().any(|(v, _)| *v == m.version))
        .collect())
}

/// Apply all pending migrations.
pub fn migrate(conn: &mut Connection) -> AppResult<MigrationReport> {
    migrate_with(conn, MIGRATIONS, None)
}

/// Apply pending migrations from `migrations` in one transaction, together
/// with the audit event that records the upgrade. On any error nothing is
/// applied. `backup_path` is recorded in the report and the audit event.
pub fn migrate_with(
    conn: &mut Connection,
    migrations: &[Migration],
    backup_path: Option<&Path>,
) -> AppResult<MigrationReport> {
    let from_version = current_version(conn)?;
    let pending = pending_in(conn, migrations)?;
    let backup_path = backup_path.map(|p| p.to_string_lossy().into_owned());
    if pending.is_empty() {
        return Ok(MigrationReport {
            from_version,
            to_version: from_version,
            applied: Vec::new(),
            backup_path,
        });
    }
    let chain_existed = crate::audit::chain_exists(conn)?;
    let tx = conn.transaction()?;
    // Events already present are sealed before the upgrade adds its own: as
    // `legacy` when this upgrade introduces the chain, otherwise as `external`
    // (FinanceCore seals its own events before committing, so unsealed ones
    // were written by another program).
    let mut applied = Vec::with_capacity(pending.len());
    for migration in &pending {
        tx.execute_batch(migration.sql)?;
        tx.execute(
            "INSERT INTO schema_migrations (version, name, checksum, applied_at)
             VALUES (?1, ?2, ?3, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
            params![migration.version, migration.name, checksum(migration.sql)],
        )?;
        applied.push(migration.version);
    }
    let to_version = current_version(&tx)?;
    crate::audit::seal(
        &tx,
        if chain_existed {
            crate::audit::Provenance::External
        } else {
            crate::audit::Provenance::Legacy
        },
    )?;
    crate::content_seal::seal_new(
        &tx,
        if chain_existed {
            crate::content_seal::Occasion::Outside
        } else {
            crate::content_seal::Occasion::Upgrade
        },
    )?;
    let has_audit: Option<i64> = tx
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'audit_events'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    if has_audit.is_some() {
        let backup_file = backup_path
            .as_deref()
            .and_then(|p| Path::new(p).file_name())
            .map(|n| n.to_string_lossy().into_owned());
        crate::audit::record(
            &tx,
            crate::audit::NewEvent {
                organization_id: None,
                actor: crate::audit::SYSTEM,
                action: "database.migrated",
                entity_type: Some("database"),
                entity_id: None,
                detail: serde_json::json!({
                    "fromVersion": from_version,
                    "toVersion": to_version,
                    "applied": applied,
                    "backupFile": backup_file,
                }),
            },
        )?;
    }
    commit(tx)?;
    Ok(MigrationReport {
        from_version,
        to_version,
        applied,
        backup_path,
    })
}

/// Open a database file, take and verify a backup if an existing schema is
/// about to be upgraded, then migrate.
pub fn open_and_migrate(path: &Path) -> AppResult<(Connection, MigrationReport)> {
    open_and_migrate_with(path, MIGRATIONS)
}

pub fn open_and_migrate_with(
    path: &Path,
    migrations: &[Migration],
) -> AppResult<(Connection, MigrationReport)> {
    let mut conn = open(path)?;
    let existing_version = current_version(&conn)?;
    let pending = pending_in(&conn, migrations)?;
    let mut backup = None;
    if existing_version > 0 && !pending.is_empty() {
        let target = backup_file_name(path, existing_version)?;
        conn.execute("VACUUM INTO ?1", params![target.to_string_lossy()])?;
        verify_backup(&conn, &target)?;
        backup = Some(target);
    }
    match migrate_with(&mut conn, migrations, backup.as_deref()) {
        Ok(report) => {
            // Label (and seal) any events another program wrote since the
            // last run, so they are visible as external from now on.
            commit(begin(&mut conn)?)?;
            Ok((conn, report))
        }
        Err(err) => Err(AppError::MigrationFailed {
            reason: err.to_string(),
            version: existing_version,
            backup_path: backup.map(|p| p.to_string_lossy().into_owned()),
        }),
    }
}

/// Begin a FinanceCore write transaction. Audit events that are unsealed at
/// this point were not written by FinanceCore; they are sealed first, as
/// `external`, so they stay identifiable.
pub fn begin(conn: &mut Connection) -> AppResult<Transaction<'_>> {
    let tx = conn.transaction()?;
    crate::audit::seal(&tx, crate::audit::Provenance::External)?;
    // Entries posted or budgets adopted by another program get a content seal
    // flagged as such, so they too stay identifiable.
    crate::content_seal::seal_new(&tx, crate::content_seal::Occasion::Outside)?;
    Ok(tx)
}

/// Seal what the transaction posted or adopted (content seals) and all of its
/// audit events (hash chain), then commit. The seals and the change are
/// committed together or not at all.
pub fn commit(tx: Transaction<'_>) -> AppResult<()> {
    crate::content_seal::seal_new(&tx, crate::content_seal::Occasion::App)?;
    crate::audit::seal(&tx, crate::audit::Provenance::App)?;
    tx.commit()?;
    Ok(())
}

/// Check that `backup` is a sound, complete copy of the database open on `source`:
/// SQLite integrity check, no foreign key violations, same schema version, and
/// the same row count in every verified table.
pub fn verify_backup(source: &Connection, backup: &Path) -> AppResult<()> {
    let fail = |what: String| AppError::BackupFailed(format!("{}: {what}", backup.display()));
    let copy = Connection::open_with_flags(backup, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let integrity: Vec<String> = copy
        .prepare("PRAGMA integrity_check")?
        .query_map([], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    if integrity != ["ok"] {
        return Err(fail(format!("integrity check reported {integrity:?}")));
    }
    let fk_violations = copy
        .prepare("PRAGMA foreign_key_check")?
        .query_map([], |_| Ok(()))?
        .count();
    if fk_violations > 0 {
        return Err(fail(format!("{fk_violations} foreign key violations")));
    }
    let (expected, found) = (current_version(source)?, current_version(&copy)?);
    if expected != found {
        return Err(fail(format!("schema version {found}, expected {expected}")));
    }
    for table in VERIFIED_TABLES {
        let exists = |c: &Connection| -> AppResult<bool> {
            Ok(c.query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                params![table],
                |r| r.get::<_, i64>(0),
            )? > 0)
        };
        if !exists(source)? {
            continue;
        }
        if !exists(&copy)? {
            return Err(fail(format!("table {table} is missing")));
        }
        // `table` comes from the fixed list above, never from input.
        let sql = format!("SELECT count(*) FROM {table}");
        let a: i64 = source.query_row(&sql, [], |r| r.get(0))?;
        let b: i64 = copy.query_row(&sql, [], |r| r.get(0))?;
        if a != b {
            return Err(fail(format!("{table} has {b} rows, expected {a}")));
        }
    }
    if crate::audit::chain_exists(source)? {
        let (a, b) = (
            crate::audit::verify_chain(source)?.checkpoint,
            crate::audit::verify_chain(&copy)?.checkpoint,
        );
        if a != b {
            return Err(fail(format!("audit chain head is {b:?}, expected {a:?}")));
        }
    }
    Ok(())
}

/// A backup name that does not exist yet: `<file>.pre-v<N>-<unix millis>[-k].bak`.
fn backup_file_name(path: &Path, version: i64) -> AppResult<PathBuf> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    backup_file_name_at(path, version, stamp)
}

fn backup_file_name_at(path: &Path, version: i64, stamp: u128) -> AppResult<PathBuf> {
    let name = path
        .file_name()
        .map_or_else(|| "financecore.sqlite3".into(), |n| n.to_string_lossy());
    for attempt in 0..1000_u32 {
        let suffix = if attempt == 0 {
            String::new()
        } else {
            format!("-{attempt}")
        };
        let candidate = path.with_file_name(format!("{name}.pre-v{version}-{stamp}{suffix}.bak"));
        if !candidate.exists() {
            return Ok(candidate);
        }
    }
    Err(AppError::BackupFailed(
        "could not choose an unused backup file name".into(),
    ))
}

/// UTC timestamp from SQLite, so all stored times share one clock and format.
/// A status-change timestamp that is strictly later than `previous`: the
/// current time, or `previous` plus one millisecond when the clock has not
/// moved past it (two changes in the same millisecond, or a clock step back).
/// Period and budget transitions require a new timestamp for every change.
pub fn next_timestamp(conn: &Connection, previous: Option<&str>) -> AppResult<String> {
    Ok(conn.query_row(
        "SELECT CASE
                    WHEN ?1 IS NOT NULL AND strftime('%Y-%m-%dT%H:%M:%fZ', 'now') <= ?1
                    THEN strftime('%Y-%m-%dT%H:%M:%fZ', ?1, '+0.001 seconds')
                    ELSE strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
                END",
        params![previous],
        |r| r.get(0),
    )?)
}

pub fn now(conn: &Connection) -> AppResult<String> {
    Ok(
        conn.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now')", [], |r| {
            r.get(0)
        })?,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_names_never_overwrite_an_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("financecore.sqlite3");
        let first = backup_file_name_at(&db, 2, 1234).unwrap();
        assert!(first.ends_with("financecore.sqlite3.pre-v2-1234.bak"));
        std::fs::write(&first, b"existing").unwrap();
        let second = backup_file_name_at(&db, 2, 1234).unwrap();
        assert!(second.ends_with("financecore.sqlite3.pre-v2-1234-1.bak"));
        std::fs::write(&second, b"existing").unwrap();
        let third = backup_file_name_at(&db, 2, 1234).unwrap();
        assert!(third.ends_with("financecore.sqlite3.pre-v2-1234-2.bak"));
    }

    #[test]
    fn connections_enable_foreign_keys_and_recursive_triggers() {
        let conn = open_in_memory().unwrap();
        for pragma in ["foreign_keys", "recursive_triggers"] {
            let on: i64 = conn
                .query_row(&format!("PRAGMA {pragma}"), [], |r| r.get(0))
                .unwrap();
            assert_eq!(on, 1, "{pragma}");
        }
    }
}
