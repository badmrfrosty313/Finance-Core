//! Tamper evidence for the audit trail (migration 0005, ADR-019).
//!
//! Several tests play an attacker with direct access to the database file: they
//! drop FinanceCore's triggers and rewrite history. The point is that such
//! changes are *detected*, not prevented. Synthetic data only.

use std::path::{Path, PathBuf};

use financecore_lib::audit::{self, Provenance};
use financecore_lib::db;
use financecore_lib::demo;
use financecore_lib::settings;
use rusqlite::{params, Connection};

fn file_db(dir: &Path) -> (PathBuf, Connection) {
    let path = dir.join("financecore.sqlite3");
    let (conn, _) = db::open_and_migrate(&path).unwrap();
    (path, conn)
}

/// A database with demo data and a settings change, all written by the app.
fn populated(dir: &Path) -> (PathBuf, Connection) {
    let (path, mut conn) = file_db(dir);
    demo::load(&mut conn, audit::LOCAL_USER).unwrap();
    settings::update(&mut conn, "theme", "dark").unwrap();
    (path, conn)
}

/// Another program: SQLite defaults, FinanceCore's protections off.
fn outsider(path: &Path) -> Connection {
    let conn = Connection::open(path).unwrap();
    conn.execute_batch("PRAGMA foreign_keys = OFF; PRAGMA recursive_triggers = OFF;")
        .unwrap();
    conn
}

/// An attacker with the file: removes every protection on the audit tables.
fn attacker(path: &Path) -> Connection {
    let conn = outsider(path);
    conn.execute_batch(
        "DROP TRIGGER trg_audit_events_no_update;
         DROP TRIGGER trg_audit_events_no_delete;
         DROP TRIGGER trg_audit_events_insert_guard;
         DROP TRIGGER trg_audit_events_append_in_order;
         DROP TRIGGER trg_audit_chain_append_only;
         DROP TRIGGER trg_audit_chain_no_update;
         DROP TRIGGER trg_audit_chain_no_delete;",
    )
    .unwrap();
    conn
}

