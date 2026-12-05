-- v0.1.27, budget connector phase 1 (docs/roadmap-budget-connector.md,
-- decisions D2 and D3).
--
-- FORWARD-ONLY. This migration is additive: seven nullable columns on
-- `events` and one new table. It changes no existing value and there is
-- no down migration. A binary older than v0.1.27 refuses to open a
-- database that carries it (exit code 3, see `_tokenscale_meta`).
--
-- Cost of applying it: ALTER TABLE ADD COLUMN on SQLite rewrites no
-- rows, so this runs in milliseconds regardless of table size.
--
-- Historical rows keep NULL in the new columns until the operator runs
-- `tokenscale backfill captures`, which fills them from `events.raw`.
-- That step is deliberately not part of the migration: it rewrites
-- every row that has a stored payload, which on a multi-gigabyte
-- database is minutes of work that should not happen implicitly on
-- open. Databases ingested with `store_raw = false` have nothing to
-- backfill from; `tokenscale scan --rebuild` is the elective path
-- there, as it was for the v0.1.16 parser captures.

-- ----------------------------------------------------------------------------
-- D3: request metadata Claude Code writes beside the usage numbers.
-- ----------------------------------------------------------------------------
ALTER TABLE events ADD COLUMN effort          TEXT;     -- low | medium | high | xhigh | max
ALTER TABLE events ADD COLUMN speed           TEXT;     -- standard | fast (fast is metered, outside a subscription)
ALTER TABLE events ADD COLUMN service_tier    TEXT;     -- message.usage.service_tier
ALTER TABLE events ADD COLUMN requested_model TEXT;     -- what the client asked for, e.g. claude-opus-5-5[1m]
ALTER TABLE events ADD COLUMN thinking_tokens INTEGER;  -- subset of output_tokens
ALTER TABLE events ADD COLUMN is_sidechain    INTEGER;  -- 1 = subagent traffic, 0 = main thread
ALTER TABLE events ADD COLUMN entrypoint      TEXT;     -- cli | claude-vscode | sdk-cli | claude-desktop

-- ----------------------------------------------------------------------------
-- D2: subscription utilization as Claude Code reports it to the status
-- line. One row per (snapshot, window). Written to a JSONL spool by
-- `tokenscale statusline` and ingested from there by scan; nothing
-- writes this table from the status line process itself.
--
-- Utilization is account-wide while each snapshot is one session's view
-- of it on one machine, hence `host` and `session_id` on every row.
-- ----------------------------------------------------------------------------
CREATE TABLE rate_limit_snapshots (
    id                        INTEGER PRIMARY KEY AUTOINCREMENT,
    observed_at               TEXT    NOT NULL,   -- ISO-8601 UTC, when the status line ran
    host                      TEXT    NOT NULL,   -- machine that observed it
    session_id                TEXT    NOT NULL,
    limit_window              TEXT    NOT NULL,   -- five_hour | seven_day | spend_limit
    used_pct                  REAL    NOT NULL,   -- 0 to 100; spend_limit can exceed 100
    resets_at                 TEXT,               -- ISO-8601 UTC

    model                     TEXT,               -- session model id at observation
    cc_version                TEXT,
    project_dir               TEXT,
    fast_mode                 INTEGER,            -- 1 when fast mode was on for the session
    effort                    TEXT,

    -- Claude Code's own client-side figures for the session, kept beside
    -- the percentages so calibration can join on them directly.
    reported_session_cost_usd REAL,               -- list-price estimate, resets on /clear
    session_duration_ms       INTEGER,            -- accumulates across resumes, excludes idle-closed time
    session_api_duration_ms   INTEGER,

    -- Gateway spend limits only (limit_window = 'spend_limit').
    spend_used_usd            REAL,
    spend_limit_usd           REAL,
    spend_period              TEXT                -- daily | weekly | monthly
);

-- Dedupe key for spool re-reads: the same snapshot line ingested twice
-- lands once.
CREATE UNIQUE INDEX rate_limit_snapshots_unique
    ON rate_limit_snapshots (session_id, limit_window, observed_at);

-- Time-ordered reads per window: "latest five_hour reading", burn rate.
CREATE INDEX rate_limit_snapshots_window_time
    ON rate_limit_snapshots (limit_window, observed_at);
