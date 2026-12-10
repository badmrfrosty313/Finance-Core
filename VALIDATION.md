# Validation

How to verify FinanceCore, and the results of the most recent verification run. Results are recorded only for commands that were actually executed.

## Final review run (0.1.1 with migration 0004, 2026-12-09)

Claude's final review of the Sprint 001.1 commit (b9d3640). ChatGPT withdrew from the project, so this is the last review before the product owner's decision. Every command was executed.

| Check | Command | Result |
| --- | --- | --- |
| Final-review attacks | 14 new SQL attacks (`UPDATE/INSERT OR REPLACE` against every unique index, automatic ids at 2^53, backdated timestamps, duplicated reversal lines, locked-period reopen), with `foreign_keys` and `recursive_triggers` **off** | Against 0003: 3 real bypasses (R1–R3, below). After 0004: all blocked. One further "bypass" was a mistake in the probe (closing an empty period, which is allowed) |
| Original review attacks | the 21 Sprint 001 attacks, same conditions | 21 of 21 blocked |
| New regression tests | `r1_…`, `r2_…`, `r3_…` in `tests/hardening.rs` | Shown to **fail** with migration 0004 removed and to pass with it |
| Frontend | `npm run check` (format, lint, typecheck, tests, clippy, Rust tests) | Pass — 27 frontend tests in 5 files |
| Rust tests | `cargo test --locked` | Pass — 26 unit + 29 regression + 18 integration = 73 |
| Rust lint | `cargo clippy --all-targets -- -D warnings`, `cargo fmt` | Pass |
| Installers | `npm run app:build` | Pass — MSI 2.36 MiB, NSIS 1.77 MiB |
| Install, upgrade, relaunch, uninstall | NSIS `/S`; two launches on a copy of the v0.1.0 fixture; `uninstall.exe /S` | Pass — install exit 0; schema 2 → 4 in one transaction (`applied [3, 4]`) with one verified backup; 98 triggers; 350 posted entries; 357 audit events (356 + one `database.migrated`); `integrity_check` ok; second launch changed nothing; uninstall exit 0 and executable removed |
| CI on b9d3640 | GitHub Actions (CI and dependency audit) | Pass — Frontend, Backend, npm audit, cargo audit |

The Sprint 001.1 run below is kept as the record for b9d3640; its test counts predate migration 0004.

### Regression tests for the final-review findings

| Finding | Test |
| --- | --- |
| R1 REPLACE deleted the adopted budget via the partial unique index | `r1_replace_cannot_delete_an_adopted_budget_or_a_budget_cell` |
| R2 automatic ids could pass 2^53 − 1 | `r2_automatic_ids_cannot_pass_the_javascript_limit` |
| R3 audit timestamps were writer-supplied and unchecked | `r3_audit_timestamps_must_be_current_and_well_formed` |

Two existing tests posted with the placeholder timestamp `'now'`. They now use the database clock, so they fail for the reason they test (unbalanced entry, closed period, immutability) and not for a bad timestamp. No assertion was removed or relaxed.

## Sprint 001.1 run (0.1.1, 2026-12-09)

Same environment as below. All commands were executed; results are as recorded.

