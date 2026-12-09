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

## ADR-004 — Money as i64 minor units; decimals only for ratios

- **Context:** Binary floating point is forbidden for money.
- **Decision:** `Money { minor: i64, currency }`. Checked add/sub/neg/abs. Exact parsing (excess precision is rejected, not rounded). `rust_decimal` is used only for multiplication by rates and for percentages, always followed by an explicit `RoundingPolicy` (default `HalfAwayFromZero`; `HalfEven` available). Allocation uses the largest-remainder method so parts always sum to the whole. Currency minor units come from a reviewed table (USD, CAD, EUR, GBP, AUD, CHF = 2; JPY = 0).
- **Consequences:** Range ±92 quadrillion USD, adequate for the target market. Supporting a new currency is a code change.

## ADR-005 — Money crosses IPC as decimal strings

- **Context:** JavaScript numbers lose precision above 2^53 and cannot represent most decimal fractions.
- **Decision:** `Money` serializes to `{"amount": "-1234.50", "currency": "USD"}`. The frontend formats these strings without converting them to `number`; ESLint forbids `parseFloat`. Whole-unit display rounding is done on the string, half away from zero.
- **Consequences:** Exact display of any stored value. Frontend arithmetic on money is intentionally unavailable; calculations belong in Rust.

## ADR-006 — Embedded, checksummed SQL migrations with pre-upgrade backups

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
