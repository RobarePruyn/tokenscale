-- OpenAI API usage and cost (docs/roadmap-openai-codex-source.md,
-- section 10, decisions D36 and D37).
--
-- FORWARD-ONLY. This migration adds one `sources` row and two tables.
-- It changes no existing row and there is no down migration. A binary
-- older than the release that carries it refuses to open the database
-- afterwards (exit code 3, see `_tokenscale_meta`).

INSERT OR IGNORE INTO sources (kind, display_name, enabled, provider) VALUES
    ('openai_api', 'OpenAI API (organization usage and costs)', 1, 'openai');

-- Usage as the provider's organization API reports it: a total per
-- time bucket and group, not a row per request. That is why this is
-- not `events`: an event is one request and is inserted once; a bucket
-- is a running total that is read again and replaced.
--
-- One row per bucket, project, key, model, service tier and batch flag.
-- Group columns are '' where the provider gave none, so the unique key
-- has no NULLs in it.
--
-- Token columns never overlap: uncached input, cached input and the two
-- cache-write lifetimes add up to the provider's `input_tokens`.
-- Reasoning tokens are not reported apart from output.
--
-- Not stored, by decision D38: user ids, e-mail addresses, and the
-- organization's and projects' names.
CREATE TABLE api_usage_buckets (
    id                     INTEGER PRIMARY KEY AUTOINCREMENT,
    source                 TEXT    NOT NULL REFERENCES sources(kind),
    provider               TEXT    NOT NULL,
    bucket_start           TEXT    NOT NULL,           -- UTC, RFC 3339
    bucket_seconds         INTEGER NOT NULL,           -- 3600 for hourly
    project_id             TEXT    NOT NULL DEFAULT '',
    api_key_id             TEXT    NOT NULL DEFAULT '', -- an identifier, not the key
    model                  TEXT    NOT NULL DEFAULT '',
    service_tier           TEXT    NOT NULL DEFAULT '', -- as reported, e.g. 'default', 'fast-tier'
    is_batch               INTEGER NOT NULL DEFAULT 0,
    requests               INTEGER NOT NULL,
    input_uncached_tokens  INTEGER NOT NULL,
    input_cached_tokens    INTEGER NOT NULL,
    cache_write_30m_tokens INTEGER NOT NULL,
    cache_write_12h_tokens INTEGER NOT NULL,
    output_tokens          INTEGER NOT NULL,
    fetched_at             TEXT    NOT NULL
);

CREATE UNIQUE INDEX api_usage_buckets_unique
    ON api_usage_buckets (source, bucket_start, bucket_seconds, project_id, api_key_id,
                          model, service_tier, is_batch);

-- What the provider says it charged: one row per UTC day, project and
-- line item. `amount_usd` is the charge; `list_amount_usd` is the list
-- price before discounts, NULL where the provider gives none. This is
-- money billed, unlike every cost figure derived from `events`, which
-- is a list-price estimate. The two are never added together (D40).
CREATE TABLE api_cost_lines (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    source          TEXT    NOT NULL REFERENCES sources(kind),
    provider        TEXT    NOT NULL,
    day             TEXT    NOT NULL,                  -- UTC, YYYY-MM-DD
    project_id      TEXT    NOT NULL DEFAULT '',
    line_item       TEXT    NOT NULL DEFAULT '',
    amount_usd      REAL    NOT NULL,
    list_amount_usd REAL,
    fetched_at      TEXT    NOT NULL
);

CREATE UNIQUE INDEX api_cost_lines_unique
    ON api_cost_lines (source, day, project_id, line_item);
