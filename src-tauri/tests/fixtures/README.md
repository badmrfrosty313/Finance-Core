# Test fixtures

`v0.1.0-demo.sqlite3` is a database written by FinanceCore 0.1.0 (schema
version 2): the two synthetic demo organizations loaded through the app's own
"Load synthetic demo organizations" action, plus three settings changes. It
contains no real financial or personal data. Every organization is flagged
`is_synthetic = 1` and named "(Synthetic Demo)".

It exists so that upgrades are tested against a real database from an older
version, not one rebuilt by the current code (`tests/hardening.rs`, finding 9).
Tests copy it to a temporary directory; the committed file is never modified.

This is the only database file allowed in Git (see the exception in
`.gitignore`). Do not replace it with anything but synthetic data.
