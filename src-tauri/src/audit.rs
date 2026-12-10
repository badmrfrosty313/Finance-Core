//! Append-only, hash-chained audit trail.
//!
//! The database rejects updates and deletes of audit events (migration 0002)
//! and keeps the chain table append-only and in order (migration 0005). This
//! module computes the SHA-256 chain, which SQLite cannot: every FinanceCore
//! transaction seals its own events before committing ([`crate::db::commit`]),
//! and [`verify_chain`] recomputes the whole chain. See ADR-019.

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use sha2::{Digest, Sha256};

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
    /// `app`, `legacy` or `external` once sealed; `None` if not sealed yet.
    pub provenance: Option<String>,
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
                e.entity_type, e.entity_id, e.detail_json, c.provenance
         FROM audit_events e
         LEFT JOIN organizations o ON o.id = e.organization_id
         LEFT JOIN audit_chain c ON c.event_id = e.id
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
            provenance: r.get(9)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

// --- Hash chain ---------------------------------------------------------------------------

/// `prev_hash` of the first sealed event.
pub const GENESIS: &str = "0000000000000000000000000000000000000000000000000000000000000000";
const DOMAIN: &[u8] = b"FinanceCore audit chain v1\0";

/// Who wrote a sealed event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provenance {
    /// Written by FinanceCore and sealed in the same transaction.
    App,
    /// Existed before the chain was introduced; sealed during that upgrade.
    Legacy,
    /// Found unsealed when a FinanceCore transaction began: written by another program.
    External,
}

impl Provenance {
    pub fn as_str(self) -> &'static str {
        match self {
            Provenance::App => "app",
            Provenance::Legacy => "legacy",
            Provenance::External => "external",
        }
    }
}

/// One stored audit event, exactly as the chain hashes it.
struct StoredEvent {
    id: i64,
    organization_id: Option<i64>,
    occurred_at: String,
    actor: String,
    action: String,
    entity_type: Option<String>,
    entity_id: Option<i64>,
    detail_json: String,
}

impl StoredEvent {
    const COLUMNS: &'static str = "e.id, e.organization_id, e.occurred_at, e.actor, e.action, e.entity_type, e.entity_id, e.detail_json";

    fn from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<StoredEvent> {
        Ok(StoredEvent {
            id: r.get(0)?,
            organization_id: r.get(1)?,
            occurred_at: r.get(2)?,
            actor: r.get(3)?,
            action: r.get(4)?,
            entity_type: r.get(5)?,
            entity_id: r.get(6)?,
            detail_json: r.get(7)?,
        })
    }

    /// SHA-256 over a domain tag and length-prefixed fields, so no two different
    /// events (or field boundaries) can produce the same input.
    fn hash(&self, provenance: &str, prev_hash: &str) -> String {
        fn field(h: &mut Sha256, value: Option<&str>) {
            match value {
                None => h.update([0u8]),
                Some(v) => {
                    h.update([1u8]);
                    h.update((v.len() as u64).to_be_bytes());
                    h.update(v.as_bytes());
                }
            }
        }
        let id = self.id.to_string();
        let org = self.organization_id.map(|v| v.to_string());
        let entity_id = self.entity_id.map(|v| v.to_string());
        let mut h = Sha256::new();
        h.update(DOMAIN);
        for value in [
            Some(id.as_str()),
            org.as_deref(),
            Some(self.occurred_at.as_str()),
            Some(self.actor.as_str()),
            Some(self.action.as_str()),
            self.entity_type.as_deref(),
            entity_id.as_deref(),
            Some(self.detail_json.as_str()),
            Some(provenance),
            Some(prev_hash),
        ] {
            field(&mut h, value);
        }
        h.finalize().iter().map(|b| format!("{b:02x}")).collect()
    }
}

/// Whether the database has the chain table (migration 0005 or later).
pub fn chain_exists(conn: &Connection) -> AppResult<bool> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'audit_chain'",
            [],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