| Check | Command | Result |
| --- | --- | --- |
| Formatting (frontend) | `npm run format:check` | Pass |
| Lint | `npm run lint` | Pass — 0 problems |
| Type check | `npm run typecheck` | Pass |
| Frontend tests | `npm test` | Pass — 5 files, 27 tests |
| Formatting (Rust) | `cargo fmt --check` | Pass |
| Rust lint | `cargo clippy --locked --all-targets -- -D warnings` | Pass |
| Rust tests | `cargo test --locked` | Pass — 26 unit + 26 regression (`tests/hardening.rs`) + 18 integration = 70 |
| Original review attacks | 21 SQL attacks from the Sprint 001 review, re-run with Python's SQLite 3.50 on a connection with `foreign_keys` and `recursive_triggers` **off** | 21 of 21 blocked (the cross-organization line was bypassed on the first re-run; fixed by the isolation triggers, ADR-012) |
| Dependency audit | `npm audit` / `cargo audit` | 0 vulnerabilities / 0 vulnerabilities, 1 warning (RUSTSEC-2026-0543, `chrono` unmaintained, transitive via Tauri; not a vulnerability) |
| Installers | `npm run app:build` | Pass — `FinanceCore_0.1.1_x64_en-US.msi` 2.36 MiB, `FinanceCore_0.1.1_x64-setup.exe` 1.77 MiB |
| NSIS install | `setup.exe /S` | Pass — exit 0; installed to `%LOCALAPPDATA%\FinanceCore` (financecore.exe + uninstall.exe); per-user uninstall entry "FinanceCore 0.1.1" |
| Upgrade in installed app | launch with `FINANCECORE_DB_PATH` = copy of `tests/fixtures/v0.1.0-demo.sqlite3` | Pass — window "FinanceCore"; schema 2 → 3; verified backup `upgrade.sqlite3.pre-v2-<ms>.bak` (schema 2, integrity ok, 350 entries); 350 posted entries, settings and 356 earlier audit events preserved; one `database.migrated` event naming the backup; `integrity_check` ok, `foreign_key_check` empty |
| Persistence | second launch on the same file | Pass — no further migration or backup; 357 audit events, 350 entries, settings unchanged |
| Fresh database | launch with a new `FINANCECORE_DB_PATH` | Pass — schema 1–3 applied, 78 triggers, no organizations |
| Uninstall | `uninstall.exe /S` | Pass — exit 0; install folder, uninstall entry and Start-menu shortcut removed; the test databases (outside the install folder) were left untouched, as intended |
| MSI | `msiexec /a … /qn` (administrative extract) | Pass — exit 0, `PFiles\FinanceCoreinancecore.exe` extracted. A per-machine MSI install was **not** run (needs administrator rights) |

Caveats: the install test ran from a shell inside the Claude desktop app, which is a packaged (MSIX) Windows app, so Windows may have virtualized some per-user writes. The app was found at its real path and removal was verified there, but a manual install outside that environment is still recommended. Dashboard figures in the installed build were not re-read on screen this time: the window did not come to the front for automation. The figures are covered by `dashboard_matches_independently_derived_figures` and by `f9_upgrading_the_v0_1_0_database_preserves_everything`, which compares the upgraded fixture's figures with v0.1.0's.

### Regression tests per finding (`src-tauri/tests/hardening.rs`)

| Finding | Tests |
| --- | --- |
| F1 REPLACE bypass | `f1_insert_or_replace_cannot_rewrite_a_posted_entry`, `f1_update_or_replace_cannot_delete_a_posted_line`, `f1_audit_events_and_source_rows_cannot_be_replaced`, `f1_reference_data_cannot_be_replaced`, `f1_ids_beyond_javascript_precision_are_refused` |
| F2 mutable reference data / periods | `f2_reference_data_is_frozen_once_used`, `f2_fund_restriction_and_codes_are_frozen_once_used`, `f2_period_lifecycle_is_explicit_and_audited`, `f2_periods_cannot_overlap` |
| F3 amounts and aggregates | `f3_line_amounts_have_a_ceiling_at_every_layer`, `f3_totals_beyond_64_bits_are_exact`, `f3_budget_amounts_have_a_ceiling`; `money.rs` i128 tests |
| F4 atomic audit | `f4_posting_rolls_back_if_its_audit_record_fails`, `f4_settings_and_period_changes_roll_back_with_their_audit_record` |
| F5 entry numbers | `f5_entry_numbers_are_never_reused` |
| F6 budget rules | `f6_budget_rules` |
| F7 provenance | `f7_import_provenance_is_permanent` |
| F8 reversals | `f8_reversals_must_mirror_a_posted_entry_once` |
| F9 migrations / backups | `f9_upgrading_the_v0_1_0_database_preserves_everything`, `f9_a_failed_upgrade_changes_nothing_and_the_backup_restores`, `f9_preflight_refuses_data_that_breaks_the_new_rules`, `f9_backup_verification_detects_a_bad_copy`; `db.rs` unit tests for backup names and pragmas |
| F10 ids / startup / settings UI | `f10_ids_and_startup_failures_are_reported`; `ids.test.ts`; `App.test.tsx` (failed save restores and alerts; startup error shown) |
| ChatGPT: Gregorian dates | `gregorian_dates_are_enforced_by_api_and_database`; `calendar.rs` unit tests |
| ChatGPT: unassigned activity | `department_and_fund_breakdowns_include_unassigned_activity_and_reconcile`; `DashboardView.test.tsx` |
| Found during verification | `isolation_holds_for_a_writer_with_foreign_keys_off` |

