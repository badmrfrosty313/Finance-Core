# Architecture Decision Records

Format: context, decision, consequences. Status is Accepted unless noted. New decisions are appended; superseded ones are marked, not deleted.

## ADR-001 — Tauri 2 + Rust + React/TypeScript + SQLite

- **Context:** The brief specifies a local-first Windows desktop application with a Rust backend and React/TypeScript frontend.
- **Decision:** Tauri 2.13 (WebView2), React 19, Vite 8, TypeScript 6.0 (strict), rusqlite 0.43 with bundled SQLite.
- **Consequences:** Small binaries, native performance for calculations, one embedded database file. Requires the MSVC toolchain and WebView2 on Windows. TypeScript is pinned to 6.0 because typescript-eslint 8.75 does not yet support TypeScript 7.

## ADR-002 — Single SQLite file, organization scoping by composite foreign keys

- **Context:** Organization data must be logically isolated; a single user may manage several organizations.
- **Decision:** One database file. Every organization-scoped table has `organization_id` and `UNIQUE (organization_id, id)`; children reference parents through `(organization_id, parent_id)`.
- **Consequences:** The database itself rejects cross-organization references. Slightly wider indexes and more verbose foreign keys. Physical isolation (one file per organization) remains possible later if a customer requires it.

## ADR-003 — Integrity rules in database triggers as well as Rust

- **Context:** Unbalanced entries must never be posted, and future modules and imports will write to the ledger.
- **Decision:** `ledger.rs` validates first (clear errors); migration 0002 triggers enforce the same rules for every writer. Posted entries and their lines are immutable; corrections use reversing entries (`reverses_entry_id`).
- **Consequences:** Rules hold even if a future module writes SQL directly. Trigger logic must be kept in sync with Rust validation, and both are tested.

## ADR-004 — Money as i64 minor units; decimals only for ratios (amended by ADR-013)

- **Context:** Binary floating point is forbidden for money.
- **Decision:** `Money { minor: i64, currency }`. Checked add/sub/neg/abs. Exact parsing (excess precision is rejected, not rounded). `rust_decimal` is used only for multiplication by rates and for percentages, always followed by an explicit `RoundingPolicy` (default `HalfAwayFromZero`; `HalfEven` available). Allocation uses the largest-remainder method so parts always sum to the whole. Currency minor units come from a reviewed table (USD, CAD, EUR, GBP, AUD, CHF = 2; JPY = 0).
- **Consequences:** Range ±92 quadrillion USD, adequate for the target market. Supporting a new currency is a code change.

## ADR-005 — Money crosses IPC as decimal strings

- **Context:** JavaScript numbers lose precision above 2^53 and cannot represent most decimal fractions.
- **Decision:** `Money` serializes to `{"amount": "-1234.50", "currency": "USD"}`. The frontend formats these strings without converting them to `number`; ESLint forbids `parseFloat`. Whole-unit display rounding is done on the string, half away from zero.
- **Consequences:** Exact display of any stored value. Frontend arithmetic on money is intentionally unavailable; calculations belong in Rust.

## ADR-006 — Embedded, checksummed SQL migrations with pre-upgrade backups (amended by ADR-016)

- **Context:** Versioned migrations are required; financial data must survive upgrades.
- **Decision:** A ~100-line runner in `db.rs` instead of a migration crate. Migrations are `include_str!` SQL, each in its own transaction, recorded with an FNV-1a checksum (CR ignored). Startup fails on unknown (newer) or modified migrations. An existing database is copied with `VACUUM INTO` before any upgrade.
- **Consequences:** No extra dependency and fully visible behavior. The checksum detects accidental edits, not malicious ones.

## ADR-007 — Deny-by-default Tauri commands

- **Context:** The brief requires restrictive Tauri permissions.
- **Decision:** `build.rs` declares an app manifest, which makes every app command require an explicit permission. `capabilities/default.json` grants only the nine FinanceCore commands to the `main` window. No Tauri plugins are installed. A strict CSP is configured.
- **Consequences:** Adding a command requires touching three places (command, `build.rs`, capability), which is deliberate.

