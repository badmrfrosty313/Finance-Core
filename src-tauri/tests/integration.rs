//! Database, ledger, isolation, and synthetic-data integrity tests.
//! All data here is synthetic.

use financecore_lib::dashboard;
use financecore_lib::db::{self, MIGRATIONS};
use financecore_lib::demo;
use financecore_lib::error::{AppError, AppResult};
use financecore_lib::ledger::{self, NewEntry, NewLine, Origin, Side};
use financecore_lib::money::{Currency, Money};
use financecore_lib::periods;
use financecore_lib::reference;
use financecore_lib::settings;
use rusqlite::{params, Connection, Transaction};

fn migrated() -> Connection {
    let mut conn = db::open_in_memory().expect("open");
    db::migrate(&mut conn).expect("migrate");
    conn
}

fn with_demo() -> Connection {
    let mut conn = migrated();
    demo::load(&mut conn, "test").expect("load demo");
    conn
}

/// Run `f` in a transaction that commits only if it succeeds.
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

fn org_id(conn: &Connection, code: &str) -> i64 {
    reference::organization_id_by_code(conn, code)
        .unwrap()
        .expect("org exists")
}

fn scalar(conn: &Connection, sql: &str, args: impl rusqlite::Params) -> i64 {
    conn.query_row(sql, args, |r| r.get(0)).unwrap()
}

/// Minimal organization with one open period and two accounts.
fn tiny_org(conn: &Connection, code: &str, currency: &str) -> (i64, i64, i64, i64) {
    conn.execute(
        "INSERT INTO organizations (code, name, base_currency, fiscal_year_start_month, is_synthetic, created_at, updated_at)
         VALUES (?1, ?1, ?2, 1, 1, 'now', 'now')",
        params![code, currency],
    )
    .unwrap();
    let org = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO fiscal_periods (organization_id, fiscal_year, period_number, name, start_date, end_date)
         VALUES (?1, 2026, 1, 'Jan 2026', '2026-01-01', '2026-01-31')",
        params![org],
    )
    .unwrap();
    let period = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO accounts (organization_id, code, name, account_type, normal_balance, is_cash)
         VALUES (?1, '1000', 'Cash', 'asset', 'debit', 1)",
        params![org],
    )
    .unwrap();
    let cash = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO accounts (organization_id, code, name, account_type, normal_balance)
         VALUES (?1, '4000', 'Revenue', 'revenue', 'credit')",
        params![org],
    )
    .unwrap();
    let revenue = conn.last_insert_rowid();
    (org, period, cash, revenue)
}

fn insert_draft(conn: &Connection, org: i64, period: i64, number: &str) -> i64 {
    conn.execute(
        "INSERT INTO journal_entries (organization_id, fiscal_period_id, entry_number, entry_date, description, origin, created_at)
         VALUES (?1, ?2, ?3, '2026-01-15', 'Test entry', 'manual', 'now')",
        params![org, period, number],
    )
    .unwrap();
    conn.last_insert_rowid()
}

// Raw SQL helper: each argument maps to one column under test.
#[allow(clippy::too_many_arguments)]
fn insert_line(
    conn: &Connection,
    org: i64,
    entry: i64,
    n: i64,
    account: i64,
    debit: i64,
    credit: i64,
    currency: &str,
) -> rusqlite::Result<usize> {
    conn.execute(
        "INSERT INTO journal_lines (organization_id, journal_entry_id, line_number, account_id, debit_minor, credit_minor, currency_code)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![org, entry, n, account, debit, credit, currency],
    )
}

fn post_sql(conn: &Connection, entry: i64) -> rusqlite::Result<usize> {
    conn.execute(
        "UPDATE journal_entries SET status = 'posted', posted_by = 'test',
                posted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE id = ?1",
        params![entry],
    )
}

// --- Database initialization and migrations -----------------------------------

#[test]
fn database_initializes_with_all_tables_and_foreign_keys() {
    let conn = migrated();
    assert_eq!(db::current_version(&conn).unwrap(), db::latest_version());
    for table in [
        "organizations",
        "fiscal_periods",
        "accounts",
        "departments",
        "funds",
        "projects",
        "vendors",
        "journal_entries",
        "journal_lines",
        "budget_versions",
        "budget_lines",
        "imported_files",
        "import_batches",
        "source_rows",
        "audit_events",
        "app_settings",
        "schema_migrations",
    ] {
        let found = scalar(
            &conn,
            "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
            params![table],
        );
        assert_eq!(found, 1, "missing table {table}");
    }
    assert_eq!(scalar(&conn, "PRAGMA foreign_keys", []), 1);
    assert_eq!(
        conn.query_row("PRAGMA foreign_key_check", [], |_| Ok(()))
            .ok(),
        None,
        "no foreign key violations"
    );
}