## Environment of the recorded run

- Date: 2026-12-09
- Windows 11 Home (10.0.26300), x64
- Node.js 24.18.0, npm 11.19.0
- Rust 1.100.1 (stable, x86_64-pc-windows-msvc), cargo 1.100.1
- Visual Studio 2026 Build Tools (MSVC), WebView2 158

## Commands and results

| Check | Command | Result |
| --- | --- | --- |
| Install | `npm ci` / `npm install` | Pass — 230 packages, lockfile committed |
| Formatting (frontend) | `npm run format:check` | Pass |
| Lint | `npm run lint` | Pass — 0 errors, 0 warnings |
| Type check | `npm run typecheck` | Pass |
| Frontend tests | `npm test` | Pass — 4 files, 21 tests |
| Formatting (Rust) | `cargo fmt --all -- --check` | Pass |
| Rust lint | `cargo clippy --all-targets -- -D warnings` | Pass |
| Rust tests | `cargo test` | Pass — 20 unit + 18 integration = 38 tests |
| Release build | `npx tauri build --no-bundle` | Pass — `financecore.exe` 4.4 MB |
| Launch | `financecore.exe` with a temporary `FINANCECORE_DB_PATH` | Pass — see "Launch check" below |
| Installers | `npm run app:build` (MSI/NSIS) | Not run |
| CI | GitHub Actions `ci.yml` | Not yet run (branch not pushed at time of writing) |

## Launch check (manual, 2026-12-09)

The release executable was started with `FINANCECORE_DB_PATH` pointing at an empty temporary folder and operated by Claude through Windows desktop automation:

1. Window "FinanceCore" opened; the database file was created and migrated (schema v2). The shell rendered in the dark theme (system preference) with "No organizations yet".
2. **Load synthetic demo organizations** created both organizations. The Harborlight dashboard for Jun 2026 showed Revenue YTD $992,575, Expenses YTD $953,955, Change in net assets $38,620, Cash $463,545, "Calculated from 175 posted entries (554 lines)", and Ledger integrity "Balanced" (debits = credits = $3,182,180). These match the hand-derived values below.
3. The theme toggle switched to light; selecting Lakeview Family Resource Center showed calendar-2026 periods and its own figures (Revenue YTD $446,659).
4. TreasuryForge showed "Planned — not yet available". Audit Activity listed settings.updated, demo.organization_loaded, and journal_entry.posted events.
5. Issue found: the default 1440×900 window extended under the taskbar on the test laptop's display (about 1530×860 usable logical pixels), hiding the sidebar's collapse button. Fixed by changing the default size to 1360×780 (minimum 1024×600). The rebuilt executable was relaunched against the same database: the window fit the screen, the collapse button worked, and the saved theme and organization selection persisted across the restart.

## Test coverage map

| Requirement | Tests |
| --- | --- |
| Financial arithmetic | `money.rs`: exact parsing, malformed input, excess precision rejected, negative values, half-away-from-zero and half-even rounding boundaries, i64 limits and overflow, 0.1 + 0.2, one million cent additions, allocation sums, rate multiplication, percentages, currency mismatch; `money.test.ts`: string formatting, whole-unit rounding, values beyond 2^53 |
| Database initialization | `database_initializes_with_all_tables_and_foreign_keys` |
| Database migrations | `migrations_are_idempotent_and_recorded_with_checksums`, `upgrading_an_existing_file_creates_a_backup_first`, `refuses_newer_or_modified_schemas` |
| Organization isolation | `rows_cannot_reference_another_organizations_records`, `dashboard_is_isolated_per_organization` |
| Journal entry balancing | `database_rejects_posting_unbalanced_entries`, `ledger_module_rejects_unbalanced_and_posts_balanced_entries`, `posting_requires_open_period_and_date_inside_period`, `posted_entries_and_their_lines_are_immutable`, `foreign_currency_lines_cannot_be_posted`, `ledger.rs` unit tests |
| Synthetic data integrity | `demo_load_is_idempotent_and_clearly_synthetic`, `every_synthetic_entry_is_posted_and_balanced`, `dashboard_matches_independently_derived_figures` |
| Serialization | `serializes_as_decimal_string`, `dashboard_serializes_money_as_strings` |
| Audit / provenance / settings | `audit_trail_is_append_only`, `original_source_rows_are_immutable`, `settings_are_allow_listed_and_validated` |
| Frontend rendering | `Sidebar.test.tsx`, `DashboardView.test.tsx`, `App.test.tsx` |

