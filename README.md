# FinanceCore

FinanceCore is a local-first financial intelligence desktop application for Windows, built with Tauri 2, a Rust backend, SQLite, and a React + TypeScript interface.

> **Status: Sprint 001 (foundation).** The application shell, financial database, exact-money engine, synthetic demonstration data, and a calculated dashboard are implemented. **None of the six financial modules (LedgerBridge, VarianceDesk, GrantForge, AuditForge, TreasuryForge, ClinicalFinance) is implemented yet.** They appear in the interface labeled "Planned". File import is not implemented. See [ROADMAP.md](ROADMAP.md).

## What works today

- Desktop shell with collapsible sidebar, organization and reporting-period selectors, light/dark/system themes, settings, an import center (history only), and an audit activity view.
- SQLite database with versioned, checksummed migrations, created in the Windows app-data folder on first launch.
- A general ledger in which unbalanced, single-line, foreign-currency, out-of-period, or closed-period entries cannot be posted, and posted entries cannot be changed, replaced, or deleted. The database enforces these rules itself, for any connection, including against `INSERT OR REPLACE` and connections with foreign keys off. Reference data that history depends on (base currency, account classification, period dates) is frozen once used. Every posting and period or budget transition writes its audit event in the same statement.
- Tamper evidence: a SHA-256 hash-chained audit trail and content seals on every posted entry and adopted budget, verified at startup, with checkpoints you can record elsewhere.
- Upgrades run in one transaction after a verified backup; a failed upgrade changes nothing and is explained in the window.
- Exact monetary arithmetic in Rust (integer minor units, 128-bit totals, checked operations, explicit rounding, no binary floating point). Each line is limited to 10^15 minor units.
- Two clearly labeled synthetic nonprofit organizations with a year of balanced journal entries and an adopted budget.
- A dashboard whose every figure is calculated from posted ledger lines and budget lines: revenue, expenses, change in net assets, cash, budget variances by department and account, fund activity, monthly trend, and a trial-balance check. Department and fund tables include unassigned activity and are checked to reconcile exactly to the totals.

## Requirements (Windows)

| Tool | Version used in Sprint 001 |
| --- | --- |
| Node.js | 24.x (22.12+ required by Vite 8) |
| npm | 11.x |
| Rust | stable, 1.85+ (developed with 1.100.1), MSVC toolchain |
| Visual Studio Build Tools | "Desktop development with C++" workload |
| Microsoft Edge WebView2 Runtime | Preinstalled on Windows 11 |

Install Rust from <https://rustup.rs> (`rustup-init.exe`, default MSVC host).

## Getting started

```powershell
npm ci                 # install exact frontend dependency versions from package-lock.json
npm run app:dev        # start Vite and the Tauri desktop app (first Rust build takes several minutes)
```

On first launch the dashboard is empty. Choose **Load synthetic demo organizations** (dashboard or Settings) to create the demonstration data.

Build a release executable (no installer):

```powershell
npx tauri build --no-bundle    # output: src-tauri\target\release\financecore.exe
```

`npm run app:build` additionally produces MSI and NSIS installers (not yet exercised; see HANDOFF.md).

## Checks

```powershell
npm run check          # everything below, in order
npm run format:check   # Prettier
npm run lint           # ESLint (type-aware)
npm run typecheck      # TypeScript strict
npm test               # Vitest component and unit tests
npm run rust:fmt       # rustfmt --check
npm run rust:lint      # clippy -D warnings
npm run rust:test      # Rust unit and integration tests
```

Results from the latest run are recorded in [VALIDATION.md](VALIDATION.md).

## Data and privacy

- Data is stored only in a local SQLite file: `%APPDATA%\com.financecore.desktop\financecore.sqlite3` by default. Set `FINANCECORE_DB_PATH` to use another file (see `.env.example`).
- No telemetry, analytics, network requests, accounts, API keys, or AI services.
- The database is **not encrypted** in this version. A person with access to the file can bypass the database's integrity rules, but the changes are detected: the audit trail is hash-chained, every posted entry and adopted budget is sealed, and Settings → Audit trail integrity shows the result and a checkpoint to record outside the computer. See [ARCHITECTURE.md](ARCHITECTURE.md#security-model-and-limitations).
- Never commit real financial data. `.gitignore` blocks database files, spreadsheets, and CSVs outside `fixtures/` folders.

## Repository layout

```
src/                 React + TypeScript frontend
  components/        Sidebar, TopBar, Icon, shared UI primitives
  views/             Dashboard, Import Center, Audit, Settings, Module placeholder
  lib/               API client, DTO types, string-based money formatting, module registry
  styles/            Design tokens and application stylesheet
  test/              Test setup and synthetic fixtures
src-tauri/           Rust backend (Tauri 2)
  src/               money, db, ledger, dashboard, demo, audit, settings, reference, commands
  migrations/        Versioned SQL migrations (embedded at compile time)
  capabilities/      Tauri capability (deny-by-default command allow-list)
  tests/             Rust integration tests
.github/workflows/   CI (Windows)
```

## Documentation

| File | Purpose |
| --- | --- |
| [PROJECT.md](PROJECT.md) | Vision, modules, scope, predecessor repositories |
| [ARCHITECTURE.md](ARCHITECTURE.md) | System design, data model, integrity rules, security |
| [DECISIONS.md](DECISIONS.md) | Architecture decision records |
| [AGENTS.md](AGENTS.md) | Rules for every AI and human contributor |
| [ROADMAP.md](ROADMAP.md) | Sprint plan |
| [VALIDATION.md](VALIDATION.md) | Test commands, results, and hand-checked figures |
| [CHANGELOG.md](CHANGELOG.md) | Release notes |
| [HANDOFF.md](HANDOFF.md) | Current state for the next contributor |

## License

No license has been chosen yet; all rights reserved by the product owner until one is.
