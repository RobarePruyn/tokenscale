-- v0.1.32, per-event price modifiers
-- (docs/roadmap-usage-schema-cost-energy.md, decisions D18 and D19).
--
-- FORWARD-ONLY. This migration is additive: one new table and nothing
-- else. It changes no existing row and there is no down migration. A
-- binary older than v0.1.32 refuses to open a database that carries it
-- (exit code 3). Back up first if you may need to go back.
--
-- Cost of applying it: creating an empty table; instant.
--
-- The table is filled from `pricing.toml` at startup, replaced in full
-- in the same transaction as `pricing` and `model_aliases`, so its rows
-- are never edited in place. Each row is a set of multipliers on the
-- base `pricing` row for one model, one dimension value and one
-- `valid_from`. An event's effective rate is the base rate times the
-- product of every modifier that matches it, each resolved with the
-- same correlated `valid_from` subquery as `pricing` (decisions.md,
-- 2026-05-06). The matching rules live in one place,
-- `crates/tokenscale-store/src/cost_sql.rs` (D19):
--
--   speed         = events.speed                  ('fast')
--   inference_geo = events.inference_geo          ('us')
--   prompt_tier   = 'over_100k' when input + cache read + cache writes
--                   exceed 100,000 tokens
--   batch         = 'batch' when events.service_tier = 'batch'
--                   (reserved: no ingest path records batch today)
--
-- Historical cost moves when this lands, by design: the 139 fast-mode
-- events of 2026-06-02 are priced at their sourced fast rates instead
-- of standard. No stored value changes; cost is computed at query time.

CREATE TABLE pricing_modifiers (
    id                 INTEGER PRIMARY KEY AUTOINCREMENT,
    provider           TEXT NOT NULL,
    model              TEXT NOT NULL,   -- canonical row key; eligibility is part of the source
    dimension          TEXT NOT NULL,   -- speed | inference_geo | prompt_tier | batch
    value              TEXT NOT NULL,   -- fast | us | over_100k | batch
    valid_from         TEXT NOT NULL,   -- ISO YYYY-MM-DD, sourced, never the day of entry
    input_mult         REAL NOT NULL,
    output_mult        REAL NOT NULL,
    cache_read_mult    REAL NOT NULL,
    cache_write_mult   REAL NOT NULL,   -- both cache-write classes
    source_url         TEXT NOT NULL,   -- where the rate is published
    source_accessed_at TEXT NOT NULL,
    valid_from_source  TEXT NOT NULL,   -- the dated statement that backs valid_from
    notes              TEXT,            -- absolute figures as published, e.g. "8 / 40 per MTok"
    UNIQUE (provider, model, dimension, value, valid_from)
);