## Hand-derived dashboard figures

`dashboard_matches_independently_derived_figures` checks the Harborlight Community Services (Synthetic Demo) dashboard for FY2026 through Jun 2026 against values derived by hand from the generator's definitions in `demo.rs` (not from running the code). Seasonal factors for fiscal months 1–12: 92, 95, 100, 104, 110, 125, 88, 90, 98, 102, 106, 115 (sum 1,225, i.e. 12.25 "base months").

**Revenue (actual)**

| Source | Derivation | Amount |
| --- | --- | ---: |
| Individual contributions | 38,500 × 12.25 | 471,625.00 |
| Program service fees | 4,200 × 12.25 | 51,450.00 |
| Special events | 24,000 × 2 (months 4 and 10) | 48,000.00 |
| Foundation grant | 12,500 × 12 | 150,000.00 |
| Government grant | Σ(21,000 + 250m), m = 1..12 = 252,000 + 250 × 78 | 271,500.00 |
| **Total** | | **992,575.00** |

**Expenses (actual)**

| Source | Derivation | Amount |
| --- | --- | ---: |
| Salaries | (9,500 + 6,000 + 12,500 + 8,000 + 10,000) × 12 | 552,000.00 |
| Benefits | 24% of salaries | 132,480.00 |
| Occupancy | 7,200 × 12 | 86,400.00 |
| Pantry supplies | 5,500 × 12.25 | 67,375.00 |
| Classroom supplies | 1,900 × 12 | 22,800.00 |
| Bookkeeping | 2,400 × 12 | 28,800.00 |
| Audit fieldwork | month 6 | 9,500.00 |
| Technology | 1,850 × 12 | 22,200.00 |
| Insurance | 1,250 × 12 | 15,000.00 |
| Travel | (850 + 600) × 12 | 17,400.00 |
| **Total** | | **953,955.00** |

Change in net assets: 992,575.00 − 953,955.00 = **38,620.00**.

**Budget:** revenue 40,000×12 + 20,000×2 + 12,500×12 + 22,000×12 + 4,000×12 = **982,000.00**; expenses 552,000 + 25% benefits 138,000 + 86,400 + 62,400 + 26,400 + (28,800 + 8,000) + 24,000 + 18,000 + 15,000 = **959,000.00**. Favorable variances: revenue +10,575.00 (+1.1%), expenses +5,045.00 (5,045 ÷ 959,000 = 0.53%).

**Cash at 2026-06-30:** opening 450,000.00 + receipts 968,575.00 (contributions 471,625; fees 51,450; events 48,000; foundation 4 × 37,500; government grant reimbursements for months 1–11 = 231,000 + 250 × 66 = 247,500) − disbursements 955,030.00 (payroll 684,480; travel 17,400; vendor payments = opening payables 22,000 + invoices of months 1–11, 252,075 − 20,925 = 231,150) = **463,545.00**.

**First period (Jul 2025) revenue:** 35,420 + 3,864 + 12,500 + 21,250 = **73,034.00**.

All of these values matched the application's output exactly.

## Manual verification script

