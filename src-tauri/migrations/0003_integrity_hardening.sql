-- FinanceCore migration 0003: integrity hardening (Sprint 001.1).
--
-- Closes the gaps found in the Sprint 001 audit. Every rule here is enforced by
-- the database, so it holds for any writer, not only FinanceCore's Rust code.
--
--   * INSERT OR REPLACE / UPDATE OR REPLACE can no longer delete or rewrite a
--     protected row. SQLite's REPLACE conflict resolution deletes the
--     conflicting row without firing DELETE triggers (unless recursive_triggers
--     is on), so every protected table now refuses an insert that collides with
--     an existing key, and refuses updates that change a row's id or move it
--     onto another row's unique key.
--   * Reference data that past reports depend on (base currency, account
--     classification, codes, fund restriction, period dates) is frozen once
--     anything uses it.
--   * Fiscal periods follow an explicit lifecycle (open -> closed -> locked,
--     closed -> open with a reason); each transition writes its own audit event.
--   * Amount ceilings, budget and import lifecycles, reversal rules, and
--     gap-free-in-intent entry numbering that is never reused.
--
-- Constants used below (SQLite has no named constants):
--   1000000000000000   maximum line or budget amount, in minor units (10^15)
--   9007199254740991   largest id the JavaScript frontend can represent (2^53 - 1)

-- 1. Preflight ----------------------------------------------------------------
-- Existing data must already satisfy the new rules. Each column counts the
-- violations of one rule; a non-zero count fails its named CHECK, which aborts
-- the migration (the whole upgrade is one transaction, so nothing changes and
-- the pre-upgrade backup remains).

CREATE TEMP TABLE m0003_preflight (
    line_ceiling      INTEGER CONSTRAINT "preflight: a journal line exceeds the maximum amount" CHECK (line_ceiling = 0),
    budget_ceiling    INTEGER CONSTRAINT "preflight: a budget line exceeds the maximum amount" CHECK (budget_ceiling = 0),
    line_currency     INTEGER CONSTRAINT "preflight: a journal line is not in its organization base currency" CHECK (line_currency = 0),
    budget_currency   INTEGER CONSTRAINT "preflight: a budget line is not in its organization base currency" CHECK (budget_currency = 0),
    budget_year       INTEGER CONSTRAINT "preflight: a budget line uses a period from another fiscal year" CHECK (budget_year = 0),
    period_overlap    INTEGER CONSTRAINT "preflight: fiscal periods of one organization overlap" CHECK (period_overlap = 0),
    date_range        INTEGER CONSTRAINT "preflight: a date is before 1900-01-01" CHECK (date_range = 0),
    import_origin     INTEGER CONSTRAINT "preflight: an imported journal entry has no import batch" CHECK (import_origin = 0),
    bad_reversal      INTEGER CONSTRAINT "preflight: a journal entry reverses itself or a draft" CHECK (bad_reversal = 0),
    unsafe_ids        INTEGER CONSTRAINT "preflight: an id exceeds 9007199254740991" CHECK (unsafe_ids = 0)
);

INSERT INTO m0003_preflight VALUES (
    (SELECT count(*) FROM journal_lines
      WHERE debit_minor > 1000000000000000 OR credit_minor > 1000000000000000),
    (SELECT count(*) FROM budget_lines
      WHERE amount_minor > 1000000000000000 OR amount_minor < -1000000000000000),
    (SELECT count(*) FROM journal_lines l JOIN organizations o ON o.id = l.organization_id
      WHERE l.currency_code <> o.base_currency),
    (SELECT count(*) FROM budget_lines b JOIN organizations o ON o.id = b.organization_id
      WHERE b.currency_code <> o.base_currency),
    (SELECT count(*) FROM budget_lines b
       JOIN budget_versions v ON v.id = b.budget_version_id
       JOIN fiscal_periods p  ON p.id = b.fiscal_period_id
      WHERE p.fiscal_year <> v.fiscal_year),
    (SELECT count(*) FROM fiscal_periods a JOIN fiscal_periods b
       ON a.organization_id = b.organization_id AND a.id < b.id
      AND a.start_date <= b.end_date AND b.start_date <= a.end_date),
    (SELECT count(*) FROM fiscal_periods WHERE start_date < '1900-01-01')
      + (SELECT count(*) FROM journal_entries WHERE entry_date < '1900-01-01'),
    (SELECT count(*) FROM journal_entries
      WHERE origin IN ('imported', 'normalized') AND import_batch_id IS NULL),
    (SELECT count(*) FROM journal_entries e
      WHERE e.reverses_entry_id IS NOT NULL
        AND (e.reverses_entry_id = e.id
             OR (SELECT status FROM journal_entries t WHERE t.id = e.reverses_entry_id) <> 'posted')),
    (SELECT count(*) FROM (
        SELECT id FROM organizations UNION ALL SELECT id FROM fiscal_periods UNION ALL
        SELECT id FROM accounts UNION ALL SELECT id FROM departments UNION ALL
        SELECT id FROM funds UNION ALL SELECT id FROM projects UNION ALL
        SELECT id FROM vendors UNION ALL SELECT id FROM journal_entries UNION ALL
        SELECT id FROM journal_lines UNION ALL SELECT id FROM budget_versions UNION ALL
        SELECT id FROM budget_lines UNION ALL SELECT id FROM audit_events UNION ALL
        SELECT id FROM imported_files UNION ALL SELECT id FROM import_batches UNION ALL
        SELECT id FROM source_rows) WHERE id >= 9007199254740991)
);

DROP TABLE m0003_preflight;

-- 2. New columns and tables ---------------------------------------------------

-- Who posted an entry. Required for every posting from this version on;
-- entries posted before 0003 keep NULL (their audit events name the actor).
ALTER TABLE journal_entries ADD COLUMN posted_by TEXT
    CHECK (posted_by IS NULL OR length(trim(posted_by)) BETWEEN 1 AND 120);

-- Fiscal period lifecycle. status stays 'open' | 'closed'; locked_at marks a
-- closed period as permanently locked.
ALTER TABLE fiscal_periods ADD COLUMN locked_at TEXT;
ALTER TABLE fiscal_periods ADD COLUMN status_changed_at TEXT;
ALTER TABLE fiscal_periods ADD COLUMN status_changed_by TEXT
    CHECK (status_changed_by IS NULL OR length(trim(status_changed_by)) BETWEEN 1 AND 120);
ALTER TABLE fiscal_periods ADD COLUMN status_reason TEXT
    CHECK (status_reason IS NULL OR length(trim(status_reason)) BETWEEN 1 AND 500);

-- Budget version lifecycle attribution.
ALTER TABLE budget_versions ADD COLUMN status_changed_at TEXT;
ALTER TABLE budget_versions ADD COLUMN status_changed_by TEXT
    CHECK (status_changed_by IS NULL OR length(trim(status_changed_by)) BETWEEN 1 AND 120);

-- Entry numbers come from a per-organization counter that only moves forward,
-- so a number is never reused, even after a draft is deleted.
CREATE TABLE journal_entry_sequences (
    organization_id INTEGER PRIMARY KEY REFERENCES organizations (id),
    last_value      INTEGER NOT NULL CHECK (last_value >= 0)
) STRICT;

