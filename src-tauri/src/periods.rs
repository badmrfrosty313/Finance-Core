//! Fiscal period lifecycle.
//!
//! ```text
//!   open --close(reason)--> closed --lock(reason)--> closed + locked (permanent)
//!     ^                        |
//!     +----reopen(reason)------+
//! ```
//!
//! * Entries can be drafted and posted only in an open period.
//! * A period with draft entries cannot be closed (finish or delete them first).
//! * A locked period never changes again and cannot be deleted.
//! * Every transition needs an actor and a reason. The database refuses a
//!   transition without them and writes the audit event itself, in the same
//!   statement (migration 0003), so lifecycle history cannot be skipped.

use rusqlite::{params, Transaction};

use crate::db;
use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Transition {
    Close,
    Reopen,
    Lock,
}

fn require(text: &str, what: &str) -> AppResult<()> {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 500 {
        return Err(AppError::validation(format!(
            "{what} is required (maximum 500 characters)"
        )));
    }
    Ok(())
}

fn transition(
    tx: &Transaction<'_>,
    organization_id: i64,
    period_id: i64,
    actor: &str,
    reason: &str,
    kind: Transition,
) -> AppResult<()> {
    require(actor, "an actor")?;
    require(reason, "a reason")?;
    let (status, locked): (String, bool) = tx
        .query_row(
            "SELECT status, locked_at IS NOT NULL FROM fiscal_periods WHERE id = ?1 AND organization_id = ?2",
            params![period_id, organization_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => {
                AppError::NotFound(format!("fiscal period {period_id} for this organization"))
            }
            other => other.into(),
        })?;
    if locked {
        return Err(AppError::validation(
            "the fiscal period is locked and cannot change",
        ));
    }
    let (expected, new_status, lock) = match kind {
        Transition::Close => ("open", "closed", false),
        Transition::Reopen => ("closed", "open", false),
        Transition::Lock => ("closed", "closed", true),
    };
    if status != expected {
        return Err(AppError::validation(format!(
            "the fiscal period is {status}; that change requires it to be {expected}"
        )));
    }
    let previous: Option<String> = tx.query_row(
        "SELECT status_changed_at FROM fiscal_periods WHERE id = ?1 AND organization_id = ?2",
        params![period_id, organization_id],
        |r| r.get(0),
    )?;
    let now = db::next_timestamp(tx, previous.as_deref())?;
    tx.execute(
        "UPDATE fiscal_periods
         SET status = ?1,
             locked_at = CASE WHEN ?2 THEN ?3 ELSE locked_at END,
             status_changed_at = ?3, status_changed_by = ?4, status_reason = ?5
         WHERE id = ?6 AND organization_id = ?7",
        params![
            new_status,
            lock,
            now,
            actor.trim(),
            reason.trim(),
            period_id,
            organization_id
        ],
    )?;
    Ok(())
}

pub fn close(
    tx: &Transaction<'_>,
    organization_id: i64,
    period_id: i64,
    actor: &str,
    reason: &str,
) -> AppResult<()> {
    transition(
        tx,
        organization_id,
        period_id,
        actor,
        reason,
        Transition::Close,
    )
}

pub fn reopen(
    tx: &Transaction<'_>,
    organization_id: i64,
    period_id: i64,
    actor: &str,
    reason: &str,
) -> AppResult<()> {
    transition(
        tx,
        organization_id,
        period_id,
        actor,
        reason,
        Transition::Reopen,
    )
}

pub fn lock(
    tx: &Transaction<'_>,
    organization_id: i64,
    period_id: i64,
    actor: &str,
    reason: &str,
) -> AppResult<()> {
    transition(
        tx,
        organization_id,
        period_id,
        actor,
        reason,
        Transition::Lock,
    )
}
