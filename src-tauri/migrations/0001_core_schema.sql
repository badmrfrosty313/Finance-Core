-- FinanceCore migration 0001: core financial schema.
--
-- Conventions
-- * Every organization-scoped table carries organization_id and declares
--   UNIQUE (organization_id, id). Child rows reference parents through the
--   composite key (organization_id, <parent>_id), so the database itself
--   refuses a row that points at another organization's data.
-- * Money is stored as INTEGER minor units (e.g. cents) plus an ISO 4217
--   currency code. Binary floating point is never used for money.
-- * Dates are ISO-8601 TEXT (YYYY-MM-DD); timestamps are UTC RFC 3339 TEXT.
-- * Tables are STRICT so SQLite enforces declared column types.

CREATE TABLE organizations (
    id                     INTEGER PRIMARY KEY,
    code                   TEXT    NOT NULL UNIQUE CHECK (length(code) BETWEEN 1 AND 32),
    name                   TEXT    NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 200),
    base_currency          TEXT    NOT NULL CHECK (length(base_currency) = 3 AND base_currency = upper(base_currency)),
    fiscal_year_start_month INTEGER NOT NULL CHECK (fiscal_year_start_month BETWEEN 1 AND 12),
    is_synthetic           INTEGER NOT NULL DEFAULT 0 CHECK (is_synthetic IN (0, 1)),
    created_at             TEXT    NOT NULL,
    updated_at             TEXT    NOT NULL
) STRICT;

CREATE TABLE fiscal_periods (
    id              INTEGER PRIMARY KEY,
    organization_id INTEGER NOT NULL REFERENCES organizations (id),
    fiscal_year     INTEGER NOT NULL CHECK (fiscal_year BETWEEN 1900 AND 9999),
    period_number   INTEGER NOT NULL CHECK (period_number BETWEEN 1 AND 13),
    name            TEXT    NOT NULL,
    start_date      TEXT    NOT NULL CHECK (date(start_date) IS start_date),
    end_date        TEXT    NOT NULL CHECK (date(end_date) IS end_date),
    status          TEXT    NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'closed')),
    CHECK (end_date >= start_date),
    UNIQUE (organization_id, fiscal_year, period_number),
    UNIQUE (organization_id, id)
) STRICT;
CREATE INDEX idx_fiscal_periods_dates ON fiscal_periods (organization_id, start_date, end_date);

CREATE TABLE accounts (
    id                INTEGER PRIMARY KEY,
    organization_id   INTEGER NOT NULL REFERENCES organizations (id),
    code              TEXT    NOT NULL CHECK (length(code) BETWEEN 1 AND 32),
    name              TEXT    NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 200),
    account_type      TEXT    NOT NULL CHECK (account_type IN ('asset', 'liability', 'equity', 'revenue', 'expense')),
    normal_balance    TEXT    NOT NULL CHECK (normal_balance IN ('debit', 'credit')),
    is_cash           INTEGER NOT NULL DEFAULT 0 CHECK (is_cash IN (0, 1)),
    parent_account_id INTEGER,
    is_active         INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0, 1)),
    UNIQUE (organization_id, code),
    UNIQUE (organization_id, id),
    FOREIGN KEY (organization_id, parent_account_id) REFERENCES accounts (organization_id, id),
    -- Normal balance follows from the account type; disagreement is a data error.
    CHECK ((account_type IN ('asset', 'expense') AND normal_balance = 'debit')
        OR (account_type IN ('liability', 'equity', 'revenue') AND normal_balance = 'credit')),
    CHECK (is_cash = 0 OR account_type = 'asset')
) STRICT;

CREATE TABLE departments (
    id              INTEGER PRIMARY KEY,
    organization_id INTEGER NOT NULL REFERENCES organizations (id),
    code            TEXT    NOT NULL CHECK (length(code) BETWEEN 1 AND 32),
    name            TEXT    NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 200),
    is_active       INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0, 1)),
    UNIQUE (organization_id, code),
    UNIQUE (organization_id, id)
) STRICT;

