-- v0.1.30, budget connector: reading sources and freshness
-- (docs/roadmap-budget-connector.md, decisions D13 and D14).
--
-- FORWARD-ONLY. This migration is additive: five columns on
-- `rate_limit_snapshots`, a wider unique index on that table, one new
-- table, and one new index on `events`. It changes no existing value
-- and there is no down migration. A binary older than v0.1.30 refuses
-- to open a database that carries it (exit code 3, see
-- `_tokenscale_meta`).
--
-- Cost of applying it: the ALTER TABLE statements rewrite no rows. The
-- new `events` index is built once, which reads every event row: about
-- a second per few hundred thousand events.

-- ----------------------------------------------------------------------------
-- D13: every reading names its source and when it was last known current.
-- ----------------------------------------------------------------------------
ALTER TABLE rate_limit_snapshots ADD COLUMN source    TEXT NOT NULL DEFAULT 'statusline'; -- statusline | usage_report
-- NULL means unknown. Rows written before v0.1.30 keep NULL: the status
-- line stamped them when it redrew, not when the session last heard
-- from the API, so their age cannot be recovered. Burn rates ignore
-- rows with NULL here.
ALTER TABLE rate_limit_snapshots ADD COLUMN fresh_at  TEXT;               -- ISO-8601 UTC

-- ----------------------------------------------------------------------------
-- D14: what the usage report carries beyond the status line.
-- ----------------------------------------------------------------------------
ALTER TABLE rate_limit_snapshots ADD COLUMN scope     TEXT;               -- e.g. model display name for seven_day_model
ALTER TABLE rate_limit_snapshots ADD COLUMN is_active INTEGER;            -- 1 when Claude Code marks this limit as the binding one
ALTER TABLE rate_limit_snapshots ADD COLUMN severity  TEXT;               -- Claude Code's own word, e.g. normal

-- A window is now (limit_window, scope): one report can carry several
-- scoped weekly limits at the same instant.
DROP INDEX rate_limit_snapshots_unique;
CREATE UNIQUE INDEX rate_limit_snapshots_unique
    ON rate_limit_snapshots (session_id, limit_window, COALESCE(scope, ''), observed_at);

-- The usage report as Claude Code printed it, kept so a format change
-- can be re-read later. One row per report whose values differed from
-- the one before. The report is marked experimental upstream.
CREATE TABLE usage_report_captures (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    observed_at TEXT    NOT NULL,   -- ISO-8601 UTC, when the report was read
    host        TEXT    NOT NULL,
    cc_version  TEXT,
    report_json TEXT    NOT NULL    -- the usage_report object, verbatim
);
CREATE UNIQUE INDEX usage_report_captures_unique
    ON usage_report_captures (host, observed_at);

-- ----------------------------------------------------------------------------
-- Usage by session over a recent period (usage_summary group_by=session,
-- session_cost with hours/since) reads events by session and time.
-- ----------------------------------------------------------------------------
CREATE INDEX events_session_occurred_at_idx ON events (session_id, occurred_at);
