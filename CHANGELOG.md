# Changelog

All notable changes are recorded here. Format based on Keep a Changelog; versions follow Semantic Versioning.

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
