//! Sprint 001.1 regression tests: one or more tests per confirmed audit finding.
//! Each test performs the original attack or failure and asserts it no longer
//! succeeds. All data here is synthetic.
//!
//! Finding numbers refer to HANDOFF.md, section "Sprint 001.1 resolution".

use std::path::{Path, PathBuf};

use financecore_lib::budget;
use financecore_lib::commands::{require_id, AppState, MAX_SAFE_ID};
use financecore_lib::dashboard;
use financecore_lib::db::{self, Migration, MIGRATIONS};
use financecore_lib::error::{AppError, AppResult};
use financecore_lib::ledger::{self, NewEntry, NewLine, Origin, Reversal, Side, MAX_LINE_MINOR};
use financecore_lib::money::{Currency, Money};
use financecore_lib::periods;
use financecore_lib::reference;
use financecore_lib::settings;
use rusqlite::{params, Connection, Transaction};

// --- Helpers -------------------------------------------------------------------

fn migrated() -> Connection {
    let mut conn = db::open_in_memory().expect("open");
    db::migrate(&mut conn).expect("migrate");
    conn
}

fn in_tx<T>(
    conn: &mut Connection,
    f: impl FnOnce(&Transaction<'_>) -> AppResult<T>,
) -> AppResult<T> {
    // The application's own transaction boundaries: seal audit events on commit.
    let tx = db::begin(conn)?;
    let value = f(&tx)?;
    db::commit(tx)?;
    Ok(value)
}

fn scalar(conn: &Connection, sql: &str, args: impl rusqlite::Params) -> i64 {
    conn.query_row(sql, args, |r| r.get(0)).unwrap()
}

fn text(conn: &Connection, sql: &str, args: impl rusqlite::Params) -> String {
    conn.query_row(sql, args, |r| r.get(0)).unwrap()
}

fn usd(minor: i64) -> Money {
    Money::from_minor(minor, Currency::USD)
}

struct Org {
    id: i64,
    period: i64,
    cash: i64,
    revenue: i64,
    expense: i64,
}

/// An organization with January 2026 open, cash, revenue and expense accounts.
fn org(conn: &Connection, code: &str) -> Org {
    conn.execute(
        "INSERT INTO organizations (code, name, base_currency, fiscal_year_start_month, is_synthetic, created_at, updated_at)
         VALUES (?1, ?1, 'USD', 1, 1, 'now', 'now')",
        params![code],
    )
    .unwrap();
    let id = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO fiscal_periods (organization_id, fiscal_year, period_number, name, start_date, end_date)
         VALUES (?1, 2026, 1, 'Jan 2026', '2026-01-01', '2026-01-31')",
        params![id],
    )
    .unwrap();
    let period = conn.last_insert_rowid();
    let account = |code: &str, kind: &str, normal: &str, cash: i64| {
        conn.execute(
            "INSERT INTO accounts (organization_id, code, name, account_type, normal_balance, is_cash)
             VALUES (?1, ?2, ?2, ?3, ?4, ?5)",
            params![id, code, kind, normal, cash],
        )
        .unwrap();
        conn.last_insert_rowid()
    };
    let cash = account("1000", "asset", "debit", 1);
    let revenue = account("4000", "revenue", "credit", 0);
    let expense = account("5000", "expense", "debit", 0);
    Org {
        id,
        period,
        cash,
        revenue,
        expense,
    }
}

fn entry(o: &Org, date: &str, lines: Vec<NewLine>) -> NewEntry {
    NewEntry {
        fiscal_period_id: o.period,
        entry_date: date.into(),
        description: "Synthetic test entry".into(),
        origin: Origin::Manual,
        lines,
    }
}

/// Post a simple cash receipt; returns the entry id.
fn post_receipt(conn: &mut Connection, o: &Org, minor: i64) -> i64 {
    let e = entry(
        o,
        "2026-01-15",
        vec![
            NewLine::new(o.cash, Side::Debit, usd(minor)),
            NewLine::new(o.revenue, Side::Credit, usd(minor)),
        ],
    );
    in_tx(conn, |tx| ledger::create_and_post(tx, o.id, &e, "test")).unwrap()
}

/// A migrated database file, plus (via [`bare`]) a second connection with
/// foreign keys and recursive triggers explicitly OFF: the worst case of
/// another writer that does not use FinanceCore's connection settings. The
/// schema-level guards must hold even then.
fn file_db(dir: &Path) -> (PathBuf, Connection) {
    let path = dir.join("financecore.sqlite3");
    let (conn, _) = db::open_and_migrate(&path).unwrap();
    (path, conn)
}

fn bare(path: &Path) -> Connection {
    let conn = Connection::open(path).unwrap();
    conn.execute_batch("PRAGMA foreign_keys = OFF; PRAGMA recursive_triggers = OFF;")
        .unwrap();
    let fk: i64 = conn
        .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
        .unwrap();
    let rt: i64 = conn
        .query_row("PRAGMA recursive_triggers", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        (fk, rt),
        (0, 0),
        "bare connection must have the protections off"
    );
    conn
}

fn fixture_copy(dir: &Path) -> PathBuf {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/v0.1.0-demo.sqlite3");
    let target = dir.join("financecore.sqlite3");
    std::fs::copy(source, &target).unwrap();
    target
}

fn hcs_full_year(conn: &Connection) -> dashboard::DashboardDto {
    let hcs = reference::organization_id_by_code(conn, "HCS-DEMO")
        .unwrap()
        .unwrap();
    let last = reference::list_fiscal_periods(conn, hcs)
        .unwrap()
        .pop()
        .unwrap();
    dashboard::build(conn, hcs, last.id).unwrap()
}

// --- Finding 1: REPLACE bypasses immutability -------------------------------------

#[test]
fn f1_insert_or_replace_cannot_rewrite_a_posted_entry() {
    let dir = tempfile::tempdir().unwrap();
    let (path, mut conn) = file_db(dir.path());
    let o = org(&conn, "R1");
    let id = post_receipt(&mut conn, &o, 10_000);
    drop(conn);
    let raw = bare(&path);

    // The exact attack from the audit: replace the posted entry with a draft...
    let err = raw
        .execute(
            "INSERT OR REPLACE INTO journal_entries (id, organization_id, fiscal_period_id, entry_number, entry_date, description, origin, created_at)
             VALUES (?1, ?2, ?3, 'JE-000001', '2026-01-15', 'Donation', 'manual', 'now')",
            params![id, o.id, o.period],
        )
        .unwrap_err();
    assert!(err.to_string().contains("cannot be replaced"), "{err}");
    // ...or by reusing its entry number under a new id, or via REPLACE INTO / upsert.
    assert!(raw
        .execute(
            "REPLACE INTO journal_entries (organization_id, fiscal_period_id, entry_number, entry_date, description, origin, created_at)
             VALUES (?1, ?2, 'JE-000001', '2026-01-15', 'x', 'manual', 'now')",
            params![o.id, o.period],
        )
        .is_err());
    assert!(raw
        .execute(
            "INSERT INTO journal_entries (id, organization_id, fiscal_period_id, entry_number, entry_date, description, origin, created_at)
             VALUES (?1, ?2, ?3, 'JE-9', '2026-01-15', 'x', 'manual', 'now')
             ON CONFLICT (id) DO UPDATE SET description = 'rewritten'",
            params![id, o.id, o.period],
        )
        .is_err());
    // Lines of the posted entry cannot be replaced either.
    assert!(raw
        .execute(
            "INSERT OR REPLACE INTO journal_lines (organization_id, journal_entry_id, line_number, account_id, debit_minor, currency_code)
             VALUES (?1, ?2, 1, ?3, 99900000, 'USD')",
            params![o.id, id, o.cash],
        )
        .is_err());

    assert_eq!(
        text(
            &raw,
            "SELECT status FROM journal_entries WHERE id = ?1",
            params![id]
        ),
        "posted"
    );
    assert_eq!(
        scalar(&raw, "SELECT sum(debit_minor) FROM journal_lines", []),
        10_000
    );
}

