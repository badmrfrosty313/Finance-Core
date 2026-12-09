# FinanceCore — Project Overview

## Vision

A professional-grade, local-first financial intelligence platform that consolidates financial automation, reconciliation, planning, auditing, forecasting, and reporting into one extensible desktop application. FinanceCore is intended to become a commercially viable product.

## Team

| Contributor | Role |
| --- | --- |
| Kyle | Product owner: priorities, acceptance, releases |
| Claude | Implementation and review |
| ChatGPT | Architecture review (withdrawn 2026-12-09) |
| Gemini | Independent review (withdrawn 2026-12-09) |

As of 2026-12-09, Claude is the only AI contributor. Because Claude both implements and reviews, every review is adversarial and test-backed: each finding gets a regression test that is shown to fail without the fix.

All contributors follow [AGENTS.md](AGENTS.md).

## Planned modules

All modules share one financial engine, database, import infrastructure, reporting system, and audit trail.

| Module | Purpose | Status |
| --- | --- | --- |
| LedgerBridge | Reconciliation and transaction matching | Planned |
| VarianceDesk | Budget-versus-actual analysis and reporting | Planned |
| GrantForge | Grant management and restricted-fund accounting | Planned |
| AuditForge | Auditing, anomaly detection, internal controls | Planned |
| TreasuryForge | Cash-flow forecasting and scenario modeling | Planned |
| ClinicalFinance | Healthcare financial and operational analytics | Planned |

"Planned" means no module-specific functionality exists. The shared foundation each module will use is described in [ARCHITECTURE.md](ARCHITECTURE.md).

## Predecessor projects

Two earlier, independent Python applications by the product owner were reviewed (read-only) in Sprint 001. Neither was modified and no code was copied; FinanceCore is a new Rust/TypeScript codebase.

| Repository | What it is | What FinanceCore carries forward |
| --- | --- | --- |
| [LedgerBridge](https://github.com/badmrfrosty313/LedgerBridge) | Python/SQLite web app: document import → validation → independent review → immutable export → simulated ERP reconciliation; single organization | Integer-cent money with no silent rounding; untrusted-input rules (bounded imports, CSV formula-injection guarding); pre-migration database snapshots; versioned migrations; append-only audit events; "never claim an unrun test passed" |
| [Variance-Desk](https://github.com/badmrfrosty313/Variance-Desk) | Python/Qt desktop app: budget vs actual, forecasts, Excel/PDF reports; uses `float` for money | Favorable-variance sign convention and percent-of-absolute-budget method (now in `dashboard.rs`); separation of calculations from UI. Its float arithmetic was deliberately **not** carried forward. |

Both repositories were accessible. Feature-level ports (LedgerBridge's matching workflow, VarianceDesk's forecasting and report exports) are future sprint work.

## Product principles

1. Correctness before feature count. Financial figures must be exact, reproducible, and traceable to source records.
2. Local-first. No mandatory external service, account, or network connection.
3. Honest software. The interface and documentation never present planned features as working.
4. Every module is independently testable on top of the shared core.
5. Restrained, dense, accessible enterprise design.

## Sprint 001 scope (complete)

Foundation only: repository tooling, CI, documentation, application shell, database schema and migrations, money module, ledger integrity rules, synthetic demo data, and a calculated dashboard. See [CHANGELOG.md](CHANGELOG.md) and [HANDOFF.md](HANDOFF.md).
