# HANDOFF — Sprint 001: Foundation

- **Date:** 2026-12-09
- **Author:** Claude (implementation)
- **Next reader:** Gemini (independent review), then ChatGPT (architecture) and Kyle (product owner)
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
Runtime (Rust): `tauri` 2.13, `serde` 1.0, `serde_json` 1.0, `rusqlite` 0.43 (`bundled`), `rust_decimal` 1.43, `thiserror` 2.0. Build: `tauri-build` 2.8. Dev: `tempfile` 3.27.
Dev (frontend): `@tauri-apps/cli`, `vite` 8.4, `@vitejs/plugin-react` 6.3, `typescript` 6.0.3, `vitest` 5.1, `jsdom` 31, `@testing-library/{react,dom,jest-dom,user-event}`, `eslint` 10, `@eslint/js`, `typescript-eslint` 8.75, `eslint-plugin-react-hooks`, `eslint-plugin-react-refresh`, `globals`, `prettier` 3.10, `@types/{react,react-dom,node}`.
All versions are pinned exactly in `package.json`.

## 5. Test results (executed 2026-12-09)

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
3. Audit immutability relies on triggers; no hash chaining. Someone with file access can alter data.
4. **File import not implemented.** Provenance tables exist but are unused.
5. No journal-entry browser, no manual entry UI, no reversing-entry UI, no period close UI (closing is enforced by the schema, but nothing in the app closes periods).
6. Multi-currency is rejected, not supported. Only seven currencies are recognized.
7. No way to delete demo data from the UI. (Organizations cannot be deleted at all yet; audit events reference them.)
8. CSP permits `style-src 'unsafe-inline'` for bar widths.
9. Release builds are unsigned; MSI/NSIS packaging not exercised.
10. The frontend tests mock the backend; there is no automated end-to-end test of the packaged app.
11. Audit trail records one event per posted demo entry (352 events after loading demo data: 350 postings + 2 organization loads). The Audit view shows the latest 500 with an action filter; no pagination.
12. CI has not run yet; action versions (`actions/checkout@v4`, `setup-node@v4`, `dtolnay/rust-toolchain@stable`, `Swatinem/rust-cache@v2`) were not re-verified against the latest releases.
13. Session note: the work was done in a fresh clone because the user's local clone must stay untouched until they pull. Windows path-length limits mattered: clone into a short path if `git clone` fails with "Filename too long", or enable `core.longpaths`.

## 7. Outstanding tasks

- Push `sprint/001-foundation` and open a PR (awaiting product owner).
- Confirm CI passes on GitHub.
- Choose a license.
- Exercise `npm run app:build` and decide on code signing.
- Everything in ROADMAP.md Sprint 002 onward.

## 8. Recommended next task (Sprint 002)

**Import pipeline for general-ledger detail (CSV first), with lineage and preview.** It unlocks every module, exercises the provenance schema that currently has no writer, and lets real (still synthetic) files drive the dashboard. Suggested acceptance:

1. File picker through a narrowly scoped `dialog` capability (new ADR) or drag-and-drop; file read in Rust with a size limit.
2. Store `imported_files` (SHA-256 dedupe) → `import_batches` → `source_rows` (raw JSON, immutable).
3. Validate headers, dates, exact decimal amounts (reuse `Money::parse`), account/department/fund codes; report row-level errors; guard against CSV formula injection on any re-export.
4. Preview, then explicit confirmation creates **draft** entries (`origin = imported`, `source_row_id` set); posting goes through `ledger::post`.
5. Journal entry list and detail views showing lineage to source rows.
6. Synthetic fixture files under `src-tauri/tests/fixtures/`; integration tests for rejection paths.

## 9. Guidance for the reviewer (Gemini)

Please verify independently rather than trusting this file:

1. `npm ci && npm run check` and record the actual output.
2. Re-derive at least one dashboard figure in VALIDATION.md from `demo.rs`.
3. Try to break the ledger directly in SQLite (e.g. with the `sqlite3` CLI against a copy of the database): post an unbalanced entry, edit a posted line, reference another organization's account, delete an audit event. Each should fail.
4. Check `money.rs` for any path that rounds without an explicit policy, and `src/` for any arithmetic on monetary values.
5. Review `capabilities/default.json`, `build.rs`, and the CSP in `tauri.conf.json`.
6. Confirm the UI labels every unimplemented module as Planned and that no figure is hard-coded.

Record findings below.

## 10. Review findings

_None yet._
