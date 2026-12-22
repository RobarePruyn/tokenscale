# OpenAI as a second provider: Codex usage, prices and limits

**Status:** D24 to D31 and D-R18 signed off by the maintainer 2026-12-15, as recommended. D32 (OpenAI API usage) was added the same day at the maintainer's request and approved. Phase 1 released as v0.1.33 on 2026-12-19 (section 7). Phase 2 released as v0.1.34 on 2026-12-20 (section 8). D33 to D35 (section 9) were proposed on 2026-12-21 after an upgrade went wrong on the Studio, signed off by the maintainer the same day, and built as v0.1.35. D32 is worked out in section 10 (D36 to D41), signed off by the maintainer on 2026-12-21 and built, unreleased; its check against real data passed on 2026-12-22 (UTC) on a copy of the production database.

**Origin:** the maintainer asked on 2026-12-15 to integrate OpenAI (ChatGPT and Codex). Steward (the Mediacast coordination session) supplied scoping notes written 2026-12-14 and its requirements on 2026-12-15. Points taken from those notes are marked "Steward"; the others were checked here against the code, the files on disk or OpenAI's pages.

**Numbering:** engineering decisions continue after D23, research decisions after D-R17 (`roadmap-usage-schema-cost-energy.md`).

---

## 1. Evidence

### 1.1 What Codex writes

Codex CLI 0.177.4 on the Studio, signed in to ChatGPT Plus. Two session files, both from 2026-12-14, under `~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl`. This is a small sample: one model, one day, one CLI version. Only structure, ids and numbers were read; `auth.json` was not opened.

| Record | Carries | Use |
|---|---|---|
| `token_usage_record` | `response_id`, `thread_id`, `turn_id`, `model`, per-response `usage`, running turn and thread totals | One event per record |
| `event_msg` / `token_count` | `rate_limits`: plan type, used percent, window minutes (300 and 10080), reset time | Limit readings |
| `event_msg` / `thread_settings_applied` | `service_tier`, `reasoning_effort` (null in this sample) | Speed and effort |
| `session_meta` | `cwd`, git branch, `originator`, CLI version, `forked_from_id` | Project, branch, fork parent |

Measured over the 22 `token_usage_record` lines:

- All 22 `response_id` values are distinct, across both files.
- Per-response usage sums to 740,541 input (680,832 cached) and 18,088 output tokens: 758,629 in total.
- `total_tokens = input_tokens + output_tokens`. Cached input is therefore part of input, and reasoning is part of output.
- The second file is a fork. Its running totals start at the parent's 236,604 tokens. Summing the two files' final totals gives 995,233, which counts the parent twice.
- `cache_write_input_tokens` is 0 on every record, so its relation to `input_tokens` cannot be observed yet.
- `token_count` repeats: one of 23 was a duplicate. It is not a safe source for usage.

### 1.2 Published prices

From https://developers.openai.com/api/docs/pricing, accessed 2026-12-15. USD per million tokens, standard, up to 272,000 input tokens.

| Model | Input | Cached input | Cache write, 30 min | Cache write, 12 h | Output |
|---|---|---|---|---|---|
| gpt-6.3-astra | 8.00 | 0.40 | 10.00 | 20.00 | 40.00 |
| gpt-6.2-astra | 8.00 | 0.40 | 10.00 | 20.00 | 40.00 |
| gpt-6.2-sol | 2.00 | 0.10 | 2.50 | 5.00 | 10.00 |
| gpt-6.1-sol | 2.00 | 0.10 | 2.50 | 5.00 | 10.00 |
| gpt-6.1-terra | 1.00 | 0.05 | 1.25 | 2.50 | 5.00 |
| gpt-6-astra | 10.00 | 1.00 | 12.50 | 25.00 | 50.00 |
| gpt-6-sol | 2.00 | 0.20 | 2.50 | 5.00 | 10.00 |
| gpt-6-luna | 0.10 | 0.01 | 0.125 | 0.25 | 0.50 |
| gpt-5.6-luna | 0.20 | 0.02 | 0.25 | 0.50 | 1.20 |

- **Fast mode:** 2x every rate, for all nine models. Codex names this tier `priority`; OpenAI renamed it Fast on 2026-07-30.
- **Long context (over 272,000 input tokens):** 2x input, cached input and cache writes; 1.5x output. OpenAI's page says the higher rate covers the whole request for GPT-6.3 Astra; it does not say so for the others.
- **The two multiply.** GPT-6.3 Astra fast and long is published as 32 input and 120 output, which is 8 x 2 x 2 and 40 x 2 x 1.5. The existing modifier product (D18) reproduces it.
- **Codex exceptions:** OpenAI's Enterprise rate card says "Codex does not charge for cache writes" and that the long-context rate "Does not apply to Codex when you sign in with ChatGPT". https://help.openai.com/en/articles/20001415-chatgpt-rate-card-enterprise-token-based-pricing, accessed 2026-12-15. It covers Enterprise agreements; no page read says what Codex costs on Plus.

At standard rates the 22 requests come to about $1.47. That is consumption at API list price, not a charge.

### 1.3 What our code assumes today