#[test]
fn migrations_are_idempotent_and_recorded_with_checksums() {
    let mut conn = migrated();
    let second = db::migrate(&mut conn).unwrap();
    assert!(second.applied.is_empty());
    let recorded = scalar(&conn, "SELECT count(*) FROM schema_migrations", []);
    assert_eq!(recorded, i64::try_from(MIGRATIONS.len()).unwrap());
    let checksum: String = conn
        .query_row(
            "SELECT checksum FROM schema_migrations WHERE version = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(checksum, db::checksum(MIGRATIONS[0].sql));
}

#[test]
fn upgrading_an_existing_file_creates_a_backup_first() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("financecore.sqlite3");
    {
        // Simulate a database created by a version that only knew migration 1.
        let conn = db::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL, checksum TEXT NOT NULL, applied_at TEXT NOT NULL) STRICT;",
        )
        .unwrap();
        conn.execute_batch(MIGRATIONS[0].sql).unwrap();
        conn.execute(
            "INSERT INTO schema_migrations VALUES (1, ?1, ?2, 'then')",
            params![MIGRATIONS[0].name, db::checksum(MIGRATIONS[0].sql)],
        )
        .unwrap();
    }
    let (conn, report) = db::open_and_migrate(&path).unwrap();
    assert_eq!(report.from_version, 1);
    assert_eq!(report.applied, vec![2, 3, 4, 5]);
    let backup = report.backup_path.expect("backup created");
    assert!(std::path::Path::new(&backup).exists());
    assert_eq!(db::current_version(&conn).unwrap(), db::latest_version());

    // Reopening a current database neither migrates nor backs up.
    drop(conn);
    let (_conn, again) = db::open_and_migrate(&path).unwrap();
    assert!(again.applied.is_empty());
    assert!(again.backup_path.is_none());
}

#[test]
fn refuses_newer_or_modified_schemas() {
    let conn = migrated();
    conn.execute(
        "INSERT INTO schema_migrations VALUES (999, 'future', 'x', 'later')",
        [],
    )
    .unwrap();
    assert!(matches!(
        db::pending_migrations(&conn),
        Err(AppError::SchemaTooNew { found: 999, .. })
    ));

    let conn = migrated();
    conn.execute(
        "UPDATE schema_migrations SET checksum = 'tampered' WHERE version = 1",
        [],
    )
    .unwrap();
    assert!(matches!(
        db::pending_migrations(&conn),
        Err(AppError::MigrationChecksumMismatch { version: 1 })
    ));
}

// --- Journal entry balancing ----------------------------------------------------

#[test]
fn database_rejects_posting_unbalanced_entries() {
    let conn = migrated();
    let (org, period, cash, revenue) = tiny_org(&conn, "T1", "USD");
    let entry = insert_draft(&conn, org, period, "JE-1");
    insert_line(&conn, org, entry, 1, cash, 10_000, 0, "USD").unwrap();
    insert_line(&conn, org, entry, 2, revenue, 0, 9_999, "USD").unwrap();
    let err = post_sql(&conn, entry).unwrap_err().to_string();
    assert!(err.contains("unbalanced"), "{err}");

    // Single-line entries cannot be posted either.
    let single = insert_draft(&conn, org, period, "JE-2");
    insert_line(&conn, org, single, 1, cash, 100, 0, "USD").unwrap();
    assert!(post_sql(&conn, single)
        .unwrap_err()
        .to_string()
        .contains("at least two lines"));

    // A line cannot carry both sides, neither side, or a negative amount.
    assert!(insert_line(&conn, org, single, 2, cash, 100, 100, "USD").is_err());
    assert!(insert_line(&conn, org, single, 3, cash, 0, 0, "USD").is_err());
    assert!(insert_line(&conn, org, single, 4, cash, -100, 0, "USD").is_err());

    // Entries cannot be inserted directly as posted.
    let direct = conn.execute(
        "INSERT INTO journal_entries (organization_id, fiscal_period_id, entry_number, entry_date, description, status, origin, created_at, posted_at)
         VALUES (?1, ?2, 'JE-9', '2026-01-15', 'Direct', 'posted', 'manual', 'now', 'now')",
        params![org, period],
    );
    assert!(direct.unwrap_err().to_string().contains("drafts"));
}