CREATE TABLE funds (
    id              INTEGER PRIMARY KEY,
    organization_id INTEGER NOT NULL REFERENCES organizations (id),
    code            TEXT    NOT NULL CHECK (length(code) BETWEEN 1 AND 32),
    name            TEXT    NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 200),
    restriction     TEXT    NOT NULL CHECK (restriction IN ('without_donor_restrictions', 'with_donor_restrictions')),
    is_active       INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0, 1)),
    UNIQUE (organization_id, code),
    UNIQUE (organization_id, id)
) STRICT;

CREATE TABLE projects (
    id              INTEGER PRIMARY KEY,
    organization_id INTEGER NOT NULL REFERENCES organizations (id),
    code            TEXT    NOT NULL CHECK (length(code) BETWEEN 1 AND 32),
    name            TEXT    NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 200),
    fund_id         INTEGER,
    start_date      TEXT CHECK (start_date IS NULL OR date(start_date) IS start_date),
    end_date        TEXT CHECK (end_date IS NULL OR date(end_date) IS end_date),
    status          TEXT    NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'closed')),
    UNIQUE (organization_id, code),
    UNIQUE (organization_id, id),
    FOREIGN KEY (organization_id, fund_id) REFERENCES funds (organization_id, id)
) STRICT;

CREATE TABLE vendors (
    id              INTEGER PRIMARY KEY,
    organization_id INTEGER NOT NULL REFERENCES organizations (id),
    code            TEXT    NOT NULL CHECK (length(code) BETWEEN 1 AND 32),
    name            TEXT    NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 200),
    is_active       INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0, 1)),
    UNIQUE (organization_id, code),
    UNIQUE (organization_id, id)
) STRICT;

-- Import provenance -----------------------------------------------------------
-- imported_files: one row per distinct file received (deduplicated by hash).
-- import_batches: one processing attempt of a file.
-- source_rows:    the original row content, preserved verbatim, for lineage.

CREATE TABLE imported_files (
    id                INTEGER PRIMARY KEY,
    organization_id   INTEGER NOT NULL REFERENCES organizations (id),
    original_filename TEXT    NOT NULL CHECK (length(original_filename) BETWEEN 1 AND 260),
    sha256            TEXT    NOT NULL CHECK (length(sha256) = 64),
    byte_size         INTEGER NOT NULL CHECK (byte_size >= 0),
    media_type        TEXT    NOT NULL,
    received_at       TEXT    NOT NULL,
    UNIQUE (organization_id, sha256),
    UNIQUE (organization_id, id)
) STRICT;

CREATE TABLE import_batches (
    id               INTEGER PRIMARY KEY,
    organization_id  INTEGER NOT NULL REFERENCES organizations (id),
    imported_file_id INTEGER NOT NULL,
    source_type      TEXT    NOT NULL CHECK (source_type IN ('general_ledger', 'budget', 'bank_statement', 'chart_of_accounts', 'other')),
    status           TEXT    NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'validated', 'committed', 'rejected')),
    row_count        INTEGER NOT NULL DEFAULT 0 CHECK (row_count >= 0),
    error_count      INTEGER NOT NULL DEFAULT 0 CHECK (error_count >= 0),
    created_at       TEXT    NOT NULL,
    committed_at     TEXT,
    UNIQUE (organization_id, id),
    FOREIGN KEY (organization_id, imported_file_id) REFERENCES imported_files (organization_id, id)
) STRICT;
CREATE INDEX idx_import_batches_file ON import_batches (organization_id, imported_file_id);