- **Ready:** pricing, alias and modifier joins all match on `sources.provider` (`crates/tokenscale-store/src/cost_sql.rs`). `events` needs no new token column.
- **Claude only, limits:** `rate_limit_snapshots` has no provider column. Its `limit_window` names are Claude's, so a Codex five-hour reading would be taken for a Claude one.
- **Claude only, budget tools:** `crates/tokenscale-connector/src/local.rs` fixes the source to `claude_code` and the provider to `anthropic`.
- **Claude only, prompt tier:** the only rule is "over 100,000 tokens", written into the shared SQL. It must not apply to OpenAI models.
- **Hidden in the dashboard:** the provider filter is hard-set to `all`, with a comment saying to restore it when a second provider lands.
- **Scan status:** `/health` and the connector report the last Claude Code scan only.

---

## 2. Decisions for sign-off

### D24. Scope: Codex first

**Recommendation:** ingest Codex's local files. OpenAI API usage is also in scope as a tracked item (maintainer, 2026-12-15); see D32. Leave ChatGPT chats out: `docs/data-sources.md` records no per-user usage feed, which should be rechecked before the docs repeat it for OpenAI.

### D25. New crate, read-only, no conversation content

**Recommendation:** `crates/tokenscale-ingest-codex`, with source kind `codex` and provider `openai`.

- It never stores raw lines, whatever `ingest.store_raw` says, and never stores titles, previews, prompts or tool output. `events.raw` stays NULL for this source.
- It opens only `rollout-*.jsonl` files under the configured roots. It never opens `auth.json` or the SQLite files.
- The walker and the parser are separate, and input is treated as untrusted, so a usage-only export could feed the same parser later (Steward).
- Roots come from a new `[ingest].codex_roots` setting, default `~/.codex/sessions`. A missing folder is not an error.

**Cost of this choice:** without raw lines, a parser mistake can be repaired only while the session files are still on disk. That is the trade for not copying prompts and code into the database.

### D26. Field mapping

| Event column | Codex value |
|---|---|
| `request_id` | `response_id` (the dedupe key) |
| `input_tokens` | `input_tokens - cached_input_tokens - cache_write_input_tokens` (D26a) |
| `cache_read_tokens` | `cached_input_tokens` |
| `cache_write_5m_tokens` | `cache_write_input_tokens`, with a 1.25 multiplier (the 30-minute price) |
| `output_tokens` | `output_tokens` |
| `thinking_tokens` | `reasoning_output_tokens` (already inside output, never added) |
| `session_id` | `thread_id` |
| `project_id`, `git_branch` | from `session_meta` and the turn's `cwd` |
| `speed` | `fast` when the service tier is `priority` |
| `effort`, `entrypoint` | reasoning effort; `originator` |

Running totals are never stored; they serve only as a check. A record whose cached and cache-write counts together exceed its input is rejected and counted, not clamped.

**D26a, resolved 2026-12-15:** cache-write tokens are inside `input_tokens`. OpenAI's usage reference describes `input_tokens` as "including cached and cache-write tokens", and its prompt-caching guide works the same subtraction. The default cache lifetime is 30 minutes at 1.25x input. These are API documents; that Codex's file uses the same convention is inferred from the matching field names, since every Codex value so far is 0. The first non-zero value is to be checked by hand.

**Naming debt, accepted:** the column would hold 30-minute writes under a `5m` name. The rename belongs with the Postgres schema in `spec-engineering-cost-service.md`.

### D27. Fork lineage

**Recommendation:** a small table `session_lineage (source, session_id, parent_session_id)`, filled from `forked_from_id`. Steward needs the parent to cost an Astra trial that spans a fork. Costs are never rolled up silently: each thread shows its own requests, and the parent is a link.

### D28. Prices

**Recommendation:** add `[providers.openai]` to `pricing.toml` with the nine models in 1.2, plus fast modifiers.

- **What cost means:** API list price, as for Claude. ChatGPT Plus goes in as a subscription row.
- **Long context:** do not apply it to the `codex` source, because OpenAI's own rate card exempts Codex under a ChatGPT sign-in. Record the rates in the file's notes for a later API source. No request so far is near the threshold (largest input: about 60,000).
- **Cache writes:** price them at list, although Codex does not charge for them, and say so in `cost-methodology.md`. The effect today is zero.
- **`valid_from`:** OpenAI's API changelog (https://developers.openai.com/api/docs/changelog, accessed 2026-12-15) dates the releases: GPT-6.3 Astra 2026-12-11, GPT-6.2 Astra and Sol 2026-11-17, GPT-6.1 Terra 2026-10-26, GPT-6.1 Sol 2026-09-29, GPT-6 Sol and Luna 2026-09-22, GPT-6 Astra 2026-09-03. GPT-5.6 Luna starts at its 2026-07-30 price cut, because the earlier price has not been read. Before each row is written, confirm that today's price also applied on its release date.
- **Drift checker:** it reads Anthropic's page only. Mark the OpenAI block as hand-checked at release, and extend the checker in phase 4. Until then a price change could go unnoticed.

### D29. Limits carry a provider

**Recommendation:** add `provider TEXT NOT NULL DEFAULT 'anthropic'` to `rate_limit_snapshots`, rebuild its unique index to include it, and filter every reader by provider. Codex windows map by length (300 minutes, 10,080 minutes), not by the labels `primary` and `secondary`. An unknown length is stored and reported as unknown.

A Codex reading is only as fresh as the last Codex request, so it goes stale when Codex is idle. The existing `fresh_at` rules (D13) cover this.

### D30. Budget tools show Codex separately

**Recommendation:** `budget_status` gains a separate OpenAI section with its own windows and pressure. Claude's pressure level, `pressure_driver` and the hook's notices stay exactly as they are, driven by Claude alone.

