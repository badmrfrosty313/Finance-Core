# Roadmap

Sprints are proposals until the product owner accepts them. Only Sprint 001 is complete.

## Sprint 001 — Foundation (complete)

Tauri 2 shell, tooling and CI, documentation set, SQLite schema with integrity triggers and migrations, Rust money module, ledger posting rules, synthetic demo organizations, calculated dashboard. See CHANGELOG.md.

## Sprint 002 — Import pipeline and ledger visibility (proposed)

- CSV/XLSX import into `imported_files` → `import_batches` → `source_rows`, with size and row limits, header validation, exact decimal parsing, CSV formula-injection guarding, and duplicate-file detection by hash.
- Preview and explicit confirmation before creating draft entries; mapped entries carry `origin = imported/normalized` and `source_row_id`.
- Journal entry browser and entry detail (read-only), including lineage back to source rows.
- Chart of accounts and reference-data views.
- Frontend e2e smoke test of the packaged app (e.g. WebdriverIO with tauri-driver) in CI.

## Sprint 003 — VarianceDesk module (proposed)

Budget import and versioning, variance drill-down (department → account → entries), commentary, Excel/PDF export. Port of the predecessor VarianceDesk features onto the shared engine.

## Sprint 004 — LedgerBridge module (proposed)

Bank statement import, matching rules, exception queue, independent review, reconciliation reports. Port of the predecessor LedgerBridge workflow.

## Later (unscheduled)

- GrantForge: awards, restricted-fund releases, funder reports.
- TreasuryForge: 13-week cash forecast, scenarios.
- AuditForge: journal-entry testing, anomaly detection, control evidence.
- ClinicalFinance: healthcare analytics.
- Platform: database encryption at rest, user identities and roles, period close workflow, reversing entries UI, multi-currency, signed installers, backup/restore UI.