#[test]
fn ledger_module_rejects_unbalanced_and_posts_balanced_entries() {
    let mut conn = migrated();
    let (org, period, cash, revenue) = tiny_org(&conn, "T1", "USD");
    let usd = |m: i64| Money::from_minor(m, Currency::USD);
    let unbalanced = NewEntry {
        fiscal_period_id: period,
        entry_date: "2026-01-10".into(),
        description: "Unbalanced".into(),
        origin: Origin::Manual,
        lines: vec![
            NewLine::new(cash, Side::Debit, usd(500)),
            NewLine::new(revenue, Side::Credit, usd(400)),
        ],
    };
    assert!(matches!(
        in_tx(&mut conn, |tx| ledger::create_draft(tx, org, &unbalanced)),
        Err(AppError::Validation(_))
    ));
    assert_eq!(scalar(&conn, "SELECT count(*) FROM journal_entries", []), 0);

    let balanced = NewEntry {
        lines: vec![
            NewLine::new(cash, Side::Debit, usd(500)),
            NewLine::new(revenue, Side::Credit, usd(500)),
        ],
        ..unbalanced
    };
    let id = in_tx(&mut conn, |tx| {
        ledger::create_and_post(tx, org, &balanced, "test")
    })
    .unwrap();
    let status: String = conn
        .query_row(
            "SELECT status FROM journal_entries WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(status, "posted");
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM audit_events WHERE action = 'journal_entry.posted'",
            []
        ),
        1
    );
}

#[test]
fn posting_requires_open_period_and_date_inside_period() {
    let conn = migrated();
    let (org, period, cash, revenue) = tiny_org(&conn, "T1", "USD");
    let entry = insert_draft(&conn, org, period, "JE-1");
    insert_line(&conn, org, entry, 1, cash, 100, 0, "USD").unwrap();
    insert_line(&conn, org, entry, 2, revenue, 0, 100, "USD").unwrap();
    conn.execute(
        "UPDATE journal_entries SET entry_date = '2026-02-01' WHERE id = ?1",
        params![entry],
    )
    .unwrap();
    assert!(post_sql(&conn, entry)
        .unwrap_err()
        .to_string()
        .contains("outside the fiscal period"));
    conn.execute(
        "UPDATE journal_entries SET entry_date = '2026-01-31' WHERE id = ?1",
        params![entry],
    )
    .unwrap();
    // A period with an unposted draft cannot be closed, so a draft can never
    // be stranded in (or posted into) a closed period.
    let err = conn
        .execute(
            "UPDATE fiscal_periods SET status = 'closed', status_changed_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now'),
                    status_changed_by = 'test', status_reason = 'month end' WHERE id = ?1",
            params![period],
        )
        .unwrap_err();
    assert!(err.to_string().contains("draft"), "{err}");
    post_sql(&conn, entry).unwrap();

    // Once closed, no entry can be created in the period.
    let mut conn = conn;
    in_tx(&mut conn, |tx| {
        periods::close(tx, org, period, "test", "month end")
    })
    .unwrap();
    let blocked = conn.execute(
        "INSERT INTO journal_entries (organization_id, fiscal_period_id, entry_number, entry_date, description, origin, created_at)
         VALUES (?1, ?2, 'JE-2', '2026-01-15', 'Late entry', 'manual', 'now')",
        params![org, period],
    );
    assert!(blocked
        .unwrap_err()
        .to_string()
        .contains("open fiscal period"));
}

#[test]
fn posted_entries_and_their_lines_are_immutable() {
    let conn = migrated();
    let (org, period, cash, revenue) = tiny_org(&conn, "T1", "USD");
    let entry = insert_draft(&conn, org, period, "JE-1");
    insert_line(&conn, org, entry, 1, cash, 100, 0, "USD").unwrap();
    insert_line(&conn, org, entry, 2, revenue, 0, 100, "USD").unwrap();
    post_sql(&conn, entry).unwrap();

    assert!(conn
        .execute(
            "UPDATE journal_entries SET description = 'changed' WHERE id = ?1",
            params![entry]
        )
        .is_err());
    assert!(conn
        .execute(
            "UPDATE journal_entries SET status = 'draft', posted_at = NULL WHERE id = ?1",
            params![entry]
        )
        .is_err());
    assert!(conn
        .execute("DELETE FROM journal_entries WHERE id = ?1", params![entry])
        .is_err());
    assert!(conn
        .execute(
            "UPDATE journal_lines SET debit_minor = 999 WHERE journal_entry_id = ?1",
            params![entry]
        )
        .is_err());
    assert!(conn
        .execute(
            "DELETE FROM journal_lines WHERE journal_entry_id = ?1",
            params![entry]
        )
        .is_err());
    assert!(insert_line(&conn, org, entry, 3, cash, 5, 0, "USD").is_err());
}