INSERT INTO journal_entry_sequences (organization_id, last_value)
SELECT o.id,
       max(
           (SELECT count(*) FROM journal_entries e WHERE e.organization_id = o.id),
           ifnull((SELECT max(CAST(substr(e.entry_number, 4) AS INTEGER))
                   FROM journal_entries e
                   WHERE e.organization_id = o.id AND e.entry_number GLOB 'JE-[0-9]*'), 0)
       )
FROM organizations o;

-- At most one posted reversal per original entry.
CREATE UNIQUE INDEX idx_journal_entries_one_reversal
    ON journal_entries (organization_id, reverses_entry_id)
    WHERE status = 'posted' AND reverses_entry_id IS NOT NULL;

-- 3. REPLACE protection: inserts may not collide with existing rows ------------
-- A plain INSERT that collides would fail anyway; these triggers make
-- INSERT OR REPLACE, REPLACE INTO and upserts fail too, instead of silently
-- deleting the existing row. They also refuse ids the frontend cannot represent.

CREATE TRIGGER trg_organizations_insert_guard BEFORE INSERT ON organizations
WHEN NEW.id >= 9007199254740991
  OR EXISTS (SELECT 1 FROM organizations WHERE id = NEW.id OR code = NEW.code)
BEGIN
    SELECT RAISE(ABORT, 'organization already exists; existing rows cannot be replaced');
END;

CREATE TRIGGER trg_fiscal_periods_insert_guard BEFORE INSERT ON fiscal_periods
WHEN NEW.id >= 9007199254740991
  OR EXISTS (SELECT 1 FROM fiscal_periods WHERE id = NEW.id
             OR (organization_id = NEW.organization_id AND fiscal_year = NEW.fiscal_year
                 AND period_number = NEW.period_number))
BEGIN
    SELECT RAISE(ABORT, 'fiscal period already exists; existing rows cannot be replaced');
END;

CREATE TRIGGER trg_accounts_insert_guard BEFORE INSERT ON accounts
WHEN NEW.id >= 9007199254740991
  OR EXISTS (SELECT 1 FROM accounts WHERE id = NEW.id
             OR (organization_id = NEW.organization_id AND code = NEW.code))
BEGIN
    SELECT RAISE(ABORT, 'account already exists; existing rows cannot be replaced');
END;

CREATE TRIGGER trg_departments_insert_guard BEFORE INSERT ON departments
WHEN NEW.id >= 9007199254740991
  OR EXISTS (SELECT 1 FROM departments WHERE id = NEW.id
             OR (organization_id = NEW.organization_id AND code = NEW.code))
BEGIN
    SELECT RAISE(ABORT, 'department already exists; existing rows cannot be replaced');
END;

CREATE TRIGGER trg_funds_insert_guard BEFORE INSERT ON funds
WHEN NEW.id >= 9007199254740991
  OR EXISTS (SELECT 1 FROM funds WHERE id = NEW.id
             OR (organization_id = NEW.organization_id AND code = NEW.code))
BEGIN
    SELECT RAISE(ABORT, 'fund already exists; existing rows cannot be replaced');
END;

CREATE TRIGGER trg_projects_insert_guard BEFORE INSERT ON projects
WHEN NEW.id >= 9007199254740991
  OR EXISTS (SELECT 1 FROM projects WHERE id = NEW.id
             OR (organization_id = NEW.organization_id AND code = NEW.code))
BEGIN
    SELECT RAISE(ABORT, 'project already exists; existing rows cannot be replaced');
END;

CREATE TRIGGER trg_vendors_insert_guard BEFORE INSERT ON vendors
WHEN NEW.id >= 9007199254740991
  OR EXISTS (SELECT 1 FROM vendors WHERE id = NEW.id
             OR (organization_id = NEW.organization_id AND code = NEW.code))
BEGIN
    SELECT RAISE(ABORT, 'vendor already exists; existing rows cannot be replaced');
END;

CREATE TRIGGER trg_imported_files_insert_guard BEFORE INSERT ON imported_files
WHEN NEW.id >= 9007199254740991
  OR EXISTS (SELECT 1 FROM imported_files WHERE id = NEW.id
             OR (organization_id = NEW.organization_id AND sha256 = NEW.sha256))
BEGIN
    SELECT RAISE(ABORT, 'imported file already exists; original import records cannot be replaced');
END;

CREATE TRIGGER trg_import_batches_insert_guard BEFORE INSERT ON import_batches
WHEN NEW.id >= 9007199254740991
  OR EXISTS (SELECT 1 FROM import_batches WHERE id = NEW.id)
BEGIN
    SELECT RAISE(ABORT, 'import batch already exists; original import records cannot be replaced');
END;

CREATE TRIGGER trg_source_rows_insert_guard BEFORE INSERT ON source_rows
WHEN NEW.id >= 9007199254740991
  OR EXISTS (SELECT 1 FROM source_rows WHERE id = NEW.id
             OR (import_batch_id = NEW.import_batch_id AND row_number = NEW.row_number))
BEGIN
    SELECT RAISE(ABORT, 'source row already exists; original source rows cannot be replaced');
END;

CREATE TRIGGER trg_journal_entries_insert_guard BEFORE INSERT ON journal_entries
WHEN NEW.id >= 9007199254740991
  OR EXISTS (SELECT 1 FROM journal_entries WHERE id = NEW.id
             OR (organization_id = NEW.organization_id AND entry_number = NEW.entry_number))
BEGIN
    SELECT RAISE(ABORT, 'journal entry already exists; ledger rows cannot be replaced');
END;

CREATE TRIGGER trg_journal_lines_insert_guard BEFORE INSERT ON journal_lines
WHEN NEW.id >= 9007199254740991
  OR EXISTS (SELECT 1 FROM journal_lines WHERE id = NEW.id
             OR (journal_entry_id = NEW.journal_entry_id AND line_number = NEW.line_number))
BEGIN
    SELECT RAISE(ABORT, 'journal line already exists; ledger rows cannot be replaced');
END;

CREATE TRIGGER trg_budget_versions_insert_guard BEFORE INSERT ON budget_versions
WHEN NEW.id >= 9007199254740991
  OR EXISTS (SELECT 1 FROM budget_versions WHERE id = NEW.id
             OR (organization_id = NEW.organization_id AND fiscal_year = NEW.fiscal_year
                 AND name = NEW.name))
BEGIN
    SELECT RAISE(ABORT, 'budget version already exists; existing rows cannot be replaced');
END;

CREATE TRIGGER trg_budget_lines_insert_guard BEFORE INSERT ON budget_lines
WHEN NEW.id >= 9007199254740991
  OR EXISTS (SELECT 1 FROM budget_lines WHERE id = NEW.id
             OR (budget_version_id = NEW.budget_version_id AND fiscal_period_id = NEW.fiscal_period_id
                 AND account_id = NEW.account_id
                 AND ifnull(department_id, 0) = ifnull(NEW.department_id, 0)
                 AND ifnull(fund_id, 0) = ifnull(NEW.fund_id, 0)
                 AND ifnull(project_id, 0) = ifnull(NEW.project_id, 0)))
BEGIN
    SELECT RAISE(ABORT, 'budget line already exists; existing rows cannot be replaced');
END;

CREATE TRIGGER trg_audit_events_insert_guard BEFORE INSERT ON audit_events
WHEN NEW.id >= 9007199254740991
  OR EXISTS (SELECT 1 FROM audit_events WHERE id = NEW.id)