1. `npm run app:dev` (or launch the release executable).
2. Dashboard shows "No organizations yet". Click **Load synthetic demo organizations**.
3. Organization selector lists both "(Synthetic Demo)" organizations; a "Synthetic data" badge is shown.
4. Harborlight, period Jun 2026: Revenue YTD $992,575; Expenses YTD $953,955; Change in net assets $38,620; Cash $463,545; Ledger integrity "Balanced".
5. Switch to Lakeview Family Resource Center: figures change; the period list shows calendar 2026.
6. Collapse/expand the sidebar; toggle the theme; restart the app — preferences persist.
7. Open each module in the sidebar: each says "Planned — not yet available".
8. Audit Activity lists `demo.organization_loaded`, `journal_entry.posted`, and `settings.updated` events.

## CI fix (2026-12-09)

| Check | Result |
| --- | --- |
| GitHub Actions on b76a3b9 | Backend failed: 2 tests refused a second period transition in the same millisecond (see HANDOFF.md, "CI fix after the final review") |
| New test `back_to_back_lifecycle_changes_get_distinct_ordered_timestamps` | Fails without the fix, passes with it |
| `cargo fmt`, `cargo clippy --all-targets -D warnings`, `cargo test --locked` | Pass — 26 unit + 30 regression + 18 integration = 74 |

## Tamper evidence (2026-12-09)

Executed on Windows 11, Rust 1.100.1, after adding migration 0005 and content seals (HANDOFF.md §13, ADR-019).

| Check | Result |
| --- | --- |
| `cargo fmt --check`, `cargo clippy --locked --all-targets -D warnings` | Pass |
| `cargo test --locked` | Pass — 26 unit + 13 audit chain + 30 regression + 18 integration = 87 |
| Prettier, ESLint, `tsc` | Pass |
| Vitest | Pass — 30 tests |
| `cargo audit` / `npm audit` | 0 vulnerabilities (1 allowed `cargo audit` warning, unchanged) |
| Mutation: hash comparison in `verify_chain` disabled | `an_edited_event_breaks_the_chain` fails |
| Mutation: digest comparison in `content_seal::verify` disabled | ledger and budget tamper tests fail |
| Tamper scenarios detected (triggers dropped first) | edited, deleted and inserted audit events; edited chain rows; full chain rebuild (via checkpoint only); changed amount, date, account, account code; deleted line; deleted entry; changed adopted budget line |
| Writes by another program | labelled `external` / `changedOutsideFinanceCore`; status `attention` |
| Upgrade of the v0.1.0 fixture | 356 events sealed `legacy`, 350 entries + 2 budgets sealed at upgrade; `verified` |
| Independent verifier (Python, from the ADR description only) | agrees with the app on the upgraded fixture |
| Release app, manual (before content seals were added) | Settings shows Verified and confirms its checkpoint; after editing event #200 in the file, the app opens with "Audit trail tampering detected" naming #200 |
| Final installers | MSI 2.39 MiB, NSIS 1.79 MiB. NSIS silent install exit 0; two launches on a copy of the v0.1.0 fixture: schema 5, `integrity_check` ok, 102 triggers, 356 legacy + 353 app events, 352 content seals, 0 unsealed; independent verifier agrees (head `709:8a4620fc…`); silent uninstall exit 0 |
| Not run | A manual UI pass of ledger-line tampering in the final build (covered by the Rust tests); the independent Python verifier checks the chain, not content seals |

Performance, release build, synthetic ledger of 20,000 posted two-line entries (40,001 audit events):

| Operation | Time |
| --- | --- |
| Full verification (startup, Audit and Settings pages) | 0.52–0.65 s |
| One posting, including sealing | ~60 ms |
| Posting and sealing all 20,000 in one transaction | 29 s |

The speed test found that the first version of the chain-order rule searched the whole audit trail for every seal (quadratic: a 20,000-entry run did not finish) and that per-record verification took 2.5 s; both were fixed before commit (primary-key lookups; one ordered pass over the ledger).

## CI fix: cargo audit runner (2026-12-09)

| Check | Result |
| --- | --- |
| GitHub Actions on 1f47220 | "cargo audit (RustSec)" failed installing the tool (`unzip: command not found` on the Windows runner); the audit did not run |
| Fix | Job moved to `ubuntu-latest`; audit command unchanged |
| Local `cargo audit` | 0 vulnerabilities, 1 allowed warning |
