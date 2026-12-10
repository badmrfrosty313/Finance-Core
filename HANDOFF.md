# HANDOFF — Sprint 001: Foundation, with Sprint 001.1: Financial integrity hardening

- **Date:** 2026-12-09
- **Author:** Claude (implementation)
- **Next reader:** Kyle (product owner), for the merge decision. Gemini and ChatGPT have withdrawn; Claude did the final review (§12).
- **Version:** 0.1.1. Sprint 001.1 is summarized in §11 and Claude's final review in §12; sections 1–10 describe Sprint 001 and were updated only where Sprint 001.1 changed the facts.
- **Branch:** `sprint/001-foundation`, based on `main` at `365e65e` (Initial commit). Remote `origin` = `https://github.com/badmrfrosty313/Finance-Core.git`, unchanged.

## 1. Summary

Sprint 001 delivers the foundation: a Tauri 2 desktop app with a React/TypeScript shell, a Rust backend with an exact-money module, a SQLite schema whose integrity rules are enforced by the database, two synthetic nonprofit organizations, and a dashboard calculated entirely from posted ledger data. **No financial module is implemented**; all six are labeled "Planned" in the interface.

Definition-of-done status:

| Criterion | Status | Evidence |
| --- | --- | --- |
| Desktop app launches locally | Done | Release build launched and operated; VALIDATION.md "Launch check" |
| Shell and navigation function | Done | `App.test.tsx`, `Sidebar.test.tsx`; manual launch check |
| SQLite initializes | Done | `database_initializes_with_all_tables_and_foreign_keys` |
| Synthetic organization loads | Done | `demo_load_is_idempotent_and_clearly_synthetic`, `every_synthetic_entry_is_posted_and_balanced` |
| Dashboard shows calculated information | Done | `dashboard_matches_independently_derived_figures` (hand-derived values in VALIDATION.md) |
| Financial calculation tests pass | Done | 14 `money.rs` tests + `money.test.ts` |
| Database integrity tests pass | Done | 18 integration tests |
| Documentation exists | Done | 9 documents listed in README |
| Handoff sufficient for independent review | This file | |

## 2. Completed work

- **Tooling:** npm with committed `package-lock.json` (`npm ci` reproducible); Cargo with committed `Cargo.lock`; TypeScript 6.0 strict (+ `noUncheckedIndexedAccess`, `exactOptionalPropertyTypes`); ESLint 10 flat config with type-aware `strictTypeChecked`, React Hooks rules, and a `parseFloat` ban; Prettier; rustfmt; clippy `-D warnings`; Vitest + Testing Library (jsdom); `.gitignore` that blocks databases, spreadsheets, CSVs outside `fixtures/`, `.env`, and keys; `.gitattributes` forcing LF; `.env.example`; `.nvmrc`; GitHub Actions CI on `windows-latest` (frontend and backend jobs).
- **Backend (`src-tauri/src`):** `money`, `db`, `ledger`, `dashboard`, `demo`, `audit`, `settings`, `reference`, `commands`, `error`. See ARCHITECTURE.md.
- **Schema:** migrations `0001_core_schema.sql` (17 tables incl. `schema_migrations`) and `0002_ledger_integrity.sql` (12 triggers).
- **Frontend (`src`):** shell (Sidebar, TopBar), Dashboard, Import Center (history + planned sources), Audit Activity (with action filter), Settings (theme, demo data, privacy statement, about/schema version), Module placeholder pages; design tokens for light and dark themes.
- **Demo data:** "Harborlight Community Services (Synthetic Demo)" (FY Jul–Jun, FY2026) and "Lakeview Family Resource Center (Synthetic Demo)" (calendar FY2026, 45% scale). 20 accounts, 5 departments, 3 funds (1 unrestricted, 2 donor-restricted), 3 projects, 6 vendors, 175 posted entries per organization, adopted budgets.
- **Predecessor review:** LedgerBridge and Variance-Desk were read (not modified). Both are Python; no code was reused. Conventions carried forward are listed in PROJECT.md.

## 3. Architectural decisions

Recorded as ADR-001 to ADR-011 in DECISIONS.md. The most consequential:

1. Money is `i64` minor units; `rust_decimal` only for rates/percentages with an explicit rounding policy (ADR-004). Money crosses IPC as decimal strings (ADR-005).
2. Organization isolation via composite foreign keys `(organization_id, id)` (ADR-002).
3. Posting rules enforced by SQLite triggers as well as Rust (ADR-003).
4. Hand-written migration runner with checksums and pre-upgrade `VACUUM INTO` backups (ADR-006).
5. Deny-by-default Tauri commands via app manifest; no plugins (ADR-007).
6. No UI/router/chart/state libraries (ADR-008).