BEGIN
    SELECT RAISE(ABORT, 'audit events are append-only; existing events cannot be replaced');
END;

CREATE TRIGGER trg_journal_entry_sequences_insert_guard BEFORE INSERT ON journal_entry_sequences
WHEN EXISTS (SELECT 1 FROM journal_entry_sequences WHERE organization_id = NEW.organization_id)
BEGIN
    SELECT RAISE(ABORT, 'entry number sequence already exists; it can only move forward');
END;

CREATE TRIGGER trg_journal_entry_sequences_forward_only BEFORE UPDATE ON journal_entry_sequences
WHEN NEW.organization_id IS NOT OLD.organization_id OR NEW.last_value <= OLD.last_value
BEGIN
    SELECT RAISE(ABORT, 'entry number sequences only move forward');
END;

CREATE TRIGGER trg_journal_entry_sequences_no_delete BEFORE DELETE ON journal_entry_sequences
BEGIN
    SELECT RAISE(ABORT, 'entry number sequences cannot be deleted');
END;

-- 4. Organizations and reference data: frozen once used ------------------------

CREATE TRIGGER trg_organizations_update_guard BEFORE UPDATE ON organizations
BEGIN
    SELECT RAISE(ABORT, 'organization ids are immutable') WHERE NEW.id IS NOT OLD.id;
    SELECT RAISE(ABORT, 'organization code already in use')
    WHERE EXISTS (SELECT 1 FROM organizations WHERE code = NEW.code AND id <> OLD.id);
    SELECT RAISE(ABORT, 'an organization base currency cannot change; create a new organization instead')
    WHERE NEW.base_currency IS NOT OLD.base_currency;
    SELECT RAISE(ABORT, 'whether an organization is synthetic demo data cannot change')
    WHERE NEW.is_synthetic IS NOT OLD.is_synthetic;
    SELECT RAISE(ABORT, 'the fiscal year start month cannot change once fiscal periods exist')
    WHERE NEW.fiscal_year_start_month IS NOT OLD.fiscal_year_start_month
      AND EXISTS (SELECT 1 FROM fiscal_periods WHERE organization_id = OLD.id);
END;

CREATE TRIGGER trg_accounts_update_guard BEFORE UPDATE ON accounts
BEGIN
    SELECT RAISE(ABORT, 'account ids and ownership are immutable')
    WHERE NEW.id IS NOT OLD.id OR NEW.organization_id IS NOT OLD.organization_id;
    SELECT RAISE(ABORT, 'account code already in use')
    WHERE EXISTS (SELECT 1 FROM accounts WHERE organization_id = NEW.organization_id
                  AND code = NEW.code AND id <> OLD.id);
    SELECT RAISE(ABORT, 'account code and classification are fixed once the account has journal or budget activity')
    WHERE (NEW.code IS NOT OLD.code OR NEW.account_type IS NOT OLD.account_type
           OR NEW.normal_balance IS NOT OLD.normal_balance OR NEW.is_cash IS NOT OLD.is_cash)
      AND (EXISTS (SELECT 1 FROM journal_lines WHERE organization_id = OLD.organization_id AND account_id = OLD.id)
           OR EXISTS (SELECT 1 FROM budget_lines WHERE organization_id = OLD.organization_id AND account_id = OLD.id));
END;

CREATE TRIGGER trg_departments_update_guard BEFORE UPDATE ON departments
BEGIN
    SELECT RAISE(ABORT, 'department ids and ownership are immutable')
    WHERE NEW.id IS NOT OLD.id OR NEW.organization_id IS NOT OLD.organization_id;
    SELECT RAISE(ABORT, 'department code already in use')
    WHERE EXISTS (SELECT 1 FROM departments WHERE organization_id = NEW.organization_id
                  AND code = NEW.code AND id <> OLD.id);
    SELECT RAISE(ABORT, 'department code is fixed once the department has journal or budget activity')
    WHERE NEW.code IS NOT OLD.code
      AND (EXISTS (SELECT 1 FROM journal_lines WHERE organization_id = OLD.organization_id AND department_id = OLD.id)
           OR EXISTS (SELECT 1 FROM budget_lines WHERE organization_id = OLD.organization_id AND department_id = OLD.id));
END;

CREATE TRIGGER trg_funds_update_guard BEFORE UPDATE ON funds
BEGIN
    SELECT RAISE(ABORT, 'fund ids and ownership are immutable')
    WHERE NEW.id IS NOT OLD.id OR NEW.organization_id IS NOT OLD.organization_id;
    SELECT RAISE(ABORT, 'fund code already in use')
    WHERE EXISTS (SELECT 1 FROM funds WHERE organization_id = NEW.organization_id
                  AND code = NEW.code AND id <> OLD.id);
    SELECT RAISE(ABORT, 'fund code and donor restriction are fixed once the fund is used')
    WHERE (NEW.code IS NOT OLD.code OR NEW.restriction IS NOT OLD.restriction)
      AND (EXISTS (SELECT 1 FROM journal_lines WHERE organization_id = OLD.organization_id AND fund_id = OLD.id)
           OR EXISTS (SELECT 1 FROM budget_lines WHERE organization_id = OLD.organization_id AND fund_id = OLD.id)
           OR EXISTS (SELECT 1 FROM projects WHERE organization_id = OLD.organization_id AND fund_id = OLD.id));
END;

CREATE TRIGGER trg_projects_update_guard BEFORE UPDATE ON projects
BEGIN
    SELECT RAISE(ABORT, 'project ids and ownership are immutable')
    WHERE NEW.id IS NOT OLD.id OR NEW.organization_id IS NOT OLD.organization_id;
    SELECT RAISE(ABORT, 'project code already in use')
    WHERE EXISTS (SELECT 1 FROM projects WHERE organization_id = NEW.organization_id
                  AND code = NEW.code AND id <> OLD.id);
    SELECT RAISE(ABORT, 'project code and fund are fixed once the project has journal or budget activity')
    WHERE (NEW.code IS NOT OLD.code OR NEW.fund_id IS NOT OLD.fund_id)
      AND (EXISTS (SELECT 1 FROM journal_lines WHERE organization_id = OLD.organization_id AND project_id = OLD.id)
           OR EXISTS (SELECT 1 FROM budget_lines WHERE organization_id = OLD.organization_id AND project_id = OLD.id));
END;

CREATE TRIGGER trg_vendors_update_guard BEFORE UPDATE ON vendors
BEGIN
    SELECT RAISE(ABORT, 'vendor ids and ownership are immutable')
    WHERE NEW.id IS NOT OLD.id OR NEW.organization_id IS NOT OLD.organization_id;
    SELECT RAISE(ABORT, 'vendor code already in use')
    WHERE EXISTS (SELECT 1 FROM vendors WHERE organization_id = NEW.organization_id
                  AND code = NEW.code AND id <> OLD.id);
    SELECT RAISE(ABORT, 'vendor code is fixed once the vendor has journal activity')
    WHERE NEW.code IS NOT OLD.code
      AND EXISTS (SELECT 1 FROM journal_lines WHERE organization_id = OLD.organization_id AND vendor_id = OLD.id);
END;

-- 5. Fiscal periods: shape, overlap, lifecycle ----------------------------------