#[test]
fn foreign_currency_lines_cannot_be_posted() {
    let conn = migrated();
    let (org, period, cash, revenue) = tiny_org(&conn, "T1", "USD");
    let entry = insert_draft(&conn, org, period, "JE-1");
    // Since migration 0003 a foreign-currency line is refused on insert, and
    // the posting check from migration 0002 remains as a second barrier.
    let err = insert_line(&conn, org, entry, 1, cash, 100, 0, "EUR").unwrap_err();
    assert!(err.to_string().contains("currency"), "{err}");
    insert_line(&conn, org, entry, 1, cash, 100, 0, "USD").unwrap();
    insert_line(&conn, org, entry, 2, revenue, 0, 100, "USD").unwrap();
    let err = conn
        .execute(
            "UPDATE journal_lines SET currency_code = 'EUR' WHERE journal_entry_id = ?1",
            params![entry],
        )
        .unwrap_err();
    assert!(err.to_string().contains("currency"), "{err}");
}

// --- Organization isolation -------------------------------------------------------

#[test]
fn rows_cannot_reference_another_organizations_records() {
    let conn = migrated();
    let (org_a, _period_a, cash_a, _) = tiny_org(&conn, "A", "USD");
    let (org_b, period_b, _cash_b, revenue_b) = tiny_org(&conn, "B", "USD");
    let entry_b = insert_draft(&conn, org_b, period_b, "JE-1");
    // Org B's line pointing at org A's account violates the composite foreign key.
    let err = insert_line(&conn, org_b, entry_b, 1, cash_a, 100, 0, "USD").unwrap_err();
    // Refused by the 0003 isolation trigger (any connection) before the
    // composite foreign key (connections with foreign keys on) is reached.
    let message = err.to_string().to_lowercase();
    assert!(
        message.contains("own organization") || message.contains("foreign key"),
        "{err}"
    );
    // A line labeled org A attached to org B's entry is also rejected.
    assert!(insert_line(&conn, org_a, entry_b, 1, cash_a, 100, 0, "USD").is_err());
    // Org B's own account works.
    insert_line(&conn, org_b, entry_b, 1, revenue_b, 0, 100, "USD").unwrap();
}

#[test]
fn dashboard_is_isolated_per_organization() {
    let mut conn = with_demo();
    let hcs = org_id(&conn, "HCS-DEMO");
    let lfrc = org_id(&conn, "LFRC-DEMO");
    let hcs_period = *reference::list_fiscal_periods(&conn, hcs)
        .unwrap()
        .last()
        .map(|p| &p.id)
        .unwrap();
    let lfrc_period = reference::list_fiscal_periods(&conn, lfrc).unwrap()[0].id;

    let before = serde_json::to_value(dashboard::build(&conn, hcs, hcs_period).unwrap()).unwrap();

    // Add activity to the other organization.
    let accounts: (i64, i64) = conn
        .query_row(
            "SELECT (SELECT id FROM accounts WHERE organization_id = ?1 AND code = '1000'),
                    (SELECT id FROM accounts WHERE organization_id = ?1 AND code = '4000')",
            params![lfrc],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    let usd = |m: i64| Money::from_minor(m, Currency::USD);
    in_tx(&mut conn, |tx| {
        ledger::create_and_post(
            tx,
            lfrc,
            &NewEntry {
                fiscal_period_id: lfrc_period,
                entry_date: "2026-01-20".into(),
                description: "Isolation probe".into(),
                origin: Origin::Manual,
                lines: vec![
                    NewLine::new(accounts.0, Side::Debit, usd(123_456_789)),
                    NewLine::new(accounts.1, Side::Credit, usd(123_456_789)),
                ],
            },
            "test",
        )
    })
    .unwrap();

    let after = serde_json::to_value(dashboard::build(&conn, hcs, hcs_period).unwrap()).unwrap();
    assert_eq!(
        before, after,
        "another organization's activity changed this dashboard"
    );

    // A period that belongs to another organization is not found.
    assert!(matches!(
        dashboard::build(&conn, hcs, lfrc_period),
        Err(AppError::NotFound(_))
    ));
    assert!(matches!(
        in_tx(&mut conn, |tx| ledger::post(tx, hcs, 1_000_000, "test")),
        Err(AppError::NotFound(_))
    ));
}

// --- Synthetic data integrity -----------------------------------------------------

#[test]
fn demo_load_is_idempotent_and_clearly_synthetic() {
    let mut conn = with_demo();
    let report = demo::load(&mut conn, "test").unwrap();
    assert!(report.created.is_empty());
    assert_eq!(report.already_present.len(), demo::PROFILES.len());
    assert_eq!(scalar(&conn, "SELECT count(*) FROM organizations", []), 2);
    assert_eq!(
        scalar(&conn, "SELECT count(*) FROM organizations WHERE is_synthetic = 1 AND name LIKE '%(Synthetic Demo)'", []),
        2
    );
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM journal_entries WHERE origin <> 'synthetic'",
            []
        ),
        0
    );
}

