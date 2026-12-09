//! Content seals: tamper evidence for the books themselves (ADR-019).
//!
//! The audit hash chain proves the audit trail is unchanged. On its own it says
//! nothing about the ledger rows. So when an entry is posted, or a budget is
//! adopted, FinanceCore records a SHA-256 fingerprint of its content as an
//! audit event (`journal_entry.content_sealed`, `budget_version.content_sealed`),
//! and that event is sealed into the chain. Verification recomputes every
//! fingerprint from the current rows.
//!
//! A fingerprint covers what reports depend on: the entry or version, every
//! line, and the classification of what each line references (account code,
//! type, normal balance and cash flag; period year, number and dates; fund
//! restriction; organization base currency). Names and descriptions of
//! reference data, and period or budget status, may legitimately change later
//! and are not covered.

use std::collections::HashMap;

use rusqlite::types::ValueRef;
use rusqlite::{params, Connection};
use sha2::{Digest, Sha256};

use crate::audit::{self, NewEvent};
use crate::error::AppResult;

pub const ENTRY_SEALED: &str = "journal_entry.content_sealed";
pub const BUDGET_SEALED: &str = "budget_version.content_sealed";

/// Append the canonical encoding of `row`'s columns `first..first + columns`.
fn encode_row(
    out: &mut Vec<u8>,
    row: &rusqlite::Row<'_>,
    first: usize,
    columns: usize,
) -> rusqlite::Result<()> {
    fn field(out: &mut Vec<u8>, tag: u8, bytes: &[u8]) {
        out.push(tag);
        out.extend_from_slice(&(bytes.len() as u64).to_be_bytes());
        out.extend_from_slice(bytes);
    }
    for i in first..first + columns {
        match row.get_ref(i)? {
            ValueRef::Null => out.push(0),
            ValueRef::Integer(v) => field(out, 1, v.to_string().as_bytes()),
            // Not used by FinanceCore's STRICT tables; kept distinct if present.
            ValueRef::Real(v) => field(out, 2, format!("real:{v:e}").as_bytes()),
            ValueRef::Text(t) => field(out, 3, t),
            ValueRef::Blob(b) => field(out, 4, b),
        }
    }
    out.push(0xff);
    Ok(())
}

/// What a content seal covers, for one kind of record. `{filter}` in the SQL
/// is replaced by a single-record condition or by `1` (every record). Header
/// rows start with the record id; line rows start with the parent id, which
/// is not part of the encoding.
struct Kind {
    domain: &'static [u8],
    header_sql: &'static str,
    header_columns: usize,
    header_filter: &'static str,
    lines_sql: &'static str,
    line_columns: usize,
    lines_filter: &'static str,
}

const ENTRY: Kind = Kind {
    domain: b"FinanceCore journal entry v1\0",
    header_sql:
        "SELECT e.id, e.organization_id, o.base_currency, e.fiscal_period_id, p.fiscal_year,
                p.period_number, p.start_date, p.end_date, e.entry_number, e.entry_date,
                e.description, e.status, e.origin, e.import_batch_id, e.reverses_entry_id,
                e.posted_at, e.posted_by
         FROM journal_entries e
         LEFT JOIN organizations o ON o.id = e.organization_id
         LEFT JOIN fiscal_periods p ON p.id = e.fiscal_period_id
         WHERE {filter} ORDER BY e.id",
    header_columns: 17,
    header_filter: "e.id = ?1",
    lines_sql:
        "SELECT l.journal_entry_id, l.id, l.organization_id, l.line_number, l.account_id, a.code,
                a.account_type, a.normal_balance, a.is_cash, l.department_id, l.fund_id,
                f.restriction, l.project_id, l.vendor_id, l.debit_minor, l.credit_minor,
                l.currency_code, l.memo, l.source_row_id
         FROM journal_lines l
         LEFT JOIN accounts a ON a.id = l.account_id
         LEFT JOIN funds f ON f.id = l.fund_id
         WHERE {filter} ORDER BY l.journal_entry_id, l.line_number, l.id",
    line_columns: 18,
    lines_filter: "l.journal_entry_id = ?1",
};