CREATE TABLE source_rows (
    id                  INTEGER PRIMARY KEY,
    organization_id     INTEGER NOT NULL REFERENCES organizations (id),
    import_batch_id     INTEGER NOT NULL,
    row_number          INTEGER NOT NULL CHECK (row_number >= 1),
    raw_json            TEXT    NOT NULL CHECK (json_valid(raw_json)),
    row_hash            TEXT    NOT NULL,
    validation_status   TEXT    NOT NULL DEFAULT 'pending' CHECK (validation_status IN ('pending', 'valid', 'invalid')),
    validation_messages TEXT    NOT NULL DEFAULT '[]' CHECK (json_valid(validation_messages)),
    UNIQUE (import_batch_id, row_number),
    UNIQUE (organization_id, id),
    FOREIGN KEY (organization_id, import_batch_id) REFERENCES import_batches (organization_id, id)
) STRICT;

-- General ledger ----------------------------------------------------------------
-- origin distinguishes how a record came to exist:
--   manual     entered by a user
--   imported   created directly from source rows
--   normalized imported data transformed by a mapping rule
--   derived    calculated by the system (allocations, closing entries)
--   synthetic  demonstration data generated by FinanceCore

CREATE TABLE journal_entries (
    id                INTEGER PRIMARY KEY,
    organization_id   INTEGER NOT NULL REFERENCES organizations (id),
    fiscal_period_id  INTEGER NOT NULL,
    entry_number      TEXT    NOT NULL,
    entry_date        TEXT    NOT NULL CHECK (date(entry_date) IS entry_date),
    description       TEXT    NOT NULL CHECK (length(trim(description)) BETWEEN 1 AND 500),
    status            TEXT    NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'posted')),
    origin            TEXT    NOT NULL CHECK (origin IN ('manual', 'imported', 'normalized', 'derived', 'synthetic')),
    import_batch_id   INTEGER,
    reverses_entry_id INTEGER,
    created_at        TEXT    NOT NULL,
    posted_at         TEXT,
    UNIQUE (organization_id, entry_number),
    UNIQUE (organization_id, id),
    FOREIGN KEY (organization_id, fiscal_period_id) REFERENCES fiscal_periods (organization_id, id),
    FOREIGN KEY (organization_id, import_batch_id) REFERENCES import_batches (organization_id, id),
    FOREIGN KEY (organization_id, reverses_entry_id) REFERENCES journal_entries (organization_id, id),
    CHECK ((status = 'posted') = (posted_at IS NOT NULL))
) STRICT;
CREATE INDEX idx_journal_entries_period ON journal_entries (organization_id, fiscal_period_id, status);

CREATE TABLE journal_lines (
    id               INTEGER PRIMARY KEY,
    organization_id  INTEGER NOT NULL REFERENCES organizations (id),
    journal_entry_id INTEGER NOT NULL,
    line_number      INTEGER NOT NULL CHECK (line_number >= 1),
    account_id       INTEGER NOT NULL,
    department_id    INTEGER,
    fund_id          INTEGER,
    project_id       INTEGER,
    vendor_id        INTEGER,
    debit_minor      INTEGER NOT NULL DEFAULT 0 CHECK (debit_minor >= 0),
    credit_minor     INTEGER NOT NULL DEFAULT 0 CHECK (credit_minor >= 0),
    currency_code    TEXT    NOT NULL CHECK (length(currency_code) = 3),
    memo             TEXT CHECK (memo IS NULL OR length(memo) <= 500),
    source_row_id    INTEGER,
    -- Exactly one side of a line carries a positive amount.
    CHECK ((debit_minor > 0 AND credit_minor = 0) OR (credit_minor > 0 AND debit_minor = 0)),
    UNIQUE (journal_entry_id, line_number),
    FOREIGN KEY (organization_id, journal_entry_id) REFERENCES journal_entries (organization_id, id),
    FOREIGN KEY (organization_id, account_id)       REFERENCES accounts (organization_id, id),
    FOREIGN KEY (organization_id, department_id)    REFERENCES departments (organization_id, id),
    FOREIGN KEY (organization_id, fund_id)          REFERENCES funds (organization_id, id),
    FOREIGN KEY (organization_id, project_id)       REFERENCES projects (organization_id, id),
    FOREIGN KEY (organization_id, vendor_id)        REFERENCES vendors (organization_id, id),
    FOREIGN KEY (organization_id, source_row_id)    REFERENCES source_rows (organization_id, id)
) STRICT;
CREATE INDEX idx_journal_lines_entry   ON journal_lines (journal_entry_id);
CREATE INDEX idx_journal_lines_account ON journal_lines (organization_id, account_id);
CREATE INDEX idx_journal_lines_dept    ON journal_lines (organization_id, department_id);
CREATE INDEX idx_journal_lines_fund    ON journal_lines (organization_id, fund_id);