#[test]
fn every_synthetic_entry_is_posted_and_balanced() {
    let conn = with_demo();
    let entries = scalar(&conn, "SELECT count(*) FROM journal_entries", []);
    assert!(
        entries > 300,
        "expected a full year of entries, found {entries}"
    );
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM journal_entries WHERE status <> 'posted'",
            []
        ),
        0
    );
    let unbalanced = scalar(
        &conn,
        "SELECT count(*) FROM (
            SELECT journal_entry_id FROM journal_lines GROUP BY journal_entry_id
            HAVING sum(debit_minor) <> sum(credit_minor) OR count(*) < 2)",
        [],
    );
    assert_eq!(unbalanced, 0);
    // Each organization's whole ledger balances.
    let out_of_balance = scalar(
        &conn,
        "SELECT count(*) FROM (
            SELECT organization_id FROM journal_lines GROUP BY organization_id
            HAVING sum(debit_minor) <> sum(credit_minor))",
        [],
    );
    assert_eq!(out_of_balance, 0);
    // Every line is in its organization's base currency.
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM journal_lines l JOIN organizations o ON o.id = l.organization_id
             WHERE l.currency_code <> o.base_currency",
            []
        ),
        0
    );
    // Reference data and budgets exist for both organizations.
    for table in [
        "accounts",
        "departments",
        "funds",
        "projects",
        "vendors",
        "budget_lines",
    ] {
        let orgs = scalar(
            &conn,
            &format!("SELECT count(DISTINCT organization_id) FROM {table}"),
            [],
        );
        assert_eq!(orgs, 2, "{table} missing for an organization");
    }
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM budget_versions WHERE status = 'adopted'",
            []
        ),
        2
    );
}

#[test]
fn dashboard_matches_independently_derived_figures() {
    // Expected values derived by hand from the generator's definitions in demo.rs
    // (see VALIDATION.md for the arithmetic).
    let conn = with_demo();
    let hcs = org_id(&conn, "HCS-DEMO");
    let periods = reference::list_fiscal_periods(&conn, hcs).unwrap();
    assert_eq!(periods.len(), 12);
    let last = periods.last().unwrap();
    assert_eq!(last.name, "Jun 2026");
    let d = dashboard::build(&conn, hcs, last.id).unwrap();

    assert_eq!(d.summary.revenue_ytd.actual.to_string(), "992575.00");
    assert_eq!(d.summary.revenue_ytd.budget.to_string(), "982000.00");
    assert_eq!(
        d.summary.revenue_ytd.favorable_variance.to_string(),
        "10575.00"
    );
    assert_eq!(
        d.summary.revenue_ytd.favorable_variance_percent.as_deref(),
        Some("1.1")
    );
    assert_eq!(d.summary.expenses_ytd.actual.to_string(), "953955.00");
    assert_eq!(d.summary.expenses_ytd.budget.to_string(), "959000.00");
    assert_eq!(
        d.summary.expenses_ytd.favorable_variance.to_string(),
        "5045.00"
    );
    assert!(d.summary.expenses_ytd.favorable);
    assert_eq!(
        d.summary.change_in_net_assets_ytd.actual.to_string(),
        "38620.00"
    );
    assert_eq!(d.summary.cash_balance.to_string(), "463545.00");
    assert!(d.trial_balance.balanced);
    assert_eq!(d.trial_balance.total_debits, d.trial_balance.total_credits);

    // Department and account rows sum to the totals.
    let usd = Currency::USD;
    let dept_rev = Money::sum(usd, d.departments.iter().map(|r| r.revenue.actual)).unwrap();
    let dept_exp = Money::sum(usd, d.departments.iter().map(|r| r.expenses.actual)).unwrap();
    assert_eq!(dept_rev, d.summary.revenue_ytd.actual);
    assert_eq!(dept_exp, d.summary.expenses_ytd.actual);
    let acct_exp = Money::sum(
        usd,
        d.accounts
            .iter()
            .filter(|a| a.account_type == "expense")
            .map(|a| a.variance.actual),
    )
    .unwrap();
    assert_eq!(acct_exp, d.summary.expenses_ytd.actual);
    let trend_rev = Money::sum(usd, d.trend.iter().map(|t| t.revenue)).unwrap();
    assert_eq!(trend_rev, d.summary.revenue_ytd.actual);

    // First period only: contributions 35,420 + fees 3,864 + Brightwater 12,500 + county 21,250.
    let first = dashboard::build(&conn, hcs, periods[0].id).unwrap();
    assert_eq!(first.summary.revenue_period.to_string(), "73034.00");
    assert_eq!(
        first.summary.revenue_ytd.actual,
        first.summary.revenue_period
    );
}