// Status is not covered: adopted versions are archived later.
const BUDGET: Kind = Kind {
    domain: b"FinanceCore budget version v1\0",
    header_sql: "SELECT v.id, v.organization_id, o.base_currency, v.fiscal_year, v.name
         FROM budget_versions v
         LEFT JOIN organizations o ON o.id = v.organization_id
         WHERE {filter} ORDER BY v.id",
    header_columns: 5,
    header_filter: "v.id = ?1",
    lines_sql:
        "SELECT b.budget_version_id, b.id, b.organization_id, b.fiscal_period_id, p.fiscal_year,
                p.period_number, p.start_date, p.end_date, b.account_id, a.code, a.account_type,
                a.normal_balance, a.is_cash, b.department_id, b.fund_id, f.restriction,
                b.project_id, b.amount_minor, b.currency_code
         FROM budget_lines b
         LEFT JOIN fiscal_periods p ON p.id = b.fiscal_period_id
         LEFT JOIN accounts a ON a.id = b.account_id
         LEFT JOIN funds f ON f.id = b.fund_id
         WHERE {filter} ORDER BY b.budget_version_id, b.id",
    line_columns: 18,
    lines_filter: "b.budget_version_id = ?1",
};

/// Fingerprints of one record (`Some(id)`) or of every record (`None`),
/// computed in a single ordered pass over the header and line tables.
fn digests(conn: &Connection, kind: &Kind, one: Option<i64>) -> AppResult<HashMap<i64, String>> {
    let (hf, lf) = match one {
        Some(_) => (kind.header_filter, kind.lines_filter),
        None => ("1", "1"),
    };
    let mut headers = conn.prepare_cached(&kind.header_sql.replace("{filter}", hf))?;
    let mut lines = conn.prepare_cached(&kind.lines_sql.replace("{filter}", lf))?;
    let mut header_rows = match one {
        Some(id) => headers.query(params![id])?,
        None => headers.query([])?,
    };
    let mut line_rows = match one {
        Some(id) => lines.query(params![id])?,
        None => lines.query([])?,
    };
    let next_line = |rows: &mut rusqlite::Rows<'_>| -> rusqlite::Result<Option<(i64, Vec<u8>)>> {
        Ok(match rows.next()? {
            Some(row) => {
                let mut buf = Vec::with_capacity(256);
                encode_row(&mut buf, row, 1, kind.line_columns)?;
                Some((row.get(0)?, buf))
            }
            None => None,
        })
    };
    let mut pending = next_line(&mut line_rows)?;
    let mut out = HashMap::new();
    let mut buf = Vec::with_capacity(512);
    while let Some(row) = header_rows.next()? {
        let id: i64 = row.get(0)?;
        let mut h = Sha256::new();
        h.update(kind.domain);
        buf.clear();
        encode_row(&mut buf, row, 0, kind.header_columns)?;
        h.update(&buf);
        // Lines are ordered by parent: skip lines of records without a header,
        // then take this record's lines.
        while let Some((parent, line)) = &pending {
            if *parent > id {
                break;
            }
            if *parent == id {
                h.update(line);
            }
            pending = next_line(&mut line_rows)?;
        }
        out.insert(
            id,
            h.finalize().iter().map(|b| format!("{b:02x}")).collect(),
        );
    }
    Ok(out)
}

/// Fingerprint of a journal entry and its lines; `None` if the entry is gone.
pub fn entry_digest(conn: &Connection, entry_id: i64) -> AppResult<Option<String>> {
    Ok(digests(conn, &ENTRY, Some(entry_id))?.remove(&entry_id))
}

/// Fingerprint of a budget version and its lines; `None` if the version is gone.
pub fn budget_digest(conn: &Connection, version_id: i64) -> AppResult<Option<String>> {
    Ok(digests(conn, &BUDGET, Some(version_id))?.remove(&version_id))
}

/// Why a record is being sealed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Occasion {
    /// Posted or adopted by FinanceCore in this transaction.
    App,
    /// Already present when the chain was introduced.
    Upgrade,
    /// Found posted or adopted without a seal: done by another program.
    Outside,
}