#[test]
fn f1_update_or_replace_cannot_delete_a_posted_line() {
    let dir = tempfile::tempdir().unwrap();
    let (path, mut conn) = file_db(dir.path());
    let o = org(&conn, "R2");
    let posted = post_receipt(&mut conn, &o, 10_000);
    let posted_line = scalar(
        &conn,
        "SELECT min(id) FROM journal_lines WHERE journal_entry_id = ?1",
        params![posted],
    );
    let e = entry(
        &o,
        "2026-01-16",
        vec![
            NewLine::new(o.cash, Side::Debit, usd(5)),
            NewLine::new(o.revenue, Side::Credit, usd(5)),
        ],
    );
    let draft = in_tx(&mut conn, |tx| ledger::create_draft(tx, o.id, &e)).unwrap();
    let draft_line = scalar(
        &conn,
        "SELECT min(id) FROM journal_lines WHERE journal_entry_id = ?1",
        params![draft],
    );
    drop(conn);
    let raw = bare(&path);
    // Moving a draft line onto a posted line's id would delete the posted line.
    let err = raw
        .execute(
            "UPDATE OR REPLACE journal_lines SET id = ?1 WHERE id = ?2",
            params![posted_line, draft_line],
        )
        .unwrap_err();
    assert!(err.to_string().contains("immutable"), "{err}");
    assert_eq!(
        scalar(
            &raw,
            "SELECT count(*) FROM journal_lines WHERE journal_entry_id = ?1",
            params![posted]
        ),
        2
    );
}

#[test]
fn f1_audit_events_and_source_rows_cannot_be_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let (path, mut conn) = file_db(dir.path());
    let o = org(&conn, "R3");
    post_receipt(&mut conn, &o, 100);
    let event = scalar(&conn, "SELECT max(id) FROM audit_events", []);
    let original = text(
        &conn,
        "SELECT action FROM audit_events WHERE id = ?1",
        params![event],
    );
    conn.execute(
        "INSERT INTO imported_files (organization_id, original_filename, sha256, byte_size, media_type, received_at)
         VALUES (?1, 'synthetic.csv', ?2, 10, 'text/csv', 'now')",
        params![o.id, "a".repeat(64)],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO import_batches (organization_id, imported_file_id, source_type, created_at)
         VALUES (?1, last_insert_rowid(), 'general_ledger', 'now')",
        params![o.id],
    )
    .unwrap();
    let batch = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO source_rows (id, organization_id, import_batch_id, row_number, raw_json, row_hash)
         VALUES (500, ?1, ?2, 1, '{\"amount\":\"1.00\"}', 'h')",
        params![o.id, batch],
    )
    .unwrap();
    drop(conn);
    let raw = bare(&path);

    assert!(raw
        .execute(
            "INSERT OR REPLACE INTO audit_events (id, organization_id, occurred_at, actor, action)
             VALUES (?1, NULL, 'now', 'local-user', 'nothing.happened')",
            params![event],
        )
        .unwrap_err()
        .to_string()
        .contains("append-only"));
    assert_eq!(
        text(
            &raw,
            "SELECT action FROM audit_events WHERE id = ?1",
            params![event]
        ),
        original
    );

    assert!(raw
        .execute(
            "INSERT OR REPLACE INTO source_rows (id, organization_id, import_batch_id, row_number, raw_json, row_hash)
             VALUES (500, ?1, ?2, 1, '{\"amount\":\"999.00\"}', 'h')",
            params![o.id, batch],
        )
        .is_err());
    assert_eq!(
        text(&raw, "SELECT raw_json FROM source_rows WHERE id = 500", []),
        "{\"amount\":\"1.00\"}"
    );
}

#[test]
fn f1_reference_data_cannot_be_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let (path, mut conn) = file_db(dir.path());
    let o = org(&conn, "R4");
    post_receipt(&mut conn, &o, 100);
    drop(conn);
    let raw = bare(&path);
    // Replacing the organization would change its base currency.
    assert!(raw
        .execute(
            "INSERT OR REPLACE INTO organizations (id, code, name, base_currency, fiscal_year_start_month, is_synthetic, created_at, updated_at)
             VALUES (?1, 'R4', 'R4', 'EUR', 1, 1, 'now', 'now')",
            params![o.id],
        )
        .is_err());
    // Replacing an account would reclassify posted activity.
    assert!(raw
        .execute(
            "INSERT OR REPLACE INTO accounts (id, organization_id, code, name, account_type, normal_balance)
             VALUES (?1, ?2, '4000', 'Revenue', 'liability', 'credit')",
            params![o.revenue, o.id],
        )
        .is_err());
    // Renaming another account onto an existing code would delete that row.
    raw.execute(
        "INSERT INTO accounts (organization_id, code, name, account_type, normal_balance) VALUES (?1, '6000', 'Spare', 'expense', 'debit')",
        params![o.id],
    )
    .unwrap();
    assert!(raw
        .execute(
            "UPDATE OR REPLACE accounts SET code = '5000' WHERE code = '6000'",
            []
        )
        .is_err());
    assert!(raw
        .execute(
            "INSERT OR REPLACE INTO fiscal_periods (id, organization_id, fiscal_year, period_number, name, start_date, end_date)
             VALUES (?1, ?2, 2026, 1, 'Feb', '2026-02-01', '2026-02-28')",
            params![o.period, o.id],
        )
        .is_err());
    assert_eq!(
        text(
            &raw,
            "SELECT base_currency FROM organizations WHERE id = ?1",
            params![o.id]
        ),
        "USD"
    );
    assert_eq!(
        text(
            &raw,
            "SELECT account_type FROM accounts WHERE id = ?1",
            params![o.revenue]
        ),
        "revenue"
    );
}

#[test]
fn f1_ids_beyond_javascript_precision_are_refused() {
    let conn = migrated();
    let err = conn
        .execute(
            "INSERT INTO organizations (id, code, name, base_currency, fiscal_year_start_month, created_at, updated_at)
             VALUES (9007199254740991, 'BIG', 'Big', 'USD', 1, 'now', 'now')",
            [],
        )
        .unwrap_err();
    assert!(err.to_string().contains("cannot be replaced"), "{err}");
}

// --- Finding 2: reference data changes rewrite history -----------------------------

#[test]
fn f2_reference_data_is_frozen_once_used() {
    let mut conn = migrated();
    let o = org(&conn, "H1");
    let before = {
        post_receipt(&mut conn, &o, 25_000);
        serde_json::to_value(dashboard::build(&conn, o.id, o.period).unwrap()).unwrap()
    };
    for (sql, expected) in [
        ("UPDATE organizations SET base_currency = 'EUR' WHERE id = ?1", "base currency"),
        ("UPDATE organizations SET is_synthetic = 0 WHERE id = ?1", "synthetic"),
        ("UPDATE organizations SET fiscal_year_start_month = 7 WHERE id = ?1", "fiscal year start"),
        ("UPDATE accounts SET account_type = 'liability' WHERE organization_id = ?1 AND code = '4000'", "classification"),
        ("UPDATE accounts SET is_cash = 0 WHERE organization_id = ?1 AND code = '1000'", "classification"),
        ("UPDATE accounts SET code = '4999' WHERE organization_id = ?1 AND code = '4000'", "classification"),
        ("UPDATE accounts SET organization_id = 999 WHERE organization_id = ?1 AND code = '4000'", "immutable"),
        ("UPDATE fiscal_periods SET start_date = '2026-02-01', end_date = '2026-02-28' WHERE organization_id = ?1", "fixed"),
        ("UPDATE fiscal_periods SET fiscal_year = 2027 WHERE organization_id = ?1", "fixed"),
    ] {
        let err = conn.execute(sql, params![o.id]).unwrap_err();
        assert!(err.to_string().contains(expected), "{sql}: {err}");
    }
    // Names are labels, not history: renaming is allowed and changes no figure.
    conn.execute(
        "UPDATE accounts SET name = 'Contributions' WHERE organization_id = ?1 AND code = '4000'",
        params![o.id],
    )
    .unwrap();
    let after = serde_json::to_value(dashboard::build(&conn, o.id, o.period).unwrap()).unwrap();
    assert_eq!(before["summary"], after["summary"]);
    assert_eq!(before["trialBalance"], after["trialBalance"]);
}