CREATE TRIGGER trg_fiscal_periods_insert_rules BEFORE INSERT ON fiscal_periods
BEGIN
    SELECT RAISE(ABORT, 'fiscal periods are created open and unlocked')
    WHERE NEW.status <> 'open' OR NEW.locked_at IS NOT NULL OR NEW.status_changed_at IS NOT NULL
       OR NEW.status_changed_by IS NOT NULL OR NEW.status_reason IS NOT NULL;
    SELECT RAISE(ABORT, 'fiscal period dates must be between 1900-01-01 and 9999-12-31')
    WHERE NEW.start_date < '1900-01-01';
    SELECT RAISE(ABORT, 'fiscal periods of an organization cannot overlap')
    WHERE EXISTS (SELECT 1 FROM fiscal_periods p
                  WHERE p.organization_id = NEW.organization_id
                    AND p.start_date <= NEW.end_date AND NEW.start_date <= p.end_date);
END;

CREATE TRIGGER trg_fiscal_periods_update_guard BEFORE UPDATE ON fiscal_periods
BEGIN
    SELECT RAISE(ABORT, 'locked fiscal periods are permanent and cannot change')
    WHERE OLD.locked_at IS NOT NULL;
    SELECT RAISE(ABORT, 'fiscal period ids and ownership are immutable')
    WHERE NEW.id IS NOT OLD.id OR NEW.organization_id IS NOT OLD.organization_id;
    SELECT RAISE(ABORT, 'fiscal year, period number and dates are fixed once the period has journal or budget activity')
    WHERE (NEW.fiscal_year IS NOT OLD.fiscal_year OR NEW.period_number IS NOT OLD.period_number
           OR NEW.start_date IS NOT OLD.start_date OR NEW.end_date IS NOT OLD.end_date)
      AND (EXISTS (SELECT 1 FROM journal_entries WHERE organization_id = OLD.organization_id AND fiscal_period_id = OLD.id)
           OR EXISTS (SELECT 1 FROM budget_lines WHERE organization_id = OLD.organization_id AND fiscal_period_id = OLD.id));
    SELECT RAISE(ABORT, 'fiscal period already exists for that year and number')
    WHERE EXISTS (SELECT 1 FROM fiscal_periods WHERE organization_id = NEW.organization_id
                  AND fiscal_year = NEW.fiscal_year AND period_number = NEW.period_number AND id <> OLD.id);
    SELECT RAISE(ABORT, 'fiscal period dates must be between 1900-01-01 and 9999-12-31')
    WHERE NEW.start_date < '1900-01-01';
    SELECT RAISE(ABORT, 'fiscal periods of an organization cannot overlap')
    WHERE EXISTS (SELECT 1 FROM fiscal_periods p
                  WHERE p.organization_id = NEW.organization_id AND p.id <> OLD.id
                    AND p.start_date <= NEW.end_date AND NEW.start_date <= p.end_date);
    -- Lifecycle: status and lock changes need an actor, a reason and a new timestamp.
    SELECT RAISE(ABORT, 'a fiscal period status change requires status_changed_at, status_changed_by and status_reason')
    WHERE (NEW.status IS NOT OLD.status OR NEW.locked_at IS NOT OLD.locked_at)
      AND (NEW.status_changed_at IS NULL OR NEW.status_changed_at IS OLD.status_changed_at
           OR NEW.status_changed_by IS NULL OR NEW.status_reason IS NULL);
    SELECT RAISE(ABORT, 'status attribution can only change together with the status')
    WHERE NEW.status IS OLD.status AND NEW.locked_at IS OLD.locked_at
      AND (NEW.status_changed_at IS NOT OLD.status_changed_at
           OR NEW.status_changed_by IS NOT OLD.status_changed_by
           OR NEW.status_reason IS NOT OLD.status_reason);
    SELECT RAISE(ABORT, 'only a closed period can be locked, and closing and locking are separate steps')
    WHERE NEW.locked_at IS NOT NULL AND (OLD.status <> 'closed' OR NEW.status <> 'closed');
    SELECT RAISE(ABORT, 'cannot close a fiscal period that still has draft journal entries')
    WHERE OLD.status = 'open' AND NEW.status = 'closed'
      AND EXISTS (SELECT 1 FROM journal_entries WHERE organization_id = OLD.organization_id
                  AND fiscal_period_id = OLD.id AND status = 'draft');
END;

CREATE TRIGGER trg_fiscal_periods_lifecycle_audit AFTER UPDATE ON fiscal_periods
WHEN NEW.status IS NOT OLD.status OR NEW.locked_at IS NOT OLD.locked_at
BEGIN
    INSERT INTO audit_events (organization_id, occurred_at, actor, action, entity_type, entity_id, detail_json)
    VALUES (
        NEW.organization_id,
        NEW.status_changed_at,
        NEW.status_changed_by,
        CASE
            WHEN NEW.locked_at IS NOT NULL THEN 'fiscal_period.locked'
            WHEN NEW.status = 'closed' THEN 'fiscal_period.closed'
            ELSE 'fiscal_period.reopened'
        END,
        'fiscal_period',
        NEW.id,
        json_object('period', NEW.name, 'fromStatus', OLD.status, 'toStatus', NEW.status,
                    'locked', json(CASE WHEN NEW.locked_at IS NULL THEN 'false' ELSE 'true' END),
                    'reason', NEW.status_reason)
    );
END;

CREATE TRIGGER trg_fiscal_periods_delete_guard BEFORE DELETE ON fiscal_periods
WHEN OLD.status <> 'open' OR OLD.locked_at IS NOT NULL
BEGIN
    SELECT RAISE(ABORT, 'closed or locked fiscal periods cannot be deleted');
END;

-- 6. Journal entries -------------------------------------------------------------

CREATE TRIGGER trg_journal_entries_insert_rules BEFORE INSERT ON journal_entries
BEGIN
    SELECT RAISE(ABORT, 'entry date must be between 1900-01-01 and 9999-12-31')
    WHERE NEW.entry_date < '1900-01-01';
    SELECT RAISE(ABORT, 'journal entries can only be created in an open fiscal period')
    WHERE (SELECT status FROM fiscal_periods WHERE id = NEW.fiscal_period_id) IS NOT 'open';
    SELECT RAISE(ABORT, 'imported and normalized journal entries must reference their import batch')
    WHERE NEW.origin IN ('imported', 'normalized') AND NEW.import_batch_id IS NULL;
    SELECT RAISE(ABORT, 'a reversal must reference a posted journal entry')
    WHERE NEW.reverses_entry_id IS NOT NULL
      AND (NEW.reverses_entry_id = NEW.id
           OR (SELECT status FROM journal_entries WHERE id = NEW.reverses_entry_id) IS NOT 'posted');
    SELECT RAISE(ABORT, 'posted_by is set only by posting')
    WHERE NEW.posted_by IS NOT NULL;
END;

