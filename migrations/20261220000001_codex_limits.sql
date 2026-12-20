-- v0.1.34, OpenAI/Codex phase 2: limits carry a provider
-- (docs/roadmap-openai-codex-source.md, decisions D29 and D30).
--
-- FORWARD-ONLY. This migration adds one column to
-- `rate_limit_snapshots`, widens that table's unique index, and clears
-- the Codex rows of `_ingest_file_state`. It changes no reading and no
-- event, and there is no down migration. A binary older than v0.1.34
-- refuses to open a database that carries it (exit code 3, see
-- `_tokenscale_meta`).
--
-- Cost of applying it: the ALTER TABLE rewrites no rows; the index is
-- rebuilt once over the snapshot rows.

-- ----------------------------------------------------------------------------
-- D29: every reading names the provider whose limit it measures.
-- ----------------------------------------------------------------------------
-- Every row written before v0.1.34 came from Claude Code.
ALTER TABLE rate_limit_snapshots ADD COLUMN provider TEXT NOT NULL DEFAULT 'anthropic'; -- anthropic | openai

-- Two providers can report a window of the same name at the same
-- instant, so the provider joins the dedupe key.
DROP INDEX rate_limit_snapshots_unique;
CREATE UNIQUE INDEX rate_limit_snapshots_unique
    ON rate_limit_snapshots (provider, session_id, limit_window, COALESCE(scope, ''), observed_at);

-- ----------------------------------------------------------------------------
-- Codex session files are read again on the next scan.
-- ----------------------------------------------------------------------------
-- v0.1.33 read usage from these files and skipped the limit readings
-- beside it. Forgetting which files were read makes the next scan read
-- them in full: the limit readings land, and the responses already
-- stored are dropped by the `(source, request_id)` unique index. This
-- is the Codex half of `tokenscale scan --rescan`, without the Claude
-- Code half.
DELETE FROM _ingest_file_state WHERE source = 'codex';