#[test]
fn f2_fund_restriction_and_codes_are_frozen_once_used() {
    let mut conn = migrated();
    let o = org(&conn, "H2");
    conn.execute(
        "INSERT INTO funds (organization_id, code, name, restriction) VALUES (?1, 'GRANT', 'Grant', 'with_donor_restrictions')",
        params![o.id],
    )
    .unwrap();
    let fund = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO departments (organization_id, code, name) VALUES (?1, 'OPS', 'Operations')",
        params![o.id],
    )
    .unwrap();
    let dept = conn.last_insert_rowid();
    let e = entry(
        &o,
        "2026-01-10",
        vec![
            NewLine::new(o.cash, Side::Debit, usd(700))
                .fund(fund)
                .department(dept),
            NewLine::new(o.revenue, Side::Credit, usd(700))
                .fund(fund)
                .department(dept),
        ],
    );
    in_tx(&mut conn, |tx| {
        ledger::create_and_post(tx, o.id, &e, "test")
    })
    .unwrap();
    assert!(conn
        .execute(
            "UPDATE funds SET restriction = 'without_donor_restrictions' WHERE id = ?1",
            params![fund]
        )
        .is_err());
    assert!(conn
        .execute(
            "UPDATE departments SET code = 'X' WHERE id = ?1",
            params![dept]
        )
        .is_err());
    conn.execute(
        "UPDATE funds SET name = 'Renamed grant' WHERE id = ?1",
        params![fund],
    )
    .unwrap();
}

#[test]
fn f2_period_lifecycle_is_explicit_and_audited() {
    let mut conn = migrated();
    let o = org(&conn, "P1");
    post_receipt(&mut conn, &o, 100);

    // Raw status changes without actor and reason are refused.
    assert!(conn
        .execute(
            "UPDATE fiscal_periods SET status = 'closed' WHERE id = ?1",
            params![o.period]
        )
        .unwrap_err()
        .to_string()
        .contains("requires"));
    // Reasons are required by the API too.
    assert!(in_tx(&mut conn, |tx| periods::close(
        tx,
        o.id,
        o.period,
        "controller",
        "  "
    ))
    .is_err());

    in_tx(&mut conn, |tx| {
        periods::close(tx, o.id, o.period, "controller", "January close")
    })
    .unwrap();
    assert!(in_tx(&mut conn, |tx| periods::close(
        tx,
        o.id,
        o.period,
        "controller",
        "again"
    ))
    .is_err());
    // Closed periods accept no entries.
    let late = entry(
        &o,
        "2026-01-20",
        vec![
            NewLine::new(o.cash, Side::Debit, usd(1)),
            NewLine::new(o.revenue, Side::Credit, usd(1)),
        ],
    );
    assert!(in_tx(&mut conn, |tx| ledger::create_draft(tx, o.id, &late)).is_err());

    in_tx(&mut conn, |tx| {
        periods::reopen(tx, o.id, o.period, "controller", "late invoice")
    })
    .unwrap();
    in_tx(&mut conn, |tx| {
        ledger::create_and_post(tx, o.id, &late, "test")
    })
    .unwrap();
    in_tx(&mut conn, |tx| {
        periods::close(tx, o.id, o.period, "controller", "January close, final")
    })
    .unwrap();
    // Locking needs a closed period and is permanent.
    in_tx(&mut conn, |tx| {
        periods::lock(tx, o.id, o.period, "controller", "audit complete")
    })
    .unwrap();
    assert!(in_tx(&mut conn, |tx| periods::reopen(
        tx,
        o.id,
        o.period,
        "controller",
        "oops"
    ))
    .is_err());
    for sql in [
        "UPDATE fiscal_periods SET status = 'open', status_changed_at = 'x', status_changed_by = 'y', status_reason = 'z' WHERE id = ?1",
        "UPDATE fiscal_periods SET locked_at = NULL, status_changed_at = 'x', status_changed_by = 'y', status_reason = 'z' WHERE id = ?1",
        "UPDATE fiscal_periods SET name = 'renamed' WHERE id = ?1",
        "DELETE FROM fiscal_periods WHERE id = ?1",
    ] {
        assert!(conn.execute(sql, params![o.period]).is_err(), "{sql}");
    }

    // Every transition wrote its own audit event, with actor and reason.
    let mut stmt = conn
        .prepare(
            "SELECT action, actor, json_extract(detail_json, '$.reason') FROM audit_events
             WHERE entity_type = 'fiscal_period' AND entity_id = ?1 ORDER BY id",
        )
        .unwrap();
    let events: Vec<(String, String, String)> = stmt
        .query_map(params![o.period], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        events,
        vec![
            (
                "fiscal_period.closed".into(),
                "controller".into(),
                "January close".into()
            ),
            (
                "fiscal_period.reopened".into(),
                "controller".into(),
                "late invoice".into()
            ),
            (
                "fiscal_period.closed".into(),
                "controller".into(),
                "January close, final".into()
            ),
            (
                "fiscal_period.locked".into(),
                "controller".into(),
                "audit complete".into()
            ),
        ]
    );
}

#[test]
fn f2_periods_cannot_overlap() {
    let conn = migrated();
    let o = org(&conn, "P2");
    let err = conn
        .execute(
            "INSERT INTO fiscal_periods (organization_id, fiscal_year, period_number, name, start_date, end_date)
             VALUES (?1, 2026, 2, 'Overlap', '2026-01-31', '2026-02-27')",
            params![o.id],
        )
        .unwrap_err();
    assert!(err.to_string().contains("overlap"), "{err}");
    conn.execute(
        "INSERT INTO fiscal_periods (organization_id, fiscal_year, period_number, name, start_date, end_date)
         VALUES (?1, 2026, 2, 'Feb 2026', '2026-02-01', '2026-02-28')",
        params![o.id],
    )
    .unwrap();
}

// --- Finding 3: amount ceiling and overflow-safe aggregates -------------------------

#[test]
fn f3_line_amounts_have_a_ceiling_at_every_layer() {
    let mut conn = migrated();
    let o = org(&conn, "C1");
    conn.execute(
        "INSERT INTO journal_entries (organization_id, fiscal_period_id, entry_number, entry_date, description, origin, created_at)
         VALUES (?1, ?2, 'JE-X', '2026-01-15', 'x', 'manual', 'now')",
        params![o.id, o.period],
    )
    .unwrap();
    let draft = conn.last_insert_rowid();
    // The audit's attack: a balanced i64::MAX entry.
    let err = conn
        .execute(
            "INSERT INTO journal_lines (organization_id, journal_entry_id, line_number, account_id, debit_minor, currency_code)
             VALUES (?1, ?2, 1, ?3, 9223372036854775807, 'USD')",
            params![o.id, draft, o.cash],
        )
        .unwrap_err();
    assert!(err.to_string().contains("maximum"), "{err}");
    conn.execute(
        "INSERT INTO journal_lines (organization_id, journal_entry_id, line_number, account_id, debit_minor, currency_code)
         VALUES (?1, ?2, 1, ?3, ?4, 'USD')",
        params![o.id, draft, o.cash, MAX_LINE_MINOR],
    )
    .unwrap();
    assert!(conn
        .execute(
            "UPDATE journal_lines SET debit_minor = debit_minor + 1 WHERE journal_entry_id = ?1",
            params![draft]
        )
        .is_err());
    let over = entry(
        &o,
        "2026-01-15",
        vec![
            NewLine::new(o.cash, Side::Debit, usd(MAX_LINE_MINOR + 1)),
            NewLine::new(o.revenue, Side::Credit, usd(MAX_LINE_MINOR + 1)),
        ],
    );
    assert!(matches!(
        in_tx(&mut conn, |tx| ledger::create_draft(tx, o.id, &over)),
        Err(AppError::Validation(_))
    ));
}

#[test]
fn f3_totals_beyond_64_bits_are_exact() {
    let mut conn = migrated();
    let o = org(&conn, "C2");
    // Ten entries of 1,000 maximum-size lines per side: 10^19 minor units of
    // revenue and cash, more than i64::MAX (about 9.22 x 10^18).
    for _ in 0..10 {
        let mut lines = vec![NewLine::new(o.cash, Side::Debit, usd(MAX_LINE_MINOR)); 1_000];
        lines.extend(vec![
            NewLine::new(
                o.revenue,
                Side::Credit,
                usd(MAX_LINE_MINOR)
            );
            1_000
        ]);
        let e = entry(&o, "2026-01-20", lines);
        in_tx(&mut conn, |tx| {
            ledger::create_and_post(tx, o.id, &e, "test")
        })
        .unwrap();
    }
    let d = dashboard::build(&conn, o.id, o.period).unwrap();
    let expected = "100000000000000000.00"; // 10^19 cents
    assert_eq!(d.summary.revenue_ytd.actual.to_string(), expected);
    assert_eq!(d.summary.cash_balance.to_string(), expected);
    assert_eq!(d.trial_balance.total_debits.to_string(), expected);
    assert!(d.trial_balance.balanced);
    assert_eq!(
        d.summary.operating_margin_ytd_percent.as_deref(),
        Some("100.0")
    );
    // The plain 64-bit SQL sum the old code used overflows on this data.
    let plain = conn.query_row(
        "SELECT sum(credit_minor) FROM journal_lines WHERE organization_id = ?1",
        params![o.id],
        |r| r.get::<_, i64>(0),
    );
    assert!(plain.is_err(), "fixture must exceed i64 to prove the point");
}

