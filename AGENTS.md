# AGENTS.md — Rules for all contributors

These rules apply to every AI contributor (Claude, ChatGPT, Gemini, and any other agent) and to human contributors. When a rule conflicts with a convenience, the rule wins. If a task requires breaking a rule, stop and ask the product owner (Kyle).

## 1. Before you start

1. Read [HANDOFF.md](HANDOFF.md) first, then [ARCHITECTURE.md](ARCHITECTURE.md) and [DECISIONS.md](DECISIONS.md).
2. Inspect the current code; do not rely on documentation alone. If they disagree, the code is the fact and the documentation is a bug to fix.
3. Run the baseline checks (`npm run check`) before changing anything, and note any failures that predate your work.

## 2. Scope and Git

- Work on a branch named for the task (e.g. `sprint/002-import-pipeline`). Never commit directly to `main`.
- **Do not push, merge, tag, release, or change repository settings without the product owner's explicit instruction for that action.**
- Keep changes reviewable. Implement only the agreed scope; propose scope changes before making them.
- Never rewrite published history or force-push shared branches.
- Do not modify the predecessor repositories (LedgerBridge, Variance-Desk).
- Do not overwrite or delete existing work you did not create without confirming.

## 3. Financial correctness (non-negotiable)

- **Never use binary floating point (`f32`, `f64`, JavaScript `number` arithmetic, `parseFloat`) for money.** Use `money::Money` in Rust (integer minor units) and decimal strings across IPC and in the frontend.
- Never silently round, truncate, infer, or discard financial data. Rounding happens only where a `RoundingPolicy` is passed explicitly, and the policy is documented.
- Never combine amounts in different currencies. Operations on mismatched currencies must return an error.
- Use checked arithmetic. Overflow is an error, never a wrap or a float.
- In SQL, use `sum()` on integer columns. Never `total()`, `avg()`, or `-` between sums for money; compute differences in Rust.
- Unbalanced journal entries must never be postable. Posted entries are immutable; corrections are reversing entries.
- Keep organization data isolated: every organization-scoped table has `organization_id`, composite foreign keys, same-organization triggers (do not rely on `PRAGMA foreign_keys`), and every query filters by organization.
- Amounts in a line must stay within ±10^15 minor units; aggregate in `i128` (or the split-sum pattern in `dashboard.rs`), never in a single `i64` SQL `sum()` over unbounded data.
- Financial writes go through APIs that take `&rusqlite::Transaction`, and their audit event must be written in the same transaction (preferably by trigger). Open write transactions with `db::begin` and finish them with `db::commit`, never `conn.transaction()` / `tx.commit()` directly: `commit` seals the audit chain and content seals.
- Preserve original imported data. Distinguish imported, normalized, and derived records (`origin`, `source_row_id`).
- Every dashboard or report figure must be calculated from stored records. Never hard-code a figure that looks calculated.

## 4. Database

- Schema changes are new numbered files in `src-tauri/migrations/` added to `db::MIGRATIONS`. **Never edit a migration that has been committed**; the checksum check will refuse to start.
- Use parameterized SQL only. If a SQL fragment must vary (e.g. a column name), select it from a fixed `match`, never from input.
- New organization-scoped tables follow the conventions in ARCHITECTURE.md (STRICT, `UNIQUE (organization_id, id)`, composite foreign keys).
- Add integration tests for every new integrity rule, including a test that the violation is rejected, and test it from a connection with `foreign_keys` and `recursive_triggers` off (see `bare()` in `tests/hardening.rs`).
- Every protected table needs an insert guard against `INSERT OR REPLACE`, and an update guard for columns history depends on.
- Upgrade tests run against `tests/fixtures/v0.1.0-demo.sqlite3`. Never replace it with non-synthetic data.

## 5. Security and privacy

- Local-first: no telemetry, analytics, crash reporting, auto-update, external AI requests, or mandatory network services.
- Do not add Tauri plugins or capabilities without a decision record. New commands must be added to `build.rs` and explicitly allowed in `capabilities/default.json`.
- Validate all command input in Rust; the frontend is not a trust boundary.
- **Use synthetic data only.** No real organization, person, account number, tax ID, or financial record may appear in code, fixtures, tests, screenshots, logs, or commit messages. Synthetic organizations are named "(Synthetic Demo)" and flagged `is_synthetic`.
- No secrets in the repository. `.env` files are ignored; `.env.example` documents variables without values.

## 6. Code quality

- TypeScript strict mode; no `any`, no non-null assertions to silence errors, no disabled lint rules without a comment explaining why.
- Rust: `cargo fmt`, `cargo clippy -- -D warnings`. No `unwrap()`/`expect()` in non-test code paths that handle user or database data.
- Prefer small, testable modules over premature abstractions. Do not add a dependency when a few lines of code suffice; justify every new dependency in DECISIONS.md.
- The interface uses design tokens only (no hard-coded colors in components) and must remain keyboard-accessible with visible focus.
- Unimplemented features must be labeled "Planned" or "not available" in the interface.

## 7. Testing and reporting

- Add tests with every change: success, rejection, boundary, and regression cases. Financial logic needs tests for negative values, rounding boundaries, large values, and currency mismatch.
- Run `npm run check` before handing off. **Report actual results. Never claim a test passed if it was not executed.** If a check could not run, say so and why.
- Record results in VALIDATION.md when they change.

## 8. Documentation and handoff

- Documentation describes what is implemented, not what is planned, unless clearly labeled as planned.
- Record architectural decisions in DECISIONS.md (context, decision, consequences). Undocumented architectural changes are not allowed.
- Update CHANGELOG.md for user-visible changes.
- Before ending a work session, update HANDOFF.md: completed work, outstanding tasks, decisions, known issues, exact test results, and the recommended next task.

## 9. Review

Reviewers verify claims independently: run the checks, read the diff, and test integrity rules directly against the database where practical. Findings go in HANDOFF.md under "Review findings" with severity and file/line references.
