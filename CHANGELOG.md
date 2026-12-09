# Changelog

All notable changes are recorded here. Format based on Keep a Changelog; versions follow Semantic Versioning.

## [0.1.1] — 2026-12-09 — Sprint 001.1: Financial integrity hardening (unreleased)

Resolves the ten findings of the Sprint 001 adversarial review, two further findings from the ChatGPT review, and three findings from Claude's final review (migration 0004). Details and evidence: HANDOFF.md §11–§12, VALIDATION.md.

### Security / integrity

- Migration 0003: `INSERT OR REPLACE` / `UPDATE OR REPLACE` can no longer delete or rewrite ledger, audit, provenance, or reference rows (insert guards on every protected table; `recursive_triggers` on as defense in depth).
- Reference data that history depends on is frozen once used: organization base currency, account classification and cash flag, codes, fund restriction, period dates.
- Organization isolation and delete protection are enforced by triggers as well as composite foreign keys, so they hold for a writer with `foreign_keys` off.
- Per-line ceiling of 10^15 minor units (journal and budget lines); aggregates computed exactly in 128-bit integers.
- Posting, period and budget transitions, and draft deletion write their audit event inside the same statement (triggers); settings and migrations write theirs in the same transaction.
- Entry numbers come from a forward-only per-organization sequence and are never reused.
- Reversals must mirror a posted entry exactly and an entry can be reversed only once.
- Imported files, import batches and source rows are permanent; import batch status follows pending → validated → committed/rejected.
- Strict Gregorian dates (leap years, month lengths, years 1900–9999) in Rust and in the database.
- Migration 0004 (final review): adopting a second budget for a year can no longer delete the adopted one through `UPDATE OR REPLACE`; budget-line cell collisions are refused; automatically assigned ids are checked against the 2^53 − 1 ceiling; posting and status-change timestamps must be the current UTC time in FinanceCore's format.
- Ids at or above 2^53 − 1 are refused by the database and by commands.

### Tamper evidence

- Migration 0005: the audit trail is SHA-256 hash-chained; every FinanceCore transaction seals its events before committing. Events written by another program are sealed as `external` and labelled in the Audit view.
- Content seals: a SHA-256 fingerprint of each posted entry and adopted budget (with the classification it depends on) is recorded in the chain and recomputed on verification, so direct edits to the books are detected.
- Settings → Audit trail integrity: status, counts, the current checkpoint, and a check for recorded checkpoints (new command `verify_audit_checkpoint`). A broken chain shows a banner in every view.

### Changed

- Period and budget transitions in quick succession get strictly increasing timestamps (CI fix).

- Fiscal periods: explicit lifecycle open → closed → locked, reopen with a reason; every transition records who, when and why. Closing is refused while drafts exist in the period.
- Budget versions are created as drafts and adopted/archived through an attributed, audited transition; lines can change only while draft.
- Department and fund breakdowns include an "Unassigned" row, and the backend verifies that department, fund, account and trend breakdowns reconcile exactly to organization totals (an `integrity` error otherwise).
- All pending migrations run in one transaction with their audit event. Pre-upgrade backups are verified (integrity check, foreign-key check, schema version, row counts) and named with millisecond precision plus a collision suffix.
- A startup failure (e.g. a failed upgrade) is reported in the window instead of crashing; the message states the database is unchanged and where the verified backup is.
- A failed settings save restores the previous value and shows a dismissible alert.
- Version 0.1.1.

### Added

- `calendar`, `periods` and `budget` Rust modules.
- Regression suite `tests/hardening.rs` (29 tests) and a committed synthetic v0.1.0 database fixture for upgrade tests.
- Dependabot (npm, cargo, GitHub Actions) and a weekly + per-PR dependency audit workflow (`npm audit`, `cargo audit`); Dependabot security alerts enabled on the repository.

## [0.1.0] — 2026-12-09 — Sprint 001: Foundation (unreleased)

### Added

- Tauri 2 desktop application (React 19, TypeScript strict, Vite 8, Rust, SQLite).
- Application shell: collapsible sidebar, organization and period selectors, light/dark/system theme, Settings, Import Center (history only), Audit Activity, and placeholders for the six planned modules, each labeled "Planned".
- Dashboard calculated from posted ledger data and the adopted budget: revenue, expenses, change in net assets, cash balance, operating margin, budget variances by department and account, fund activity, monthly trend, and trial-balance check.
- SQLite schema (migration 0001) for organizations, fiscal periods, accounts, departments, funds, projects, vendors, journal entries and lines, budget versions and lines, imported files, import batches, source rows, audit events, and settings.
- Ledger integrity triggers (migration 0002): draft-then-post, balanced posting, base currency, open period, date in period, immutable posted entries, immutable source rows, append-only audit trail.
- Migration runner with checksums, newer-schema refusal, and pre-upgrade backups.
- Rust `money` module: exact parsing, checked arithmetic, explicit rounding policies, allocation, currency-mismatch errors, string serialization.
- Two synthetic demonstration organizations with a year of balanced entries and an adopted budget.
- Deny-by-default Tauri command permissions and a strict Content Security Policy.
- Tests: 38 Rust (unit + integration), 21 frontend. GitHub Actions CI on Windows.
- Documentation: README, PROJECT, ARCHITECTURE, AGENTS, ROADMAP, DECISIONS, CHANGELOG, VALIDATION, HANDOFF.
