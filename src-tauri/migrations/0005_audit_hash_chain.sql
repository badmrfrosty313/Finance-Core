-- FinanceCore migration 0005: tamper-evident audit trail (Sprint 001.1, ADR-019).
--
-- Every audit event is sealed by a row in audit_chain:
--
--   hash = SHA-256("FinanceCore audit chain v1" || length-prefixed fields of the
--          event || provenance || prev_hash)
--
-- where prev_hash is the hash of the previous sealed event (64 zeros for the
-- first). Changing, deleting or inserting any sealed event, or any chain row,
-- breaks every later hash. SQLite has no SHA-256 function, so FinanceCore's Rust
-- code computes and verifies the hashes (audit::seal, audit::verify_chain);
-- this migration makes the database enforce everything it can without hashing:
--
--   * chain rows are append-only and are added in event order, each pointing at
--     the hash of the previous chain row;
--   * audit events can only be appended with increasing ids, so the event order
--     the chain covers can never be back-filled.
--
-- provenance records who wrote the event:
--   app      written by FinanceCore and sealed in the same transaction;
--   legacy   existed before this migration (sealed during the upgrade);
--   external found unsealed at the start of a FinanceCore transaction, i.e.
--            written by another program; sealed so it is labelled permanently.
--
-- Hashes are computed in Rust after this migration runs, inside the same
-- upgrade transaction (db::migrate_with).

CREATE TABLE audit_chain (
    event_id   INTEGER PRIMARY KEY REFERENCES audit_events (id),
    provenance TEXT NOT NULL CHECK (provenance IN ('app', 'legacy', 'external')),
    prev_hash  TEXT NOT NULL CHECK (length(prev_hash) = 64 AND prev_hash NOT GLOB '*[^0-9a-f]*'),
    hash       TEXT NOT NULL CHECK (length(hash) = 64 AND hash NOT GLOB '*[^0-9a-f]*')
) STRICT;

-- The next chain row must seal the oldest unsealed event and link to the
-- current head. This also makes INSERT OR REPLACE of an existing row fail.
-- Because events are appended in id order (below) and sealed in that order,
-- the oldest unsealed event is the first one after the chain head: both
-- lookups use primary keys, so sealing stays fast however long the trail is.
CREATE TRIGGER trg_audit_chain_append_only BEFORE INSERT ON audit_chain
BEGIN
    SELECT RAISE(ABORT, 'audit chain rows must seal the oldest unsealed audit event')
    WHERE NEW.event_id IS NOT (
        SELECT min(e.id) FROM audit_events e
        WHERE e.id > ifnull((SELECT max(event_id) FROM audit_chain), -9223372036854775808));
    SELECT RAISE(ABORT, 'audit chain rows must link to the current chain head')
    WHERE NEW.prev_hash IS NOT ifnull(
        (SELECT hash FROM audit_chain ORDER BY event_id DESC LIMIT 1),
        '0000000000000000000000000000000000000000000000000000000000000000');
END;

CREATE TRIGGER trg_audit_chain_no_update BEFORE UPDATE ON audit_chain
BEGIN
    SELECT RAISE(ABORT, 'the audit chain is append-only');
END;

CREATE TRIGGER trg_audit_chain_no_delete BEFORE DELETE ON audit_chain
BEGIN
    SELECT RAISE(ABORT, 'the audit chain is append-only');
END;

-- Audit events are appended in id order; an event cannot be slipped in below
-- the newest one.
CREATE TRIGGER trg_audit_events_append_in_order AFTER INSERT ON audit_events
WHEN NEW.id < (SELECT max(id) FROM audit_events)
BEGIN
    SELECT RAISE(ABORT, 'audit events can only be appended after the newest event');
END;

-- Content seals (content_seal.rs) look up the seal event of each posted entry
-- and adopted budget by entity.
CREATE INDEX idx_audit_events_entity ON audit_events (entity_type, entity_id, action);
