# FinanceCore Architecture

This document describes what is implemented as of Sprint 001. Planned work is marked as such.

## Overview

```
┌──────────────────────────── Tauri 2 window (WebView2) ────────────────────────────┐
│ React 19 + TypeScript (strict)                                                    │
│   App shell · Sidebar · TopBar · Views (Dashboard, Imports, Audit, Settings,      │
│   Module placeholders)                                                            │
│   lib/api.ts ── typed invoke() wrappers ── the only data access path              │
└───────────────────────────────┬───────────────────────────────────────────────────┘
                                │ IPC (JSON). Money crosses as decimal strings.
                                │ Commands are deny-by-default; capabilities/default.json
                                │ allow-lists exactly ten commands.
┌───────────────────────────────▼───────────────────────────────────────────────────┐
│ Rust backend (src-tauri/src)                                                      │
│   commands   input validation at the boundary, one Mutex<Connection>              │
│   dashboard  calculated metrics           demo       synthetic data generator      │
│   ledger     entry validation + posting   reference  organizations, periods       │
│   money      exact arithmetic             audit      append-only events            │
│   settings   allow-listed preferences     db         connection, migrations        │
└───────────────────────────────┬───────────────────────────────────────────────────┘
                                │ rusqlite (bundled SQLite), parameterized SQL only
┌───────────────────────────────▼───────────────────────────────────────────────────┐
│ SQLite file  %APPDATA%\com.financecore.desktop\financecore.sqlite3                │
│   STRICT tables · composite org-scoped foreign keys · integrity triggers · WAL    │
└───────────────────────────────────────────────────────────────────────────────────┘
```

There is no server, no network access, and no background process beyond the desktop app.

## Backend modules

| Module | Responsibility |
| --- | --- |
| `money.rs` | `Money` (i64 minor units + `Currency`), checked add/sub/neg/abs, exact parsing, explicit `RoundingPolicy`, largest-remainder allocation, `percent_of`, string serialization |
| `db.rs` | Opens SQLite with `foreign_keys=ON`, `journal_mode=WAL`, `synchronous=FULL`, `trusted_schema=OFF`; runs embedded migrations; refuses newer or modified schemas; snapshots an existing database (`VACUUM INTO`) before upgrading it |
| `ledger.rs` | `NewEntry`/`NewLine` validation (≥2 lines, positive amounts, base currency, debits = credits), draft creation, posting with an audit event |
| `dashboard.rs` | All dashboard figures, computed from posted lines and the adopted budget |
| `demo.rs` | Deterministic synthetic organizations, posted through `ledger` like real data |
| `audit.rs` | Append-only audit events |
| `settings.rs` | Allow-listed keys with per-key validators |
| `reference.rs` | Organizations, fiscal periods, import batches (read) |
| `commands.rs` | Tauri commands; validates ids, limits, and string lengths before any query |
| `error.rs` | `AppError`, serialized to the frontend as `{ kind, message }` |

## Data model

Migration `0001_core_schema.sql` defines the schema; `0002_ledger_integrity.sql` adds integrity triggers.

```
organizations ─┬─ fiscal_periods
               ├─ accounts (self-parent)       ├─ departments
               ├─ funds ── projects            ├─ vendors
               ├─ imported_files ── import_batches ── source_rows
               ├─ journal_entries ── journal_lines ─┬→ accounts, departments, funds,
               │        (→ fiscal_periods,          │  projects, vendors, source_rows
               │         import_batches, reversal)  │
               ├─ budget_versions ── budget_lines ──┘
               └─ audit_events (organization optional)
app_settings, schema_migrations (application level)
```

### Organization isolation

Every organization-scoped table has `organization_id` and `UNIQUE (organization_id, id)`. Children reference parents with **composite** foreign keys, e.g. `FOREIGN KEY (organization_id, account_id) REFERENCES accounts (organization_id, id)`. The database therefore rejects a journal line in organization B that points at organization A's account, entry, fund, department, project, vendor, or source row. Because foreign keys are enforced only on connections that enable them, migration 0003 adds triggers that enforce the same isolation, and refuse deleting referenced rows, for any connection. All queries filter by `organization_id`, and commands verify that a requested period belongs to the requested organization.

### Money storage

`*_minor INTEGER` columns hold minor units (cents) with a `currency_code`. Each journal or budget line is limited to ±10^15 minor units. `Money` holds `i128` in memory and is narrowed to `i64` only for storage. Dashboard sums are computed as two exact SQL sums (`x / 10^9`, `x % 10^9`) recombined in `i128`, so totals cannot overflow (ADR-013). Journal lines use non-negative `debit_minor`/`credit_minor` with a CHECK that exactly one is positive. Budget lines hold a signed amount in the account's normal-balance direction. SQLite `sum()` over integers is exact and raises on overflow; `total()` (floating point) is never used for money, and differences of sums are taken in checked Rust arithmetic because SQLite's `-` operator converts overflow to a float.

