-- v0.1.33, Codex as a second ingest source, OpenAI as a second provider
-- (docs/roadmap-openai-codex-source.md, decisions D25 to D27).
--
-- FORWARD-ONLY. This migration is additive: one `sources` row and one
-- new table. It changes no existing row and there is no down migration.
-- A binary older than v0.1.33 refuses to open a database that carries
-- it (exit code 3). Back up first if you may need to go back.
--
-- Cost of applying it: one insert and one empty table; instant.
--
-- `codex` events come from Codex's local session files
-- (`~/.codex/sessions/**/rollout-*.jsonl`), one per model response,
-- deduplicated on `(source, request_id)` with request_id = the
-- response id. They never carry a raw payload: the session files hold
-- prompts, code and tool output, and this source stores only counts,
-- ids and metadata (D25).
--
-- Every cost path already joins prices on `sources.provider`, so
-- `openai` rows in pricing.toml price these events with no query change.

INSERT OR IGNORE INTO sources (kind, display_name, enabled, provider) VALUES
    ('codex', 'Codex (local session files)', 1, 'openai');

-- D27: a forked Codex thread records the thread it was forked from.
-- Each thread keeps its own requests; the parent is a link for callers
-- who want to cost a piece of work that spans a fork, never a roll-up.
CREATE TABLE session_lineage (
    source            TEXT NOT NULL REFERENCES sources(kind),
    session_id        TEXT NOT NULL,
    parent_session_id TEXT NOT NULL,
    PRIMARY KEY (source, session_id)
);