- The two are never merged into one level (Steward).
- `usage_summary` can group and filter by provider. Its default stays Claude only, so figures other sessions rely on do not shift.
- `gpt-6.3-astra` is not offered as a subagent model in advice (Steward).

### D31. Dashboard

**Recommendation:** restore the provider filter, defaulting to all providers, and label the total when it covers more than one.

### D32. OpenAI API usage (design proposed, not signed off)

**Superseded in detail by section 10**, which rests on a real usage test and replaces the recommendation below where they differ.

The maintainer wants API use tracked. OpenAI has two organization endpoints, both called with an admin key:

| Endpoint | Gives | Limits |
|---|---|---|
| `/v1/organization/usage/completions` | Tokens by model, project, key and service tier, with cached and cache-write counts split out; buckets of one minute, hour or day | Totals per bucket, not per request; no long-context field |
| `/v1/organization/costs` | Actual cost by line item, project and key | Daily buckets only |

**Recommendation:**

- A separate source kind, `openai_api`, in its own crate, so API and Codex usage never mix.
- Hourly usage buckets, stored in their own table. A recent bucket can still grow, so each read replaces it; `events` holds one row per request and ignores repeats, which is the wrong rule here.
- Cost comes from the costs endpoint, because it is what OpenAI says it charged. Our list-price estimate is shown beside it as a check; it cannot see long-context surcharges.
- The admin key lives in 1Password and reaches the process through `op-env`. It is never written to the config file or the database.
- Whether these endpoints include Codex under a ChatGPT sign-in is not stated. Check for overlap with Codex totals before adding the two together.

**Needs from the maintainer:** an admin key, and confirmation of whether any API spend exists yet. If there is none, the parser can be built on fixtures, but the real-data check has to wait.

### D-R18. Energy for GPT-6 models

**Recommendation:** ship with no factor, shown as missing. The file has GPT-4o, GPT-5, o3 and GPT-4.1 nano only, and OpenAI publishes no per-model energy. Estimating GPT-6 from price, as was done for Claude models, is a methodology choice that needs its own pass through `research-cadence.md`. Usage is captured from day one, so a later factor fills in history.

---

## 3. Phases

| Phase | Contents | Needs |
|---|---|---|
| 1 | D25, D26, D27, D28, and the provider filter in `usage_summary`: Codex usage and cost per thread | D24 to D28 |
| 2 | D29, D30: Codex limits beside Claude's | Phase 1 |
| 3 | D32: OpenAI API usage and cost | D32 sign-off, an admin key |
| 4 | D31, the drift checker, D-R18 | Phase 1 |

Phase 1 answers Steward's first need (tokens and cost per Codex thread), phase 2 the second (headroom, so Astra can take overflow when Fable is short).

The `usage_summary` default has to land in phase 1 with the ingester. Otherwise Codex cost would appear in figures Claude sessions already read.

**Migrations** are forward-only and additive: the `sources` row and `session_lineage` in phase 1, the provider column in phase 2. This is also to be stated in each migration header and in the CHANGELOG.

**Release timing:** no Studio upgrade on Thu 2026-12-17 or Fri 2026-12-18; other sessions depend on the live hook and budget readings then (Steward).

## 4. Tests and release gate

- Redacted fixtures only: both file shapes, a fork, a duplicate, a non-zero cache write, a truncated last line.
- The two real files must give 22 events, 59,709 uncached input, 680,832 cached and 18,088 output tokens. A rescan must add none.
- A check that no stored column holds prompt or tool text.
- Claude totals, limits and hook output unchanged on a copy of the production database.
- One priced GPT event through every path in the `cost_sql.rs` agreement test.

## 5. Maintainer's answers, 2026-12-15

1. **Machines:** Codex runs on the laptop and on the Studio.
2. **API use:** to be included as a tracked item (D32).
3. **Freeze:** the Platform freeze (2026-12-20 to 2026-12-27) does not bind this repo.
4. **Owner:** the Tokenscale session that wrote this document.

## 6. Still open

- **The laptop's files do not reach the Studio.** The existing mirror, `~/.claude-synced/laptop/projects`, holds nothing newer than 2026-08-23. Codex on the laptop needs the same transport, for example `~/.codex/sessions` mirrored to `~/.codex-synced/laptop/sessions` and listed in `codex_roots`. A mirror copies full session files, prompts included, between the two machines; TokenScale still stores only the numbers.
- **A separate macOS account for Astra** is proposed, not approved. Steward would prefer a usage-only export to a shared folder. D25 allows for it; nothing is built for it now.

## 7. Phase 1 build (v0.1.33)

Built 2026-12-15. Crate `tokenscale-ingest-codex`, migration `20261215000001_codex_source` (forward-only), `pricing.toml` 1.8, a provider filter on the budget connector's usage queries.

**Choices made while building, for the maintainer to confirm:**

1. **Chat folders lose their name.** Codex runs a chat that has no project in `~/Documents/Codex/<date>/<words from the first message>`. That folder name is a preview of the conversation, so it is stored as `~/Documents/Codex`. Found on the real files: one of the two threads ran there.
2. **Seven of nine models priced.** GPT-6.1 Terra and GPT-5.6 Luna have no release-day price on record and stay unpriced (counted as missing pricing). Neither appears in the data.
3. **Fast mode priced for GPT-6 Astra only.** Today's pricing page shows Fast at 2x for every model, but only GPT-6 Astra's launch post dates it. A Fast request on GPT-6.3 Astra is therefore priced at Standard and counted as `events_fast_premium_unsourced`, the same rule as Mythos 5.2 on the Anthropic side. None so far.
4. **The dashboard's default includes Codex.** The API's `provider=all` default now adds Codex to dashboard totals (1.47 USD so far). The provider filter in the dashboard itself is phase 4 (D31). The budget connector, hook and `tokenscale budget` commands count Anthropic only.
5. **Default roots include `~/.codex/archived_sessions`**, so archived threads are not lost; response-id dedupe makes overlap harmless.
6. **`scan --rebuild` deletes Codex events too**, and can restore only the responses whose files remain, since no raw line is kept. `--rescan` forgets which files were read.
7. **The budget connector does not scan Codex** when it brings usage current; `serve` and `tokenscale scan` do. Its figures exclude Codex anyway.
8. **The health endpoint lists `openai`** among providers, because it reads `sources`.