## ADR-008 — No UI framework, router, state library, or chart library

- **Context:** The brief asks to avoid unnecessary dependencies and generic dashboard styling.
- **Decision:** Hand-written components with CSS design tokens, a discriminated-union route, React state, and CSS bars for the monthly trend.
- **Consequences:** Four runtime dependencies (`react`, `react-dom`, `@tauri-apps/api`, plus Tauri itself). Richer charts or routing may justify a dependency later; record that decision when it happens.

## ADR-009 — Dashboard calculation conventions follow VarianceDesk's methodology

- **Context:** The predecessor VarianceDesk documented a favorable-variance convention the product owner already uses.
- **Decision:** Favorable variance is positive (revenue above budget, expense below); percent is favorable variance ÷ |budget|, undefined for a zero budget. Year to date = fiscal periods 1..selected. Cash and trial balance = all posted entries dated on or before the period end.
- **Consequences:** Consistent semantics across the product family. VarianceDesk's float arithmetic was not carried forward.

## ADR-010 — Deterministic synthetic demo data generated in Rust

- **Context:** Development must use synthetic data only, and the dashboard must use real calculations.
- **Decision:** `demo.rs` generates two fictional nonprofits ("(Synthetic Demo)", `is_synthetic = 1`, entry origin `synthetic`) from fixed tables, without randomness, and posts every entry through `ledger::create_and_post`. Loading is explicit (button), idempotent, and transactional per organization.
- **Consequences:** Figures are reproducible, so tests assert exact hand-derived values. Demo data shares the production code path, so it also exercises the integrity rules. There is no "remove demo data" action yet.

## ADR-011 — Single connection behind a mutex

- **Context:** One local user; SQLite.
- **Decision:** `AppState` holds one `Mutex<Connection>`; commands are synchronous.
- **Consequences:** Simple and correct for Sprint 001. Long-running imports in future sprints may need a dedicated worker connection or async commands.

## ADR-012 — Schema-level guards that do not depend on connection settings

- **Context:** The Sprint 001 review showed that `INSERT OR REPLACE` deleted posted rows without firing DELETE triggers, and that organization isolation relied on `PRAGMA foreign_keys`, which is per connection and off by default in SQLite.
- **Decision:** Migration 0003 adds BEFORE INSERT guards that refuse an existing primary key or natural key on every protected table (so REPLACE never reaches its delete step), same-organization triggers that duplicate the composite foreign keys, and delete guards for referenced rows. FinanceCore's own connections additionally enable `recursive_triggers`. The integrity rules hold for any writer using the SQLite library, whatever its pragmas.
- **Consequences:** 78 triggers after 0003 (98 after 0004, ADR-018); trigger logic must stay in sync with Rust validation (both are tested, including from a connection with protections off). A person who can open the file can still drop triggers; that requires tamper evidence (not implemented; see limitations).

## ADR-013 — 128-bit aggregates and a per-line ceiling

- **Context:** A per-transaction limit does not bound a sum: enough maximum-size lines overflow `i64` in SQLite `sum()` (an error) or in Rust.
- **Decision:** Journal and budget lines are limited to ±10^15 minor units (USD 10 trillion), enforced in Rust and by triggers. `Money` holds `i128` internally; it is narrowed to `i64` only for storage (`to_storage_minor`, an error if out of range). Dashboard sums are computed in SQL as two exact integer sums (`x / 10^9` and `x % 10^9`) and recombined in `i128`, so no partial sum can overflow before roughly 9.2 × 10^27 minor units.
- **Consequences:** Totals are exact for any realistic ledger. Amounts above 10^15 minor units in one line must be split; that is a documented product limit.

## ADR-014 — Audit events written in the same statement or transaction as the change