fn count(conn: &Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

fn verify(path: &Path) -> audit::ChainReport {
    audit::verify_chain(&Connection::open(path).unwrap()).unwrap()
}

#[test]
fn every_event_the_app_writes_is_sealed_in_the_same_transaction() {
    let dir = tempfile::tempdir().unwrap();
    let (_, conn) = populated(dir.path());
    let report = audit::verify_chain(&conn).unwrap();
    let events = count(&conn, "SELECT count(*) FROM audit_events");
    assert!(events > 350, "demo data writes hundreds of events");
    assert_eq!(report.status, "verified", "{report:?}");
    assert_eq!((report.events, report.app), (events, events));
    assert_eq!((report.legacy, report.external, report.unsealed), (0, 0, 0));
    let checkpoint = report.checkpoint.unwrap();
    let max_id = count(&conn, "SELECT max(id) FROM audit_events");
    assert!(checkpoint.starts_with(&format!("{max_id}:")));
    assert_eq!(checkpoint.len(), max_id.to_string().len() + 1 + 64);
    let listed = audit::list(&conn, None, 1000).unwrap();
    assert!(listed
        .iter()
        .all(|e| e.provenance.as_deref() == Some("app")));
}

#[test]
fn a_failed_transaction_leaves_neither_event_nor_seal() {
    let dir = tempfile::tempdir().unwrap();
    let (_, mut conn) = populated(dir.path());
    let before = count(&conn, "SELECT count(*) FROM audit_chain");
    {
        let tx = db::begin(&mut conn).unwrap();
        audit::record(
            &tx,
            audit::NewEvent {
                organization_id: None,
                actor: audit::LOCAL_USER,
                action: "test.rolled_back",
                entity_type: None,
                entity_id: None,
                detail: serde_json::json!({}),
            },
        )
        .unwrap();
        audit::seal(&tx, Provenance::App).unwrap();
        // Dropped without commit: rolled back.
    }
    assert_eq!(count(&conn, "SELECT count(*) FROM audit_chain"), before);
    // If sealing fails, the change it belongs to is not committed either.
    conn.execute_batch(
        "CREATE TEMP TRIGGER fail_seal BEFORE INSERT ON audit_chain
         BEGIN SELECT RAISE(ABORT, 'injected seal failure'); END;",
    )
    .unwrap();
    assert!(settings::update(&mut conn, "theme", "light").is_err());
    conn.execute_batch("DROP TRIGGER fail_seal").unwrap();
    assert_eq!(settings::get_all(&conn).unwrap()["theme"], "dark");
    assert_eq!(audit::verify_chain(&conn).unwrap().status, "verified");
}

#[test]
fn the_database_keeps_the_chain_append_only_and_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let (path, conn) = populated(dir.path());
    drop(conn);
    let raw = outsider(&path);
    let head: (i64, String) = raw
        .query_row(
            "SELECT event_id, hash FROM audit_chain ORDER BY event_id DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    let zeros = audit::GENESIS;
    for (sql, what) in [
        ("UPDATE audit_chain SET hash = ?1 WHERE event_id = 1", "update"),
        ("DELETE FROM audit_chain WHERE event_id = 1 AND ?1 IS NOT NULL", "delete"),
        (
            "INSERT OR REPLACE INTO audit_chain (event_id, provenance, prev_hash, hash) VALUES (1, 'app', ?1, ?1)",
            "replace",
        ),
    ] {
        assert!(raw.execute(sql, params![zeros]).is_err(), "{what}");
    }
    // A new event can only be sealed after the head, linked to it.
    raw.execute(
        "INSERT INTO audit_events (organization_id, occurred_at, actor, action) VALUES (NULL, 'x', 'intruder', 'forged')",
        [],
    )
    .unwrap();
    let forged = raw.last_insert_rowid();
    assert!(raw
        .execute(
            "INSERT INTO audit_chain (event_id, provenance, prev_hash, hash) VALUES (?1, 'app', ?2, ?2)",
            params![forged, zeros],
        )
        .unwrap_err()
        .to_string()
        .contains("current chain head"));
    assert!(raw
        .execute(
            "INSERT INTO audit_chain (event_id, provenance, prev_hash, hash) VALUES (?1, 'app', ?2, ?2)",
            params![forged + 1, head.1],
        )
        .is_err());
    // Events cannot be back-filled below the newest one.
    assert!(raw
        .execute(
            "INSERT INTO audit_events (id, organization_id, occurred_at, actor, action) VALUES (?1, NULL, 'x', 'intruder', 'backfill')",
            params![head.0 - 1000],
        )
        .is_err());
}

#[test]
fn events_written_by_another_program_are_labelled_external() {
    let dir = tempfile::tempdir().unwrap();
    let (path, conn) = populated(dir.path());
    drop(conn);
    outsider(&path)
        .execute(
            "INSERT INTO audit_events (organization_id, occurred_at, actor, action) VALUES (NULL, '2026-01-01T00:00:00.000Z', 'local-user', 'journal_entry.posted')",
            [],
        )
        .unwrap();
    let report = verify(&path);
    assert_eq!((report.status, report.unsealed), ("attention", 1));
    // The next FinanceCore transaction seals it, labelled as not FinanceCore's.
    let mut conn = db::open(&path).unwrap();
    settings::update(&mut conn, "theme", "light").unwrap();
    let report = audit::verify_chain(&conn).unwrap();
    assert_eq!(
        (report.status, report.external, report.unsealed),
        ("attention", 1, 0),
        "{report:?}"
    );
    assert!(report.problem.unwrap().contains("another program"));
    let forged = audit::list(&conn, None, 5)
        .unwrap()
        .into_iter()
        .find(|e| e.action == "journal_entry.posted")
        .unwrap();
    assert_eq!(forged.provenance.as_deref(), Some("external"));
    // Reopening the app also labels them at startup.
    drop(conn);
    outsider(&path)
        .execute(
            "INSERT INTO audit_events (organization_id, occurred_at, actor, action) VALUES (NULL, 'x', 'y', 'z')",
            [],
        )
        .unwrap();
    let (conn, _) = db::open_and_migrate(&path).unwrap();
    assert_eq!(audit::verify_chain(&conn).unwrap().external, 2);
}

#[test]
fn an_edited_event_breaks_the_chain() {
    let dir = tempfile::tempdir().unwrap();
    let (path, conn) = populated(dir.path());
    let victim: i64 = conn
        .query_row(
            "SELECT min(id) FROM audit_events WHERE action = 'journal_entry.posted'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    drop(conn);
    attacker(&path)
        .execute(
            "UPDATE audit_events SET detail_json = json_set(detail_json, '$.totalDebitMinor', '1') WHERE id = ?1",
            params![victim],
        )
        .unwrap();
    let report = verify(&path);
    assert_eq!(report.status, "broken");
    let problem = report.problem.unwrap();
    assert!(problem.contains(&format!("#{victim} ")), "{problem}");
    assert!(problem.contains("changed"), "{problem}");
    // Changing the seal's provenance label is detected the same way.
    let dir = tempfile::tempdir().unwrap();
    let (path, conn) = populated(dir.path());
    drop(conn);
    attacker(&path)
        .execute(
            "UPDATE audit_chain SET provenance = 'legacy' WHERE event_id = 3",
            [],
        )
        .unwrap();
    assert!(verify(&path).problem.unwrap().contains("#3 "));
}

#[test]
fn deleted_or_inserted_events_break_the_chain() {
    // Deleting an event together with its seal.
    let dir = tempfile::tempdir().unwrap();
    let (path, conn) = populated(dir.path());
    drop(conn);
    let raw = attacker(&path);
    raw.execute_batch(
        "DELETE FROM audit_chain WHERE event_id = 10; DELETE FROM audit_events WHERE id = 10;",
    )
    .unwrap();
    let problem = verify(&path).problem.unwrap();
    assert!(
        problem.contains("interrupted before audit event #11"),
        "{problem}"
    );

    // Deleting only the event.
    let dir = tempfile::tempdir().unwrap();
    let (path, conn) = populated(dir.path());
    drop(conn);
    attacker(&path)
        .execute("DELETE FROM audit_events WHERE id = 10", [])
        .unwrap();
    let report = verify(&path);
    assert_eq!(report.status, "broken");
    assert!(report.problem.unwrap().contains("#10 was deleted"));

    // Slipping an event into a gap in the history.
    let dir = tempfile::tempdir().unwrap();
    let (path, conn) = populated(dir.path());
    drop(conn);
    let raw = attacker(&path);
    raw.execute_batch(
        "DELETE FROM audit_chain WHERE event_id = 10; DELETE FROM audit_events WHERE id = 10;",
    )
    .unwrap();
    raw.execute(
        "INSERT INTO audit_events (id, organization_id, occurred_at, actor, action) VALUES (10, NULL, 'x', 'intruder', 'forged')",
        [],
    )
    .unwrap();
    assert_eq!(verify(&path).status, "broken");
}

#[test]
fn a_rebuilt_chain_is_caught_by_an_external_checkpoint() {
    let dir = tempfile::tempdir().unwrap();
    let (path, conn) = populated(dir.path());
    let checkpoint = audit::verify_chain(&conn).unwrap().checkpoint.unwrap();
    assert!(
        audit::verify_checkpoint(&conn, &checkpoint)
            .unwrap()
            .matches
    );
    drop(conn);

    // The strongest attacker: edits history, deletes the whole chain and
    // re-seals everything with FinanceCore's own algorithm.
    let raw = attacker(&path);
    raw.execute_batch(
        "UPDATE audit_events SET actor = 'someone-else' WHERE id = 5;
         DELETE FROM audit_chain;",
    )
    .unwrap();
    audit::seal(&raw, Provenance::App).unwrap();
    drop(raw);

    // Inside the file, the rebuilt chain is consistent: this is the limit of
    // what a hash chain alone can show.
    let conn = Connection::open(&path).unwrap();
    assert_eq!(audit::verify_chain(&conn).unwrap().status, "verified");
    // The checkpoint recorded outside the file exposes the rewrite.
    let result = audit::verify_checkpoint(&conn, &checkpoint).unwrap();
    assert!(!result.matches);
    assert!(
        result.message.contains("changed or rebuilt"),
        "{}",
        result.message
    );
}

#[test]
fn checkpoints_are_validated() {
    let dir = tempfile::tempdir().unwrap();
    let (_, conn) = populated(dir.path());
    for bad in ["", "abc", "12:xyz", "0:", "-1:0000"] {
        assert!(audit::verify_checkpoint(&conn, bad).is_err(), "{bad:?}");
    }
    let unknown = format!("999999:{}", "a".repeat(64));
    let result = audit::verify_checkpoint(&conn, &unknown).unwrap();
    assert!(!result.matches && result.message.contains("not in this audit chain"));
    // Case and surrounding spaces do not matter.
    let checkpoint = audit::verify_chain(&conn).unwrap().checkpoint.unwrap();
    let relaxed = format!("  {}  ", checkpoint.to_uppercase());
    assert!(audit::verify_checkpoint(&conn, &relaxed).unwrap().matches);
}

#[test]
fn upgrading_seals_existing_history_as_legacy() {
    let dir = tempfile::tempdir().unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/v0.1.0-demo.sqlite3");
    let path = dir.path().join("financecore.sqlite3");
    std::fs::copy(source, &path).unwrap();
    let (conn, report) = db::open_and_migrate(&path).unwrap();
    assert_eq!(report.applied, vec![3, 4, 5]);
    let chain = audit::verify_chain(&conn).unwrap();
    // 356 events from v0.1.0 sealed as legacy; then, written by the upgrade,
    // content seals for the 350 posted entries and 2 adopted budgets, and the
    // upgrade's own event.
    assert_eq!(
        (
            chain.status,
            chain.legacy,
            chain.app,
            chain.external,
            chain.unsealed
        ),
        ("verified", 356, 353, 0, 0),
        "{chain:?}"
    );
    assert_eq!(
        (
            chain.records_sealed,
            chain.records_outside,
            chain.records_unsealed
        ),
        (352, 0, 0)
    );
    assert_eq!(
        count(
            &conn,
            "SELECT count(*) FROM audit_events WHERE json_extract(detail_json, '$.sealedAtUpgrade') = 1"
        ),
        352
    );
    let newest = audit::list(&conn, None, 1).unwrap().remove(0);
    assert_eq!(
        (newest.action.as_str(), newest.provenance.as_deref()),
        ("database.migrated", Some("app"))
    );
}

// --- Content seals: the books themselves --------------------------------------------------

fn posted_entry(conn: &Connection) -> (i64, i64) {
    conn.query_row(
        "SELECT e.id, min(l.id) FROM journal_entries e JOIN journal_lines l ON l.journal_entry_id = e.id
         WHERE e.status = 'posted' GROUP BY e.id ORDER BY e.id LIMIT 1 OFFSET 20",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .unwrap()
}

#[test]
fn every_posted_entry_and_adopted_budget_has_a_content_seal() {
    let dir = tempfile::tempdir().unwrap();
    let (_, conn) = populated(dir.path());
    let report = audit::verify_chain(&conn).unwrap();
    let posted = count(
        &conn,
        "SELECT count(*) FROM journal_entries WHERE status = 'posted'",
    );
    let adopted = count(
        &conn,
        "SELECT count(*) FROM budget_versions WHERE status = 'adopted'",
    );
    assert_eq!(report.status, "verified", "{report:?}");
    assert_eq!(
        (
            report.records_sealed,
            report.records_outside,
            report.records_unsealed
        ),
        (posted + adopted, 0, 0)
    );
}

#[test]
fn changing_the_ledger_directly_breaks_its_content_seal() {
    // An attacker with the file drops the ledger protections and edits the
    // books without touching the audit trail.
    let attacks: &[(&str, &str)] = &[
        (
            "UPDATE journal_lines SET debit_minor = debit_minor + 100000 WHERE journal_entry_id = ?1 AND debit_minor > 0 AND ?2 > 0",
            "amount",
        ),
        (
            "UPDATE journal_entries SET entry_date = date(entry_date, '+1 day') WHERE id = ?1 AND ?2 > 0",
            "entry date",
        ),
        (
            "UPDATE journal_lines SET account_id = (SELECT a.id FROM accounts a WHERE a.organization_id = journal_lines.organization_id AND a.id <> journal_lines.account_id LIMIT 1) WHERE id = ?2 AND ?1 > 0",
            "account",
        ),
        (
            "UPDATE accounts SET code = code || 'X' WHERE id = (SELECT account_id FROM journal_lines WHERE id = ?2) AND ?1 > 0",
            "account code",
        ),
        ("DELETE FROM journal_lines WHERE id = ?2 AND ?1 > 0", "deleted line"),
        (
            "DELETE FROM journal_entries WHERE id = ?1 AND ?2 > 0",
            "deleted entry",
        ),
    ];
    for (sql, what) in attacks {
        let dir = tempfile::tempdir().unwrap();
        let (path, conn) = populated(dir.path());
        let (entry, line) = posted_entry(&conn);
        drop(conn);
        let raw = outsider(&path);
        let triggers: Vec<String> = raw
            .prepare(
                "SELECT name FROM sqlite_master WHERE type = 'trigger'
                 AND tbl_name IN ('journal_entries', 'journal_lines', 'accounts')",
            )
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        for t in triggers {
            raw.execute_batch(&format!("DROP TRIGGER {t}")).unwrap();
        }
        let changed = raw.execute(sql, params![entry, line]).unwrap();
        assert!(changed > 0, "{what}: the attack changed nothing");
        drop(raw);
        let report = verify(&path);
        assert_eq!(report.status, "broken", "{what}: {report:?}");
        let problem = report.problem.unwrap();
        assert!(
            problem.contains("journal entry")
                && (problem.contains("changed") || problem.contains("deleted")),
            "{what}: {problem}"
        );
    }
}

#[test]
fn changing_an_adopted_budget_directly_breaks_its_content_seal() {
    let dir = tempfile::tempdir().unwrap();
    let (path, conn) = populated(dir.path());
    drop(conn);
    let raw = outsider(&path);
    raw.execute_batch(
        "DROP TRIGGER trg_budget_lines_update_guard;
         DROP TRIGGER trg_budget_lines_same_org_update;
         DROP TRIGGER trg_budget_lines_cell_unique;
         UPDATE budget_lines SET amount_minor = amount_minor * 2 WHERE id = (SELECT min(id) FROM budget_lines);",
    )
    .unwrap();
    drop(raw);
    let report = verify(&path);
    assert_eq!(report.status, "broken");
    assert!(report.problem.unwrap().contains("budget version"));
}

#[test]
fn entries_posted_by_another_program_are_flagged() {
    let dir = tempfile::tempdir().unwrap();
    let (path, conn) = populated(dir.path());
    let (org, period, cash, revenue, date): (i64, i64, i64, i64, String) = conn
        .query_row(
            "SELECT o.id, p.id,
                    (SELECT id FROM accounts WHERE organization_id = o.id AND is_cash = 1 LIMIT 1),
                    (SELECT id FROM accounts WHERE organization_id = o.id AND account_type = 'revenue' LIMIT 1),
                    p.start_date
             FROM organizations o JOIN fiscal_periods p ON p.organization_id = o.id
             WHERE p.status = 'open' ORDER BY o.id, p.id DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .unwrap();
    drop(conn);
    // Another program posts a valid entry, following the database's rules.
    let raw = outsider(&path);
    raw.execute(
        "INSERT INTO journal_entries (organization_id, fiscal_period_id, entry_number, entry_date, description, origin, created_at)
         VALUES (?1, ?2, 'JE-OUTSIDE', ?3, 'Posted elsewhere', 'manual', 'now')",
        params![org, period, date],
    )
    .unwrap();
    let entry = raw.last_insert_rowid();
    raw.execute(
        "INSERT INTO journal_lines (organization_id, journal_entry_id, line_number, account_id, debit_minor, credit_minor, currency_code)
         VALUES (?1, ?2, 1, ?3, 700, 0, 'USD'), (?1, ?2, 2, ?4, 0, 700, 'USD')",
        params![org, entry, cash, revenue],
    )
    .unwrap();
    raw.execute(
        "UPDATE journal_entries SET status = 'posted', posted_by = 'other-tool',
                posted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE id = ?1",
        params![entry],
    )
    .unwrap();
    drop(raw);
    // Opening FinanceCore labels both the posting event and the entry.
    let (conn, _) = db::open_and_migrate(&path).unwrap();
    let report = audit::verify_chain(&conn).unwrap();
    assert_eq!(report.status, "attention", "{report:?}");
    assert_eq!(
        (
            report.external,
            report.records_outside,
            report.records_unsealed
        ),
        (1, 1, 0)
    );
}