#[test]
fn f3_budget_amounts_have_a_ceiling() {
    let conn = migrated();
    let o = org(&conn, "C3");
    conn.execute(
        "INSERT INTO budget_versions (organization_id, fiscal_year, name, created_at) VALUES (?1, 2026, 'B', 'now')",
        params![o.id],
    )
    .unwrap();
    let version = conn.last_insert_rowid();
    for amount in [MAX_LINE_MINOR + 1, -MAX_LINE_MINOR - 1, i64::MIN] {
        assert!(conn
            .execute(
                "INSERT INTO budget_lines (organization_id, budget_version_id, fiscal_period_id, account_id, amount_minor, currency_code)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'USD')",
                params![o.id, version, o.period, o.revenue, amount],
            )
            .is_err());
    }
}

// --- Finding 4: financial writes and audit records are atomic -----------------------

fn fail_audit_action(conn: &Connection, action: &str) {
    conn.execute_batch(&format!(
        "CREATE TEMP TRIGGER test_fail_audit BEFORE INSERT ON main.audit_events
         WHEN NEW.action = '{action}'
         BEGIN SELECT RAISE(ABORT, 'injected audit failure'); END;"
    ))
    .unwrap();
}

#[test]
fn f4_posting_rolls_back_if_its_audit_record_fails() {
    let mut conn = migrated();
    let o = org(&conn, "A1");
    fail_audit_action(&conn, "journal_entry.posted");
    let e = entry(
        &o,
        "2026-01-15",
        vec![
            NewLine::new(o.cash, Side::Debit, usd(100)),
            NewLine::new(o.revenue, Side::Credit, usd(100)),
        ],
    );
    let err = in_tx(&mut conn, |tx| {
        ledger::create_and_post(tx, o.id, &e, "test")
    })
    .unwrap_err();
    assert!(err.to_string().contains("injected"), "{err}");
    assert_eq!(scalar(&conn, "SELECT count(*) FROM journal_entries", []), 0);
    assert_eq!(scalar(&conn, "SELECT count(*) FROM journal_lines", []), 0);
    // And no posted entry exists without its event.
    conn.execute_batch("DROP TRIGGER temp.test_fail_audit")
        .unwrap();
    post_receipt(&mut conn, &o, 100);
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM journal_entries e WHERE status = 'posted' AND NOT EXISTS
               (SELECT 1 FROM audit_events a WHERE a.entity_type = 'journal_entry' AND a.entity_id = e.id
                AND a.action = 'journal_entry.posted' AND a.actor = 'test')",
            []
        ),
        0
    );
}

#[test]
fn f4_settings_and_period_changes_roll_back_with_their_audit_record() {
    let mut conn = migrated();
    let o = org(&conn, "A2");
    fail_audit_action(&conn, "settings.updated");
    assert!(settings::update(&mut conn, "theme", "dark").is_err());
    assert_eq!(settings::get_all(&conn).unwrap()["theme"], "system");

    conn.execute_batch("DROP TRIGGER temp.test_fail_audit")
        .unwrap();
    fail_audit_action(&conn, "fiscal_period.closed");
    assert!(in_tx(&mut conn, |tx| periods::close(
        tx,
        o.id,
        o.period,
        "controller",
        "close"
    ))
    .is_err());
    assert_eq!(
        text(
            &conn,
            "SELECT status FROM fiscal_periods WHERE id = ?1",
            params![o.period]
        ),
        "open"
    );
}

// --- Finding 5: entry numbers can collide --------------------------------------------

#[test]
fn f5_entry_numbers_are_never_reused() {
    let mut conn = migrated();
    let o = org(&conn, "N1");
    let make = |day: &str| {
        entry(
            &o,
            day,
            vec![
                NewLine::new(o.cash, Side::Debit, usd(1)),
                NewLine::new(o.revenue, Side::Credit, usd(1)),
            ],
        )
    };
    let a = in_tx(&mut conn, |tx| {
        ledger::create_draft(tx, o.id, &make("2026-01-01"))
    })
    .unwrap();
    let b = in_tx(&mut conn, |tx| {
        ledger::create_draft(tx, o.id, &make("2026-01-02"))
    })
    .unwrap();
    let c = in_tx(&mut conn, |tx| {
        ledger::create_draft(tx, o.id, &make("2026-01-03"))
    })
    .unwrap();
    // The audit's scenario: delete a draft, then create another entry.
    conn.execute(
        "DELETE FROM journal_lines WHERE journal_entry_id = ?1",
        params![b],
    )
    .unwrap();
    conn.execute("DELETE FROM journal_entries WHERE id = ?1", params![b])
        .unwrap();
    let d = in_tx(&mut conn, |tx| {
        ledger::create_draft(tx, o.id, &make("2026-01-04"))
    })
    .unwrap();
    let number = |id: i64| {
        text(
            &conn,
            "SELECT entry_number FROM journal_entries WHERE id = ?1",
            params![id],
        )
    };
    assert_eq!(
        [number(a), number(c), number(d)],
        [
            "JE-000001".to_string(),
            "JE-000003".into(),
            "JE-000004".into()
        ]
    );
    // The deletion is in the audit trail, and the counter only moves forward.
    assert_eq!(
        scalar(&conn, "SELECT count(*) FROM audit_events WHERE action = 'journal_entry.draft_deleted' AND entity_id = ?1", params![b]),
        1
    );
    assert!(conn
        .execute(
            "UPDATE journal_entry_sequences SET last_value = 1 WHERE organization_id = ?1",
            params![o.id]
        )
        .is_err());
    assert!(conn
        .execute("DELETE FROM journal_entry_sequences", [])
        .is_err());
    assert!(conn
        .execute(
            "UPDATE journal_entries SET entry_number = 'JE-000002' WHERE id = ?1",
            params![d]
        )
        .is_err());
}

// --- Finding 6: budget lines were under-checked ----------------------------------------

#[test]
fn f6_budget_rules() {
    let mut conn = migrated();
    let o = org(&conn, "B1");
    conn.execute(
        "INSERT INTO fiscal_periods (organization_id, fiscal_year, period_number, name, start_date, end_date)
         VALUES (?1, 2027, 1, 'Jan 2027', '2027-01-01', '2027-01-31')",
        params![o.id],
    )
    .unwrap();
    let next_year = conn.last_insert_rowid();
    // Budgets are created as drafts.
    assert!(conn
        .execute(
            "INSERT INTO budget_versions (organization_id, fiscal_year, name, status, created_at) VALUES (?1, 2026, 'Direct', 'adopted', 'now')",
            params![o.id],
        )
        .is_err());
    conn.execute(
        "INSERT INTO budget_versions (organization_id, fiscal_year, name, created_at) VALUES (?1, 2026, 'FY26', 'now')",
        params![o.id],
    )
    .unwrap();
    let version = conn.last_insert_rowid();
    let add = |period: i64, currency: &str| {
        conn.execute(
            "INSERT INTO budget_lines (organization_id, budget_version_id, fiscal_period_id, account_id, amount_minor, currency_code)
             VALUES (?1, ?2, ?3, ?4, 50000, ?5)",
            params![o.id, version, period, o.revenue, currency],
        )
    };
    // A period from another fiscal year is refused.
    assert!(add(next_year, "USD")
        .unwrap_err()
        .to_string()
        .contains("fiscal year"));
    add(o.period, "USD").unwrap();
    // The audit's attack: switch the currency after insert.
    let err = conn
        .execute("UPDATE budget_lines SET currency_code = 'EUR'", [])
        .unwrap_err();
    assert!(err.to_string().contains("currency"), "{err}");
    assert!(conn
        .execute(
            "UPDATE budget_lines SET fiscal_period_id = ?1",
            params![next_year]
        )
        .is_err());

    in_tx(&mut conn, |tx| budget::adopt(tx, o.id, version, "board")).unwrap();
    // Adopted budgets are fixed.
    for sql in [
        "UPDATE budget_lines SET amount_minor = 1",
        "DELETE FROM budget_lines",
        "UPDATE budget_versions SET status = 'draft', status_changed_at = 'x', status_changed_by = 'y'",
        "UPDATE budget_versions SET name = 'Other'",
        "DELETE FROM budget_versions",
    ] {
        assert!(conn.execute(sql, []).is_err(), "{sql}");
    }
    let add_after = conn.execute(
        "INSERT INTO budget_lines (organization_id, budget_version_id, fiscal_period_id, account_id, amount_minor, currency_code)
         VALUES (?1, ?2, ?3, ?4, 1, 'USD')",
        params![o.id, version, o.period, o.expense],
    );
    assert!(add_after.is_err());
    assert_eq!(
        text(&conn, "SELECT actor FROM audit_events WHERE action = 'budget_version.adopted' AND entity_id = ?1", params![version]),
        "board"
    );
    in_tx(&mut conn, |tx| budget::archive(tx, o.id, version, "board")).unwrap();
    assert!(conn
        .execute("UPDATE budget_versions SET name = 'x'", [])
        .is_err());
}