CREATE TRIGGER trg_journal_entries_draft_update_guard BEFORE UPDATE ON journal_entries
WHEN OLD.status = 'draft'
BEGIN
    SELECT RAISE(ABORT, 'journal entry ids, ownership and numbers are immutable')
    WHERE NEW.id IS NOT OLD.id OR NEW.organization_id IS NOT OLD.organization_id
       OR NEW.entry_number IS NOT OLD.entry_number;
    SELECT RAISE(ABORT, 'entry date must be between 1900-01-01 and 9999-12-31')
    WHERE NEW.entry_date < '1900-01-01';
    SELECT RAISE(ABORT, 'journal entries can only be moved to an open fiscal period')
    WHERE NEW.fiscal_period_id IS NOT OLD.fiscal_period_id
      AND (SELECT status FROM fiscal_periods WHERE id = NEW.fiscal_period_id) IS NOT 'open';
    SELECT RAISE(ABORT, 'imported and normalized journal entries must reference their import batch')
    WHERE NEW.origin IN ('imported', 'normalized') AND NEW.import_batch_id IS NULL;
    SELECT RAISE(ABORT, 'a reversal must reference another posted journal entry')
    WHERE NEW.reverses_entry_id IS NOT NULL
      AND (NEW.reverses_entry_id = NEW.id
           OR (SELECT status FROM journal_entries WHERE id = NEW.reverses_entry_id) IS NOT 'posted');
    SELECT RAISE(ABORT, 'cannot post: posted_by is required')
    WHERE NEW.status = 'posted' AND (NEW.posted_by IS NULL OR length(trim(NEW.posted_by)) = 0);
    SELECT RAISE(ABORT, 'posted_by is set only by posting')
    WHERE NEW.status = 'draft' AND NEW.posted_by IS NOT NULL;
END;

-- Posting a reversal: it must mirror the original exactly (every account and
-- dimension combination with debits and credits swapped), and an entry can be
-- reversed only once.
CREATE TRIGGER trg_journal_entries_post_reversal_checks
BEFORE UPDATE OF status ON journal_entries
WHEN NEW.status = 'posted' AND OLD.status = 'draft' AND NEW.reverses_entry_id IS NOT NULL
BEGIN
    SELECT RAISE(ABORT, 'cannot post: this entry has already been reversed')
    WHERE EXISTS (SELECT 1 FROM journal_entries
                  WHERE organization_id = NEW.organization_id AND reverses_entry_id = NEW.reverses_entry_id
                    AND status = 'posted' AND id <> NEW.id);
    SELECT RAISE(ABORT, 'cannot post: a reversal must mirror the original entry exactly')
    WHERE EXISTS (
        SELECT account_id, department_id, fund_id, project_id, vendor_id, sum(debit_minor), sum(credit_minor)
        FROM journal_lines WHERE journal_entry_id = NEW.id
        GROUP BY account_id, department_id, fund_id, project_id, vendor_id
        EXCEPT
        SELECT account_id, department_id, fund_id, project_id, vendor_id, sum(credit_minor), sum(debit_minor)
        FROM journal_lines WHERE journal_entry_id = NEW.reverses_entry_id
        GROUP BY account_id, department_id, fund_id, project_id, vendor_id
    ) OR EXISTS (
        SELECT account_id, department_id, fund_id, project_id, vendor_id, sum(credit_minor), sum(debit_minor)
        FROM journal_lines WHERE journal_entry_id = NEW.reverses_entry_id
        GROUP BY account_id, department_id, fund_id, project_id, vendor_id
        EXCEPT
        SELECT account_id, department_id, fund_id, project_id, vendor_id, sum(debit_minor), sum(credit_minor)
        FROM journal_lines WHERE journal_entry_id = NEW.id
        GROUP BY account_id, department_id, fund_id, project_id, vendor_id
    );
END;

-- Posting writes its audit event in the same statement, so a posted entry
-- without an audit record (or the reverse) cannot exist.
CREATE TRIGGER trg_journal_entries_posted_audit AFTER UPDATE OF status ON journal_entries
WHEN OLD.status = 'draft' AND NEW.status = 'posted'
BEGIN
    INSERT INTO audit_events (organization_id, occurred_at, actor, action, entity_type, entity_id, detail_json)
    VALUES (
        NEW.organization_id,
        NEW.posted_at,
        NEW.posted_by,
        CASE WHEN NEW.reverses_entry_id IS NULL THEN 'journal_entry.posted' ELSE 'journal_entry.reversal_posted' END,
        'journal_entry',
        NEW.id,
        json_object(
            'entryNumber', NEW.entry_number,
            'fiscalPeriodId', NEW.fiscal_period_id,
            'reversesEntryId', NEW.reverses_entry_id,
            'lineCount', (SELECT count(*) FROM journal_lines WHERE journal_entry_id = NEW.id),
            'totalDebitMinor', (SELECT CAST(sum(debit_minor) AS TEXT) FROM journal_lines WHERE journal_entry_id = NEW.id)
        )
    );
END;

-- Deleting a draft is recorded too; its entry number is never reused.
CREATE TRIGGER trg_journal_entries_draft_delete_audit AFTER DELETE ON journal_entries
WHEN OLD.status = 'draft'
BEGIN
    INSERT INTO audit_events (organization_id, occurred_at, actor, action, entity_type, entity_id, detail_json)
    VALUES (
        OLD.organization_id,
        strftime('%Y-%m-%dT%H:%M:%fZ', 'now'),
        'system',
        'journal_entry.draft_deleted',
        'journal_entry',
        OLD.id,
        json_object('entryNumber', OLD.entry_number)
    );
END;

-- 7. Journal lines ---------------------------------------------------------------

CREATE TRIGGER trg_journal_lines_insert_rules BEFORE INSERT ON journal_lines
BEGIN
    SELECT RAISE(ABORT, 'journal line amount exceeds the maximum of 1000000000000000 minor units')
    WHERE NEW.debit_minor > 1000000000000000 OR NEW.credit_minor > 1000000000000000;
    SELECT RAISE(ABORT, 'journal line currency must match the organization base currency')
    WHERE NEW.currency_code IS NOT (SELECT base_currency FROM organizations WHERE id = NEW.organization_id);
    SELECT RAISE(ABORT, 'a line that cites a source row must belong to an entry from that source row''s import batch')
    WHERE NEW.source_row_id IS NOT NULL
      AND (SELECT import_batch_id FROM source_rows WHERE id = NEW.source_row_id)
          IS NOT (SELECT import_batch_id FROM journal_entries WHERE id = NEW.journal_entry_id);
END;

CREATE TRIGGER trg_journal_lines_draft_update_guard BEFORE UPDATE ON journal_lines
BEGIN
    SELECT RAISE(ABORT, 'journal line ids and ownership are immutable')
    WHERE NEW.id IS NOT OLD.id OR NEW.organization_id IS NOT OLD.organization_id;
    SELECT RAISE(ABORT, 'journal line number already in use for that entry')
    WHERE EXISTS (SELECT 1 FROM journal_lines WHERE journal_entry_id = NEW.journal_entry_id
                  AND line_number = NEW.line_number AND id <> OLD.id);
    SELECT RAISE(ABORT, 'journal line amount exceeds the maximum of 1000000000000000 minor units')
    WHERE NEW.debit_minor > 1000000000000000 OR NEW.credit_minor > 1000000000000000;
    SELECT RAISE(ABORT, 'journal line currency must match the organization base currency')
    WHERE NEW.currency_code IS NOT (SELECT base_currency FROM organizations WHERE id = NEW.organization_id);
    SELECT RAISE(ABORT, 'a line that cites a source row must belong to an entry from that source row''s import batch')
    WHERE NEW.source_row_id IS NOT NULL
      AND (SELECT import_batch_id FROM source_rows WHERE id = NEW.source_row_id)
          IS NOT (SELECT import_batch_id FROM journal_entries WHERE id = NEW.journal_entry_id);