/// Record a content seal for every posted entry and adopted (or archived)
/// budget version that has none yet. Returns how many were sealed.
pub fn seal_new(conn: &Connection, occasion: Occasion) -> AppResult<usize> {
    if !audit::chain_exists(conn)? {
        return Ok(0);
    }
    let mut sealed = 0;
    for (sql, action, entity, digest_fn, label) in [
        (
            "SELECT e.id, e.organization_id, e.entry_number FROM journal_entries e
             WHERE e.status = 'posted' AND NOT EXISTS (
                 SELECT 1 FROM audit_events a WHERE a.entity_type = 'journal_entry'
                 AND a.entity_id = e.id AND a.action = 'journal_entry.content_sealed')
             ORDER BY e.id",
            ENTRY_SEALED,
            "journal_entry",
            entry_digest as fn(&Connection, i64) -> AppResult<Option<String>>,
            "entryNumber",
        ),
        (
            "SELECT v.id, v.organization_id, v.name FROM budget_versions v
             WHERE v.status IN ('adopted', 'archived') AND NOT EXISTS (
                 SELECT 1 FROM audit_events a WHERE a.entity_type = 'budget_version'
                 AND a.entity_id = v.id AND a.action = 'budget_version.content_sealed')
             ORDER BY v.id",
            BUDGET_SEALED,
            "budget_version",
            budget_digest,
            "name",
        ),
    ] {
        let pending: Vec<(i64, i64, String)> = conn
            .prepare(sql)?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<_, _>>()?;
        for (id, organization_id, name) in pending {
            let Some(sha) = digest_fn(conn, id)? else {
                continue;
            };
            let mut detail = serde_json::json!({ label: name, "sha256": sha });
            match occasion {
                Occasion::App => {}
                Occasion::Upgrade => detail["sealedAtUpgrade"] = true.into(),
                Occasion::Outside => detail["changedOutsideFinanceCore"] = true.into(),
            }
            audit::record(
                conn,
                NewEvent {
                    organization_id: Some(organization_id),
                    actor: audit::SYSTEM,
                    action,
                    entity_type: Some(entity),
                    entity_id: Some(id),
                    detail,
                },
            )?;
            sealed += 1;
        }
    }
    Ok(sealed)
}

/// Content-seal verification counts and the first problem found.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ContentReport {
    pub sealed: i64,
    pub outside: i64,
    pub unsealed: i64,
    pub broken: Option<String>,
}

/// A recorded content seal: event id, action, entity id, digest, outside flag.
type SealRow = (i64, String, Option<i64>, Option<String>, i64);

/// Recompute every content seal from the current rows.
pub fn verify(conn: &Connection) -> AppResult<ContentReport> {
    let mut report = ContentReport::default();
    let mut stmt = conn.prepare(
        "SELECT id, action, entity_id, json_extract(detail_json, '$.sha256'),
                ifnull(json_extract(detail_json, '$.changedOutsideFinanceCore'), 0)
         FROM audit_events
         WHERE action IN ('journal_entry.content_sealed', 'budget_version.content_sealed')
         ORDER BY id",
    )?;
    let seals: Vec<SealRow> = stmt
        .query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?
        .collect::<Result<_, _>>()?;
    let entries = digests(conn, &ENTRY, None)?;
    let budgets = digests(conn, &BUDGET, None)?;
    for (event_id, action, entity_id, sha, outside) in seals {
        report.sealed += 1;
        report.outside += outside;
        let (kind, current) = match (action.as_str(), entity_id) {
            (ENTRY_SEALED, Some(id)) => ("journal entry", entries.get(&id).cloned()),
            (_, Some(id)) => ("budget version", budgets.get(&id).cloned()),
            (_, None) => ("record", None),
        };
        if report.broken.is_some() {
            continue;
        }
        let id = entity_id.unwrap_or_default();
        match current {
            None => {
                report.broken = Some(format!(
                    "{kind} #{id} was deleted after it was sealed (audit event #{event_id})"
                ))
            }
            Some(now) if Some(&now) != sha.as_ref() => {
                report.broken = Some(format!(
                    "{kind} #{id} changed after it was sealed (audit event #{event_id})"
                ))
            }
            Some(_) => {}
        }
    }
    report.unsealed = conn.query_row(
        "SELECT (SELECT count(*) FROM journal_entries e WHERE e.status = 'posted' AND NOT EXISTS (
                     SELECT 1 FROM audit_events a WHERE a.entity_type = 'journal_entry'
                     AND a.entity_id = e.id AND a.action = 'journal_entry.content_sealed'))
              + (SELECT count(*) FROM budget_versions v WHERE v.status IN ('adopted', 'archived') AND NOT EXISTS (
                     SELECT 1 FROM audit_events a WHERE a.entity_type = 'budget_version'
                     AND a.entity_id = v.id AND a.action = 'budget_version.content_sealed'))",
        [],
        |r| r.get(0),
    )?;
    Ok(report)
}