// --- Finding 7: import provenance could be deleted -----------------------------------------

#[test]
fn f7_import_provenance_is_permanent() {
    let mut conn = migrated();
    let o = org(&conn, "I1");
    conn.execute(
        "INSERT INTO imported_files (organization_id, original_filename, sha256, byte_size, media_type, received_at)
         VALUES (?1, 'synthetic.csv', ?2, 10, 'text/csv', 'now')",
        params![o.id, "b".repeat(64)],
    )
    .unwrap();
    let file = conn.last_insert_rowid();
    let new_batch = |conn: &Connection| {
        conn.execute(
            "INSERT INTO import_batches (organization_id, imported_file_id, source_type, created_at)
             VALUES (?1, ?2, 'general_ledger', 'now')",
            params![o.id, file],
        )
        .unwrap();
        conn.last_insert_rowid()
    };
    let batch = new_batch(&conn);
    let other_batch = new_batch(&conn);
    conn.execute(
        "INSERT INTO source_rows (organization_id, import_batch_id, row_number, raw_json, row_hash)
         VALUES (?1, ?2, 1, '{\"amount\":\"3.00\"}', 'h1')",
        params![o.id, batch],
    )
    .unwrap();
    let row = conn.last_insert_rowid();

    for sql in [
        "DELETE FROM source_rows",
        "DELETE FROM import_batches",
        "DELETE FROM imported_files",
        "UPDATE imported_files SET original_filename = 'other.csv'",
        "UPDATE imported_files SET sha256 = 'cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc'",
        "UPDATE import_batches SET imported_file_id = imported_file_id",
        "UPDATE import_batches SET status = 'committed'",
    ] {
        let result = conn.execute(sql, []);
        // The no-op file reassignment is allowed; everything else is refused.
        if sql.contains("imported_file_id = imported_file_id") {
            result.unwrap();
        } else {
            assert!(result.is_err(), "{sql}");
        }
    }

    // Imported entries must name their batch, and cited source rows must come from it.
    assert!(conn
        .execute(
            "INSERT INTO journal_entries (organization_id, fiscal_period_id, entry_number, entry_date, description, origin, created_at)
             VALUES (?1, ?2, 'JE-I1', '2026-01-05', 'Imported', 'imported', 'now')",
            params![o.id, o.period],
        )
        .is_err());
    conn.execute(
        "INSERT INTO journal_entries (organization_id, fiscal_period_id, entry_number, entry_date, description, origin, import_batch_id, created_at)
         VALUES (?1, ?2, 'JE-I2', '2026-01-05', 'Imported', 'imported', ?3, 'now')",
        params![o.id, o.period, other_batch],
    )
    .unwrap();
    let wrong_batch_entry = conn.last_insert_rowid();
    let err = conn
        .execute(
            "INSERT INTO journal_lines (organization_id, journal_entry_id, line_number, account_id, debit_minor, currency_code, source_row_id)
             VALUES (?1, ?2, 1, ?3, 300, 'USD', ?4)",
            params![o.id, wrong_batch_entry, o.cash, row],
        )
        .unwrap_err();
    assert!(err.to_string().contains("import batch"), "{err}");

    // Lifecycle: pending -> validated -> committed, then final.
    conn.execute(
        "UPDATE source_rows SET validation_status = 'valid' WHERE id = ?1",
        params![row],
    )
    .unwrap();
    conn.execute(
        "UPDATE import_batches SET status = 'validated' WHERE id = ?1",
        params![batch],
    )
    .unwrap();
    assert!(conn
        .execute(
            "UPDATE import_batches SET status = 'committed' WHERE id = ?1",
            params![batch]
        )
        .unwrap_err()
        .to_string()
        .contains("committed_at"));
    conn.execute(
        "UPDATE import_batches SET status = 'committed', committed_at = 'now' WHERE id = ?1",
        params![batch],
    )
    .unwrap();
    assert!(conn
        .execute(
            "UPDATE source_rows SET validation_status = 'invalid' WHERE id = ?1",
            params![row]
        )
        .is_err());
    assert!(conn
        .execute(
            "UPDATE import_batches SET row_count = 99 WHERE id = ?1",
            params![batch]
        )
        .is_err());
    let _ = &mut conn;
}

// --- Finding 8: reversals were unchecked ----------------------------------------------------

#[test]
fn f8_reversals_must_mirror_a_posted_entry_once() {
    let mut conn = migrated();
    let o = org(&conn, "V1");
    let original = post_receipt(&mut conn, &o, 4_200);
    let reversal = Reversal {
        fiscal_period_id: o.period,
        entry_date: "2026-01-31".into(),
        description: "Reverse duplicate receipt".into(),
    };
    let rev = in_tx(&mut conn, |tx| {
        ledger::reverse(tx, o.id, original, &reversal, "controller")
    })
    .unwrap();
    let d = dashboard::build(&conn, o.id, o.period).unwrap();
    assert!(d.summary.revenue_ytd.actual.is_zero());
    assert!(d.summary.cash_balance.is_zero());
    assert_eq!(
        text(&conn, "SELECT group_concat(action, ',') FROM (SELECT action FROM audit_events WHERE entity_id = ?1 AND entity_type = 'journal_entry' ORDER BY id)", params![rev]),
        "journal_entry.reversal_posted,journal_entry.content_sealed"
    );
    // Only once.
    assert!(in_tx(&mut conn, |tx| ledger::reverse(
        tx,
        o.id,
        original,
        &reversal,
        "controller"
    ))
    .is_err());

    // Raw SQL: a reversal of a draft, or of itself, is refused.
    let draft_entry = entry(
        &o,
        "2026-01-15",
        vec![
            NewLine::new(o.cash, Side::Debit, usd(1)),
            NewLine::new(o.revenue, Side::Credit, usd(1)),
        ],
    );
    let draft = in_tx(&mut conn, |tx| ledger::create_draft(tx, o.id, &draft_entry)).unwrap();
    assert!(conn
        .execute(
            "INSERT INTO journal_entries (organization_id, fiscal_period_id, entry_number, entry_date, description, origin, reverses_entry_id, created_at)
             VALUES (?1, ?2, 'JE-R1', '2026-01-20', 'x', 'manual', ?3, 'now')",
            params![o.id, o.period, draft],
        )
        .is_err());
    assert!(conn
        .execute(
            "UPDATE journal_entries SET reverses_entry_id = id WHERE id = ?1",
            params![draft]
        )
        .is_err());

    // A "reversal" that does not mirror the original cannot be posted.
    let other = post_receipt(&mut conn, &o, 900);
    conn.execute(
        "INSERT INTO journal_entries (organization_id, fiscal_period_id, entry_number, entry_date, description, origin, reverses_entry_id, created_at)
         VALUES (?1, ?2, 'JE-R2', '2026-01-20', 'Partial reversal', 'manual', ?3, 'now')",
        params![o.id, o.period, other],
    )
    .unwrap();
    let fake = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO journal_lines (organization_id, journal_entry_id, line_number, account_id, debit_minor, credit_minor, currency_code)
         VALUES (?1, ?2, 1, ?3, 500, 0, 'USD'), (?1, ?2, 2, ?4, 0, 500, 'USD')",
        params![o.id, fake, o.revenue, o.cash],
    )
    .unwrap();
    let err = conn
        .execute(
            "UPDATE journal_entries SET status = 'posted', posted_by = 'x',
                    posted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE id = ?1",
            params![fake],
        )
        .unwrap_err();
    assert!(err.to_string().contains("mirror"), "{err}");
}

