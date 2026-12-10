//! Budget version lifecycle: draft -> adopted -> archived.
//!
//! Lines can be added or changed only while a version is a draft, so an adopted
//! budget, and every variance reported against it, stays fixed. The database
//! enforces this and writes the audit event for each transition (migration 0003).

use rusqlite::{params, OptionalExtension, Transaction};

use crate::db;
use crate::error::{AppError, AppResult};

fn set_status(
    tx: &Transaction<'_>,
    organization_id: i64,
    version_id: i64,
    from: &str,
    to: &str,
    actor: &str,
) -> AppResult<()> {
    if actor.trim().is_empty() {
        return Err(AppError::validation(
            "a budget status change requires an actor",
        ));
    }
    let previous: Option<String> = tx
        .query_row(
            "SELECT status_changed_at FROM budget_versions WHERE id = ?1 AND organization_id = ?2",
            params![version_id, organization_id],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    let now = db::next_timestamp(tx, previous.as_deref())?;
    let changed = tx.execute(
        "UPDATE budget_versions SET status = ?1, status_changed_at = ?2, status_changed_by = ?3
         WHERE id = ?4 AND organization_id = ?5 AND status = ?6",
        params![to, now, actor.trim(), version_id, organization_id, from],
    )?;
    if changed == 0 {
        return Err(AppError::NotFound(format!(
            "{from} budget version {version_id} for this organization"
        )));
    }
    Ok(())
}

/// Adopt a draft version. At most one version per fiscal year can be adopted.
pub fn adopt(
    tx: &Transaction<'_>,
    organization_id: i64,
    version_id: i64,
    actor: &str,
) -> AppResult<()> {
    set_status(tx, organization_id, version_id, "draft", "adopted", actor)
}

pub fn archive(
    tx: &Transaction<'_>,
    organization_id: i64,
    version_id: i64,
    actor: &str,
) -> AppResult<()> {
    set_status(
        tx,
        organization_id,
        version_id,
        "adopted",
        "archived",
        actor,
    )
}