**Release gate (smoke on a copy of the production database, 2026-12-15):** migration applied, `quick_check` ok. With Claude Code roots pointed at an empty folder, so the Claude rows stayed fixed: the two Codex session files gave 22 responses, 59,709 uncached input, 680,832 cached input and 18,088 output tokens, 59 reasoning tokens, no raw line, one fork linked, two threads (one in the Platform-astra worktree, one in `~/Documents/Codex`). A second scan added nothing. The dashboard API priced the threads at 1.02 and 0.45 USD. The budget connector's 366-day totals were identical before (0.1.32) and after: 138,300 events, 35,814.37 USD, and the same fast and subagent shares. 395 tests pass; clippy adds no warning; the drift detector's tests and a live run pass.

**Seen, not changed:** the sessions API reports `co2eG: 0.0` for a Codex thread whose energy is `null` (all events missing a factor). A zero there reads as "no emissions" rather than "unknown". Whether the dashboard shows it that way was not checked; it applies to any unfactored model, and belongs with D-R18.

## 8. Phase 2 build (v0.1.34)

Built 2026-12-20. Migration `20261220000001_codex_limits` (forward-only), limit readings in `tokenscale-ingest-codex`, provider-aware readers in `tokenscale-store`, the `openai` section in `budget_status`, and `provider` in `usage_summary`.

**Sampled first.** The six session files on the Studio (2026-12-14 to 2026-12-18) hold 101 `token_count` messages. Every one carries `rate_limits` with `limit_id: "codex"`, a `primary` window of 300 minutes and a `secondary` of 10,080, each with `used_percent` and `resets_at` in epoch seconds, plus `plan_type: "plus"` and a `credits` block. Readings from threads running at the same time rise in step, so the figure is account-wide, as D29 assumed. `resets_at` varies by a second between threads; the existing same-instance rule (within a minute) covers it.

**Choices made while building, for the maintainer to confirm:**

1. **The provider is an argument, not a field of the reading.** The store's insert and read functions take the provider; the existing Claude functions call them with `anthropic`. Every reader therefore names one provider, and no call can return both.
2. **The migration makes the next scan re-read the Codex files.** v0.1.33 had already marked them as read. Clearing their `_ingest_file_state` rows brings the limit readings in without a manual `scan --rescan`, which would also re-read every Claude Code transcript.
3. **`budget_status` reads the Codex files itself.** This changes choice 7 of section 7 for limits: the connector now runs the Codex scan when a tool asks for Codex's limits, so the section is current without `serve`. New Codex responses found on the way are stored too; Claude's figures are filtered by provider and do not see them. The hook does not run it.
4. **The section is `openai`, with `product: "Codex"`,** and appears only when Codex readings exist.
5. **Same thresholds.** Codex's pressure is judged with the configured warn and critical percentages, the ones Claude's windows use.
6. **Every report is kept:** two rows per Codex response, no thinning. A reading's age is the point of the section, and the volume is small.
7. **Unknown lengths and other limits.** A window of any other length is stored as `unknown` with the length as its scope. A `limit_id` other than `codex` becomes the scope of a separate window. Neither has been seen.
8. **Plan type, credits and limit-reached flags are not stored.** Nothing reads them yet, and a column added later costs nothing.
9. **`group_by: "provider"` counts every provider** unless `provider` is given; every other grouping stays Claude only by default.
10. **Codex events are left out of the missing-captures count.** The count drives a note that recommends `tokenscale backfill captures`, which cannot apply to them.

**Steward's conditions.** The two providers are never merged into one level: a test requires `budget_status` with the `openai` section removed to equal the answer given without Codex. `gpt-6.3-astra` is not offered as a subagent model: `model_rates` lists Anthropic rows only, and the section carries no model name.

**Release gate (smoke on a copy of the production database, 2026-12-20):** migration applied, `quick_check` ok. Claude Code roots pointed at an empty folder and the collector off, so Claude's rows stayed fixed. The scan read the six Codex files again: 202 limit readings, 100 responses skipped as already stored, none new; a second scan added nothing. `usage_summary` since 2026-01-01 was identical with the released 0.1.33 binary and this build: 143,236 events, 36,314.14 USD. `budget_status` gave the same pressure, driver and windows for Claude, with the same set of keys apart from `openai`. The Codex section reported both windows as not current, correctly: the five-hour window had reset since its last reading and the seven-day reading was 1 d 11 h old. `usage_summary` with `provider: "openai"` gave 100 responses and 6.80 USD on `gpt-6.3-astra`; grouped by provider it gave the two rows. `model_rates` listed no GPT model. 402 tests pass; clippy adds no warning.

**Owed after release:** regenerate the eval suite in `plugin/` (`gen_evals.py`), because the server's instructions and two tool descriptions changed, and add a case for the `openai` section.

