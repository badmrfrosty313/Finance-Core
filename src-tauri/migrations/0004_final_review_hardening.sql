-- FinanceCore migration 0004: final-review hardening (Sprint 001.1).
--
-- Closes three gaps found in the final review of migration 0003:
--
--   R1  UPDATE OR REPLACE could adopt a second budget version for a fiscal year.
--       The partial unique index on adopted versions then deleted the existing
--       adopted version through REPLACE (no DELETE trigger fires), leaving its
--       budget lines orphaned. The same kind of collision is now refused on the
--       budget-line cell index.
--   R2  The 0003 id ceiling was checked in BEFORE INSERT triggers, where an id
--       that SQLite assigns automatically is not yet known. After an explicit id
--       just below the ceiling, automatic ids could pass 2^53 - 1. The ceiling is
--       now checked again AFTER INSERT, on the id actually stored.
--   R3  Posting and status-change timestamps were taken from the writer and copied
--       into the audit trail unchecked, so they could be backdated or malformed.
--       They must now be UTC timestamps in FinanceCore's format and within five
--       minutes of the database clock.
--
-- 9007199254740991 is the largest id the JavaScript frontend can represent (2^53 - 1).
-- 300 seconds = 0.00347222222 days is the allowed clock difference for R3.

-- R2. Id ceiling on the stored id -------------------------------------------------

CREATE TRIGGER trg_organizations_stored_id_guard AFTER INSERT ON organizations
WHEN NEW.id >= 9007199254740991
BEGIN
    SELECT RAISE(ABORT, 'record ids must stay below 9007199254740991 (2^53 - 1)');
END;

CREATE TRIGGER trg_fiscal_periods_stored_id_guard AFTER INSERT ON fiscal_periods
WHEN NEW.id >= 9007199254740991
BEGIN
    SELECT RAISE(ABORT, 'record ids must stay below 9007199254740991 (2^53 - 1)');
END;

CREATE TRIGGER trg_accounts_stored_id_guard AFTER INSERT ON accounts
WHEN NEW.id >= 9007199254740991
BEGIN
    SELECT RAISE(ABORT, 'record ids must stay below 9007199254740991 (2^53 - 1)');
END;

CREATE TRIGGER trg_departments_stored_id_guard AFTER INSERT ON departments
WHEN NEW.id >= 9007199254740991
BEGIN
    SELECT RAISE(ABORT, 'record ids must stay below 9007199254740991 (2^53 - 1)');
END;

CREATE TRIGGER trg_funds_stored_id_guard AFTER INSERT ON funds
WHEN NEW.id >= 9007199254740991
BEGIN
    SELECT RAISE(ABORT, 'record ids must stay below 9007199254740991 (2^53 - 1)');
END;

CREATE TRIGGER trg_projects_stored_id_guard AFTER INSERT ON projects
WHEN NEW.id >= 9007199254740991
BEGIN
    SELECT RAISE(ABORT, 'record ids must stay below 9007199254740991 (2^53 - 1)');
END;

CREATE TRIGGER trg_vendors_stored_id_guard AFTER INSERT ON vendors
WHEN NEW.id >= 9007199254740991
BEGIN
    SELECT RAISE(ABORT, 'record ids must stay below 9007199254740991 (2^53 - 1)');
END;

CREATE TRIGGER trg_imported_files_stored_id_guard AFTER INSERT ON imported_files
WHEN NEW.id >= 9007199254740991
BEGIN
    SELECT RAISE(ABORT, 'record ids must stay below 9007199254740991 (2^53 - 1)');
END;

CREATE TRIGGER trg_import_batches_stored_id_guard AFTER INSERT ON import_batches
WHEN NEW.id >= 9007199254740991
BEGIN
    SELECT RAISE(ABORT, 'record ids must stay below 9007199254740991 (2^53 - 1)');
END;

CREATE TRIGGER trg_source_rows_stored_id_guard AFTER INSERT ON source_rows
WHEN NEW.id >= 9007199254740991
BEGIN
    SELECT RAISE(ABORT, 'record ids must stay below 9007199254740991 (2^53 - 1)');
END;

CREATE TRIGGER trg_journal_entries_stored_id_guard AFTER INSERT ON journal_entries
WHEN NEW.id >= 9007199254740991
BEGIN
    SELECT RAISE(ABORT, 'record ids must stay below 9007199254740991 (2^53 - 1)');
END;

CREATE TRIGGER trg_journal_lines_stored_id_guard AFTER INSERT ON journal_lines
WHEN NEW.id >= 9007199254740991
BEGIN
    SELECT RAISE(ABORT, 'record ids must stay below 9007199254740991 (2^53 - 1)');