### Record provenance

- `imported_files`: one row per distinct file (SHA-256, size, media type).
- `import_batches`: one processing attempt of a file, with status and counts.
- `source_rows`: the original row as JSON, with hash and validation result. Original content is immutable (trigger).
- `journal_entries.origin` is one of `manual`, `imported`, `normalized`, `derived`, `synthetic`; `journal_lines.source_row_id` links a line to the row it came from.

Imported files, import batches and source rows cannot be deleted or replaced; batch status moves pending → validated → committed or rejected, and an imported or normalized entry must name its batch, whose source rows its lines may reference. Sprint 001 creates no import records; the import pipeline is planned.

### Integrity rules enforced by the database

| Rule | Mechanism |
| --- | --- |
| Entries are created as drafts | `trg_journal_entries_insert_draft_only` |
| Posting requires ≥2 lines, debits = credits, base currency, open period, date within period | `trg_journal_entries_post_checks` |
| Posted entries cannot be edited or deleted | `trg_journal_entries_posted_immutable`, `..._posted_no_delete` |
| Lines of posted entries cannot be added, edited, or deleted | `trg_journal_lines_*_draft_only` |
| A line carries exactly one positive side | CHECK on `journal_lines` |
| `posted_at` is set exactly when status is posted | CHECK on `journal_entries` |
| Budget lines use the base currency | `trg_budget_lines_currency` |
| One adopted budget per organization and fiscal year | Partial unique index |
| Source rows keep original content | `trg_source_rows_raw_immutable` |
| Audit events are append-only | `trg_audit_events_no_update`, `..._no_delete` |
| Normal balance matches account type; only assets can be cash | CHECKs on `accounts` |
| **Migration 0003 (Sprint 001.1)** | |
| No row of a protected table can be replaced (`INSERT/UPDATE OR REPLACE`) | `trg_*_insert_guard`; `recursive_triggers` on |
| Ids stay below 2^53 − 1 (exact in JavaScript) | insert guards |
| Base currency, account classification and cash flag, codes, fund restriction and period dates are fixed once used | `trg_*_update_guard` |
| Line and budget amounts ≤ 10^15 minor units; currency = base currency on insert and update | `trg_journal_lines_*`, `trg_budget_lines_*` |
| Strict calendar dates, years 1900–9999; periods do not overlap | period and entry insert rules |
| Period lifecycle open → closed → locked, reopen with reason, attributed and audited; no close while drafts exist | `trg_fiscal_periods_*` |
| Budget lifecycle draft → adopted → archived, attributed and audited; lines change only while draft; line period in the version's fiscal year | `trg_budget_*` |
| Posting and draft deletion write their audit event in the same statement | `trg_journal_entries_posted_audit`, `..._draft_delete_audit` |
| Entry numbers never reused | `journal_entry_sequences` (forward-only) |
| A reversal mirrors a posted entry exactly; one reversal per entry | `trg_journal_entries_post_reversal_checks`, unique index |
| Import provenance permanent | `trg_imported_files_*`, `trg_import_batches_*`, `trg_source_rows_*` |
| Organization isolation and delete protection without `foreign_keys` | `trg_*_same_org_*`, `trg_*_delete_guard` |
| **Migration 0005 (tamper evidence)** | |
| Audit chain rows are append-only, seal events in order and link to the head | `trg_audit_chain_*` |
| Audit events are appended with increasing ids | `trg_audit_events_append_in_order` |
| **Migration 0004 (final review)** | |
| Only one adopted budget per year, even through `UPDATE OR REPLACE`; budget-line cells cannot collide | `trg_budget_versions_single_adopted`, `trg_budget_lines_cell_unique` |
| Automatically assigned ids stay below 2^53 − 1 | `trg_*_stored_id_guard` (AFTER INSERT) |
| Posting and status-change times are the current UTC time in FinanceCore's format | `trg_journal_entries_posted_at_check`, `trg_fiscal_periods_status_time_check`, `trg_budget_versions_status_time_check` |

The Rust `ledger` module checks the same rules first to give clear errors.

### Migrations

SQL files are embedded with `include_str!` and listed in `db::MIGRATIONS`. All pending migrations, and the `database.migrated` audit event, are applied in **one** transaction; each is recorded in `schema_migrations` with an FNV-1a checksum (CR characters ignored, so checkouts with CRLF line endings verify identically). On startup FinanceCore refuses to run if the database has a migration it does not know (newer version) or an applied migration whose SQL changed. Before upgrading an existing database it writes `financecore.sqlite3.pre-v{N}-{unix ms}[-k].bak` next to it and verifies the copy (integrity check, foreign-key check, schema version, row counts). Migration 0003 starts with a preflight that aborts the upgrade if existing data violates its rules. If anything fails, the database is unchanged and the window shows the error and the backup path. **Never edit an applied migration; add a new one.**

### Tamper evidence (ADR-019)

