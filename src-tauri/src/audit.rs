//! Append-only audit trail. The database rejects updates and deletes.

use rusqlite::{params, Connection};
use serde::Serialize;

use crate::db;
use crate::error::AppResult;

/// The only actor in Sprint 001: a single local user. Multi-user identity is future work.
pub const LOCAL_USER: &str = "local-user";
pub const SYSTEM: &str = "system";

pub struct NewEvent<'a> {
    pub organization_id: Option<i64>,
    pub actor: &'a str,
    pub action: &'a str,
    pub entity_type: Option<&'a str>,
    pub entity_id: Option<i64>,
    pub detail: serde_json::Value,
}

pub fn record(conn: &Connection, event: NewEvent<'_>) -> AppResult<i64> {
    let occurred_at = db::now(conn)?;
    conn.execute(
        "INSERT INTO audit_events (organization_id, occurred_at, actor, action, entity_type, entity_id, detail_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            event.organization_id,
            occurred_at,
            event.actor,
            event.action,
            event.entity_type,
            event.entity_id,
            event.detail.to_string()
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditEventDto {
    pub id: i64,
    pub organization_id: Option<i64>,
    pub organization_name: Option<String>,
    pub occurred_at: String,
    pub actor: String,
    pub action: String,
    pub entity_type: Option<String>,
    pub entity_id: Option<i64>,
    pub detail: serde_json::Value,
}

/// Most recent events first. With an organization, returns that organization's
/// events plus application-level events (which belong to no organization).
pub fn list(
    conn: &Connection,
    organization_id: Option<i64>,
    limit: u32,
) -> AppResult<Vec<AuditEventDto>> {
    let mut stmt = conn.prepare(
        "SELECT e.id, e.organization_id, o.name, e.occurred_at, e.actor, e.action,
                e.entity_type, e.entity_id, e.detail_json
         FROM audit_events e
         LEFT JOIN organizations o ON o.id = e.organization_id
         WHERE (?1 IS NULL OR e.organization_id = ?1 OR e.organization_id IS NULL)
         ORDER BY e.id DESC
         LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![organization_id, limit], |r| {
        let detail: String = r.get(8)?;
        Ok(AuditEventDto {
            id: r.get(0)?,
            organization_id: r.get(1)?,
            organization_name: r.get(2)?,
            occurred_at: r.get(3)?,
            actor: r.get(4)?,
            action: r.get(5)?,
            entity_type: r.get(6)?,
            entity_id: r.get(7)?,
            detail: serde_json::from_str(&detail).unwrap_or(serde_json::Value::Null),
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}