END;

-- 8. Budgets ----------------------------------------------------------------------
-- Versions move draft -> adopted -> archived. Lines can only change while their
-- version is a draft, so an adopted budget (and every report against it) is fixed.

CREATE TRIGGER trg_budget_versions_insert_rules BEFORE INSERT ON budget_versions
WHEN NEW.status <> 'draft' OR NEW.status_changed_at IS NOT NULL OR NEW.status_changed_by IS NOT NULL
BEGIN
    SELECT RAISE(ABORT, 'budget versions are created as drafts and adopted separately');
END;

CREATE TRIGGER trg_budget_versions_update_guard BEFORE UPDATE ON budget_versions
BEGIN
    SELECT RAISE(ABORT, 'budget version ids and ownership are immutable')
    WHERE NEW.id IS NOT OLD.id OR NEW.organization_id IS NOT OLD.organization_id;
    SELECT RAISE(ABORT, 'archived budget versions cannot change')
    WHERE OLD.status = 'archived';
    SELECT RAISE(ABORT, 'budget status moves only draft -> adopted -> archived')
    WHERE NEW.status IS NOT OLD.status
      AND NOT ((OLD.status = 'draft' AND NEW.status = 'adopted')
            OR (OLD.status = 'adopted' AND NEW.status = 'archived'));
    SELECT RAISE(ABORT, 'a budget status change requires status_changed_at and status_changed_by')
    WHERE NEW.status IS NOT OLD.status
      AND (NEW.status_changed_at IS NULL OR NEW.status_changed_at IS OLD.status_changed_at
           OR NEW.status_changed_by IS NULL);
    SELECT RAISE(ABORT, 'status attribution can only change together with the status')
    WHERE NEW.status IS OLD.status
      AND (NEW.status_changed_at IS NOT OLD.status_changed_at OR NEW.status_changed_by IS NOT OLD.status_changed_by);
    SELECT RAISE(ABORT, 'an adopted budget version cannot be renamed or moved to another year')
    WHERE OLD.status <> 'draft' AND (NEW.name IS NOT OLD.name OR NEW.fiscal_year IS NOT OLD.fiscal_year);
    SELECT RAISE(ABORT, 'a budget version with lines cannot move to another fiscal year')
    WHERE NEW.fiscal_year IS NOT OLD.fiscal_year
      AND EXISTS (SELECT 1 FROM budget_lines WHERE budget_version_id = OLD.id);
    SELECT RAISE(ABORT, 'budget version already exists with that name and year')
    WHERE EXISTS (SELECT 1 FROM budget_versions WHERE organization_id = NEW.organization_id
                  AND fiscal_year = NEW.fiscal_year AND name = NEW.name AND id <> OLD.id);
END;

CREATE TRIGGER trg_budget_versions_lifecycle_audit AFTER UPDATE OF status ON budget_versions
WHEN NEW.status IS NOT OLD.status
BEGIN
    INSERT INTO audit_events (organization_id, occurred_at, actor, action, entity_type, entity_id, detail_json)
    VALUES (
        NEW.organization_id,
        NEW.status_changed_at,
        NEW.status_changed_by,
        'budget_version.' || NEW.status,
        'budget_version',
        NEW.id,
        json_object('name', NEW.name, 'fiscalYear', NEW.fiscal_year, 'fromStatus', OLD.status, 'toStatus', NEW.status,
                    'lineCount', (SELECT count(*) FROM budget_lines WHERE budget_version_id = NEW.id))
    );
END;

CREATE TRIGGER trg_budget_versions_delete_guard BEFORE DELETE ON budget_versions
WHEN OLD.status <> 'draft'
BEGIN
    SELECT RAISE(ABORT, 'only draft budget versions can be deleted');
END;

CREATE TRIGGER trg_budget_lines_insert_rules BEFORE INSERT ON budget_lines
BEGIN
    SELECT RAISE(ABORT, 'budget lines can only be added to a draft budget version')
    WHERE (SELECT status FROM budget_versions WHERE id = NEW.budget_version_id) IS NOT 'draft';
    SELECT RAISE(ABORT, 'budget line amount exceeds the maximum of 1000000000000000 minor units')
    WHERE NEW.amount_minor > 1000000000000000 OR NEW.amount_minor < -1000000000000000;
    SELECT RAISE(ABORT, 'a budget line must use a fiscal period from its budget version''s fiscal year')
    WHERE (SELECT fiscal_year FROM fiscal_periods WHERE id = NEW.fiscal_period_id)
          IS NOT (SELECT fiscal_year FROM budget_versions WHERE id = NEW.budget_version_id);
END;

CREATE TRIGGER trg_budget_lines_update_guard BEFORE UPDATE ON budget_lines
BEGIN
    SELECT RAISE(ABORT, 'budget lines of an adopted or archived budget are immutable')
    WHERE (SELECT status FROM budget_versions WHERE id = OLD.budget_version_id) IS NOT 'draft'
       OR (SELECT status FROM budget_versions WHERE id = NEW.budget_version_id) IS NOT 'draft';
    SELECT RAISE(ABORT, 'budget line ids and ownership are immutable')
    WHERE NEW.id IS NOT OLD.id OR NEW.organization_id IS NOT OLD.organization_id;
    SELECT RAISE(ABORT, 'budget line currency must match the organization base currency')
    WHERE NEW.currency_code IS NOT (SELECT base_currency FROM organizations WHERE id = NEW.organization_id);
    SELECT RAISE(ABORT, 'budget line amount exceeds the maximum of 1000000000000000 minor units')
    WHERE NEW.amount_minor > 1000000000000000 OR NEW.amount_minor < -1000000000000000;
    SELECT RAISE(ABORT, 'a budget line must use a fiscal period from its budget version''s fiscal year')
    WHERE (SELECT fiscal_year FROM fiscal_periods WHERE id = NEW.fiscal_period_id)
          IS NOT (SELECT fiscal_year FROM budget_versions WHERE id = NEW.budget_version_id);
    SELECT RAISE(ABORT, 'budget line already exists for that cell')
    WHERE EXISTS (SELECT 1 FROM budget_lines WHERE id <> OLD.id
                  AND budget_version_id = NEW.budget_version_id AND fiscal_period_id = NEW.fiscal_period_id
                  AND account_id = NEW.account_id
                  AND ifnull(department_id, 0) = ifnull(NEW.department_id, 0)
                  AND ifnull(fund_id, 0) = ifnull(NEW.fund_id, 0)
                  AND ifnull(project_id, 0) = ifnull(NEW.project_id, 0));
END;

CREATE TRIGGER trg_budget_lines_delete_guard BEFORE DELETE ON budget_lines
WHEN (SELECT status FROM budget_versions WHERE id = OLD.budget_version_id) IS NOT 'draft'
BEGIN
    SELECT RAISE(ABORT, 'budget lines of an adopted or archived budget are immutable');
END;

-- 9. Import provenance --------------------------------------------------------------
-- The record of what was received is permanent. Batches move
-- pending -> validated -> committed, and any non-final state -> rejected.