// --- Finding 9: migrations, backups and recovery -----------------------------------------------

#[test]
fn f9_upgrading_the_v0_1_0_database_preserves_everything() {
    let dir = tempfile::tempdir().unwrap();
    let path = fixture_copy(dir.path());
    let before = {
        let c = Connection::open(&path).unwrap();
        (
            scalar(&c, "SELECT count(*) FROM journal_lines", []),
            scalar(&c, "SELECT count(*) FROM audit_events", []),
            scalar(&c, "SELECT max(version) FROM schema_migrations", []),
        )
    };
    assert_eq!(before.2, 2, "fixture is a v0.1.0 (schema 2) database");

    let (mut conn, report) = db::open_and_migrate(&path).unwrap();
    assert_eq!((report.from_version, report.to_version), (2, 5));
    assert_eq!(report.applied, vec![3, 4, 5]);
    let backup = PathBuf::from(report.backup_path.expect("backup"));
    assert!(backup.exists());

    // Data, settings and figures survive unchanged.
    assert_eq!(
        scalar(&conn, "SELECT count(*) FROM journal_lines", []),
        before.0
    );
    assert_eq!(
        scalar(&conn, "SELECT count(*) FROM audit_events", []),
        before.1 + 352 + 1,
        "new events: a content seal for each of the 350 posted entries and 2 adopted budgets, and the migration itself"
    );
    assert_eq!(
        text(&conn, "SELECT json_extract(detail_json, '$.backupFile') FROM audit_events WHERE action = 'database.migrated' ORDER BY id DESC LIMIT 1", []),
        backup.file_name().unwrap().to_string_lossy()
    );
    let s = settings::get_all(&conn).unwrap();
    assert_eq!(
        (s["theme"].as_str(), s["sidebar_collapsed"].as_str()),
        ("light", "true")
    );
    let d = hcs_full_year(&conn);
    assert_eq!(d.summary.revenue_ytd.actual.to_string(), "992575.00");
    assert_eq!(d.summary.expenses_ytd.actual.to_string(), "953955.00");
    assert_eq!(d.summary.cash_balance.to_string(), "463545.00");
    assert!(d.trial_balance.balanced);

    // Numbering continues after the existing 175 entries.
    let hcs = reference::organization_id_by_code(&conn, "HCS-DEMO")
        .unwrap()
        .unwrap();
    let period = reference::list_fiscal_periods(&conn, hcs)
        .unwrap()
        .pop()
        .unwrap();
    let accounts: (i64, i64) = conn
        .query_row(
            "SELECT (SELECT id FROM accounts WHERE organization_id = ?1 AND code = '1000'),
                    (SELECT id FROM accounts WHERE organization_id = ?1 AND code = '4000')",
            params![hcs],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    let e = NewEntry {
        fiscal_period_id: period.id,
        entry_date: period.end_date.clone(),
        description: "Post-upgrade entry".into(),
        origin: Origin::Manual,
        lines: vec![
            NewLine::new(accounts.0, Side::Debit, usd(100)),
            NewLine::new(accounts.1, Side::Credit, usd(100)),
        ],
    };
    let id = in_tx(&mut conn, |tx| ledger::create_and_post(tx, hcs, &e, "test")).unwrap();
    assert_eq!(
        text(
            &conn,
            "SELECT entry_number FROM journal_entries WHERE id = ?1",
            params![id]
        ),
        "JE-000176"
    );

    // The backup is a verified copy of the pre-upgrade database.
    let copy = Connection::open(&backup).unwrap();
    assert_eq!(
        scalar(&copy, "SELECT max(version) FROM schema_migrations", []),
        2
    );
    assert_eq!(
        scalar(&copy, "SELECT count(*) FROM journal_lines", []),
        before.0
    );
    assert_eq!(text(&copy, "PRAGMA integrity_check", []), "ok");
}

const BROKEN: Migration = Migration {
    version: 4,
    name: "deliberately_broken",
    sql: "CREATE TABLE will_not_exist (id INTEGER PRIMARY KEY) STRICT; SELECT no_such_function();",
};

#[test]
fn f9_a_failed_upgrade_changes_nothing_and_the_backup_restores() {
    let dir = tempfile::tempdir().unwrap();
    let path = fixture_copy(dir.path());
    let migrations: Vec<Migration> = MIGRATIONS
        .iter()
        .map(|m| Migration {
            version: m.version,
            name: m.name,
            sql: m.sql,
        })
        .chain(std::iter::once(BROKEN))
        .collect();

    let Err(err) = db::open_and_migrate_with(&path, &migrations) else {
        panic!("broken migration must fail");
    };
    let AppError::MigrationFailed {
        version,
        backup_path,
        ..
    } = &err
    else {
        panic!("unexpected error {err}");
    };
    assert_eq!(*version, 2);
    let message = err.to_string();
    assert!(
        message.contains("unchanged at schema version 2"),
        "{message}"
    );
    assert!(message.contains("backup"), "{message}");

    // Migrations 3 and 4 ran in one transaction, so not even 3 was applied.
    {
        let c = Connection::open(&path).unwrap();
        assert_eq!(
            scalar(&c, "SELECT max(version) FROM schema_migrations", []),
            2
        );
        assert_eq!(
            scalar(&c, "SELECT count(*) FROM sqlite_master WHERE name IN ('will_not_exist', 'journal_entry_sequences')", []),
            0
        );
    }

    // Recovery: restore the verified backup and upgrade with the real migrations.
    let backup = PathBuf::from(backup_path.clone().expect("backup taken"));
    std::fs::copy(&backup, &path).unwrap();
    let (conn, report) = db::open_and_migrate(&path).unwrap();
    assert_eq!(report.to_version, 5);
    assert_eq!(
        hcs_full_year(&conn).summary.revenue_ytd.actual.to_string(),
        "992575.00"
    );
}

#[test]
fn f9_preflight_refuses_data_that_breaks_the_new_rules() {
    let dir = tempfile::tempdir().unwrap();
    let path = fixture_copy(dir.path());
    {
        // v0.1.0 allowed an i64::MAX draft line; 0003 must refuse to upgrade over it.
        let c = Connection::open(&path).unwrap();
        c.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        c.execute(
            "INSERT INTO journal_entries (organization_id, fiscal_period_id, entry_number, entry_date, description, origin, created_at)
             SELECT 1, id, 'JE-HUGE', start_date, 'Huge draft', 'manual', 'now' FROM fiscal_periods WHERE organization_id = 1 LIMIT 1",
            [],
        )
        .unwrap();
        c.execute(
            "INSERT INTO journal_lines (organization_id, journal_entry_id, line_number, account_id, debit_minor, currency_code)
             SELECT 1, last_insert_rowid(), 1, id, 9223372036854775807, 'USD' FROM accounts WHERE organization_id = 1 AND code = '1000'",
            [],
        )
        .unwrap();
    }
    let Err(err) = db::open_and_migrate(&path) else {
        panic!("preflight must refuse");
    };
    assert!(
        err.to_string()
            .contains("preflight: a journal line exceeds the maximum amount"),
        "{err}"
    );
    let c = Connection::open(&path).unwrap();
    assert_eq!(
        scalar(&c, "SELECT max(version) FROM schema_migrations", []),
        2
    );
}

#[test]
fn f9_backup_verification_detects_a_bad_copy() {
    let dir = tempfile::tempdir().unwrap();
    let path = fixture_copy(dir.path());
    let source = db::open(&path).unwrap();
    // An empty database is not a valid backup of the fixture.
    let empty = dir.path().join("empty.sqlite3");
    Connection::open(&empty)
        .unwrap()
        .execute_batch("CREATE TABLE schema_migrations (version INTEGER);")
        .unwrap();
    assert!(matches!(
        db::verify_backup(&source, &empty),
        Err(AppError::BackupFailed(_))
    ));
    // A copy missing rows is not valid either.
    let partial = dir.path().join("partial.sqlite3");
    source
        .execute("VACUUM INTO ?1", params![partial.to_string_lossy()])
        .unwrap();
    {
        let c = Connection::open(&partial).unwrap();
        c.execute_batch(
            "DROP TRIGGER trg_audit_events_no_delete; DELETE FROM audit_events WHERE id = 1;",
        )
        .unwrap();
    }
    let err = db::verify_backup(&source, &partial).unwrap_err();
    assert!(err.to_string().contains("audit_events"), "{err}");
    // A faithful copy passes.
    let good = dir.path().join("good.sqlite3");
    source
        .execute("VACUUM INTO ?1", params![good.to_string_lossy()])
        .unwrap();
    db::verify_backup(&source, &good).unwrap();
}

// --- Finding 10: frontend-facing robustness (backend half) -------------------------------

#[test]
fn f10_ids_and_startup_failures_are_reported() {
    assert!(require_id(1, "id").is_ok());
    assert!(require_id(MAX_SAFE_ID - 1, "id").is_ok());
    for bad in [0, -1, MAX_SAFE_ID, i64::MAX] {
        assert!(require_id(bad, "id").is_err(), "{bad}");
    }
    let failed = AppState::failed(
        &AppError::validation("disk unavailable"),
        PathBuf::from("financecore.sqlite3"),
    );
    let Err(err) = failed.conn() else {
        panic!("a failed state has no connection");
    };
    let wire = serde_json::to_value(&err).unwrap();
    assert_eq!(wire["kind"], "startup");
    assert!(wire["message"]
        .as_str()
        .unwrap()
        .contains("disk unavailable"));
}

// --- ChatGPT finding: strict Gregorian dates -------------------------------------------------

#[test]
fn gregorian_dates_are_enforced_by_api_and_database() {
    let mut conn = migrated();
    let o = org(&conn, "G1");
    for (date, ok) in [
        ("2026-01-29", true),
        ("2026-02-29", false),
        ("2026-01-32", false),
        ("2026-1-05", false),
    ] {
        let e = entry(
            &o,
            date,
            vec![
                NewLine::new(o.cash, Side::Debit, usd(1)),
                NewLine::new(o.revenue, Side::Credit, usd(1)),
            ],
        );
        assert_eq!(
            in_tx(&mut conn, |tx| ledger::create_draft(tx, o.id, &e)).is_ok(),
            ok,
            "{date}"
        );
    }
    // Leap days exist only in leap years, at the database layer too.
    let period = |fiscal_year: i64, start: &str, end: &str| {
        conn.execute(
            "INSERT INTO fiscal_periods (organization_id, fiscal_year, period_number, name, start_date, end_date)
             VALUES (?1, ?2, 2, 'Probe', ?3, ?4)",
            params![o.id, fiscal_year, start, end],
        )
    };
    assert!(
        period(2024, "2024-02-01", "2024-02-29").is_ok(),
        "2024 is a leap year"
    );
    assert!(
        period(2023, "2023-02-01", "2023-02-29").is_err(),
        "2023 is not"
    );
    assert!(
        period(2100, "2100-02-01", "2100-02-29").is_err(),
        "centuries are not, unless divisible by 400"
    );
    assert!(
        period(2000, "2000-02-01", "2000-02-29").is_ok(),
        "2000 is divisible by 400"
    );
    assert!(
        period(2025, "2025-04-01", "2025-04-31").is_err(),
        "April has 30 days"
    );
    assert!(
        period(1900, "0000-01-01", "0000-01-31").is_err(),
        "year zero is outside the range"
    );
}

// --- ChatGPT finding: unassigned activity in breakdowns ----------------------------------------

#[test]
fn department_and_fund_breakdowns_include_unassigned_activity_and_reconcile() {
    let mut conn = migrated();
    let o = org(&conn, "U1");
    conn.execute(
        "INSERT INTO departments (organization_id, code, name) VALUES (?1, 'OPS', 'Operations')",
        params![o.id],
    )
    .unwrap();
    let dept = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO funds (organization_id, code, name, restriction) VALUES (?1, 'GEN', 'General', 'without_donor_restrictions')",
        params![o.id],
    )
    .unwrap();
    let fund = conn.last_insert_rowid();
    let e = entry(
        &o,
        "2026-01-12",
        vec![
            NewLine::new(o.cash, Side::Debit, usd(10_000)),
            NewLine::new(o.revenue, Side::Credit, usd(6_000))
                .department(dept)
                .fund(fund),
            NewLine::new(o.revenue, Side::Credit, usd(4_000)), // no department, no fund
            NewLine::new(o.expense, Side::Debit, usd(2_500))
                .department(dept)
                .fund(fund),
            NewLine::new(o.expense, Side::Debit, usd(1_500)), // no department, no fund
            NewLine::new(o.cash, Side::Credit, usd(4_000)),
        ],
    );
    in_tx(&mut conn, |tx| {
        ledger::create_and_post(tx, o.id, &e, "test")
    })
    .unwrap();
    let d = dashboard::build(&conn, o.id, o.period).unwrap();
    assert_eq!(d.summary.revenue_ytd.actual.to_string(), "100.00");
    assert_eq!(d.summary.expenses_ytd.actual.to_string(), "40.00");

    let unassigned = d
        .departments
        .iter()
        .find(|r| r.code.is_none())
        .expect("Unassigned department row");
    assert_eq!(unassigned.name, "Unassigned");
    assert_eq!(unassigned.revenue.actual.to_string(), "40.00");
    assert_eq!(unassigned.expenses.actual.to_string(), "15.00");
    let dept_rev = Money::sum(
        Currency::USD,
        d.departments.iter().map(|r| r.revenue.actual),
    )
    .unwrap();
    assert_eq!(dept_rev, d.summary.revenue_ytd.actual);

    let unassigned_fund = d
        .funds
        .iter()
        .find(|r| r.code.is_none())
        .expect("Unassigned fund row");
    assert_eq!(unassigned_fund.revenue.to_string(), "40.00");
    assert_eq!(unassigned_fund.expenses.to_string(), "15.00");
    assert_eq!(unassigned_fund.restriction, None);
    let fund_exp = Money::sum(Currency::USD, d.funds.iter().map(|r| r.expenses)).unwrap();
    assert_eq!(fund_exp, d.summary.expenses_ytd.actual);

    // With everything assigned there is no Unassigned row.
    let demo = {
        let mut c = migrated();
        financecore_lib::demo::load(&mut c, "test").unwrap();
        hcs_full_year(&c)
    };
    assert!(demo.departments.iter().all(|r| r.code.is_some()));
}