## 9. Upgrading while an older process is running (D33 to D35)

**Status:** proposed 2026-12-21 and signed off by the maintainer the same day: D33 approved; D34 with `serve` restarting itself on the new version "unless you see a good argument otherwise"; D35 approved; and the v0.1.34 CHANGELOG entry to carry the note on affected installs. Built as v0.1.35; what the build does differently from the text below is listed under "As built" at the end of this section.

### What happened on the Studio, 2026-12-21

All times UTC, from `_sqlx_migrations`, `_tokenscale_meta`, `_ingest_file_state` and the process list.

| Time | Event |
|---|---|
| 2026-12-19 19:00 | `tokenscale serve` 0.1.33 starts under launchd and keeps running |
| 17:08 | Homebrew installs 0.1.34. Nobody asked this session to; the service is not restarted |
| 17:13:38 | A new Claude Code session starts `tokenscale mcp`. It is 0.1.34, opens the database and applies migration `20261220000001`, which clears the Codex rows of `_ingest_file_state` |
| 17:14:11 | The 0.1.33 `serve`, still running, scans. It finds the Codex files unread, reads them without their limit readings, and marks them read |
| 18:41 | Found during the planned upgrade: schema at v0.1.34, no `openai` row in `rate_limit_snapshots`, seven Codex files marked read |

Repair, by hand: the service was restarted, the seven Codex rows of `_ingest_file_state` were deleted, and a scan brought in 216 limit readings. No event was lost or duplicated, and `quick_check` passed.

Three separate faults are in that timeline.

1. **A marker any binary can write.** `_ingest_file_state` records that a file was read, not what was read from it. `upsert_file_state` is an `ON CONFLICT DO UPDATE` on `mtime_ns`, `len` and `last_scanned_at`, so an older binary that reads a file leaves a row a newer one accepts.
2. **An old process keeps writing to a newer schema.** The refusal to open a newer database (exit code 3, v0.1.22) is checked once, when the process opens the file. `serve` had opened it two days earlier. About twenty `tokenscale mcp` processes from before the upgrade were in the same position.
3. **Any command migrates.** Every command opens the database through `Database::open`, which applies pending migrations: `mcp`, `hook` and `statusline` included. The CHANGELOG says "back up first if you may need to go back", but here the migration was applied by a session start, five minutes after a package upgrade, with no backup taken. The backup made at 18:41 already carried the new schema.

### D33. A file is read only when this build's reader has read it

**Recommendation:** add one column, `reader_stamp TEXT`, to `_ingest_file_state`. A reader writes `<reader version>:<mtime_ns>:<len>` when it marks a file, and skips a file only when the stored stamp equals the one it would write. Each ingester carries its own reader version, a small integer raised whenever it starts storing something more from the same files (the Codex reader would have gone from 1 to 2 in v0.1.34).

- An older binary cannot produce a matching stamp. If it inserts a row, the stamp is NULL. If it updates one, it changes `mtime_ns` and `len` and leaves the stamp behind, so the stamp no longer matches the file. Either way the next current scan reads the file again.
- A version number alone would not be enough: an older binary updating an existing row would leave the newer number in place.
- Raising a reader version replaces "clear the file state in a migration", which is what failed here.
- Cost: the first scan after upgrading reads every file once, as the `len` column did in May 2026. On the Studio that is the full Claude Code re-read, some minutes. Events already stored are skipped as duplicates.
- Limit: this repairs what a re-read can repair, which is side tables such as limit readings and tool data. An event an older binary inserted keeps the columns it wrote, because inserts ignore duplicates; filling those in is what `scan --rescan` does. D34 is what stops the older binary writing in the first place.

**Migration:** forward-only and additive, one nullable column. To be stated in the migration header and the CHANGELOG as well.

### D34. A running process stops writing when the schema passes it

**Recommendation:** before each batch of writes (every scan tick in `serve`, every refresh in `mcp` and `hook`, every spool ingest), read `_tokenscale_meta.last_migrated_by_version`. If it is newer than the running binary:

- `serve` logs one line and exits with code 3. Under the Homebrew service it is not restarted (the plist restarts on a crash, not on a clean exit code), so the docs must say to restart it; or it exits non-zero in a way launchd restarts, which then starts the new binary. Which of the two is a choice for the maintainer.
- `mcp` and `hook` stop ingesting and answer from what is stored, with a note that tokenscale was upgraded and the session should be restarted.

This cannot reach binaries already released: 0.1.33 and 0.1.34 will keep writing to a schema newer than themselves. It protects every upgrade after the release that carries it.

### D35. Who may migrate, and the backup

**The question:** should a hook or an MCP server starting up be allowed to change the schema?

**Recommendation:** only `serve`, `scan` and a new `tokenscale migrate` apply migrations. `mcp`, `hook` and `statusline`, on finding a pending migration, do not apply it: the hook stays silent, the status line still spools, and the MCP tools answer with an error that names the command to run. Before a migrating command applies anything, it writes a copy of the database to `backups/tokenscale-pre-<version>-<date>.db` and keeps the two newest, unless `[storage] backup_before_migrate = false`.

- With this, "back up first" stops being advice nobody can follow when Homebrew upgrades unattended.
- Cost: the copy is the size of the database (2.6 GB on the Studio, about ten seconds) and it happens once per schema release.
- The alternative, leaving every command able to migrate and adding only the automatic backup, keeps sessions working without a manual step but puts a multi-gigabyte copy inside an MCP server's startup, where Claude Code may time it out.