CREATE TRIGGER trg_imported_files_immutable BEFORE UPDATE ON imported_files
BEGIN
    SELECT RAISE(ABORT, 'imported file records are immutable');
END;

CREATE TRIGGER trg_imported_files_no_delete BEFORE DELETE ON imported_files
BEGIN
    SELECT RAISE(ABORT, 'imported file records cannot be deleted');
END;

CREATE TRIGGER trg_import_batches_insert_rules BEFORE INSERT ON import_batches
WHEN NEW.status <> 'pending' OR NEW.committed_at IS NOT NULL
BEGIN
    SELECT RAISE(ABORT, 'import batches are created pending');
END;

CREATE TRIGGER trg_import_batches_update_guard BEFORE UPDATE ON import_batches
BEGIN
    SELECT RAISE(ABORT, 'import batch identity and source are immutable')
    WHERE NEW.id IS NOT OLD.id OR NEW.organization_id IS NOT OLD.organization_id
       OR NEW.imported_file_id IS NOT OLD.imported_file_id OR NEW.source_type IS NOT OLD.source_type
       OR NEW.created_at IS NOT OLD.created_at;
    SELECT RAISE(ABORT, 'committed or rejected import batches are final')
    WHERE OLD.status IN ('committed', 'rejected');
    SELECT RAISE(ABORT, 'import batch status moves only pending -> validated -> committed, or to rejected')
    WHERE NEW.status IS NOT OLD.status
      AND NOT ((OLD.status = 'pending' AND NEW.status IN ('validated', 'rejected'))
            OR (OLD.status = 'validated' AND NEW.status IN ('committed', 'rejected')));
    SELECT RAISE(ABORT, 'committed_at is set exactly when a batch is committed')
    WHERE (NEW.status = 'committed') <> (NEW.committed_at IS NOT NULL);
END;

CREATE TRIGGER trg_import_batches_no_delete BEFORE DELETE ON import_batches
BEGIN
    SELECT RAISE(ABORT, 'import batches cannot be deleted');
END;

CREATE TRIGGER trg_source_rows_update_guard BEFORE UPDATE ON source_rows
BEGIN
    SELECT RAISE(ABORT, 'source row ids and ownership are immutable')
    WHERE NEW.id IS NOT OLD.id OR NEW.organization_id IS NOT OLD.organization_id;
    SELECT RAISE(ABORT, 'source row validation is final once its batch is committed or rejected')
    WHERE (SELECT status FROM import_batches WHERE id = OLD.import_batch_id) IN ('committed', 'rejected');
END;

CREATE TRIGGER trg_source_rows_no_delete BEFORE DELETE ON source_rows
BEGIN
    SELECT RAISE(ABORT, 'original source rows cannot be deleted');
END;