-- Budgets -----------------------------------------------------------------------

CREATE TABLE budget_versions (
    id              INTEGER PRIMARY KEY,
    organization_id INTEGER NOT NULL REFERENCES organizations (id),
    fiscal_year     INTEGER NOT NULL CHECK (fiscal_year BETWEEN 1900 AND 9999),
    name            TEXT    NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 200),
    status          TEXT    NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'adopted', 'archived')),
    created_at      TEXT    NOT NULL,
    UNIQUE (organization_id, fiscal_year, name),
    UNIQUE (organization_id, id)
) STRICT;
-- At most one adopted budget per organization and fiscal year.
CREATE UNIQUE INDEX idx_budget_versions_adopted
    ON budget_versions (organization_id, fiscal_year) WHERE status = 'adopted';

CREATE TABLE budget_lines (
    id                INTEGER PRIMARY KEY,
    organization_id   INTEGER NOT NULL REFERENCES organizations (id),
    budget_version_id INTEGER NOT NULL,
    fiscal_period_id  INTEGER NOT NULL,
    account_id        INTEGER NOT NULL,
    department_id     INTEGER,
    fund_id           INTEGER,
    project_id        INTEGER,
    -- Signed amount in the account's normal-balance direction.
    amount_minor      INTEGER NOT NULL,
    currency_code     TEXT    NOT NULL CHECK (length(currency_code) = 3),
    FOREIGN KEY (organization_id, budget_version_id) REFERENCES budget_versions (organization_id, id),
    FOREIGN KEY (organization_id, fiscal_period_id)  REFERENCES fiscal_periods (organization_id, id),
    FOREIGN KEY (organization_id, account_id)        REFERENCES accounts (organization_id, id),
    FOREIGN KEY (organization_id, department_id)     REFERENCES departments (organization_id, id),
    FOREIGN KEY (organization_id, fund_id)           REFERENCES funds (organization_id, id),
    FOREIGN KEY (organization_id, project_id)        REFERENCES projects (organization_id, id)
) STRICT;
CREATE UNIQUE INDEX idx_budget_lines_cell ON budget_lines (
    budget_version_id, fiscal_period_id, account_id,
    ifnull(department_id, 0), ifnull(fund_id, 0), ifnull(project_id, 0)
);
CREATE INDEX idx_budget_lines_org_period ON budget_lines (organization_id, fiscal_period_id);

-- Audit trail and settings -------------------------------------------------------

CREATE TABLE audit_events (
    id              INTEGER PRIMARY KEY,
    organization_id INTEGER REFERENCES organizations (id),
    occurred_at     TEXT    NOT NULL,
    actor           TEXT    NOT NULL CHECK (length(trim(actor)) BETWEEN 1 AND 120),
    action          TEXT    NOT NULL CHECK (length(action) BETWEEN 1 AND 80),
    entity_type     TEXT,
    entity_id       INTEGER,
    detail_json     TEXT    NOT NULL DEFAULT '{}' CHECK (json_valid(detail_json))
) STRICT;
CREATE INDEX idx_audit_events_org_time ON audit_events (organization_id, occurred_at DESC);

CREATE TABLE app_settings (
    key        TEXT PRIMARY KEY CHECK (length(key) BETWEEN 1 AND 64),
    value      TEXT NOT NULL CHECK (length(value) <= 1000),
    updated_at TEXT NOT NULL
) STRICT;
