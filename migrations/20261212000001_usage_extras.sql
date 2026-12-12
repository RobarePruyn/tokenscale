-- v0.1.31, usage schema and ingest correctness
-- (docs/roadmap-usage-schema-cost-energy.md, decisions D15, D17, D20, D23).
--
-- FORWARD-ONLY. This migration is additive: nullable columns on
-- `events`, `tool_uses` and `tool_results`, one defaulted column on
-- `tool_results`, and one index. It changes no existing value and there
-- is no down migration. A binary older than v0.1.31 refuses to open a
-- database that carries it (exit code 3). Back up first if you may need
-- to go back.
--
-- Cost of applying it: ALTER TABLE ADD COLUMN on SQLite rewrites no
-- rows; the one new index is built over `tool_uses` (about a second on a
-- table of 150,000 rows).
--
-- Historical rows keep NULL in the new `events` columns until the
-- operator runs `tokenscale backfill captures`, which since v0.1.31 also
-- fills them from `events.raw` and applies the D17 cache-write rule.
-- `tool_uses.request_id` cannot come from `events.raw` (the event row
-- keeps one line per request); `tokenscale scan --rescan` fills it from
-- transcripts still on disk, and corrects partial output counts (D16) in
-- the same pass. Rows whose transcript is gone stay NULL.

-- ----------------------------------------------------------------------------
-- D15: usage-object fields, captured verbatim.
-- ----------------------------------------------------------------------------
ALTER TABLE events ADD COLUMN inference_geo        TEXT;     -- global | us | not_available | '' ; NULL = key absent
ALTER TABLE events ADD COLUMN web_search_requests  INTEGER;  -- usage.server_tool_use.web_search_requests
ALTER TABLE events ADD COLUMN web_fetch_requests   INTEGER;  -- usage.server_tool_use.web_fetch_requests
ALTER TABLE events ADD COLUMN iteration_count      INTEGER;  -- length of usage.iterations; NULL when absent or null
ALTER TABLE events ADD COLUMN usage_reconciliation TEXT;     -- D17 flags, comma-separated; NULL = consistent
ALTER TABLE events ADD COLUMN iterations_json      TEXT;     -- usage.iterations, only when more than one or flagged
ALTER TABLE events ADD COLUMN fallback_credit_json TEXT;     -- usage.fallback_credit as JSON text ('null' included); not interpreted

-- ----------------------------------------------------------------------------
-- D20: the request a tool call belongs to. parent_event_uuid matches an
-- events.uuid for only about a quarter of tool calls, because Claude Code
-- writes one line per content block and the event row keeps one line.
-- ----------------------------------------------------------------------------
ALTER TABLE tool_uses ADD COLUMN request_id TEXT;
CREATE INDEX tool_uses_source_request_id_idx ON tool_uses (source, request_id);

-- ----------------------------------------------------------------------------
-- D23: tool result content, going forward. Results of Bash calls (read by
-- commit extraction) and results whose tool call is unknown are stored
-- verbatim. Every other tool's result is stored as its length and SHA-256
-- with `content = ''` and `content_elided = 1`. Existing rows are not
-- touched: compacting them is a separate, destructive step.
-- ----------------------------------------------------------------------------
ALTER TABLE tool_results ADD COLUMN content_bytes  INTEGER;            -- UTF-8 length of the original content
ALTER TABLE tool_results ADD COLUMN content_sha256 TEXT;               -- hex SHA-256 of the original content
ALTER TABLE tool_results ADD COLUMN content_elided INTEGER NOT NULL DEFAULT 0;  -- 1 = content not stored