-- 10. Organization isolation without relying on PRAGMA foreign_keys -------------
-- The composite foreign keys from 0001 are enforced only on connections that
-- enable foreign keys (FinanceCore's always do). These triggers enforce the same
-- isolation, and refuse deleting referenced rows, for any connection.
-- A subquery for a missing row yields NULL, so dangling references fail too.

CREATE TRIGGER trg_journal_entries_same_org_insert BEFORE INSERT ON journal_entries
WHEN (SELECT organization_id FROM fiscal_periods WHERE id = NEW.fiscal_period_id) IS NOT NEW.organization_id
  OR (NEW.import_batch_id IS NOT NULL
      AND (SELECT organization_id FROM import_batches WHERE id = NEW.import_batch_id) IS NOT NEW.organization_id)
  OR (NEW.reverses_entry_id IS NOT NULL
      AND (SELECT organization_id FROM journal_entries WHERE id = NEW.reverses_entry_id) IS NOT NEW.organization_id)
BEGIN
    SELECT RAISE(ABORT, 'a journal entry may only reference its own organization''s period, import batch and entries');
END;

CREATE TRIGGER trg_journal_entries_same_org_update BEFORE UPDATE ON journal_entries
WHEN (SELECT organization_id FROM fiscal_periods WHERE id = NEW.fiscal_period_id) IS NOT NEW.organization_id
  OR (NEW.import_batch_id IS NOT NULL
      AND (SELECT organization_id FROM import_batches WHERE id = NEW.import_batch_id) IS NOT NEW.organization_id)
  OR (NEW.reverses_entry_id IS NOT NULL
      AND (SELECT organization_id FROM journal_entries WHERE id = NEW.reverses_entry_id) IS NOT NEW.organization_id)
BEGIN
    SELECT RAISE(ABORT, 'a journal entry may only reference its own organization''s period, import batch and entries');
END;

CREATE TRIGGER trg_journal_lines_same_org_insert BEFORE INSERT ON journal_lines
WHEN (SELECT organization_id FROM journal_entries WHERE id = NEW.journal_entry_id) IS NOT NEW.organization_id
  OR (SELECT organization_id FROM accounts WHERE id = NEW.account_id) IS NOT NEW.organization_id
  OR (NEW.department_id IS NOT NULL AND (SELECT organization_id FROM departments WHERE id = NEW.department_id) IS NOT NEW.organization_id)
  OR (NEW.fund_id IS NOT NULL AND (SELECT organization_id FROM funds WHERE id = NEW.fund_id) IS NOT NEW.organization_id)
  OR (NEW.project_id IS NOT NULL AND (SELECT organization_id FROM projects WHERE id = NEW.project_id) IS NOT NEW.organization_id)
  OR (NEW.vendor_id IS NOT NULL AND (SELECT organization_id FROM vendors WHERE id = NEW.vendor_id) IS NOT NEW.organization_id)
  OR (NEW.source_row_id IS NOT NULL AND (SELECT organization_id FROM source_rows WHERE id = NEW.source_row_id) IS NOT NEW.organization_id)
BEGIN
    SELECT RAISE(ABORT, 'a journal line may only reference its own organization''s entry, account and dimensions');
END;

CREATE TRIGGER trg_journal_lines_same_org_update BEFORE UPDATE ON journal_lines
WHEN (SELECT organization_id FROM journal_entries WHERE id = NEW.journal_entry_id) IS NOT NEW.organization_id
  OR (SELECT organization_id FROM accounts WHERE id = NEW.account_id) IS NOT NEW.organization_id
  OR (NEW.department_id IS NOT NULL AND (SELECT organization_id FROM departments WHERE id = NEW.department_id) IS NOT NEW.organization_id)
  OR (NEW.fund_id IS NOT NULL AND (SELECT organization_id FROM funds WHERE id = NEW.fund_id) IS NOT NEW.organization_id)
  OR (NEW.project_id IS NOT NULL AND (SELECT organization_id FROM projects WHERE id = NEW.project_id) IS NOT NEW.organization_id)
  OR (NEW.vendor_id IS NOT NULL AND (SELECT organization_id FROM vendors WHERE id = NEW.vendor_id) IS NOT NEW.organization_id)
  OR (NEW.source_row_id IS NOT NULL AND (SELECT organization_id FROM source_rows WHERE id = NEW.source_row_id) IS NOT NEW.organization_id)
BEGIN
    SELECT RAISE(ABORT, 'a journal line may only reference its own organization''s entry, account and dimensions');
END;

CREATE TRIGGER trg_budget_lines_same_org_insert BEFORE INSERT ON budget_lines
WHEN (SELECT organization_id FROM budget_versions WHERE id = NEW.budget_version_id) IS NOT NEW.organization_id
  OR (SELECT organization_id FROM fiscal_periods WHERE id = NEW.fiscal_period_id) IS NOT NEW.organization_id
  OR (SELECT organization_id FROM accounts WHERE id = NEW.account_id) IS NOT NEW.organization_id
  OR (NEW.department_id IS NOT NULL AND (SELECT organization_id FROM departments WHERE id = NEW.department_id) IS NOT NEW.organization_id)
  OR (NEW.fund_id IS NOT NULL AND (SELECT organization_id FROM funds WHERE id = NEW.fund_id) IS NOT NEW.organization_id)
  OR (NEW.project_id IS NOT NULL AND (SELECT organization_id FROM projects WHERE id = NEW.project_id) IS NOT NEW.organization_id)
BEGIN
    SELECT RAISE(ABORT, 'a budget line may only reference its own organization''s version, period, account and dimensions');
END;

CREATE TRIGGER trg_budget_lines_same_org_update BEFORE UPDATE ON budget_lines
WHEN (SELECT organization_id FROM budget_versions WHERE id = NEW.budget_version_id) IS NOT NEW.organization_id
  OR (SELECT organization_id FROM fiscal_periods WHERE id = NEW.fiscal_period_id) IS NOT NEW.organization_id
  OR (SELECT organization_id FROM accounts WHERE id = NEW.account_id) IS NOT NEW.organization_id
  OR (NEW.department_id IS NOT NULL AND (SELECT organization_id FROM departments WHERE id = NEW.department_id) IS NOT NEW.organization_id)
  OR (NEW.fund_id IS NOT NULL AND (SELECT organization_id FROM funds WHERE id = NEW.fund_id) IS NOT NEW.organization_id)
  OR (NEW.project_id IS NOT NULL AND (SELECT organization_id FROM projects WHERE id = NEW.project_id) IS NOT NEW.organization_id)
BEGIN
    SELECT RAISE(ABORT, 'a budget line may only reference its own organization''s version, period, account and dimensions');
END;

CREATE TRIGGER trg_import_rows_same_org BEFORE INSERT ON source_rows
WHEN (SELECT organization_id FROM import_batches WHERE id = NEW.import_batch_id) IS NOT NEW.organization_id
BEGIN
    SELECT RAISE(ABORT, 'a source row must belong to its import batch''s organization');
END;

CREATE TRIGGER trg_import_batches_same_org BEFORE INSERT ON import_batches
WHEN (SELECT organization_id FROM imported_files WHERE id = NEW.imported_file_id) IS NOT NEW.organization_id
BEGIN
    SELECT RAISE(ABORT, 'an import batch must belong to its file''s organization');
END;

CREATE TRIGGER trg_projects_same_org BEFORE INSERT ON projects
WHEN NEW.fund_id IS NOT NULL AND (SELECT organization_id FROM funds WHERE id = NEW.fund_id) IS NOT NEW.organization_id
BEGIN
    SELECT RAISE(ABORT, 'a project may only reference its own organization''s fund');
END;

-- Referenced rows cannot be deleted, whatever the connection's settings.
CREATE TRIGGER trg_organizations_delete_guard BEFORE DELETE ON organizations
WHEN EXISTS (SELECT 1 FROM fiscal_periods WHERE organization_id = OLD.id)
  OR EXISTS (SELECT 1 FROM accounts WHERE organization_id = OLD.id)
  OR EXISTS (SELECT 1 FROM journal_entries WHERE organization_id = OLD.id)
  OR EXISTS (SELECT 1 FROM budget_versions WHERE organization_id = OLD.id)
  OR EXISTS (SELECT 1 FROM imported_files WHERE organization_id = OLD.id)
  OR EXISTS (SELECT 1 FROM audit_events WHERE organization_id = OLD.id)
BEGIN
    SELECT RAISE(ABORT, 'an organization with records cannot be deleted');
END;

CREATE TRIGGER trg_fiscal_periods_delete_referenced BEFORE DELETE ON fiscal_periods
WHEN EXISTS (SELECT 1 FROM journal_entries WHERE fiscal_period_id = OLD.id)
  OR EXISTS (SELECT 1 FROM budget_lines WHERE fiscal_period_id = OLD.id)
BEGIN
    SELECT RAISE(ABORT, 'a fiscal period with entries or budget lines cannot be deleted');
END;

CREATE TRIGGER trg_accounts_delete_guard BEFORE DELETE ON accounts
WHEN EXISTS (SELECT 1 FROM journal_lines WHERE account_id = OLD.id)
  OR EXISTS (SELECT 1 FROM budget_lines WHERE account_id = OLD.id)
  OR EXISTS (SELECT 1 FROM accounts WHERE parent_account_id = OLD.id)
BEGIN
    SELECT RAISE(ABORT, 'an account with activity or sub-accounts cannot be deleted');
END;

CREATE TRIGGER trg_departments_delete_guard BEFORE DELETE ON departments
WHEN EXISTS (SELECT 1 FROM journal_lines WHERE department_id = OLD.id)
  OR EXISTS (SELECT 1 FROM budget_lines WHERE department_id = OLD.id)
BEGIN
    SELECT RAISE(ABORT, 'a department with activity cannot be deleted');
END;

CREATE TRIGGER trg_funds_delete_guard BEFORE DELETE ON funds
WHEN EXISTS (SELECT 1 FROM journal_lines WHERE fund_id = OLD.id)
  OR EXISTS (SELECT 1 FROM budget_lines WHERE fund_id = OLD.id)
  OR EXISTS (SELECT 1 FROM projects WHERE fund_id = OLD.id)
BEGIN
    SELECT RAISE(ABORT, 'a fund with activity or projects cannot be deleted');
END;

CREATE TRIGGER trg_projects_delete_guard BEFORE DELETE ON projects
WHEN EXISTS (SELECT 1 FROM journal_lines WHERE project_id = OLD.id)
  OR EXISTS (SELECT 1 FROM budget_lines WHERE project_id = OLD.id)
BEGIN
    SELECT RAISE(ABORT, 'a project with activity cannot be deleted');
END;

CREATE TRIGGER trg_vendors_delete_guard BEFORE DELETE ON vendors
WHEN EXISTS (SELECT 1 FROM journal_lines WHERE vendor_id = OLD.id)
BEGIN
    SELECT RAISE(ABORT, 'a vendor with activity cannot be deleted');
END;

CREATE TRIGGER trg_journal_entries_delete_referenced BEFORE DELETE ON journal_entries
WHEN EXISTS (SELECT 1 FROM journal_lines WHERE journal_entry_id = OLD.id)
  OR EXISTS (SELECT 1 FROM journal_entries WHERE reverses_entry_id = OLD.id)
BEGIN
    SELECT RAISE(ABORT, 'delete a draft''s lines first; entries referenced by a reversal cannot be deleted');
END;

CREATE TRIGGER trg_budget_versions_delete_referenced BEFORE DELETE ON budget_versions
WHEN EXISTS (SELECT 1 FROM budget_lines WHERE budget_version_id = OLD.id)
BEGIN
    SELECT RAISE(ABORT, 'delete a draft budget''s lines first');
END;