## 4. Dependencies introduced

Runtime (frontend): `react` 19.3.1, `react-dom` 19.3.1, `@tauri-apps/api` 2.13.0.
Runtime (Rust): `tauri` 2.13, `serde` 1.0, `serde_json` 1.0, `rusqlite` 0.43 (`bundled`), `rust_decimal` 1.43, `thiserror` 2.0, `sha2` 0.11 (added in §13; already in the tree through Tauri). Build: `tauri-build` 2.8. Dev: `tempfile` 3.27.
Dev (frontend): `@tauri-apps/cli`, `vite` 8.4, `@vitejs/plugin-react` 6.3, `typescript` 6.0.3, `vitest` 5.1, `jsdom` 31, `@testing-library/{react,dom,jest-dom,user-event}`, `eslint` 10, `@eslint/js`, `typescript-eslint` 8.75, `eslint-plugin-react-hooks`, `eslint-plugin-react-refresh`, `globals`, `prettier` 3.10, `@types/{react,react-dom,node}`.
All versions are pinned exactly in `package.json`.

## 5. Test results (Sprint 001, executed 2026-12-09)

Superseded by the Sprint 001.1 run in §11 and VALIDATION.md.

| Check | Result |
| --- | --- |
| `npm run format:check` | Pass |
| `npm run lint` | Pass (0 problems) |
| `npm run typecheck` | Pass |
| `npm test` | Pass — 21 tests in 4 files |
| `cargo fmt --check` | Pass |
| `cargo clippy --all-targets -D warnings` | Pass |
| `cargo test` | Pass — 20 unit + 18 integration |
| `npx tauri build --no-bundle` | Pass (4.4 MB executable) |
| Launch of release executable | Pass — dashboard figures matched hand derivation; see VALIDATION.md |
| `npm run app:build` (installers) | Not run |
| GitHub Actions | Not run yet (requires push) |

## 6. Known issues and limitations

1. **Database not encrypted** at rest; backups (`*.pre-v*.bak`) sit beside it, also unencrypted.
2. **No authentication or roles.** Audit actor is always `local-user` (or `system`). No segregation of duties.
3. Integrity and audit immutability rely on triggers. Someone with file access can still drop triggers and alter data, but since §13 that is detected (hash-chained audit trail, content seals). Rewriting history *and* recomputing the whole chain is caught only by a checkpoint recorded outside the database; events or postings written by another program are labelled but their content cannot be checked.
4. **File import not implemented.** Provenance tables exist but are unused.
5. No journal-entry browser, no manual entry UI, no reversing-entry UI, no period close/lock or budget adopt UI (Rust APIs `periods::{close, reopen, lock}` and `budget::{adopt, archive}` exist and are tested).
6. Multi-currency is rejected, not supported. Only seven currencies are recognized.
7. No way to delete demo data from the UI. (Organizations cannot be deleted at all yet; audit events reference them.)
8. CSP permits `style-src 'unsafe-inline'` for bar widths.
9. Release builds are unsigned. NSIS install/uninstall was exercised in Sprint 001.1; a per-machine MSI install was not (administrator rights).
10. The frontend tests mock the backend; there is no automated end-to-end test of the packaged app.
11. Audit trail records one event per posted demo entry (352 events after loading demo data: 350 postings + 2 organization loads). The Audit view shows the latest 500 with an action filter; no pagination.
12. CI passed on PR #1 for Sprint 001; action versions (`actions/checkout@v4`, `setup-node@v4`, `dtolnay/rust-toolchain@stable`, `Swatinem/rust-cache@v2`) were not re-verified against the latest releases.
13. Session note: the work was done in a fresh clone because the user's local clone must stay untouched until they pull. Windows path-length limits mattered: clone into a short path if `git clone` fails with "Filename too long", or enable `core.longpaths`.

## 7. Outstanding tasks

- PR #1 is open and has passed the final review (§12). Merging is the product owner's decision.
- Choose a license.
- Decide on code signing.
- Everything in ROADMAP.md Sprint 002 onward.

## 8. Recommended next task (Sprint 002)

**Import pipeline for general-ledger detail (CSV first), with lineage and preview.** It unlocks every module, exercises the provenance schema that currently has no writer, and lets real (still synthetic) files drive the dashboard. Suggested acceptance:

1. File picker through a narrowly scoped `dialog` capability (new ADR) or drag-and-drop; file read in Rust with a size limit.
2. Store `imported_files` (SHA-256 dedupe) → `import_batches` → `source_rows` (raw JSON, immutable).
3. Validate headers, dates, exact decimal amounts (reuse `Money::parse`), account/department/fund codes; report row-level errors; guard against CSV formula injection on any re-export.
4. Preview, then explicit confirmation creates **draft** entries (`origin = imported`, `source_row_id` set); posting goes through `ledger::post`.
5. Journal entry list and detail views showing lineage to source rows.
6. Synthetic fixture files under `src-tauri/tests/fixtures/`; integration tests for rejection paths.

## 9. Guidance for the reviewer

Please verify independently rather than trusting this file:

1. `npm ci && npm run check` and record the actual output.
2. Re-derive at least one dashboard figure in VALIDATION.md from `demo.rs`.
3. Try to break the ledger directly in SQLite (e.g. with the `sqlite3` CLI against a copy of the database): post an unbalanced entry, edit a posted line, reference another organization's account, delete an audit event. Each should fail.
4. Check `money.rs` for any path that rounds without an explicit policy, and `src/` for any arithmetic on monetary values.
5. Review `capabilities/default.json`, `build.rs`, and the CSP in `tauri.conf.json`.
6. Confirm the UI labels every unimplemented module as Planned and that no figure is hard-coded.

Record findings below.

## 10. Review findings

Sprint 001 adversarial review (Claude, 2026-12-09), corroborated by ChatGPT: ten findings F1–F10, plus two from ChatGPT (strict Gregorian dates; unassigned activity in breakdowns). All twelve are resolved in Sprint 001.1; see §11.

## 11. Sprint 001.1 — financial integrity hardening (0.1.1)

Authorized by the product owner after the review in §10: "You have approval to make the necessary accounting integrity, security, and architectural corrections." Decisions: ADR-012 to ADR-017. Evidence: VALIDATION.md "Sprint 001.1 run".

### Resolution by finding

| # | Finding | Resolution | Regression tests |
| --- | --- | --- | --- |
| F1 | `INSERT OR REPLACE` / `UPDATE OR REPLACE` deleted posted rows, audit events and source rows without firing delete triggers | Insert guards on every protected table refuse an existing id or natural key, so REPLACE never reaches its delete step; update guards keep ids and ownership fixed; `recursive_triggers` on for FinanceCore connections | `f1_*` (5) |
| F2 | Base currency, account type/cash flag, codes, fund restriction, period dates and period status could change after posting | Frozen once used (update guards). Period lifecycle open → closed → locked, reopen only with a reason, every transition attributed (`status_changed_at/by/reason`) and audited by trigger; no close while drafts exist; periods cannot overlap | `f2_*` (4) |
| F3 | No amount ceiling; sums could overflow `i64` | ±10^15 minor units per journal/budget line (Rust and triggers); `Money` is `i128` in memory; dashboard sums split into two exact SQL sums recombined in `i128` (tested past 2^63) | `f3_*` (3) |
| F4 | Writes and their audit records were separate (ledger, settings, migrations) | Posting, period/budget transitions and draft deletion audited by triggers in the same statement; settings and migrations in the same transaction; ledger APIs require `&Transaction` | `f4_*` (2), with injected audit failures |
| F5 | Entry numbers from `count + 1` could collide after a draft deletion | Forward-only `journal_entry_sequences` per organization, seeded on upgrade from existing numbers | `f5_*` |
| F6 | Budget currency checked on insert only; budget lines could use another year's period; adopted budgets editable | Currency and ceiling on insert and update; period must be in the version's fiscal year; versions draft → adopted → archived, lines editable only while draft | `f6_budget_rules` |
| F7 | Source rows and import records could be deleted | Imported files, batches and source rows undeletable and unreplaceable; batch lifecycle enforced; imported/normalized entries must name their batch, line source rows must belong to it | `f7_*` |
| F8 | Reversals were not checked | A reversal must reference a posted entry of the same organization, mirror its lines exactly (debits ↔ credits), and an entry can be reversed once (unique index) | `f8_*` |
| F9 | Backups unverified, names could collide, partial upgrades possible, startup failure crashed the app | One transaction for all pending migrations and their audit event; preflight refuses data violating new rules; backup verified (integrity, foreign keys, version, row counts) and named with ms + suffix; startup errors shown in the window with the backup path; upgrade tested from a real v0.1.0 database | `f9_*` (4), `db.rs` unit tests |
| F10 | Ids above 2^53 lose precision in JavaScript; failed settings saves were silent | Database and commands refuse ids ≥ 2^53 − 1; frontend `parseId` never rounds; failed saves restore the previous value and show a dismissible alert | `f10_*`, `ids.test.ts`, `App.test.tsx` |
| C1 | (ChatGPT) Strict Gregorian date validation | `calendar.rs` (leap years, month lengths, 1900–9999) in Rust; `date(x) IS x` plus year floor in triggers | `gregorian_dates_are_enforced_by_api_and_database` |
| C2 | (ChatGPT) Department and fund reports omitted unassigned activity | "Unassigned" rows; `dashboard::reconcile` returns an `integrity` error unless departments, funds, accounts and trend sum exactly to totals | `department_and_fund_breakdowns_include_unassigned_activity_and_reconcile`, `DashboardView.test.tsx` |
| V1 | (found while verifying) Organization isolation relied on `PRAGMA foreign_keys`; a writer with it off could attach org B's line to org A's account, or delete referenced rows | Same-organization triggers on entries, lines, budget lines, import rows/batches and projects; delete guards on referenced rows | `isolation_holds_for_a_writer_with_foreign_keys_off` |

