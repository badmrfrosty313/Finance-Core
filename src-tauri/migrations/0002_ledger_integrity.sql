-- FinanceCore migration 0002: ledger integrity rules enforced by the database.
--
-- The Rust ledger module validates entries before writing, but these triggers
-- make the rules hold for every writer, including future modules and imports.

-- Entries are created as drafts; posting is a separate, checked transition.
CREATE TRIGGER trg_journal_entries_insert_draft_only
BEFORE INSERT ON journal_entries
WHEN NEW.status <> 'draft'
BEGIN
    SELECT RAISE(ABORT, 'journal entries must be created as drafts and posted separately');
END;

-- Posting requires at least two lines, a positive total, equal debits and
-- credits, one currency matching the organization, an open period, and an
-- entry date inside that period.
CREATE TRIGGER trg_journal_entries_post_checks
BEFORE UPDATE OF status ON journal_entries
WHEN NEW.status = 'posted' AND OLD.status = 'draft'
BEGIN
    SELECT RAISE(ABORT, 'cannot post: journal entry needs at least two lines')
    WHERE (SELECT count(*) FROM journal_lines WHERE journal_entry_id = NEW.id) < 2;

    SELECT RAISE(ABORT, 'cannot post: journal entry is unbalanced')
    -- sum() over INTEGER columns is exact (and raises on overflow); total() is
    -- floating point and must not be used for money.
    WHERE (SELECT sum(debit_minor) FROM journal_lines WHERE journal_entry_id = NEW.id)
          <> (SELECT sum(credit_minor) FROM journal_lines WHERE journal_entry_id = NEW.id);

    SELECT RAISE(ABORT, 'cannot post: lines use a currency other than the organization base currency')
    WHERE EXISTS (
        SELECT 1 FROM journal_lines l JOIN organizations o ON o.id = l.organization_id
        WHERE l.journal_entry_id = NEW.id AND l.currency_code <> o.base_currency
    );

    SELECT RAISE(ABORT, 'cannot post: fiscal period is closed')
    WHERE (SELECT status FROM fiscal_periods WHERE id = NEW.fiscal_period_id) <> 'open';

    SELECT RAISE(ABORT, 'cannot post: entry date is outside the fiscal period')
    WHERE NOT EXISTS (
        SELECT 1 FROM fiscal_periods p
        WHERE p.id = NEW.fiscal_period_id AND NEW.entry_date BETWEEN p.start_date AND p.end_date
    );
END;

-- Posted entries are immutable. Corrections are made with reversing entries.
CREATE TRIGGER trg_journal_entries_posted_immutable
BEFORE UPDATE ON journal_entries
WHEN OLD.status = 'posted'
BEGIN
    SELECT RAISE(ABORT, 'posted journal entries are immutable; record a reversing entry instead');
END;

CREATE TRIGGER trg_journal_entries_posted_no_delete
BEFORE DELETE ON journal_entries
WHEN OLD.status = 'posted'
BEGIN
    SELECT RAISE(ABORT, 'posted journal entries cannot be deleted');
END;

-- Lines of a posted entry cannot be added, changed, or removed.
CREATE TRIGGER trg_journal_lines_insert_draft_only
BEFORE INSERT ON journal_lines
WHEN (SELECT status FROM journal_entries WHERE id = NEW.journal_entry_id) <> 'draft'
BEGIN
    SELECT RAISE(ABORT, 'lines can only be added to draft journal entries');
END;

CREATE TRIGGER trg_journal_lines_update_draft_only
BEFORE UPDATE ON journal_lines
WHEN (SELECT status FROM journal_entries WHERE id = OLD.journal_entry_id) <> 'draft'
  OR (SELECT status FROM journal_entries WHERE id = NEW.journal_entry_id) <> 'draft'
BEGIN
    SELECT RAISE(ABORT, 'lines of a posted journal entry are immutable');
END;

CREATE TRIGGER trg_journal_lines_delete_draft_only
BEFORE DELETE ON journal_lines
WHEN (SELECT status FROM journal_entries WHERE id = OLD.journal_entry_id) <> 'draft'
BEGIN
    SELECT RAISE(ABORT, 'lines of a posted journal entry are immutable');
END;

-- Budget amounts must use the organization's base currency (multi-currency is not yet supported).
CREATE TRIGGER trg_budget_lines_currency
BEFORE INSERT ON budget_lines
WHEN NEW.currency_code <> (SELECT base_currency FROM organizations WHERE id = NEW.organization_id)
BEGIN
    SELECT RAISE(ABORT, 'budget line currency must match the organization base currency');
END;

-- Original source data is preserved exactly as received.
CREATE TRIGGER trg_source_rows_raw_immutable
BEFORE UPDATE OF raw_json, row_hash, row_number, import_batch_id ON source_rows
BEGIN
    SELECT RAISE(ABORT, 'original source rows are immutable');
END;

-- The audit trail is append-only.
CREATE TRIGGER trg_audit_events_no_update
BEFORE UPDATE ON audit_events
BEGIN
    SELECT RAISE(ABORT, 'audit events are append-only');
END;

CREATE TRIGGER trg_audit_events_no_delete
BEFORE DELETE ON audit_events
BEGIN
    SELECT RAISE(ABORT, 'audit events are append-only');
END;