### Order

D34 and D35 are code only. D33 touches the schema. All three could ship together as v0.1.35; D33 alone would have prevented the missing limit readings, and D35 alone would have left a pre-migration backup.

**Affected installs today:** any machine that had `serve` 0.1.33 running when 0.1.34 was installed has no Codex limit readings until `tokenscale scan --rescan` is run. The CHANGELOG entry for v0.1.34 says so since 2026-12-21.

### As built (v0.1.35)

The three decisions are built as signed off. Where the build departs from the wording above, and what was measured:

1. **D33.** Migration `20261221000001_reader_stamp.sql`, forward-only, one nullable column. Reader versions: Claude Code 1, status line spool 1, Codex 2. The test `a_file_marked_by_an_older_binary_is_not_current` writes to the table with v0.1.34's own statement.
2. **D34 compares migrations, not version strings.** The check is "does `_sqlx_migrations` hold a version this binary does not ship", the same condition the startup refusal rests on. `last_migrated_by_version` is only read to name the newer version in the message. A release that changes no schema therefore stops nobody.
3. **D34, how `serve` restarts.** The Homebrew plist restarts a job only when it died of a crash signal, and with `ThrottleInterval` 300 only up to five minutes later; getting launchd to restart it would have meant aborting on purpose, which leaves a crash report each time. Instead `serve` replaces itself (`exec`) with the program it was started as. Under the service that is the `opt` link, which names the upgraded binary. It needs nothing from the service manager, so it behaves the same under systemd and in a terminal. It cannot loop: a replacement that is no newer refuses the database at startup with exit code 3, and that path does not restart. Where the replacement cannot be started, and on non-Unix builds, the process exits with code 3. The check runs at each scan tick, so a server with `scan_interval_seconds = 0` is not watched; it also writes nothing.
4. **D34 and D35 do not concern the hook or the status line.** The text above lists them among the commands that open the database. They do not: both write spool files only, by design. Nothing changes for them.
5. **D35, who migrates.** `serve`, `scan`, `migrate`, and also `init`, whose documented job is to create or update the database. `mcp`, every `budget` command, `backfill captures` and `audit pricing-launch-dates` refuse with a message naming `tokenscale migrate`. A database that does not exist yet is created by any of them. The MCP server starts regardless and retries the open on each tool call, so a session started between the package upgrade and the migration does not need restarting.
6. **D35, the backup's name.** `backups/auto-pre-<version>-<UTC time>.db`, not `tokenscale-pre-<version>-<date>.db` as proposed: backups made by hand already use the proposed pattern, and pruning to two would have deleted them. Only `auto-pre-*` files are pruned. The copy is `VACUUM INTO` under a `.partial` name, renamed when complete. A failed copy stops the migration.
7. **Measured on a copy of the Studio database, 2026-12-21:** backup 6.7 seconds and 2.51 GB for a 2.56 GB database; the one-time re-read 21 seconds for 3,622 transcripts and 7 Codex files (183,070 duplicates skipped, none inserted twice). Replaying the 2026-12-21 fault on the copy, the next scan restored all 216 Codex limit readings.

**What v0.1.35 does not fix:** v0.1.34 and earlier have none of this. During the upgrade to v0.1.35 itself, an older `serve` or MCP server still running keeps writing as before; D33 makes its file marks harmless, and nothing else it writes is known to be wrong. From v0.1.35 on, the sequence is: the package is upgraded, nothing migrates until the service is restarted or `tokenscale migrate` is run, and until then new sessions are told so.

## 10. OpenAI API usage in detail (D36 to D41)

**Status:** proposed 2026-12-21 and signed off by the maintainer the same day ("Agreed on all"), with two answers: the admin key is to be kept in the Claude vault of 1Password, and the key in use is already limited to reading usage. Built the same day and not yet released; see "As built" at the end of this section. The check against real data passed on 2026-12-22 (UTC), after the key was moved to the Claude vault.

### Evidence, 2026-12-21

A usage test was run that day by the model-eval session, with the maintainer's go: 20 synthetic requests in one project, 10 each on GPT-6.3 Astra and GPT-6 Luna, two of them asking for service tier `priority`. Its per-request record was compared with OpenAI's organization endpoints, read with an admin key between 21:49 and 22:33 UTC. The documentation was read the same day by a subagent, which saw page summaries and only part of the long usage page; a point marked "docs" below needs a second look before it is quoted anywhere.