// --- Found while verifying: isolation must not depend on PRAGMA foreign_keys -----------

#[test]
fn isolation_holds_for_a_writer_with_foreign_keys_off() {
    let dir = tempfile::tempdir().unwrap();
    let (path, mut conn) = file_db(dir.path());
    let a = org(&conn, "ISO-A");
    let b = org(&conn, "ISO-B");
    post_receipt(&mut conn, &a, 100);
    let b_draft = {
        let e = entry(
            &b,
            "2026-01-15",
            vec![
                NewLine::new(b.cash, Side::Debit, usd(5)),
                NewLine::new(b.revenue, Side::Credit, usd(5)),
            ],
        );
        in_tx(&mut conn, |tx| ledger::create_draft(tx, b.id, &e)).unwrap()
    };
    drop(conn);
    let raw = bare(&path);
    let line = |org: i64, entry: i64, account: i64| {
        raw.execute(
            "INSERT INTO journal_lines (organization_id, journal_entry_id, line_number, account_id, debit_minor, currency_code)
             VALUES (?1, ?2, 9, ?3, 1, 'USD')",
            params![org, entry, account],
        )
    };
    // The probe that passed with foreign keys off: org B's line on org A's account,
    // a line labelled org A on org B's entry, and a dangling account id.
    assert!(line(b.id, b_draft, a.cash)
        .unwrap_err()
        .to_string()
        .contains("own organization"));
    assert!(line(a.id, b_draft, a.cash).is_err());
    assert!(line(b.id, b_draft, 999_999).is_err());
    assert!(raw
        .execute(
            "INSERT INTO journal_entries (organization_id, fiscal_period_id, entry_number, entry_date, description, origin, created_at)
             VALUES (?1, ?2, 'JE-X', '2026-01-15', 'x', 'manual', 'now')",
            params![b.id, a.period],
        )
        .is_err());
    // Rows that history depends on cannot be deleted out from under it.
    for (sql, id) in [
        ("DELETE FROM accounts WHERE id = ?1", a.revenue),
        ("DELETE FROM fiscal_periods WHERE id = ?1", a.period),
        ("DELETE FROM organizations WHERE id = ?1", a.id),
    ] {
        assert!(raw.execute(sql, params![id]).is_err(), "{sql}");
    }
}