- **Context:** Audit events were written by Rust after the change; a failure between the two left a change without its audit record.
- **Decision:** Posting, reversal posting, period transitions, budget transitions and draft deletion write their audit event from AFTER triggers, so the change and the record succeed or fail together. Settings changes and migrations write theirs inside the same transaction. Ledger, period and budget APIs take `&rusqlite::Transaction`, so calling them outside a transaction does not compile.
- **Consequences:** Rolling back the change rolls back the record and vice versa (tested by injecting an audit failure). Trigger-written events carry the actor stored on the row (`posted_by`, `status_changed_by`); draft deletion records `system` because a DELETE carries no actor.

## ADR-015 — Explicit period and budget lifecycles

- **Context:** Period status and budget status could be changed freely, including reopening periods and editing adopted budgets.
- **Decision:** Fiscal periods: open → closed → locked; closed → open only with a reason; locked is permanent; every transition requires `status_changed_at/by/reason` and is audited. Closing is refused while drafts exist in the period. Budget versions: draft → adopted → archived, lines editable only while draft.
- **Consequences:** Historical reports for closed and locked periods cannot change. Reopening is possible but always attributed and audited. No UI for these transitions yet (Rust API only).

## ADR-016 — One transaction for all pending migrations, with a verified backup

- **Context:** Migrations ran in separate transactions with a separate audit write, and the backup was not checked.
- **Decision:** All pending migrations and the `database.migrated` audit event run in one transaction. Before it starts, the existing database is copied with `VACUUM INTO` to a millisecond-stamped, collision-suffixed file, and the copy is verified (`integrity_check`, `foreign_key_check`, schema version, row counts of the protected tables). Migration 0003 begins with a preflight that aborts the upgrade if existing data violates the new rules. A failure leaves the database at its previous version and is shown in the window with the backup's path.
- **Consequences:** An upgrade either completes or changes nothing. Upgrades are tested against a committed database written by v0.1.0 (`tests/fixtures/v0.1.0-demo.sqlite3`).

## ADR-017 — Unassigned rows and reconciliation in breakdowns

- **Context:** Department and fund tables omitted activity without a department or fund, so they did not add up to organization totals.
- **Decision:** Breakdowns include an "Unassigned" row (code `null`) when it is non-zero, and `dashboard::reconcile` verifies that departments (actual and budget), funds, accounts and the monthly trend each sum exactly to the organization totals; a mismatch is returned as an `integrity` error instead of figures.
- **Consequences:** Every breakdown reconciles by construction and by check. The frontend renders `null` codes as Unassigned.

## ADR-018 — Final-review hardening (migration 0004)

- **Context:** The final review of migration 0003 found three gaps. (R1) Unique-index conflicts that `REPLACE` resolves by deleting a row were guarded for primary and natural keys but not for the partial unique index on adopted budgets: `UPDATE OR REPLACE` adopting a second version deleted the adopted one and orphaned its lines. (R2) The id ceiling ran in BEFORE INSERT, where an automatically assigned id is not yet known. (R3) Posting and status-change timestamps came from the writer and were copied into the audit trail unchecked.
- **Decision:** Migration 0004, not an edit to 0003, because 0003 may already be applied to databases and its checksum is recorded. It adds: a guard that refuses adopting a budget while another version of the same year is adopted; a guard on the budget-line cell index; AFTER INSERT id-ceiling checks on all 15 protected tables; and checks that `posted_at`, period `status_changed_at`/`locked_at` and budget `status_changed_at` are UTC timestamps in FinanceCore's format (`YYYY-MM-DDTHH:MM:SS.SSSZ`) within five minutes of the database clock.
- **Consequences:** Every unique index on a protected table is now either covered by a guard or, where a collision would hit a posted or adopted row, refused by an earlier rule. Audit times for these events follow the machine clock; someone who changes the system clock can still choose them, which is recorded as a limitation. Writers must use the database clock (`db::now`), as the Rust APIs already did.