fn head(conn: &Connection) -> AppResult<String> {
    Ok(conn
        .query_row(
            "SELECT hash FROM audit_chain ORDER BY event_id DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or_else(|| GENESIS.to_string()))
}

/// Seal every unsealed audit event, oldest first, with `provenance`. Call
/// inside the transaction that wrote the events. Returns how many were sealed.
pub fn seal(conn: &Connection, provenance: Provenance) -> AppResult<usize> {
    if !chain_exists(conn)? {
        return Ok(0);
    }
    let mut stmt = conn.prepare(&format!(
        "SELECT {} FROM audit_events e
         WHERE e.id > ifnull((SELECT max(event_id) FROM audit_chain), -9223372036854775808)
         ORDER BY e.id",
        StoredEvent::COLUMNS
    ))?;
    let events: Vec<StoredEvent> = stmt
        .query_map([], StoredEvent::from_row)?
        .collect::<Result<_, _>>()?;
    let mut prev = head(conn)?;
    for event in &events {
        let hash = event.hash(provenance.as_str(), &prev);
        conn.execute(
            "INSERT INTO audit_chain (event_id, provenance, prev_hash, hash) VALUES (?1, ?2, ?3, ?4)",
            params![event.id, provenance.as_str(), prev, hash],
        )?;
        prev = hash;
    }
    Ok(events.len())
}

/// The result of recomputing the chain.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ChainReport {
    /// `verified`: every event sealed by FinanceCore and every hash correct.
    /// `attention`: hashes correct, but some events were written by another
    /// program (`external`) or are not sealed yet. `broken`: a sealed event or
    /// chain row was changed, removed or inserted.
    pub status: &'static str,
    pub events: i64,
    pub app: i64,
    pub legacy: i64,
    pub external: i64,
    pub unsealed: i64,
    /// Posted entries and adopted budgets whose content seal still matches.
    pub records_sealed: i64,
    /// Of those, records that were posted or adopted by another program.
    pub records_outside: i64,
    /// Posted entries and adopted budgets without a content seal yet.
    pub records_unsealed: i64,
    /// `"<event id>:<hash>"` of the newest sealed event. Recorded outside the
    /// database, it later proves the history up to that event is unchanged.
    pub checkpoint: Option<String>,
    /// The first problem found, if any.
    pub problem: Option<String>,
}

/// Recompute the whole chain from the stored events.
pub fn verify_chain(conn: &Connection) -> AppResult<ChainReport> {
    let mut report = ChainReport {
        status: "verified",
        events: 0,
        app: 0,
        legacy: 0,
        external: 0,
        unsealed: 0,
        records_sealed: 0,
        records_outside: 0,
        records_unsealed: 0,
        checkpoint: None,
        problem: None,
    };
    if !chain_exists(conn)? {
        report.status = "attention";
        report.problem = Some("this database has no audit chain".into());
        return Ok(report);
    }
    let mut broken: Option<String> = None;
    let orphans: Vec<i64> = conn
        .prepare(
            "SELECT event_id FROM audit_chain
             WHERE NOT EXISTS (SELECT 1 FROM audit_events e WHERE e.id = event_id)
             ORDER BY event_id LIMIT 1",
        )?
        .query_map([], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    if let Some(id) = orphans.first() {
        broken = Some(format!("audit event #{id} was deleted after it was sealed"));
    }
    let mut stmt = conn.prepare(&format!(
        "SELECT {}, c.provenance, c.prev_hash, c.hash
         FROM audit_events e LEFT JOIN audit_chain c ON c.event_id = e.id
         ORDER BY e.id",
        StoredEvent::COLUMNS
    ))?;
    let mut rows = stmt.query([])?;
    let mut expected_prev = GENESIS.to_string();
    let mut seen_unsealed = false;
    while let Some(row) = rows.next()? {
        let event = StoredEvent::from_row(row)?;
        let seal: Option<(String, String, String)> = match row.get::<_, Option<String>>(8)? {
            Some(p) => Some((p, row.get(9)?, row.get(10)?)),
            None => None,
        };
        report.events += 1;
        let Some((provenance, prev_hash, hash)) = seal else {
            seen_unsealed = true;
            report.unsealed += 1;
            continue;
        };
        match provenance.as_str() {
            "app" => report.app += 1,
            "legacy" => report.legacy += 1,
            _ => report.external += 1,
        }
        if broken.is_none() {
            if seen_unsealed {
                broken = Some(format!(
                    "audit event #{} is sealed after an unsealed event",
                    event.id
                ));
            } else if prev_hash != expected_prev {
                broken = Some(format!(
                    "the chain is interrupted before audit event #{}: an earlier event was removed, inserted or re-sealed",
                    event.id
                ));
            } else if event.hash(&provenance, &prev_hash) != hash {
                broken = Some(format!(
                    "audit event #{} no longer matches its seal: it was changed after it was recorded",
                    event.id
                ));
            }
        }
        expected_prev = hash.clone();
        report.checkpoint = Some(format!("{}:{hash}", event.id));
    }
    drop(rows);
    let content = crate::content_seal::verify(conn)?;
    report.records_sealed = content.sealed;
    report.records_outside = content.outside;
    report.records_unsealed = content.unsealed;
    if let Some(problem) = broken.or(content.broken) {
        report.status = "broken";
        report.problem = Some(problem);
    } else if report.external > 0 || report.unsealed > 0 {
        report.status = "attention";
        report.problem = Some(format!(
            "{} audit event(s) were written by another program{}",
            report.external + report.unsealed,
            if report.unsealed > 0 {
                " and are not sealed yet"
            } else {
                ""
            }
        ));
    } else if content.outside > 0 || content.unsealed > 0 {
        report.status = "attention";
        report.problem = Some(format!(
            "{} journal entries or budgets were posted or adopted by another program{}",
            content.outside + content.unsealed,
            if content.unsealed > 0 {
                " and are not sealed yet"
            } else {
                ""
            }
        ));
    }
    Ok(report)
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CheckpointResult {
    pub matches: bool,
    pub message: String,
}

/// Check a checkpoint (`"<event id>:<hash>"`) recorded earlier. A match proves
/// that the audit history up to that event is exactly what it was then, even
/// against someone who rebuilt the whole chain inside the database file.
pub fn verify_checkpoint(conn: &Connection, checkpoint: &str) -> AppResult<CheckpointResult> {
    let parsed = checkpoint.trim().split_once(':').and_then(|(id, hash)| {
        let id: i64 = id.trim().parse().ok().filter(|v| *v > 0)?;
        let hash = hash.trim().to_ascii_lowercase();
        (hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit())).then_some((id, hash))
    });
    let Some((event_id, hash)) = parsed else {
        return Err(crate::error::AppError::validation(
            "a checkpoint looks like 1234:followed-by-64-hexadecimal-characters",
        ));
    };
    let report = verify_chain(conn)?;
    if report.status == "broken" {
        return Ok(CheckpointResult {
            matches: false,
            message: format!(
                "The audit chain itself is broken, so the checkpoint cannot be confirmed: {}.",
                report.problem.unwrap_or_default()
            ),
        });
    }
    let stored: Option<String> = conn
        .query_row(
            "SELECT hash FROM audit_chain WHERE event_id = ?1",
            params![event_id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(match stored {
        Some(h) if h == hash => CheckpointResult {
            matches: true,
            message: format!(
                "Checkpoint confirmed: the audit history up to event #{event_id} is unchanged."
            ),
        },
        Some(_) => CheckpointResult {
            matches: false,
            message: format!(
                "Checkpoint does NOT match: the audit history up to event #{event_id} was changed or rebuilt since the checkpoint was recorded."
            ),
        },
        None => CheckpointResult {
            matches: false,
            message: format!(
                "Event #{event_id} is not in this audit chain: it was removed, or the checkpoint belongs to another database."
            ),
        },
    })
}