// --- Final review (migration 0004) ------------------------------------------------------

/// R1: adopting a second version through UPDATE OR REPLACE used to delete the
/// adopted version via the partial unique index, orphaning its budget lines.
#[test]
fn r1_replace_cannot_delete_an_adopted_budget_or_a_budget_cell() {
    let dir = tempfile::tempdir().unwrap();
    let (path, mut conn) = file_db(dir.path());
    let o = org(&conn, "R1");
    let version = |name: &str| {
        conn.execute(
            "INSERT INTO budget_versions (organization_id, fiscal_year, name, created_at) VALUES (?1, 2026, ?2, 'now')",
            params![o.id, name],
        )
        .unwrap();
        conn.last_insert_rowid()
    };
    let adopted = version("Adopted");
    let rival = version("Rival");
    for (v, account) in [(adopted, o.revenue), (rival, o.revenue), (rival, o.expense)] {
        conn.execute(
            "INSERT INTO budget_lines (organization_id, budget_version_id, fiscal_period_id, account_id, amount_minor, currency_code)
             VALUES (?1, ?2, ?3, ?4, 50000, 'USD')",
            params![o.id, v, o.period, account],
        )
        .unwrap();
    }
    in_tx(&mut conn, |tx| budget::adopt(tx, o.id, adopted, "board")).unwrap();
    drop(conn);

    let raw = bare(&path);
    let err = raw
        .execute(
            "UPDATE OR REPLACE budget_versions SET status = 'adopted', status_changed_by = 'x',
                    status_changed_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE id = ?1",
            params![rival],
        )
        .unwrap_err();
    assert!(err.to_string().contains("already adopted"), "{err}");
    // A draft line moved onto another draft line's cell is refused, not merged away.
    let err = raw
        .execute(
            "UPDATE OR REPLACE budget_lines SET account_id = ?1 WHERE budget_version_id = ?2 AND account_id = ?3",
            params![o.revenue, rival, o.expense],
        )
        .unwrap_err();
    assert!(err.to_string().contains("already has a line"), "{err}");

    assert_eq!(scalar(&raw, "SELECT count(*) FROM budget_versions", []), 2);
    assert_eq!(scalar(&raw, "SELECT count(*) FROM budget_lines", []), 3);
    assert_eq!(
        text(
            &raw,
            "SELECT status FROM budget_versions WHERE id = ?1",
            params![adopted]
        ),
        "adopted"
    );
}

/// R2: automatically assigned ids could pass 2^53 - 1 because the 0003 guard ran
/// before SQLite chose the id.
#[test]
fn r2_automatic_ids_cannot_pass_the_javascript_limit() {
    let dir = tempfile::tempdir().unwrap();
    let (path, conn) = file_db(dir.path());
    let o = org(&conn, "R2");
    drop(conn);
    let raw = bare(&path);
    let add = |id: Option<i64>, code: &str| {
        raw.execute(
            "INSERT INTO accounts (id, organization_id, code, name, account_type, normal_balance, is_cash)
             VALUES (?1, ?2, ?3, 'Probe', 'expense', 'debit', 0)",
            params![id, o.id, code],
        )
    };
    add(Some(MAX_SAFE_ID - 2), "7000").unwrap();
    add(None, "7001").unwrap(); // assigned MAX_SAFE_ID - 1
    let err = add(None, "7002").unwrap_err(); // would be assigned MAX_SAFE_ID
    assert!(err.to_string().contains("below 9007199254740991"), "{err}");
    assert_eq!(
        scalar(
            &raw,
            "SELECT count(*) FROM accounts WHERE id >= ?1",
            params![MAX_SAFE_ID]
        ),
        0
    );
}

/// R3: posting and status-change times feed the audit trail, so they must be the
/// current time in FinanceCore's format, not whatever a writer supplies.
#[test]
fn r3_audit_timestamps_must_be_current_and_well_formed() {
    let mut conn = migrated();
    let o = org(&conn, "R3");
    let e = entry(
        &o,
        "2026-01-15",
        vec![
            NewLine::new(o.cash, Side::Debit, usd(100)),
            NewLine::new(o.revenue, Side::Credit, usd(100)),
        ],
    );
    let draft = in_tx(&mut conn, |tx| ledger::create_draft(tx, o.id, &e)).unwrap();
    let post_at = |at: &str| {
        conn.execute(
            "UPDATE journal_entries SET status = 'posted', posted_at = ?1, posted_by = 'x' WHERE id = ?2",
            params![at, draft],
        )
    };
    for bad in [
        "1999-01-01T00:00:00.000Z",
        "2026-01-15",
        "now",
        "2026-02-30T00:00:00.000Z",
    ] {
        let err = post_at(bad).unwrap_err();
        assert!(err.to_string().contains("current UTC time"), "{bad}: {err}");
    }
    let backdate = |table: &str| {
        conn.execute(
            &format!(
                "UPDATE {table} SET status = 'closed', status_changed_at = '2000-01-01T00:00:00.000Z',
                        status_changed_by = 'x', status_reason = 'r' WHERE id = ?1"
            ),
            params![o.period],
        )
    };
    assert!(backdate("fiscal_periods")
        .unwrap_err()
        .to_string()
        .contains("current UTC time"));
    // The API path uses the database clock and still works.
    in_tx(&mut conn, |tx| ledger::post(tx, o.id, draft, "tester")).unwrap();
    let (posted_at, occurred_at): (String, String) = conn
        .query_row(
            "SELECT e.posted_at, a.occurred_at FROM journal_entries e
             JOIN audit_events a ON a.entity_type = 'journal_entry' AND a.entity_id = e.id
                              AND a.action = 'journal_entry.posted'
             WHERE e.id = ?1",
            params![draft],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(posted_at, occurred_at);
    in_tx(&mut conn, |tx| {
        periods::close(tx, o.id, o.period, "controller", "month end")
    })
    .unwrap();
    in_tx(&mut conn, |tx| {
        periods::lock(tx, o.id, o.period, "controller", "audited")
    })
    .unwrap();
}

/// CI regression (b76a3b9): two lifecycle changes in the same millisecond were
/// refused because each change needs a new timestamp. Back-to-back changes
/// must always succeed, and stay strictly ordered.
#[test]
fn back_to_back_lifecycle_changes_get_distinct_ordered_timestamps() {
    let mut conn = migrated();
    let o = org(&conn, "RAPID");
    for round in 0..25 {
        in_tx(&mut conn, |tx| {
            periods::close(tx, o.id, o.period, "controller", "close")?;
            periods::reopen(tx, o.id, o.period, "controller", &format!("reopen {round}"))
        })
        .unwrap();
    }
    in_tx(&mut conn, |tx| {
        periods::close(tx, o.id, o.period, "controller", "final")?;
        periods::lock(tx, o.id, o.period, "controller", "audited")
    })
    .unwrap();
    let times: Vec<String> = conn
        .prepare(
            "SELECT occurred_at FROM audit_events WHERE entity_type = 'fiscal_period' AND entity_id = ?1 ORDER BY id",
        )
        .unwrap()
        .query_map(params![o.period], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(times.len(), 52);
    assert!(times.windows(2).all(|w| w[0] < w[1]), "{times:?}");

    conn.execute(
        "INSERT INTO budget_versions (organization_id, fiscal_year, name, created_at) VALUES (?1, 2026, 'Rapid', 'now')",
        params![o.id],
    )
    .unwrap();
    let version = conn.last_insert_rowid();
    in_tx(&mut conn, |tx| {
        budget::adopt(tx, o.id, version, "board")?;
        budget::archive(tx, o.id, version, "board")
    })
    .unwrap();
}