#[test]
fn dashboard_serializes_money_as_strings() {
    let conn = with_demo();
    let hcs = org_id(&conn, "HCS-DEMO");
    let period = reference::list_fiscal_periods(&conn, hcs).unwrap()[0].id;
    let json = serde_json::to_value(dashboard::build(&conn, hcs, period).unwrap()).unwrap();
    let cash = &json["summary"]["cashBalance"];
    assert!(cash["amount"].is_string());
    assert_eq!(cash["currency"], "USD");
}

// --- Audit trail, provenance, settings ------------------------------------------

#[test]
fn audit_trail_is_append_only() {
    let conn = with_demo();
    assert!(scalar(&conn, "SELECT count(*) FROM audit_events", []) > 0);
    assert!(conn
        .execute("UPDATE audit_events SET actor = 'someone-else'", [])
        .is_err());
    assert!(conn.execute("DELETE FROM audit_events", []).is_err());
}

#[test]
fn original_source_rows_are_immutable() {
    let conn = migrated();
    let (org, _, _, _) = tiny_org(&conn, "T1", "USD");
    conn.execute(
        "INSERT INTO imported_files (organization_id, original_filename, sha256, byte_size, media_type, received_at)
         VALUES (?1, 'synthetic.csv', ?2, 10, 'text/csv', 'now')",
        params![org, "a".repeat(64)],
    )
    .unwrap();
    let file = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO import_batches (organization_id, imported_file_id, source_type, created_at)
         VALUES (?1, ?2, 'general_ledger', 'now')",
        params![org, file],
    )
    .unwrap();
    let batch = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO source_rows (organization_id, import_batch_id, row_number, raw_json, row_hash)
         VALUES (?1, ?2, 1, '{\"amount\":\"10.00\"}', 'h1')",
        params![org, batch],
    )
    .unwrap();
    assert!(conn
        .execute(
            "UPDATE source_rows SET raw_json = '{\"amount\":\"99.00\"}'",
            []
        )
        .is_err());
    // Validation status may change; original content may not.
    conn.execute("UPDATE source_rows SET validation_status = 'valid'", [])
        .unwrap();
    assert!(conn
        .execute(
            "INSERT INTO source_rows (organization_id, import_batch_id, row_number, raw_json, row_hash)
             VALUES (?1, ?2, 2, 'not json', 'h2')",
            params![org, batch],
        )
        .is_err());
}

#[test]
fn settings_are_allow_listed_and_validated() {
    let mut conn = migrated();
    assert_eq!(settings::get_all(&conn).unwrap()["theme"], "system");
    settings::update(&mut conn, "theme", "dark").unwrap();
    assert_eq!(settings::get_all(&conn).unwrap()["theme"], "dark");
    assert!(settings::update(&mut conn, "theme", "purple").is_err());
    assert!(settings::update(&mut conn, "telemetry_endpoint", "https://example.invalid").is_err());
    assert!(settings::update(&mut conn, "selected_organization_id", "-1").is_err());
    assert!(settings::update(
        &mut conn,
        "selected_organization_id",
        "1; DROP TABLE organizations"
    )
    .is_err());
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM audit_events WHERE action = 'settings.updated'",
            []
        ),
        1
    );
}