Also: Dependabot (npm, cargo, GitHub Actions; weekly) and a dependency-audit workflow (`npm audit --audit-level=moderate`, `cargo audit`) on every PR and weekly; Dependabot security alerts enabled on the repository (API returned 204). The synthetic v0.1.0 fixture is committed through a single `.gitignore` exception.

### Results (executed 2026-12-09)

Results for b9d3640 (see §12 for the current figures). Frontend: format, lint, typecheck pass; 27 tests in 5 files pass. Rust: fmt and clippy `-D warnings` pass; 70 tests pass (26 unit, 26 regression, 18 integration). The 21 original review attacks were re-run with protections off: all blocked. `npm audit` 0, `cargo audit` 0 vulnerabilities (1 unmaintained warning). Installers built; NSIS silent install, upgrade of a v0.1.0 database, relaunch persistence, fresh database and silent uninstall all passed; MSI administrative extract passed. Full detail and caveats in VALIDATION.md.

### Remaining limitations (as of b9d3640; current list in §12)

1. **No tamper evidence.** Anyone who can open the file can drop triggers and change anything; audit events can be inserted (forged) by any writer. A hash chain or signed log is not implemented. *(Addressed in §13, ADR-019.)*
2. Database and backups are not encrypted.
3. Draft deletion is audited with actor `system`; import batch transitions are not audited (no importer yet).
4. Period, budget and reversal operations have Rust APIs but no UI.
5. Line ceiling of 10^15 minor units is a product limit; larger amounts must be split.
6. Ledger currency is single-currency per organization; multi-currency is rejected, not supported.
7. The migration checksum detects accidental edits, not malicious ones.
8. Installers are unsigned; the per-machine MSI install was not exercised; the install test ran inside the Claude desktop app's packaged environment (see VALIDATION.md caveat).
9. No license file has been chosen.
10. `cargo audit` reports `chrono` as unmaintained (transitive through Tauri; no fix available upstream yet).

## 12. Final review (Claude, 2026-12-09)

ChatGPT withdrew from the project, so Claude did the final review of b9d3640. Because Claude also wrote the code, the review was adversarial and test-backed: 14 new attacks were run directly against the schema from a connection with `foreign_keys` and `recursive_triggers` off, the Rust command layer was read for panics, unchecked casts and input handling, and every confirmed finding got a regression test shown to fail without its fix.

### Findings

| # | Severity | Finding | Resolution | Test |
| --- | --- | --- | --- | --- |
| R1 | High | `UPDATE OR REPLACE` adopting a second budget for a year made the partial unique index delete the adopted version (no DELETE trigger fires), orphaning its budget lines and changing historical budget reports | Migration 0004 refuses adopting while another version is adopted; budget-line cell collisions are refused too | `r1_replace_cannot_delete_an_adopted_budget_or_a_budget_cell` |
| R2 | Low | The 2^53 − 1 id ceiling was checked BEFORE INSERT, where an automatically assigned id is unknown; after an explicit id just below the ceiling, automatic ids could pass it | AFTER INSERT checks on the stored id, all 15 protected tables | `r2_automatic_ids_cannot_pass_the_javascript_limit` |
| R3 | Medium | `posted_at` and status-change times were writer-supplied and copied into audit events unchecked (e.g. a 2026 posting dated 1999) | Must be UTC in FinanceCore's format and within five minutes of the database clock | `r3_audit_timestamps_must_be_current_and_well_formed` |