| Question | Finding | From |
|---|---|---|
| Do the counts agree? | Exactly. 20 requests; 22,780 input tokens, of which 220 uncached, 16,824 cached and 5,736 written to cache; 467 output | Test |
| What does `input_tokens` include? | Cached and cache-write tokens. `input_uncached_tokens` is given separately | Test |
| Cache-write lifetimes | Split: `input_cache_write_30m_tokens` and `input_cache_write_12h_tokens` | Test |
| Reasoning tokens | Not reported. They are inside output only | Test |
| Bucket widths, usage | `1m`, `1h`, `1d`. `15m` is refused. Page limits 1,440, 168 and 31 buckets | Test, docs |
| Bucket widths, costs | `1d` only; `1h` is refused. Up to 180 buckets a page | Test, docs |
| Grouping, usage | `project_id`, `user_id`, `api_key_id`, `model`, `batch`, `service_tier` all at once works. Docs add `api_source` and `completion_window` | Test, docs |
| Grouping, costs | `project_id`, `line_item`, `api_key_id` works. Docs add `user_id`, `model_family`, `api_source`, `completion_window` | Test, docs |
| Service tier | A `priority` request comes back as `fast` and is reported as `fast-tier`; others as `default` | Test |
| Cost fields | `amount` and `list_amount` (list price before discounts; docs say null before 2026-12-17), `line_item`, and when grouped `model`, `model_family`, `token_type`, `quantity`. Line items read like "fast mode \| gpt-6.3-astra, input" | Test, docs |
| Do costs match our prices? | Yes, to the last digit: 0.03752232 USD, equal to the buckets priced from `pricing.toml` 1.9 | Test |
| How late is the data? | Requests at 21:41 were in both endpoints by 21:49. Whether a closed bucket can change later is not documented and not yet tested | Test, docs |
| Refused requests | 20 requests refused with HTTP 429 (no credit) at 19:14 appear in neither endpoint | Test |
| Is Codex in here? | No. Codex under its ChatGPT sign-in made 135 responses on the Studio from 2026-12-14 to 2026-12-21; the organization's usage since 2026-12-01 holds only the 20 test requests | Test |
| Personal data in results | `user_id` on usage rows; `user_email`, `organization_name` and `project_name` on cost rows | Test |
| Can the key be read-only? | The create-key reference shows a name and an expiry, no scope. A help article speaks of "Usage API read access". Unresolved | Docs |
| Other usage endpoints | Embeddings, images, audio, moderations, vector stores, code interpreter, web search calls, file search calls. Not sampled | Docs |

### D36. A source of its own, stored as buckets

**Recommendation:** source kind `openai_api`, provider `openai`, in a new crate. One table, `api_usage_buckets`, one row per hour, project, key, model, service tier and batch flag, holding the request count and five token counts (uncached input, cached input, 30-minute writes, 12-hour writes, output).

- Buckets are not events. `events` is one row per request with insert-and-ignore; a bucket is a total that is read again and replaced. Putting buckets in `events` would give every per-request query a row that is really many requests.
- Hourly, not per minute: an hour is what the cost side and the budget tools can use, and a day at one-minute width is 1,440 rows per key and model.
- The table carries a `provider` column so Anthropic's organization usage report can use it later. Nothing is built for Anthropic here.
- Each read fetches the last 48 hours and replaces those rows; older rows are left alone. 48 hours is a guess until the revision question below is answered.
- No energy figure: there is no factor for the GPT-6 models (D-R18). These buckets count as missing a factor.

**Migration:** forward-only and additive (the `sources` row and the tables of D36 and D37).

### D37. Cost is what OpenAI billed, with ours beside it as a check

**Recommendation:** a second table, `api_cost_lines`: one row per day, project and line item, with `amount` and `list_amount`. Each read replaces the last seven days. Reports show the billed amount as the cost of API use. The buckets priced from `pricing.toml` are shown beside it, and a difference beyond rounding is reported as a note.

- This is the first source where a dollar figure is money spent. Everything else in TokenScale is a list-price estimate of subscription use. The two must never be added together (see D40).
- The comparison doubles as a price check for OpenAI: when our file is wrong or OpenAI changes a rate, the two columns part. On 2026-12-21 they agreed exactly, and the same comparison is what showed Fast mode billed at 2x.
- Costs cover every line item, including the usage endpoints D41 leaves out, so the money is complete even where the token detail is not.

### D38. What is not stored

**Recommendation:** store project ids and key ids. Do not store `user_id`, `user_email`, `organization_name`, `organization_id` or `project_name`. Requests do not ask for the user grouping at all.

- A key id is an identifier, not a secret; it is what lets a report say which key spent what.
- A project can be given a readable label in the config file, which stays on the machine. The API's own names are not copied into the database.

### D39. The admin key

The constraint from Steward: the key is held in 1Password and never given to a Claude session.

**Recommendation:**

- A one-shot command, `tokenscale collect openai-api`, is the only code that reads the key, and only from the environment variable `OPENAI_ADMIN_KEY`. It reads the two endpoints, writes the tables, and exits.
- The key is never read from the config file and never written to the database, a spool file or a log. Error text from OpenAI is passed through a filter that removes the key before it is logged.
- `serve`, `mcp`, the hook and the status line never hold the key. They read the stored tables. A Claude session therefore sees figures, never the credential.
- The command is run on a timer by something outside TokenScale that can supply the variable from 1Password, for example a launchd agent that wraps it in `op-env --strict`. With no key in the environment the command says so and exits; nothing else is affected.

**For the maintainer to decide:** how the Studio supplies the key unattended. The choices seen:

| Choice | Unattended | Cost |
|---|---|---|
| A 1Password service account that can read the item, used by a launchd agent | Yes | A service-account token on the Studio; the item must be in a vault that account can read |
| Run the command by hand when a figure is wanted | No | Figures are as old as the last run, and the tools must say so |
| A macOS Keychain item read by the launchd agent | Yes | The key leaves 1Password, against the constraint as written |

The first is recommended. Because no read-only scope was found for admin keys, the key can also manage the organization; the short-lived, single-purpose process is what limits its exposure.

### D40. Reporting: never merged with Codex or Claude

**Recommendation:**

- `usage_summary` keeps its meaning: `provider: "openai"` is Codex. API use is asked for by name with a new option, `source: "openai_api"`, and answers with billed cost, the list-price check, tokens and requests by model, project or key. No default changes.
- `budget_status` gains nothing in the first build. API use has no window or limit to assess.
- A later step, not part of this sign-off: a "metered spend this month" line for sessions whose policy forbids unapproved metered spend. It is the one figure here a Claude session might act on, so it deserves its own decision.