END;

CREATE TRIGGER trg_budget_versions_stored_id_guard AFTER INSERT ON budget_versions
WHEN NEW.id >= 9007199254740991
BEGIN
    SELECT RAISE(ABORT, 'record ids must stay below 9007199254740991 (2^53 - 1)');
END;

CREATE TRIGGER trg_budget_lines_stored_id_guard AFTER INSERT ON budget_lines
WHEN NEW.id >= 9007199254740991
BEGIN
    SELECT RAISE(ABORT, 'record ids must stay below 9007199254740991 (2^53 - 1)');
END;

CREATE TRIGGER trg_audit_events_stored_id_guard AFTER INSERT ON audit_events
WHEN NEW.id >= 9007199254740991
BEGIN
    SELECT RAISE(ABORT, 'record ids must stay below 9007199254740991 (2^53 - 1)');
END;

-- R1. Unique-index collisions that REPLACE would resolve by deleting a row ------------

CREATE TRIGGER trg_budget_versions_single_adopted BEFORE UPDATE OF status ON budget_versions
WHEN NEW.status = 'adopted'
  AND EXISTS (SELECT 1 FROM budget_versions
              WHERE organization_id = NEW.organization_id AND fiscal_year = NEW.fiscal_year
                AND status = 'adopted' AND id <> OLD.id)
BEGIN
    SELECT RAISE(ABORT, 'another budget version is already adopted for this fiscal year; archive it first');
END;

CREATE TRIGGER trg_budget_lines_cell_unique BEFORE UPDATE ON budget_lines
WHEN EXISTS (SELECT 1 FROM budget_lines
             WHERE budget_version_id = NEW.budget_version_id
               AND fiscal_period_id = NEW.fiscal_period_id
               AND account_id = NEW.account_id
               AND ifnull(department_id, 0) = ifnull(NEW.department_id, 0)
               AND ifnull(fund_id, 0) = ifnull(NEW.fund_id, 0)
               AND ifnull(project_id, 0) = ifnull(NEW.project_id, 0)
               AND id <> OLD.id)
BEGIN
    SELECT RAISE(ABORT, 'the budget version already has a line for that period, account and dimensions');
END;

-- R3. Timestamps that feed the audit trail ------------------------------------------

CREATE TRIGGER trg_journal_entries_posted_at_check BEFORE UPDATE OF status ON journal_entries
WHEN OLD.status = 'draft' AND NEW.status = 'posted'
  AND (NEW.posted_at IS NULL
       OR strftime('%Y-%m-%dT%H:%M:%fZ', NEW.posted_at) IS NOT NEW.posted_at
       OR abs(julianday(NEW.posted_at) - julianday('now')) > 0.00347222222)
BEGIN
    SELECT RAISE(ABORT, 'posting requires posted_at to be the current UTC time (YYYY-MM-DDTHH:MM:SS.SSSZ)');
END;

CREATE TRIGGER trg_fiscal_periods_status_time_check BEFORE UPDATE ON fiscal_periods
WHEN (NEW.status IS NOT OLD.status OR NEW.locked_at IS NOT OLD.locked_at)
  AND (NEW.status_changed_at IS NULL
       OR strftime('%Y-%m-%dT%H:%M:%fZ', NEW.status_changed_at) IS NOT NEW.status_changed_at
       OR abs(julianday(NEW.status_changed_at) - julianday('now')) > 0.00347222222
       OR (NEW.locked_at IS NOT NULL AND NEW.locked_at IS NOT OLD.locked_at
           AND NEW.locked_at IS NOT NEW.status_changed_at))
BEGIN
    SELECT RAISE(ABORT, 'a fiscal period status change requires status_changed_at (and locked_at when locking) to be the current UTC time (YYYY-MM-DDTHH:MM:SS.SSSZ)');
END;

CREATE TRIGGER trg_budget_versions_status_time_check BEFORE UPDATE OF status ON budget_versions
WHEN NEW.status IS NOT OLD.status
  AND (NEW.status_changed_at IS NULL
       OR strftime('%Y-%m-%dT%H:%M:%fZ', NEW.status_changed_at) IS NOT NEW.status_changed_at
       OR abs(julianday(NEW.status_changed_at) - julianday('now')) > 0.00347222222)
BEGIN
    SELECT RAISE(ABORT, 'a budget status change requires status_changed_at to be the current UTC time (YYYY-MM-DDTHH:MM:SS.SSSZ)');
END;