Checked and found sound: the reversal mirror check (grouped sums, so duplicated lines are caught); entry-number, period, account and budget-name collisions under `UPDATE OR REPLACE`; second reversals; locked-period reopening; backup verification; command input validation (ids, limits, settings allow-list); no `unwrap`/`expect`/`panic` in non-test code except Tauri's top-level `run`; dashboard split sums (exact for negative values, because SQLite's `/` and `%` truncate toward zero consistently).

Decision: ADR-018. Evidence: VALIDATION.md "Final review run".

### Current results

Rust 73 tests pass (26 unit, 29 regression, 18 integration); frontend 27 pass; fmt, clippy `-D warnings`, lint and typecheck pass; both attack suites fully blocked; installers rebuilt; install → upgrade v0.1.0 to schema 4 → relaunch → uninstall passed.

### Remaining limitations

1. **No tamper evidence.** Anyone with access to the file can drop triggers and change anything; any writer can insert a forged audit event. A hash chain or signed log needs a product decision (it is a security-architecture change). *(Approved and added in §13, ADR-019.)*
2. Database and backups are not encrypted.
3. Audit times follow the machine clock.
4. Draft deletion is audited as `system`; import batch transitions are not audited (no importer yet).
5. Period, budget and reversal operations have Rust APIs but no UI.
6. Line ceiling of 10^15 minor units; one currency per organization.
7. The migration checksum detects accidental edits, not deliberate ones.
8. Installers are unsigned; the per-machine MSI install was not exercised; install tests ran inside the Claude desktop app's packaged environment.
9. No license file. `cargo audit` reports `chrono` as unmaintained (transitive via Tauri).

### Verdict

No known integrity bypass remains for a writer that uses SQLite normally (any pragmas, any conflict clause). The remaining risks need file-level access or are product limits, and all are documented above. Ready for the product owner's merge decision.

### CI fix after the final review

CI on b76a3b9 failed in `f2_period_lifecycle_is_explicit_and_audited` and `r3_audit_timestamps_must_be_current_and_well_formed`: on the faster CI runner, two period transitions (close then reopen, close then lock) happened in the same millisecond, and the database correctly refused the second because each status change needs a new timestamp. This was a real product bug, not a flaky test: two legitimate changes in quick succession were refused. Period and budget transitions now take `db::next_timestamp`, the current time or the previous change's time plus 1 ms, whichever is later. No trigger or assertion was relaxed. Regression test: `back_to_back_lifecycle_changes_get_distinct_ordered_timestamps` (52 back-to-back period transitions plus a budget adopt-and-archive in one transaction), shown to fail without the fix.

## 13. Tamper evidence (approved 2026-12-09)

The product owner approved adding tamper evidence before merge ("Add it now"). Design and limits: ADR-019; layout: ARCHITECTURE.md "Tamper evidence".

**What changed**

- Migration 0005: `audit_chain` (SHA-256 seal per audit event, linked to the previous one), with database-enforced append-only ordering for chain rows and audit events; index on `audit_events(entity_type, entity_id, action)`.
- `db::begin` / `db::commit` wrap every FinanceCore write. `commit` writes content seals for anything posted or adopted, then seals all new audit events, in the same transaction. `begin` and startup seal anything found unsealed as `external` (written by another program).
- Content seals (`content_seal.rs`): SHA-256 of each posted entry and adopted budget version with its lines and the classification they depend on (account code, type, normal balance, cash flag; period; fund restriction; base currency).
- Upgrading seals existing events as `legacy` and existing postings with `sealedAtUpgrade` (the v0.1.0 fixture: 356 legacy events, 352 content seals).
- `AppInfo.auditChain` reports `verified` / `attention` / `broken`; new command `verify_audit_checkpoint` (ten commands). UI: Settings → Audit trail integrity (status, counts, checkpoint, checkpoint check); Audit view badges for events written outside FinanceCore; a banner in every view if the chain is broken.

**What it does not do** — it detects, it does not prevent. Someone with the file who rewrites history and recomputes the entire chain is detected only by a checkpoint recorded elsewhere; deleting the newest events with their seals likewise. Reference-data names and period/budget status are outside content seals. Postings now write two audit events each.

**Rules for future work** — open write transactions only with `db::begin` and finish with `db::commit` (AGENTS.md). Never edit migration 0005 once merged.

### CI fix: cargo audit runner

CI on 1f47220 failed in "cargo audit (RustSec)" before the audit ran: the Windows runner image no longer has `unzip`, which `taiki-e/install-action` needs to install `cargo-audit`. The job now runs on `ubuntu-latest`; it reads only `Cargo.lock`, so the result is the same on any OS. The audit command and its failure rules are unchanged. Locally, `cargo audit` reports 0 vulnerabilities.