### D41. Which endpoints

**Recommendation:** the completions usage endpoint and the costs endpoint only. Embeddings, images, audio, web search calls and the rest are left out until some use of them exists; their cost still arrives through D37.

### Tests and release gate

- Fixtures made from the 2026-12-21 responses with every id replaced.
- On real data, the test day must give 20 requests, 22,780 input tokens (220 uncached, 16,824 cached, 5,736 written), 467 output tokens and 0.03752232 USD, with the list-price check equal to the bill. A second read must change nothing.
- A check that no stored column holds a user id, an email or a name, and that the key appears in no file or log line.
- Claude and Codex figures unchanged on a copy of the production database.

### Still to check before building

1. **Do closed buckets change?** Read the 2026-12-21 buckets again on 2026-12-22 and a week later. This sets the replace window of D36 and D37.
2. **Read-only keys.** Confirm in the OpenAI console whether an admin key can be limited to usage reading. If it can, D39 should require it.
3. **Codex with an API key.** The no-overlap finding holds for Codex under a ChatGPT sign-in. Codex run with an API key would appear in both sources; the two are never summed (D40), so nothing double-counts, but the docs should say so.

### As built (unreleased)

1. **D36.** Migration `20261221000002_openai_api_usage.sql`, forward-only: the `openai_api` row in `sources`, and the tables `api_usage_buckets` and `api_cost_lines`. New crate `tokenscale-ingest-openai-api`. A read replaces exactly the buckets and days the provider returned, in one transaction, and stores nothing unless every page of both endpoints was read. Bucket length is stored as 3,600 seconds whatever the provider says about the hour still in progress, so a bucket keeps one identity across reads.
2. **D37.** `PricingFile::bucket_list_price` prices a bucket from `pricing.toml`, with the Fast modifier where one covers the model and day. A test prices the four buckets of the 2026-12-21 usage test and requires 0.03752232 USD, the bill.
3. **D38.** Nothing in either table can hold a user, an e-mail address or a name; a test reads pages that carry all of them and searches every stored column. Project labels come from `[openai_api] project_labels` in the config file.
4. **D39.** `tokenscale collect openai-api` reads `OPENAI_ADMIN_KEY` from the environment before it opens anything, exits 2 when it is not set, and passes every provider error through a filter that removes the key. `--days N` (up to 180) reads further back for a first run. It is not a migrating command (D35). Nothing schedules it yet: the timer is outside TokenScale, and `docs/data-sources.md` has an example.
5. **D39, the key's home.** The maintainer chose the Claude vault. That vault is readable by the service account every Claude session on the Studio holds, so the separation Steward asked for is kept by what the code does, not by the vault: no TokenScale process that a session starts (`mcp`, the hook, `budget`) reads the variable, and the key is limited to reading usage. If the stricter reading is wanted, the item moves to a vault only the timer's service account can read and nothing in TokenScale changes.
6. **D40.** `usage_summary` takes `source: "openai_api"` and then answers with `billed_cost_usd`, `list_price_check_usd`, their difference, tokens and requests grouped by model, project, key or day, the largest billed line items, and a stale flag when the last read is missing or over 26 hours old. Periods are whole UTC days, 30 by default. `provider`, `project` and `hours` are refused with it. Without `source` nothing changes. `tokenscale budget usage-summary --source openai_api` is the shell form.
7. **D41.** Completions usage and costs only.

**Tests:** 424 pass (410 before). On a copy of the Studio database: the migration applied with its automatic backup, `collect openai-api` refused before the migration and exited 2 with no key, the report said the data had never been read, and events, limit readings and `quick_check` were unchanged.

**The real-data check (2026-12-22 04:23 UTC, on a copy of the production database):**

- `collect openai-api --days 3` stored 4 usage rows and 20 cost lines: 20 requests, 22,780 input tokens (220 uncached, 16,824 cached, 5,736 written), 467 output tokens, 0.03752232 USD billed. The report gave a list-price check equal to the bill (difference 0). A second read left every row identical. Events were untouched and `quick_check` passed. The copy is deleted.
- **A finding, and a change made because of it.** That night the endpoints were slow and unreliable for every request shape tried: answers took 35 to 57 seconds, and about half the requests returned HTTP 500 or 504 or did not answer. The first build's 30-second timeout and single attempt could not complete a read. The collector now allows 120 seconds per request and makes up to four attempts (pauses of 3, 10 and 30 seconds) on HTTP 5xx, HTTP 429 or no answer; a refusal (400, 401, 403) is not retried. Transport errors now name their cause. The rule that nothing is stored unless every page was read is unchanged.

**Not done:**

- **Do closed buckets change?** The 2026-12-21 21:00 bucket and the day's cost lines were the same seven hours later (the read above). One more read is due about 2026-12-28; the 48-hour and 7-day replace windows are provisional until then.
- **The timer on the Studio.** Installed 2026-12-22, after v0.1.36 went live there: a launchd agent runs `tokenscale collect openai-api` hourly, with the key supplied from 1Password by a service account that can only read. The agent and its wrapper are the maintainer's own machine configuration and are not part of this repository; the product's side is unchanged (one environment variable, any scheduler). First live read: 20 requests, 0.03752232 USD, equal to the real-data check.
- **An older binary and the new config section.** A config file with `[openai_api]` is refused by v0.1.35 and earlier, which reject unknown sections. Add the section only after upgrading.