- Every FinanceCore write runs between `db::begin` and `db::commit`. `commit` adds content seals for anything posted or adopted, then seals all new audit events into `audit_chain` with SHA-256, in the same transaction.
- Chain hash: `SHA-256("FinanceCore audit chain v1\0" ‖ field₁ ‖ … ‖ provenance ‖ prev_hash)`, each field encoded as `0x00` (null) or `0x01` + 8-byte big-endian length + UTF-8 bytes, in the order id, organization_id, occurred_at, actor, action, entity_type, entity_id, detail_json. An independent verifier needs only this description.
- Content seal: `SHA-256` over the entry (or budget version) row, its lines in order, and the referenced classification, recorded as `journal_entry.content_sealed` / `budget_version.content_sealed` with the digest in `detail_json.sha256`.
- `audit::verify_chain` recomputes both on startup and whenever the Audit or Settings page opens, and returns `verified`, `attention` or `broken` with the first problem found. `audit::verify_checkpoint` checks a recorded `"<event id>:<hash>"`.

## Financial calculation conventions

- Revenue = credits − debits on revenue accounts; expense = debits − credits on expense accounts.
- Favorable variance is positive: revenue above budget, expenses below budget. Change in net assets is treated like revenue.
- Variance percent = favorable variance ÷ |budget| × 100, rounded half away from zero to one place; shown as "n/a" when the budget is zero.
- Department and fund breakdowns include an "Unassigned" row for activity without a department or fund. The backend checks that departments, funds, accounts and the monthly trend each reconcile exactly to the organization totals and returns an `integrity` error instead of figures if they do not.
- Year to date = fiscal periods 1 through the selected period of the selected fiscal year. Cash and the trial balance include all posted entries dated on or before the period end.
- Display rounding to whole currency units happens only in the frontend formatter, on strings, half away from zero. Stored and transmitted values are exact.

## Frontend

- `App.tsx` holds shell state (settings, organizations, periods, route) and receives an `Api` object, so tests inject a mock.
- Navigation is a small discriminated-union `Route`; no router dependency.
- `lib/money.ts` formats decimal strings without converting them to `number`. ESLint forbids `parseFloat`. Bar widths use a BigInt ratio and are visual only.
- Design tokens (`styles/tokens.css`) define color, type, spacing, and radius for light and dark themes; components use only tokens.
- Accessibility: semantic landmarks and headings, `aria-current` navigation, labelled selects, focus-visible outlines, variance direction given in text (screen-reader prefix and sign) as well as color, `prefers-reduced-motion` respected.

## Security model and limitations

Implemented:

- No network code. No telemetry, analytics, auto-update, or external AI calls. No API keys.
- Tauri: commands are deny-by-default through an app manifest (`build.rs`); the only capability grants the ten FinanceCore commands to the `main` window. No filesystem, shell, HTTP, dialog, or other plugins are installed. Content Security Policy restricts scripts to the bundled app and network connections to Tauri IPC. `freezePrototype` is enabled.
- All SQL is parameterized. The only formatted SQL fragments are column names chosen from fixed `match` arms in `dashboard.rs`.
- Command inputs are validated (positive ids below 2^53 − 1, clamped limits, bounded strings, allow-listed settings with validators). The frontend parses ids with `lib/ids.ts` and never rounds.
- A startup failure is held in `AppState` and returned by every command, so the window explains it instead of the process exiting.
- `.gitignore` blocks databases, backups, spreadsheets, `.env` files, keys, and CSVs outside `fixtures/`.

Known limitations (not yet addressed):

- **The SQLite database and its backups are not encrypted.** Anyone with access to the Windows user profile can read them.
- No user accounts, authentication, roles, or segregation of duties. The audit actor is the fixed string `local-user`.
- Audit timestamps follow the machine clock; changing the Windows clock changes them.
- Integrity rules and audit immutability are enforced by triggers, which a person with direct file access could drop. Such changes are **detected, not prevented**: the audit trail is SHA-256 hash-chained and every posted entry and adopted budget carries a content seal (see "Tamper evidence"). Someone who rewrites history and recomputes the whole chain is detected only by a checkpoint recorded outside the database.
- Audit events and postings written by another program are labelled "external" / "posted outside FinanceCore" when FinanceCore next opens or writes, but their content cannot be checked against anything.
- Draft deletion is audited with actor `system` (a DELETE carries no actor). Import batch status changes are not audited yet (no writer exists).
- Period close/reopen/lock and budget adopt/archive exist as Rust APIs only; there is no UI for them.
- `style-src 'unsafe-inline'` is allowed in the CSP so React can set bar widths through the `style` attribute.
- The single `Mutex<Connection>` serializes all commands; adequate for one user, not tuned for heavy workloads.
- Release builds are unsigned; Windows SmartScreen will warn. The MSI installs per machine and needs administrator rights; the NSIS installer installs per user.
- Multi-currency is rejected rather than supported.
