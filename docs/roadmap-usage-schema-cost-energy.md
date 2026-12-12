# Usage schema, cost correctness and energy-model structure

**Status:** All decisions (D15 to D23, D-R11 to D-R17) signed off by the maintainer 2026-12-12, as recommended. Phase 1 built and smoke-tested, not committed (section "Sign-off and build" at the end). No factor value or rate has changed.

**Origin:** an outside review (2026-12-11) of the Messages API usage object against `crates/tokenscale-ingest-cc/src/parser.rs` and the factor model. Every claim from that review was checked against the code, the live pricing page and real data before it went into this document. Where the data contradicted it or went further, that is said.

**Numbering:** engineering decisions continue the plain D series after D14 (`roadmap-budget-connector.md`). Factor and methodology decisions continue the research series after D-R10 (`research-log.md`, Sweep #4).

**Evidence base:**

- Real transcripts: 3,566 JSONL files under `~/.claude/projects`, 169,956 assistant lines with a usage object, 79,300 distinct request ids, 2026-05-26 to 2026-12-12. Files are live, so counts drift by a few between runs.
- Database: a `.backup` copy of the production database (2.45 GB, 138,329 events) in the session scratchpad. The live file was opened read-only for the copy and not otherwise touched.
- Factor file 0.9 and pricing file 1.6 as synced into that database by v0.1.30. Default region us-east-1, PUE 1.15 (2025 row).
- Pricing page https://platform.claude.com/docs/en/about-claude/pricing, fetched 2026-12-12, no last-updated date shown.
- Analysis scripts: `usage_scan.py`, `anom.py`, `lines.py`, `outgap.py`, `workload.py` in the session scratchpad (not in the repo).

---

## Part A: findings, ranked by impact on reported numbers

| # | Finding | Effect on reported numbers | Confidence |
|---|---|---|---|
| A1 | First JSONL line of a request kept, with a partial output count | 12.9M output tokens, $456.19, 37.8 kWh missing | High |
| A2 | Fast-mode premium applied nowhere | 139 events priced at standard ($41.79); premium for those dates unsourced | High on code, rate unknown |
| A3 | Claude Code web searches absent from transcript usage | At least 1,206 searches, at least $12.06, energy unknown | High that they are absent, medium on why |
| A4 | Cache-write breakdown overrides a disagreeing total | 2 requests: $8.64 and about 0.46 kWh | High |
| A5 | Haiku 5.5 over-100k tier (Issue #11) | 15 events, $0.27 | High |
| A6 | `inference_geo` "us" 1.1x | 0 events affected | High |
| A7 | Batch 50 percent | Not applicable until Admin API ingest | High |
| A8 | Ingest gaps: four usage fields dropped | No direct effect; blocks A2, A6, region and workload work | High |
| A9 | `tool_uses` link to only 26 percent of events | Blocks per-request tool counts (Part B, D21) | High |
| A10 | Doc fixes (item 8) | None on numbers | High |

### A1. Partial `output_tokens` stored for 10,199 requests (not in the outside review)

Claude Code writes one JSONL line per content block, and each line carries a usage object. In 10,207 line pairs the lines of one request disagree on `output_tokens` only: an early line carries a mid-stream count (8, 16, 3) and the last line the final count (2,661, 307, 471). The store inserts with `INSERT OR IGNORE` on `(source, request_id)` (`crates/tokenscale-store/src/events.rs:55`), so the first line scanned wins.

Checked against the database copy: `req_011CgDnEJqJPtcDJSGZyJiiD` is stored with `output_tokens = 8`; the transcript's last line says 2,661. Across all requests still on disk (79,265 matched to an event row):

| Month | Requests | Short | Missing output tokens | List price | Facility kWh |
|---|---|---|---|---|---|
| 2026-06 | 156 | 2 | 303 | $0.00 | 0.00 |
| 2026-07 | 297 | 132 | 173,142 | $4.33 | 0.36 |
| 2026-08 | 111 | 9 | 5,542 | $0.28 | 0.02 |
| 2026-09 | 23,533 | 9,998 | 12,692,734 | $450.64 | 37.31 |
| 2026-10 | 8,950 | 58 | 31,775 | $0.94 | 0.08 |
| 2026-11, 12 | 45,773 | 0 | 0 | $0.00 | 0.00 |
| **Total** | 79,265 | 10,199 | 12,903,496 | **$456.19** | **37.77** |

That is 16.4 percent of the final output tokens of the matched requests, concentrated in September 2026 (a Claude Code behavior that has since stopped). Later lines are monotonic except for 7 pairs, so the maximum is the final count. `thinking_tokens` comes from the same first line and is likely short on the same requests (not measured).

**Proposed change: D16.** Time-sensitive: the stored `raw` holds only the first line, so once Claude Code deletes these transcripts the correct values are gone.

### A2. Fast mode: both cost paths ignore it, and agree with each other

What each path does today:

- Dashboard: `impact_query.rs:296-307` and `sessions_query.rs:272-284` price every event at the standard row. Neither reads `speed`.
- Connector: `budget_queries.rs:94` derives `is_fast` from `speed = 'fast'`, but `cost_usd` (`budget_queries.rs:100-110`) uses the same standard-row formula. `tools.rs:423` and `:853` report `metered_fast_share` as the standard-rate cost of fast events.
- So the two paths agree, and both understate fast events by the full premium. `metered_fast_share` is labelled as metered cost but is the standard-rate figure.

Pricing page, verified 2026-12-12 (rows in the database match the page for Opus 5.5, Fable 5.2 and Haiku 5.5):

- Fast mode: Opus 5.5 $8 / $40, Fable 5.2 and Mythos 5.2 $16 / $80, Opus 5 $10 / $50. All four are exactly 2.0x standard on input and output. "Prompt caching multipliers apply on top of fast mode pricing." "Data residency multipliers apply on top of fast mode pricing." "Fast mode is not available with the Batch API."
- The outside review's figures are correct.

On this database: 139 fast events, all on 2026-06-02, on Opus 4.7 (5) and Opus 4.8 (134), $41.79 at standard rates. Neither model is on today's fast-mode list, so the premium that applied on that date is not on the current page. It has to come from a dated source (an archived copy of the pricing page from that date) before any row is written. At a 2x premium the missing amount would be $41.79; I have not verified the rate for those models and dates.

**Proposed change: D18 and D19.**

### A3. Claude Code's web searches are not in transcript usage

`usage.server_tool_use` appears on 139,795 lines, and `web_search_requests` and `web_fetch_requests` are zero on every one. Yet the database holds 1,206 `WebSearch` and 1,552 `WebFetch` tool calls, and their results are real search results. Claude Code evidently runs the search outside the request whose usage it logs; the transcript records the tool call and its result, but not the request that performed the search or its usage. Confidence that they are absent: high. Confidence on the mechanism: medium, since it is inferred, not documented.

Effect: at $10 per 1,000 searches and at least one search per call, at least $12.06 is missing, and the token usage and energy of the request that ran the search are missing too, with no way to measure them from the transcript. Web fetch carries no surcharge, but its own model call, if any, is equally invisible.

**Proposed change:** capture `server_tool_use` anyway (D15), because Admin API and Messages API ingest will report real counts. For Claude Code, disclose the gap in the tool-boundary text (D-R17) and count `WebSearch` tool calls as a lower bound, rather than inventing a usage figure.

### A4. Cache-write breakdown overrides a disagreeing total, and `iterations[]` is not always the sum

`parser.rs:414-425` treats `cache_creation.ephemeral_*` as authoritative whenever it is present. On 7 lines (2 requests) the breakdown disagrees with `cache_creation_input_tokens`.

How the reconciliation was checked: for every line with a non-empty `iterations` list, each of the four token fields was summed across iterations and compared to the top-level field.

| Pattern | Lines | What the top level holds |
|---|---|---|
| One iteration, equal to top level | 137,610 | The sum (trivially) |
| Two iterations, `message` then `fallback_message` | 4 (1 request) | The last iteration only, not the sum |
| One iteration, top level all zero | 3 (1 request) | Nothing; the iteration carries the tokens |
| Empty list | 2 | n/a |
| `iterations: null` | 2,176 | `<synthetic>` lines |

The two exceptions, as stored in the database:

- `req_011CePy9fBPoC8uqz4THWGqg` (2026-08-25, event 4364572): `claude-fable-5` then a `fallback_message` on `claude-opus-4-8`. The top-level counts are the fallback iteration's (input 3,707, output 5,374, cache read 27,476, cache creation 823,635), but the top-level breakdown is the first iteration's (1h = 13,189). The parser stored `cache_write_1h_tokens = 13189`: 810,446 1h-write tokens lost, $8.10 at Opus 4.8 rates and about 0.42 kWh. The first iteration (922,043 cache read on Fable 5) is not in the top level at all; whether it was billed is unknown, and `fallback_credit` is null on this line.
- `req_011CezVZKXFRbszEN9PChruR` (2026-09-13, event 4354528): every top-level count is zero and the breakdown says 1h = 3,330; the single iteration carries 962,597 cache read and 2,510 output. Stored: 3,330 1h-write tokens and nothing else. The iteration's tokens would be $0.54 and about 45 Wh.

Conclusions: the rule "never add `iterations[]` to the totals" holds, and is necessary: in the fallback case the sum would double-count the prompt. But the parser should not let the breakdown override a disagreeing total, and the zero-top-level case should be flagged, not repaired by guesswork.

**Proposed change: D17.**

### A5. Haiku 5.5 over-100k tier (Issue #11)

The page confirms $0.50 / $2.50 / cache hit $0.05 over 100,000 prompt tokens, where the prompt "counts all of its input tokens, including cache reads and cache writes", and "a request over the threshold pays the higher prices even when part of its prompt is a cache hit". The data residency multiplier also applies to the higher prices. On this database: 228 Haiku 5.5 events, 15 over 100k, standard cost $0.60, missing $0.27. Small here, but this is a correctness bug for anyone running Haiku 5.5 on long contexts. **Proposed change: D18** (a modifier row, prompt length derived from the event).

### A6. `inference_geo`: never "us" in this data

The page confirms: "For Claude 4.6 and later models, specifying US-only inference through the `inference_geo` parameter incurs a 1.1x multiplier on all token pricing categories, including input tokens, output tokens, cache writes, and cache reads." Observed values, which differ from the outside review's "global | us":

| Value | Lines | When |
|---|---|---|
| `"global"` | 106,578 | From October 2026; every line since November |
| `"not_available"` | 60,589 | May to October 2026, every model including 4.6+ |
| `""` | 613 | May 2026, Opus 4.7 |
| null | 2,176 | `<synthetic>` |
| `"us"` | 0 | |

So "not_available" is a reporting state, not a region, and the 1.1x premium affects nothing today. **Proposed change:** store the value verbatim (D15), price only `"us"` (D18), and show the distribution beside the declared region (D22).

### A7. Batch 50 percent

The page confirms "a 50 percent discount on both input and output tokens"; caching multipliers stack with it; fast mode is excluded. Claude Code ingest has no batch traffic. **Proposed change:** reserve a `batch` modifier dimension in D18 so Admin API ingest needs no second design.

### A8. Ingest gaps (item 1)

Frequency in real transcripts (share of 169,956 assistant lines with usage):

| Field | Lines | Share | First seen | Content |
|---|---|---|---|---|
| `inference_geo` | 169,956 | 100.0% | 2026-05-26 | see A6 |
| `server_tool_use.{web_search_requests, web_fetch_requests}` | 139,795 | 82.3% | 2026-05-26 | always 0 / 0 (A3) |
| `iterations` | 139,795 | 82.3% | 2026-05-26 | 137,619 lists, 2,176 null (A4) |
| `fallback_credit` | 106,816 | 62.8% | 2026-10-01 | always null |

The parser reads none of them (`AssistantUsage`, `parser.rs:328-353`). The fixture `CAPTURES_LINE` (`parser.rs:630`) does carry `"inference_geo":"global"`, but no test asserts on it. Every event row keeps its `raw` line (138,329 of 138,329), so a backfill from `raw` covers all history for these fields. **Proposed change: D15.**

### A9. `tool_uses` link to events for only 26 percent of rows

Of 155,712 `tool_uses`, 41,080 have a `parent_event_uuid` that matches an `events.uuid`. The rest belong to the second and later lines of multi-line requests, whose uuids are never stored because the event row keeps the first line only. Per-request tool counts (Part B, D21) need a request id on `tool_uses`. **Proposed change: D20.**

### A10. Doc fixes (item 8)

1. `docs/request-for-research.md:57` still says "The file sets cache reads to 0.1x input and cache writes to 1.25x (5-minute) and 2.0x (1-hour) input." Line 71 records D-R3, but the present tense is wrong since factor file 0.9. Proposed text: "At filing the file set cache reads to 0.1x input and cache writes to 1.25x (5-minute) and 2.0x (1-hour) input, all copied from price multipliers. D-R3 has since set the 1-hour value equal to the 5-minute value."
2. `environmental-factors.toml` `[defaults] output_to_input_energy_ratio = 4`, with a comment of "~4-5x". No code reads it (no match in `crates/` or `frontend/`). The rows carry 5.0x (Opus, Fable, Mythos), 4.95x (Sonnet), 4.71x (Haiku 4.5 and 5.5) and about 10x (Haiku 3 and 3.5); the research log's "5x" (`research-log.md:92`) describes the rows. Proposed: keep the value, since changing it would be an unsourced factor change, and rewrite the comment to say it is informational, read by no computation, and that rows carry their own ratio (4.7x to 5.0x on current models). Removing the key is the alternative.
3. `pricing.toml` `cache_write_1h_multiplier = 2.00` is correct for price: the page lists 1h writes at 2x base input for every model (for example Opus 5.5 $8 against $4). The energy path does not touch it: energy uses `ef.wh_per_mtok_cache_write_1h` (`impact_query.rs:186-271`, `impact.rs:332`), price uses `pr.cache_write_1h_multiplier` (`impact_query.rs:305`), and every Anthropic `env_factors` row in the database has 1h equal to 5m. Not conflated.
4. Found in passing: `docs/research-log.md:11` says Sweep #4 is "Not yet released"; it shipped in v0.1.27 (`CHANGELOG.md:82`).
5. ~~Found in passing: the repo-root `request-for-research.md` is an early copy of `docs/request-for-research.md`.~~ Withdrawn at build time: it is the engineering-to-research request channel (README, "engineering → research request channel"; its own header says resolved entries are kept). Left as is. Its one entry (Deliverable 3, 2026-04-29) still reads `open` although the values shipped long ago; flipping it is the maintainer's call.

---

## Part B: proposed decisions

### D15. Capture the four usage fields (migration, forward-only)

Columns on `events`, all nullable, values verbatim:

```sql
-- 20261212000001_usage_extras.sql
-- FORWARD-ONLY. Additive: nullable columns on events and tool_uses, one index.
-- No existing value changes; no down migration. Older binaries refuse the
-- database (exit code 3). Historical rows stay NULL until
-- `tokenscale backfill captures` runs (D15 backfill below).
ALTER TABLE events ADD COLUMN inference_geo        TEXT;    -- verbatim: global | us | not_available | '' (NULL = key absent)
ALTER TABLE events ADD COLUMN web_search_requests  INTEGER; -- usage.server_tool_use.web_search_requests
ALTER TABLE events ADD COLUMN web_fetch_requests   INTEGER; -- usage.server_tool_use.web_fetch_requests
ALTER TABLE events ADD COLUMN iteration_count      INTEGER; -- len(usage.iterations); NULL when absent or null
ALTER TABLE events ADD COLUMN usage_reconciliation TEXT;    -- D17 outcome; NULL = consistent
ALTER TABLE events ADD COLUMN iterations_json      TEXT;    -- only when iteration_count > 1 or reconciliation is not NULL
ALTER TABLE events ADD COLUMN fallback_credit_json TEXT;    -- JSON text of the value when the key is present ('null' included); not interpreted
ALTER TABLE tool_uses ADD COLUMN request_id        TEXT;    -- D20
CREATE INDEX tool_uses_source_request_id_idx ON tool_uses (source, request_id);
```

Why not one row per iteration: 99.99 percent of lists are a single iteration equal to the top level, so a child table would be 137,000 rows saying nothing. The JSON is kept exactly where it carries information.

Backfill: reuse the captures backfill (`captures_backfill.rs`, `backfill.rs`) with a second cursor key, `usage_extras_backfill_through_id`, and no NULL predicate (NULL is a legitimate outcome for old lines). `tool_uses.request_id` cannot come from `events.raw`; it needs a reread of transcripts still on disk (D20).

The forward-only statement goes in three places: CHANGELOG, the migration header above, and this document.

### D16. Usage from the last line of a request, plus a backfill from disk

Options: (A) keep first line wins; (B) upsert, keeping the maximum `output_tokens` and `thinking_tokens` per `(source, request_id)`, with `raw` replaced by the line that supplied the maximum; (C) buffer lines per request in the parser and emit one event per request.

Recommendation: B. It is a store change, keeps the parser pure, and survives a scan that reads a file mid-stream. Note that the `request_id` unique index is partial, so the upsert's conflict target has to repeat its WHERE clause. Backfill: `tokenscale backfill output-tokens` rereads transcripts still on disk and applies the same maximum. Rows whose transcript is gone keep their value, and are counted and disclosed. This changes reported numbers (+$456.19, +37.8 kWh on this database), so it also gets an entry in the corrections log in `cost-methodology.md`. Not schema-touching.

### D17. Cache-write breakdown against total

Options: (A) keep the breakdown authoritative; (B) the total is authoritative: when the breakdown sum differs, assign the total to the single non-zero class, or split it in proportion when both are non-zero, and set `usage_reconciliation = 'breakdown_total_mismatch'`; (C) take the numbers from `iterations`.

Recommendation: B. Never add iterations (the fallback case would double-count the prompt). When the top level is all zero and the iterations are not, store the top level as reported and set `usage_reconciliation = 'top_zero_iterations_nonzero'`, so the case is visible and counted, without assuming which iteration was billed. Effect on this database: +810,446 1h-write tokens on event 4364572 ($8.10); 3,330 1h-write tokens removed from event 4354528 ($0.03).

### D18. Per-event price modifiers, time-anchored

A `pricing_modifiers` table beside `pricing`, one row per (model, dimension, value, valid_from), each a set of multipliers on the base row:

```sql
CREATE TABLE pricing_modifiers (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    provider         TEXT NOT NULL,
    model            TEXT NOT NULL,          -- explicit per model: eligibility is part of the source
    dimension        TEXT NOT NULL,          -- speed | inference_geo | prompt_tier | batch
    value            TEXT NOT NULL,          -- fast | us | over_100k | batch
    valid_from       TEXT NOT NULL,
    input_mult       REAL NOT NULL,
    output_mult      REAL NOT NULL,
    cache_read_mult  REAL NOT NULL,
    cache_write_mult REAL NOT NULL,
    source_url       TEXT NOT NULL,
    accessed_at      TEXT NOT NULL,
    notes            TEXT,                   -- absolute figures as published, e.g. "8 / 40 per MTok"
    UNIQUE (provider, model, dimension, value, valid_from)
);
```

Rows the current page supports, each needing a sourced `valid_from`, not today's date (the v0.1.11 seed-bug rule in `request-for-research.md`):

- speed = fast: Opus 5.5, Opus 5, Fable 5.2, Mythos 5.2: 2.0 on all four categories (absolute prices are 2.0x on input and output; caching multipliers apply on top, so cache categories scale too).
- inference_geo = us: every 4.6+ model, 1.1 on all four.
- prompt_tier = over_100k: Haiku 5.5, 5.0 on all four (0.50 / 2.50 / 0.05 against 0.10 / 0.50 / 0.01). Applied when input + cache read + cache writes exceed 100,000.
- batch: 0.5, reserved for Admin API ingest.

Effective rate = base × the product of the matching modifiers. Every modifier is a multiplier, so the order does not matter (the page does not state one). Each dimension joins with the same correlated `valid_from` subquery as `pricing`, per the 2026-05-06 decision in `decisions.md`. Unmatched values (`global`, `not_available`, `''`, NULL) get no modifier. A fast event with no sourced modifier for its model and date is priced at standard and counted as `events_fast_premium_unsourced`, which covers all 139 events here until a dated rate for Opus 4.7 / 4.8 on 2026-06-02 is found.

Options considered: absolute rows keyed by (model, speed, tier) would duplicate every base row and cannot express geo or batch stacking cleanly. Recommendation: the modifier table.

### D19. One cost expression for all three paths

The cost formula is written out three times (`impact_query.rs:296`, `sessions_query.rs:272`, `budget_queries.rs:100`). D18 would triple the drift risk. Proposed: one Rust `const` SQL fragment, used by all three, plus a test that prices one fixture containing a fast, a geo "us" and an over-100k event through all three paths and requires identical totals. `metered_fast_share` then reports the fast rate.

### D20. `tool_uses.request_id`

The parser sets it from the assistant line's `requestId`. The backfill rereads transcripts on disk; rows whose transcript is gone stay NULL, and the count is reported. Without it, D21 can classify only the 26 percent of tool calls that link today.

### D21. Workload classes and per-class energy

Proposed classes, from captured fields (measured on transcripts, last 90 days, 62,806 requests, flat model, facility Wh):

| Class | Rule | Requests | Total kWh | Median Wh |
|---|---|---|---|---|
| subagent | `is_sidechain` | 17,862 | 311.7 | 9.14 |
| tool-heavy | main thread, 2 or more `tool_use` blocks in the request | 5,757 | 246.6 | 27.38 |
| agentic | main thread, 1 `tool_use`, or context of 100k or more | 38,953 | 1,260.6 | 21.15 |
| chat-like | main thread, no `tool_use`, context under 100k | 239 | 2.2 | 5.62 |

Context here is input + cache read + cache writes. Its 1st percentile is 47,304 tokens, so Claude Code produces almost no chat-shaped requests: 0.4 percent of requests by this rule. `server_tool_use` cannot drive a class for Claude Code (A3); the `WebSearch` tool name can (452 requests, median 11.65 Wh). `thinking_tokens` is a useful second axis (37,957 requests with thinking, median 19.49 Wh) rather than a class.

The web-search reference line is held until a sourced per-search energy figure exists (D-R16).

### D22. Region: show `inference_geo` beside the declared region

Add to the environmental banner and `methodology.md` ("Region attribution is a user-declared assumption"): the share of requests by reported routing, for example "since 2026-11: 100 percent `global` routing, which can run outside the US". `global` weakens us-east-1 eGRID attribution; `us` narrows it to the US but not to a subregion; `not_available` says nothing. No factor change.

### D23. Storage of `tool_results.content`

What Phase 1.5 decided: D1 to D4 in `roadmap-1.5-tool-use-ingest.md` cover table grain, parser fan-out, linkage and phasing. None decides verbatim content against length plus hash. Verbatim storage came in with the signed-off D1 schema (`content TEXT NOT NULL -- raw tool output`, line 175), on the estimate that "Storage is small (~62% of assistant message volume)" (line 41). So verbatim storage was signed off implicitly, as part of the schema, not as an explicit choice.

What has changed:

| Item | Size |
|---|---|
| Database | 2.45 GB |
| `tool_results` (pages) | 1,081 MiB, the largest table |
| of which `Read` results | 666 MiB (15,842 rows) |
| of which `Bash` results | 207 MiB (97,583 rows) |
| `events.raw` | 474 MiB |
| `tool_uses.input_json` | 158 MiB |

A current query needs the full text: `commit_extract.rs:209` (`extract_sha`) reads `Bash` results to find commit SHAs, and rereads everything when `COMMIT_EXTRACTOR_VERSION` changes. Nothing reads `Read` results or other tools' content beyond existence.

Options: (A) keep verbatim; (B) verbatim for `Bash`, length plus SHA-256 for every other tool; (C) length plus hash for everything, with commit SHAs extracted at ingest. Recommendation: B, going forward. It saves about 800 MiB of new growth per equivalent period and stops copying file contents and mail search results into the database. Compacting existing rows is destructive and irreversible: a separate sign-off, a backup first, then `VACUUM` (about 18 GiB free on this disk, enough).

### D-R11. Context-aware estimator beside the flat model

`impact.rs:317-336` charges a flat Wh per cached token. C.7 and C.8 say the cost of a cached context is paid per decode step and scales with output × context.

Options: (A) flat only, documented; (B) add a second estimate whose cache-read term is c × output × cache-read tokens × the model's input factor, with c calibrated so it reproduces the flat total on a reference workload: it redistributes, and makes no new absolute claim; (C) calibrate c absolutely from C.7 / C.8, which `sources.md` says do not transfer.

Recommendation: B, shown beside the flat number and labelled as structural sensitivity, never replacing it silently. Calibrated on the last 90 days (c = 9.84e-11):

| Class | Flat cache-read kWh | Context-aware | Change | Median Wh, flat → context-aware |
|---|---|---|---|---|
| agentic | 886.5 | 772.3 | -13% | 21.15 → 11.59 |
| tool-heavy | 131.0 | 239.2 | +82% | 27.38 → 29.03 |
| subagent | 202.6 | 209.0 | +3% | 9.14 → 3.78 |
| chat-like | 1.0 | 0.7 | -22% | 5.62 → 3.86 |

The structure matters most at request level: long-context, short-output requests (the typical agentic turn) fall by about half; long-output requests rise. No schema change needed.

### D-R12. Calibration check against per-prompt anchors

Reproduced with factor file 0.9, Opus 5.5 row (288 / 1,440 / 29 / 360 Wh per MTok), PUE 1.15:

| Request | Facility Wh | vs Google 0.24 | vs Oviedo 0.31 |
|---|---|---|---|
| Chat turn: 50 input, 400 output, 25k cache read | 1.51 | 6.3x | 4.9x |
| Same, 300 input | 1.60 | 6.7x | 5.1x |
| Same, first turn (25k 5-minute write) | 11.1 | 46x | 36x |
| Same, context-aware (D-R11) | 0.96 to 1.05 | 4.0x to 4.4x | 3.1x to 3.4x |
| Median Claude Code request, last 90 days | 17.4 | 73x | 56x |
| Median main-thread request | 21.9 | 91x | 71x |

The outside review's 1.6 Wh holds (300 uncached input tokens).

Why the gap: about half is the flat cache term (25k × 29 Wh/MTok = 0.83 Wh, by itself 3.5x the Google anchor). The other half is the per-token level: the output term alone is 0.66 Wh (400 × 1,440). Opus 5.5 blended at 60/40 is about 860 Wh/MTok facility, against about 160 for the Google anchor spread over the file's 1,500-token median prompt. The Anthropic rows scale from that anchor through Couch (G.1) with model-class steps, so a frontier Opus turn sits about 5x the Gemini Apps median per token. Whether 5x is right is a question for the model-level rows, not for the cache structure. Per-prompt anchors are also not comparable to Claude Code requests, whose median context is 264,000 tokens. Oviedo's own long-query case (15x typical length, 3.91 Wh) is the closer analog.

Proposal: keep the synthetic chat turn as a unit test that prints its ratio to both anchors, so a factor change that moves it is visible in review.

### D-R13. Per-token-type uncertainty bands

The cache-read term is 67 percent of facility energy over the last 90 days (1,220 of 1,821 kWh); cache writes are 23 percent. The evidence range for cache reads, 0.045x to 0.40x of input against the file's 0.1x, is an asymmetric band of 0.45x to 4.0x, so that term alone spans 549 to 4,880 kWh. The current single band is ±45 percent on Opus 5.5.

Options: (A) per-type low and high columns on `env_factors` (schema); (B) a side table `env_factor_bands (provider, model, valid_from, token_type, low_mult, high_mult, source)`; (C) widen the single band. Recommendation: B. It keeps `env_factors` stable and allows asymmetric bands with their own sources. The bands are shown as structural ranges, not as statistical intervals. Schema-touching; diff to follow on sign-off.

### D-R14. Does the output-to-input ratio "barely matter" outside cache-heavy work?

On Claude Code, uncached input is under 0.5 percent of energy in every class, and output is 5 to 17 percent. With the input value held fixed, a different ratio moves only the output term, so the Sweep #4 statement holds for this workload.

It does not hold in two cases:

1. Chat-shaped, uncached traffic (API ingest): at 60/40 and 5x, input is 23 percent of energy; at the 32x to 103x low-batch range in C.9 it would be 4.5 to 1.4 percent.
2. If a revised ratio kept output fixed and lowered input, every cache value would fall with it, because the cache values are defined as multiples of input (0.1x, 1.25x). Then the ratio would govern about 90 percent of Claude Code energy.

Which of the two a revision would do depends on how the Couch-derived rows fix their level (G.1 gives per-type Wh/MTok; whether input or output is the anchored figure is not established here). Recommendation: record the dependency in `methodology.md` and settle it in the next sweep before any ratio change.

### D-R15. Fast mode energy: unknown, not modeled

No source in `sources.md` addresses energy per token at higher output speed. The page says only "up to 2.5x higher output tokens per second". The general serving literature says energy per token rises as batch size falls (for example arXiv 2504.17674, which also covers speculative decoding), but Anthropic does not say how fast mode is served, and these leads have not been read for this decision. Recommendation: no factor; mark fast-mode events "energy per token at fast speed unknown" and file a research request.

### D-R16. Research request: energy per server-side web search

`sources.md` has no per-search figure. The commonly cited 0.3 Wh comes from Google's 2009 blog post, over 17 years old and for a different system. File it in `request-for-research.md` before any web-search reference line is shown (D21).

### D-R17. Tool boundary, draft for `methodology.md`

> **What tool use is and is not counted.**
>
> - **Counted:** every model token a request reports, including the tokens Claude writes to call a tool and the tool results it reads back as input or cache.
> - **Not counted, provider side:** execution of server-side tools at the provider: the search backend, fetches made by the provider, code-execution containers. No sourced energy figure exists for these. For Claude Code, server-side searches do not appear in transcript usage at all: transcripts report zero searches even where the WebSearch tool ran.
> - **Not counted, by boundary:** client-side tool execution on your machine (shell commands, builds and tests, file reads, browsers, MCP servers and the services they call). That is your own electricity and those services' footprint, not inference.
> - **Not counted, not visible:** any model request Claude Code makes that its transcript does not record.

---

## Sign-off and build

**Sign-off:** all of D15 to D23 and D-R11 to D-R17, as recommended, by the maintainer on 2026-12-12. Compacting existing `tool_results` rows (D23) is outside that sign-off by its own terms and needs a separate one.

**Phases:**

| Phase | Decisions | State |
|---|---|---|
| 1. Ingest correctness | D15, D16, D17, D20, D23 going forward, A10, D-R14 to D-R17 text | v0.1.31, committed 2026-12-12 (`6cb934f`); not yet pushed or tagged |
| 2. Pricing | D18, D19 | v0.1.32: built, tested, smoke-tested on a copy; not committed |
| 3. Energy views | D-R11, D-R12, D-R13, D21, D22 | Not started; D-R13 adds a table |

**Build-time refinements to phase 1:**

- D16 backfill: no new command. `scan` rereads a whole transcript whenever it changes, and `scan --rescan` rereads all of them, so once `insert_events` corrects a row that is short, a rescan is the backfill. The correction is an `INSERT OR IGNORE` followed, on a request-id conflict, by an `UPDATE ... WHERE output_tokens < new AND model = new model`, which avoids an upsert against three partial unique indexes. A `<synthetic>` error line sharing a request id (seen once, all zeros) cannot win.
- D15 backfill runs inside `tokenscale backfill captures`, on the cursor `usage_backfill_through_id`, and also applies D17 to existing rows.
- D20: rescans fill `tool_uses.request_id` with an `UPDATE ... WHERE request_id IS NULL`; a stored value is never overwritten.
- D23: a result's tool is looked up from `tool_uses` in the same transaction. Bash results and results whose call is not found are kept verbatim. Every new result row, elided or not, carries `content_bytes` and `content_sha256`.

**Findings during build:**

1. The database reaches back further than the transcripts on disk, so D17 found 12 flagged requests, not 2: eight more fallbacks (June and July 2026), one more all-zero top level, and two April 2026 rows (4166126, 4209465) whose total says 415 and 7,287 cache-creation tokens while both the breakdown and the single iteration say 0. Under the signed-off rule the total wins, so those two rows gained 7,702 5-minute write tokens (about $0.05). If the maintainer prefers "breakdown and iteration agree against the total, follow them", it is a two-line change.
2. Pre-existing, not from this change: a rescan logs 292 "duplicate uuid" warnings. A local transcript (`06d0f17a…` under the Mediacast project) carries lines whose `requestId` equals their own `uuid`, 521 event rows in all; the laptop root has the same lines with real request ids. The uuid index keeps them from double-counting. Whatever wrote that transcript is worth a look, separately.
3. 49,028 tool calls (31 percent) have no request id after the rescan: their transcripts are gone.

**Tests:** `cargo test --workspace` passes (378 tests: 364 before, 14 new). `cargo clippy --workspace --all-targets` adds no warning over the baseline.

**Real-database smoke (on a `.backup` copy, never the live file):**

| Step | Result |
|---|---|
| Migration | 67 ms on 2.45 GB, 138,451 events; `quick_check` ok |
| `backfill captures` | 23.1 s; 138,451 examined, all with usage fields; 11 cache-write splits corrected |
| `scan --rescan` | 23.3 s over 3,714 transcripts; 12,437 events corrected; 106,814 tool calls linked; 0 malformed |
| Second rescan, second backfill | No corrections, no links, nothing to backfill |
| Output tokens | 121,608,798 to 136,285,754 (+14,671,075 excluding 9 new events) |
| List-price cost, all time | $34,901.22 to $35,429.75 (+$527.79 excluding new events) |
| IT energy, all time | 3,042.7 to 3,080.6 kWh (+37.8 excluding new events) |
| `req_011CgDnEJqJPtcDJSGZyJiiD` | output 8 to 2,661 |
| Event 4364572 | 1-hour writes 13,189 to 823,635 |
| `inference_geo` | `not_available` 56,159; `global` 56,119; empty 23,815; NULL 2,358 |
| `fallback_credit` | `null` on 56,728 rows, absent on the rest; never a value |
| `web_search_requests`, `web_fetch_requests` | 0 on all 117,959 rows that carry them |

### Phase 2 (v0.1.32): D18 and D19

**Sourcing.** Every modifier row has a dated statement for its `valid_from`, quoted in the row. Web archive snapshots were not used (the fetch tool refuses web.archive.org, and that was not worked around). The rate for the 139 fast events of 2026-06-02 is sourced for both models: Opus 4.8 at 10 / 50 (2x) from its launch post of 2026-05-28, and Opus 4.7 at 30 / 150 (6x) from the repo's 2026-05-18 capture of the pricing page, the same launch post ("three times cheaper than it was for previous models") and a dated third-party post. Rows not written, for want of a dated source: Mythos 5.2 fast mode; Opus 4.6 fast mode and US-only inference before 2026-05-18 (the February release-note entries were read only in summary); Claude Mythos Preview residency; batch (no ingest path records it).

**Build-time refinements to D18, for the maintainer to confirm:**

1. On disk, one entry lists several models (`models = [...]`) and the loader expands it to one row per model; the table is as signed off. This keeps the residency statement, which covers 15 models, to one entry.
2. Two columns beyond the signed-off schema: `valid_from_source` (the dated statement, required) and `source_accessed_at` (named to match `pricing`, in place of `accessed_at`).
3. US-only inference rows start 2026-05-18, the earliest verbatim statement, for all 15 models. For models launched later this is no constraint; for Opus 4.6, Sonnet 4.6 and Opus 4.7 a US-only request before that date would be priced at standard. None exists.
4. Opus 4.6 and 4.7 fast rows have no end row: 4.7 fast requests return an error after removal on 2026-07-24, and 4.6 fast requests fell back to standard speed after its removal. The same holds for Opus 4.8 after 2026-11-30.
5. `events_fast_premium_unsourced` reaches the budget connector (as a note) and the dashboard API (`eventsFastPremiumUnsourced`); the dashboard does not display it yet.
6. D19 covers four SQL paths, not three: the budget connector's latest-request cost was a fourth copy. The connector's `model_rates` comparison stays at standard rates on purpose, since it compares models, not requests.

**Tests:** 385 pass (378 before, 7 new). The agreement test prices a plain, a fast, a US-only, a fast and US-only, an over-100k Haiku 5.5, an exactly-100k Haiku 5.5, an unsourced fast and a pre-launch event through all four paths, against figures worked by hand. `cargo clippy --workspace --all-targets` adds no warning.

**Real-database smoke (on the phase 1 copy, never the live file):**

| Step | Result |
|---|---|
| Migration and sync | `pricing_modifiers` created; 22 rows (6 speed, 15 inference_geo, 1 prompt_tier); `quick_check` ok |
| All-time list-price cost, same 138,600 events | $35,439.96 to $35,511.28 (+$71.32) |
| Fast mode, Opus 4.7 (5 events) | $7.28 to $43.70 |
| Fast mode, Opus 4.8 (134 events) | $34.51 to $69.02 |
| `metered_fast_share` (connector) | $112.72; no unsourced-fast note |
| Haiku 5.5 over 100k (21 events) | $0.10 to $0.50 |
| `inference_geo = us` | 0 events; nothing moves |
| Connector total against an independent SQL query | Equal to the cent |
| Full-table cost query | 0.46 s to 0.68 s for 138,600 events |
| Second run | Same totals, same 22 rows |

