# Changelog

Notable changes per release. Format loosely follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Versioning follows [SemVer](https://semver.org/spec/v2.0.0.html).

Newest releases on top. Unreleased changes accumulate under `## Unreleased`.

---

## Unreleased

---

## v0.1.36, 2026-12-22

**Claude Opus 5.6 and Claude Sonnet 5.6, and OpenAI API usage.** Two additions. The first gives the two models launched on 2026-12-21 their price and energy rows; events already stored for them showed 0.00 USD under v0.1.35 and are priced once this build's `serve` has started, because cost is computed when it is asked for. The second is phase 3 of `docs/roadmap-openai-codex-source.md`.

**After upgrading:** restart the service (`brew services restart tokenscale-cli`) or run `tokenscale migrate`. The migration is FORWARD-ONLY; a backup is written first (`backups/auto-pre-0.1.36-<time>.db`).

- **Claude Opus 5.6 and Claude Sonnet 5.6.** Both launched on 2026-12-21 (`docs/roadmap-model-additions-5-6.md`, D1 to D5, signed off 2026-12-22).
  - **Prices (`pricing.toml` 1.10):** `claude-opus-5-6` at 4 / 20 USD per MTok with cache reads at 0.20, and `claude-sonnet-5-6` at 2 / 10 with cache reads at 0.10, both from 2026-12-21 and both identical to their 5.5 predecessors. Both join the US-only inference modifier (1.1x). Opus 5.6 gets a Fast mode modifier at 2x; on launch day that price applied on Google Cloud only, and the row is in place so a fast event is never priced at the standard rate.
  - **Energy (`environmental-factors.toml` 0.10):** each model is held flat against its predecessor (Opus 288 / 1,440 Wh per MTok, band 45; Sonnet 195 / 965, band 40). Both rows are estimates: Anthropic published no compute or energy statement for either model.
  - **Lifecycle notes:** Opus 4.5 is deprecated (retires 2027-01-22) and Sonnet 4.5 is retired on Anthropic's platforms. No rate changes.
  - **Drift detector:** tracks both models, with the 0.05x cache-read rule of the pricing page's footnote 2. Snapshot re-captured 2026-12-22.
- **Fast mode priced for GPT-6.3 Astra and GPT-6 Luna.** `pricing.toml` 1.9 adds a 2x Fast-mode modifier for both, valid from 2026-12-21. No published statement dates Fast mode for either model; the date is the first day OpenAI's costs API showed it billed at 2x, in a usage test whose token counts and Standard rates matched this file exactly. Earlier Fast requests on these models stay priced at Standard and counted as unsourced. No stored figure moves: no Codex event so far is in Fast mode. Details in the corrections log of `docs/cost-methodology.md`.
- **OpenAI API usage, with the cost OpenAI billed.** Phase 3 of `docs/roadmap-openai-codex-source.md` (D32, worked out as D36 to D41, signed off 2026-12-21).
  - **A new command, `tokenscale collect openai-api`,** reads OpenAI's organization usage and costs endpoints and stores hourly usage totals (by project, key, model, service tier and batch flag) and daily billed cost by line item. Each run re-reads the last 48 hours of usage and 7 days of cost and replaces them; `--days N` reads further back. It needs an admin key in the environment variable `OPENAI_ADMIN_KEY`. The key is read from nowhere else and stored nowhere, there is no setting for it, and no other TokenScale process reads it. Nothing runs the command for you: put it on a timer under something that supplies the variable from your password manager (`docs/data-sources.md` has an example).
  - **A separate report.** `usage_summary` takes `source: "openai_api"` (`tokenscale budget usage-summary --source openai_api`): the billed cost, a list-price check computed from the stored tokens and `pricing.toml`, their difference, and tokens and requests by model, project, key or day. Billed cost is real money; it is never added to Claude or Codex figures, which are list-price estimates of subscription use, and no existing answer changes.
  - **Not stored:** user ids, e-mail addresses, and the organization's and projects' names, all of which the endpoints return. Projects can be labelled in the config file (`[openai_api] project_labels`).
  - **Codex is not in this data.** Codex under a ChatGPT sign-in does not appear in the organization's API usage (checked 2026-12-21), so the two sources do not overlap.
  - **Migration (FORWARD-ONLY):** `20261221000002_openai_api_usage.sql` adds the `openai_api` row to `sources` and two tables, `api_usage_buckets` and `api_cost_lines`. It changes no existing row. A binary older than this release refuses to open the database afterwards. The backup is written automatically before it applies.
  - **Config:** a config file with an `[openai_api]` section is refused by v0.1.35 and earlier. Add it only after upgrading.
  - **Slow or failing answers from OpenAI are retried.** Each request may take 120 seconds and is tried up to four times on HTTP 5xx, HTTP 429 or no answer. Nothing is stored unless every page of both endpoints was read.
  - **Checked against real data** on a copy of a production database (2026-12-22): 20 requests, 22,780 input tokens, 467 output tokens and 0.03752232 USD, equal to the bill and to the list-price check; a second read changed nothing.
  - **Tests:** 425 pass (410 at v0.1.35). The recorded pages of the 2026-12-21 usage test give exactly 20 requests, 22,780 input tokens, 467 output tokens and 0.03752232 USD, and the stored buckets priced from `pricing.toml` equal the bill. The check against the live endpoints is still owed.
- **Eval suite.** `plugin/` regenerated from the v0.1.35 connector, with an eighth case: a critical Codex limit must not hold back Claude subagents.

---

## v0.1.35, 2026-12-21

**Upgrading while an older tokenscale is still running.** Section 9 of `docs/roadmap-openai-codex-source.md` (D33 to D35, signed off 2026-12-21). On 2026-12-21 a v0.1.33 `serve` left running across the v0.1.34 upgrade read the Codex session files without their limit readings and marked them read, after a session's MCP server had applied the migration with no backup taken. Three changes, one for each fault.

- **A file is read only when this build's reader has read it (D33).** `_ingest_file_state` gains a `reader_stamp` column holding `<reader version>:<mtime_ns>:<len>`. A scan skips a file only when the stored stamp is the one it would write itself. An older binary cannot write a matching stamp: a row it inserts has none, and a row it updates keeps a stamp that no longer matches the file. Each reader has its own version (Claude Code 1, status line spool 1, Codex 2), raised when it starts storing something more from the same files; that replaces clearing file state in a migration. **The first scan after upgrading reads every file once.** On the maintainer's database that took 21 seconds for 3,622 transcripts; events already stored are skipped as duplicates. That scan also restores Codex limit readings on an install the v0.1.34 note below describes.
- **A running process stops writing when the schema passes it (D34).** The refusal to use a database migrated by a newer tokenscale was checked once, when a process opened the file. It is now checked before every batch of writes: each scan tick in `serve`, and each scan and spool ingest whoever calls it. `serve`, on finding a newer schema, logs one line and replaces itself with the program it was started as, which under the Homebrew service is the upgraded binary; if that program is no newer it refuses at startup with exit code 3, as before, and stays down. `tokenscale mcp` stops reading new data, keeps answering from what is stored, and adds a note to restart the Claude Code session. This cannot reach v0.1.34 and earlier, which keep writing to a newer schema; D33 is what makes that harmless for file marks.
- **Only `serve`, `scan`, `init` and the new `tokenscale migrate` change the schema (D35).** `tokenscale mcp` and `tokenscale budget` no longer apply a pending migration. The MCP server still starts and lists its tools; each call answers with an error naming `tokenscale migrate` until the migration has been applied, and the first call after that works without restarting the session. `backfill captures` and `audit pricing-launch-dates` refuse the same way. A database that does not exist yet is still created by any command.
- **A backup before every migration (D35).** A migrating command first copies the database to `backups/auto-pre-<version>-<time>.db` beside it (`VACUUM INTO`: one consistent file, no `-wal`), keeps the two newest such copies, and migrates nothing if the copy fails. Files in `backups/` with any other name are never removed. On the maintainer's 2.56 GB database the copy took 6.7 seconds and 2.51 GB. `[storage] backup_before_migrate = false` switches it off.

**After upgrading:** restart the service (`brew services restart tokenscale-cli`) or run `tokenscale migrate`. Until one of those has run, the budget tools in new sessions report the pending migration and nothing else changes. The hook and the status line never open the database and are not affected.

**Migration (FORWARD-ONLY):** `20261221000001_reader_stamp.sql` adds one nullable column, `reader_stamp`, to `_ingest_file_state`. It changes no existing value. A binary older than v0.1.35 refuses to open a database that carries it. The backup is now written for you; restoring it and installing the older version is the only way back.

**Tests:** 410 pass (402 at v0.1.34, 8 new: the stamp against an older binary's writes, the running-process check, four for the migration policy and backup, one Codex scan that replays the 2026-12-21 sequence, and one for the MCP server that starts before its database can be opened). Real-database smoke on a copy: with the migration pending, `budget status` and an MCP tool call both refused and changed nothing; `migrate` wrote the backup (`quick_check` ok, schema of v0.1.34) and applied one migration; the first scan read all 3,622 transcripts, 7 Codex files and the spool with 183,070 duplicates skipped, and the second read only the one transcript still being written; event, tool-call and limit-reading counts were unchanged apart from live activity since the copy. Replaying the fault (Codex rows rewritten as v0.1.34 writes them, limit readings deleted) the next scan re-read the 7 files and restored all 216 readings. A `serve` running on the copy when a newer migration row appeared restarted within one tick, was refused with exit code 3, and wrote nothing; an MCP server in the same position kept answering with the note. `quick_check` ok throughout. Clippy adds no warning.

---

## v0.1.34, 2026-12-20

**Codex limits beside Claude's.** Phase 2 of `docs/roadmap-openai-codex-source.md` (D29 and D30, signed off 2026-12-15). Codex writes the account's limit state after every response; TokenScale now keeps it and reports it in a section of its own.

- **Limit readings (D29).** The Codex scan stores each reported window as a `rate_limit_snapshots` row with provider `openai` and source `codex_session`. A window is identified by its length, not by Codex's labels: 300 minutes is `five_hour`, 10,080 minutes is `seven_day`. Any other length is stored as `unknown`, with the length as its scope, and is never projected. A limit other than the account's own (`limit_id` not `codex`) is kept as a separate window. Readings that cannot be read (no time, no length, a negative percentage) are counted and skipped.
- **A separate section (D30).** `budget_status` gains an `openai` section when Codex readings exist: Codex's windows, each assessed like Claude's, with its own pressure level, pressure driver and stale flag. Nothing in it reaches Claude's answer: `pressure`, `pressure_driver`, `stale`, the advice and the hook's notices are computed from Claude's readings alone, and a test requires the answer with the section removed to equal the answer without Codex. The section names no model to route subagents to. An account without Codex sees no change.
- **Freshness.** A Codex reading is as old as the last Codex response. When Codex is idle its windows are reported as stale, or as reset since they were read, with the reason. `budget_status` reads the Codex session files itself before answering (a `stat` per file when nothing changed), so the section does not wait for `serve`.
- **Usage by provider.** `usage_summary` takes `provider` (`anthropic`, `openai` or `all`) and `group_by: "provider"`. The default is still Claude only, so existing figures do not move; grouping by provider counts every provider unless one is named. `tokenscale budget usage-summary` takes `--provider`.
- **A wrong note removed.** Codex session files carry no subagent flag. Codex events are no longer counted as "ingested before the subagent flag was captured", so the advice to run `tokenscale backfill captures` no longer appears for them.

**Not stored:** Codex's plan type, credit balance and limit-reached flags. Nothing reads them yet.

**Migration (FORWARD-ONLY):** `20261220000001_codex_limits.sql` adds a `provider` column to `rate_limit_snapshots` (existing rows become `anthropic`), widens that table's unique index to include it, and clears the Codex rows of `_ingest_file_state` so the next scan reads the Codex session files again and picks up their limit readings; responses already stored are skipped as duplicates. It changes no reading and no event. A binary older than v0.1.34 refuses to open a database that carries it. Back up first if you may need to go back.

**Known fault (added 2026-12-21):** if `tokenscale serve` v0.1.33 was still running when v0.1.34 first opened the database, the older process re-read the Codex session files before the new one did and marked them read, so no Codex limit readings were stored and `budget_status` shows no `openai` section. Restart the service, then run `tokenscale scan --rescan` once. Nothing is lost or duplicated. v0.1.35 repairs this on its first scan and removes the cause.

**Tests:** 402 pass (395 at v0.1.33, 7 new: two for the limit parser, one for unknown window lengths, one that keeps the two providers' windows apart in the store, and three for the tools: the separate section, stale Codex readings, and the provider option; two existing tests extended). Real-database smoke on a copy: migration clean, `quick_check` ok; the six Codex session files on the Studio gave 202 limit readings (101 reports, two windows each) and no new responses; a second scan added nothing. Claude's usage since 2026-01-01 was identical with 0.1.33 and with this build (143,236 events, 36,314.14 USD), and `budget_status` differed only by the new section. Clippy adds no warning.

---

## v0.1.33, 2026-12-15

**Codex usage, and OpenAI as a second provider.** Phase 1 of `docs/roadmap-openai-codex-source.md` (D24 to D28, signed off 2026-12-15). TokenScale now reads Codex's local session files and prices them at OpenAI's API list rates, beside Claude Code.

- **Codex ingest (D25, D26).** New crate `tokenscale-ingest-codex`, source `codex`, provider `openai`. It reads `rollout-*.jsonl` under `~/.codex/sessions` and `~/.codex/archived_sessions` (configurable with `[ingest] codex_roots`; `[]` switches it off) and stores one event per model response, deduplicated on the response id. `tokenscale scan` and `serve`'s background scan both run it; a machine without Codex scans nothing.
- **Usage numbers only.** A Codex event never carries a raw line, whatever `store_raw` says: the session files hold prompts, code and tool output. No title or preview is stored either. A chat Codex runs in its own folder, named from the first message, is recorded as `~/Documents/Codex` without that name.
- **Counting.** OpenAI's input count includes cached and cache-write tokens; the stored input is the uncached part, as for Claude. Reasoning tokens are part of output and are kept as `thinking_tokens`. A forked thread's running total starts at its parent's, so only per-response usage is read, never the totals.
- **Forks (D27).** A new table, `session_lineage`, links a forked thread to its parent. Each thread keeps its own requests; nothing rolls a parent into a child.
- **OpenAI prices (D28).** `pricing.toml` 1.8 adds `[providers.openai]`: GPT-6.3 Astra, 6.2 Astra, 6.2 Sol, 6.1 Sol, 6 Sol, 6 Luna and 6 Astra, each from its release date with a dated price, and Fast mode at 2x for GPT-6 Astra, the only model with a dated statement of it. GPT-6.1 Terra and GPT-5.6 Luna have no release-day price on record and stay unpriced. Fast-mode Codex requests on other models are priced at Standard and counted as `events_fast_premium_unsourced`. The long-context rate is not applied: OpenAI's rate card says it does not apply to Codex under a ChatGPT sign-in. Cost is list price, as for Claude; it is not what a ChatGPT plan charges. Details in `docs/cost-methodology.md`.
- **Claude's figures do not move.** The budget connector, its hook and the `tokenscale budget` commands count Anthropic usage only; Codex gets its own section in phase 2. The dashboard's API takes `provider=openai` or `provider=anthropic`; with the default, `all`, its totals now include Codex. No energy factor exists for the GPT-6 models (D-R18), so Codex events count as missing a factor.

**Migration (FORWARD-ONLY):** `20261215000001_codex_source.sql` adds the `codex` row to `sources` and one table, `session_lineage`. It changes no existing row. A binary older than v0.1.33 refuses to open a database that carries it. Back up first if you may need to go back.

**Tests:** 395 pass (385 at v0.1.32, 10 new: eight for the Codex parser, walker and scan, one pricing test for the OpenAI block, and one cost test that prices Codex events from OpenAI rows only and checks the provider filter; four existing tests updated for the new source row and modifier). Real-database smoke on a copy: migration clean, `quick_check` ok, the two Codex session files on the Studio gave 22 responses (59,709 uncached input, 680,832 cached and 18,088 output tokens, 1.47 USD at list price, one fork linked), a second scan added none, and Claude's 366-day totals in the budget connector were identical before and after (138,300 events, 35,814.37 USD).

---

## v0.1.32, 2026-12-12

**Price modifiers: fast mode, US-only inference and the Haiku 5.5 long-prompt tier are priced.** Phase 2 of `docs/roadmap-usage-schema-cost-energy.md` (D18 and D19, signed off 2026-12-12). Until now every path priced these requests at the standard rate.

- **Modifier rows (D18).** `pricing.toml` 1.7 adds `[[providers.anthropic.modifiers]]` entries: multipliers on a model's base rates for events with `speed = fast`, `inference_geo = us`, a prompt over 100,000 tokens (input plus cache reads and writes), or batch. Each row is time-anchored like the base rows and needs a dated source for its `valid_from`; the loader refuses one without it. v1.7 carries fast mode for Opus 4.6 and 4.7 (6x), Opus 4.8, Opus 5, Opus 5.5 and Fable 5.2 (2x); US-only inference at 1.1x for every 4.6 and later model; and the Haiku 5.5 tier at 5x. Mythos 5.2 fast mode has no dated source and no row; batch is reserved with no rows. Sources and the gaps are in `docs/cost-methodology.md`.
- **Unsourced fast traffic is counted.** A fast-mode event with no modifier row for its model and date is priced at the standard rate and counted as `events_fast_premium_unsourced`; the budget connector adds a note when it is nonzero, and the dashboard API returns `eventsFastPremiumUnsourced`.
- **One cost expression (D19).** The impact aggregate, the session list, and the budget connector's usage cells and latest-request cost now share one set of SQL fragments (`crates/tokenscale-store/src/cost_sql.rs`), with a test that prices one fixture through all four and requires the same total. `metered_fast_share` reports the fast rate.
- **History moves, by design.** Cost is computed at query time, so earlier events are repriced on upgrade; nothing stored changes and no backfill is needed. On the maintainer's database all-time list-price cost rose $71.32: the 139 fast-mode events of 2026-06-02 went from $41.79 to $112.72, and 21 long Haiku 5.5 prompts from $0.10 to $0.50. Energy figures do not change.

**Migration (FORWARD-ONLY):** `20261212000002_pricing_modifiers.sql` adds one table, `pricing_modifiers`, filled from `pricing.toml` at startup. A binary older than v0.1.32 refuses to open a database that carries it. Back up first if you may need to go back.

**Tests:** 385 pass (378 at v0.1.31, 7 new: the four-path agreement test, a per-case pricing test, four loader tests and a sync test). Real-database smoke on a copy: migration and sync clean, `quick_check` ok, figures as above, second run unchanged.

---

## v0.1.31, 2026-12-12

**Ingest correctness: final output counts, the cache-write total, and the usage fields that were dropped.** An outside review of the usage object, checked against real transcripts and the database, found the ingest losing tokens in two ways and dropping four usage fields. Decisions D15 to D23 and D-R11 to D-R17 are in `docs/roadmap-usage-schema-cost-energy.md`, all signed off 2026-12-12; this release carries phase 1 of them. Price modifiers (fast mode, US-only inference, the Haiku 5.5 long-prompt tier) are phase 2, and the energy-structure views are phase 3.

- **Output counts are the final ones (D16).** Claude Code writes one transcript line per content block, each with a usage object, and an early line can carry a mid-stream output count. The first line scanned used to win, so some requests were stored with a fraction of their output (8 tokens where the request produced 2,661). A later line of the same request with a larger output count now replaces the stored counts, thinking count and payload. Run `tokenscale scan --rescan` once after upgrading: it rereads the transcripts still on disk and corrects what they cover. On the maintainer's database it corrected 12,437 requests, almost all from September 2026, adding 14.7M output tokens. With the D17 corrections below, all-time list-price cost rose $527.79 and IT energy 37.8 kWh. Requests whose transcript Claude Code has already deleted cannot be corrected.
- **The cache-write total wins over its breakdown (D17).** When `cache_creation`'s 5-minute and 1-hour split disagrees with `cache_creation_input_tokens`, the total is stored, split in the breakdown's proportions. This happens on model fallback, where the breakdown belongs to the first attempt and the total to the last. `usage.iterations` is never added to the totals (on fallback the sum would count the prompt twice); disagreement is recorded in `usage_reconciliation`. On the maintainer's database: 12 requests flagged, 11 splits corrected, +661,624 1-hour write tokens.
- **Four usage fields captured (D15):** `inference_geo` (verbatim: `global`, `us`, `not_available`, empty), `server_tool_use` search and fetch counts, `iterations` (count always; JSON only when it says more than the totals), and `fallback_credit` (raw JSON, not interpreted). `tokenscale backfill captures` now also fills these from stored payloads and applies D17 to existing rows, on a cursor of its own. Claude Code transcripts report zero server-side searches even when its WebSearch tool ran, so searches remain uncounted for Claude Code (see `methodology.md`, "Tool use").
- **Tool calls know their request (D20).** `tool_uses.request_id`, set at ingest. The old link through `parent_event_uuid` reaches an event row for only about a quarter of tool calls. `scan --rescan` fills it for transcripts still on disk (106,814 of 155,851 on the maintainer's database).
- **Tool results other than Bash are stored as length and hash (D23).** New results of every tool except Bash are stored with `content = ''`, their byte length, a SHA-256 and `content_elided = 1`. Bash output stays verbatim because commit extraction reads it. File contents from Read were most of `tool_results` (666 of 1,005 MiB on the maintainer's database). Existing rows are untouched; compacting them is a separate step.
- **Docs.** `methodology.md` gains a tool-use boundary and notes on the output-to-input ratio and on fast mode. Two research requests filed (fast-mode energy, energy per server-side search). Factor file 0.9.1: one comment, no value change.

**Schema: forward-only.** Migration `20261212000001_usage_extras` adds seven nullable columns to `events`, `request_id` and an index to `tool_uses`, and three columns to `tool_results` (two nullable, one defaulted to 0). It changes no existing value and has no down migration. A v0.1.30 or older binary refuses to open a migrated database (exit code 3). Back up first if you may need to go back.

**After upgrading:** `tokenscale backfill captures`, then `tokenscale scan --rescan`. Both are resumable or idempotent, and both are safe beside a running `serve`.

**Release gate (real-database smoke, on a copy):** migration applied in 67 ms on a 2.45 GB database with 138,451 events, `quick_check` ok before and after. `backfill captures` took 23 s; `scan --rescan` over 3,714 transcripts took 23 s. A second rescan and a second backfill changed nothing. All-time list-price cost moved from $34,901.22 to $35,429.75, of which $0.74 is nine events that arrived after the copy was made.

---

## v0.1.30, 2026-12-07

**Budget connector: readings you can trust the age of, and a second source that works outside the terminal.** The connector's first day of real use showed it reporting a two-day-old percentage as current, with a burn rate that was not one, and seeing almost none of the account's work because the VS Code extension has no status line. Decisions D13 and D14 and the build findings are in sections 3 and 10 of `docs/roadmap-budget-connector.md`.

- **Every reading is dated by when its values were last known current (D13).** A status line redraws on timers and repeats what its session last heard, so the time a snapshot was written says nothing about how current it is. A status line reading now counts as current only when its session shows API activity (a window that is new or reads differently, or API time or cost that rose); a session's first snapshot has unknown age. A reading of unknown age is reported as `unverified`, never triggers a hook notice, never enters a burn rate, and loses to any reading of known age. Existing rows have unknown age and stay that way.
- **`tokenscale collect`: a usage report collector (D14).** It runs `claude -p "/usage"` with hooks and session persistence off and records the limits Claude Code prints, including **per-model weekly limits**, which the status line never shows. The call makes no model request: zero turns and zero tokens in every measured run, about 3 seconds. The collector checks that on every run and suspends itself if it ever changes. It needs no terminal session, so it covers work done in the VS Code extension. Off by default; switch it on with `[collector] enabled = true`. Then `tokenscale serve` reads about every 10 minutes while Claude Code is in use, the hook starts a background read when the last one is over 5 minutes old (the hook does not wait for it), and a budget tool reads first when the last read is over 2 minutes old.
- **`budget_status` never drops a window silently.** The five-hour and seven-day windows are always returned, each with a `status` (`ok`, `stale`, `unverified`, `reset_since_observation`, `not_reported`, `no_reading`) and a reason in words when it is not `ok`. A failed or suspended usage report read is stated with its reason and the time of the last good read. Nothing falls back to old values without saying so.
- **Pressure follows the limit that binds.** `pressure_driver` names the window that sets the overall pressure: the one Claude Code marks active, or the one under most pressure when none is marked. When it is a per-model limit, the advice says that routing work to other models eases it.
- **Clearer projections.** Each window gives its projected percent at reset on both bases (recent burn and window average), the burn rate that would land at 90 percent, and which basis its pressure rests on. A burn rate is never computed across sessions that disagree, and a rise during a stretch when nothing was read is averaged over that whole stretch, not charged to the last day.
- **`usage_summary` by session, and periods in hours.** `group_by: "session"` with `hours` or `since` shows which sessions drove recent spend, with each session's project, models and subagent share. `session_cost` takes `hours` or `since` too, and reports request counts, mean cost per request, and the context size and cost of the latest main-thread request.
- **`tokenscale budget`**: the four tools from a shell (`status`, `session-cost`, `usage-summary`, `model-rates`), printing the same JSON, for a session that does not have the MCP tools loaded. The hook's session-id line mentions it.
- **Smaller fixes.** Entries Claude Code writes with the placeholder model `<synthetic>` are reported as non-billable instead of as missing a price. `model_rates` accepts alias names in `models`. Unknown `rate_limits` blocks from the status line are kept under their own names. Whether extra usage is switched on is reported as a yes or no; no credit figure is surfaced. Durable guidance moved into the MCP server's instructions, which load at session start where tool descriptions do not.
- **`[collector]` config section**: `enabled`, `claude_path`, `interval_seconds`, `active_within_minutes`, `hook_min_interval_seconds`, `refresh_floor_seconds`, `timeout_seconds`. As with any new config key, a config file that sets one is rejected by older binaries.

**Schema: forward-only.** Migration `20261207000001_reading_sources` adds five nullable or defaulted columns to `rate_limit_snapshots` (`source`, `fresh_at`, `scope`, `is_active`, `severity`), replaces that table's unique index with one that includes the scope, and adds the table `usage_report_captures` and an index on `events (session_id, occurred_at)`. It changes no existing value and has no down migration. A v0.1.29 or older binary refuses to open a migrated database (exit code 3). Back up first if you may need to go back. The status line spool format moves to version 2; v0.1.30 reads both versions, and older binaries skip version 2 lines.

**Release gate (real-database smoke, on a copy):** migration applied in 0.2 seconds on a 2.4 GB database with 135,085 events, `quick_check` ok; the collector run by hand, from the hook, from a launchd job and from the `serve` timer read the real account each time with zero tokens, no transcript written and no hook fired; the hook with the collector on returned in 6 ms median; a failed read was reported with its reason and never papered over; the stale reading that started this was superseded. Full table in section 10.4 of the scoping doc. An independent review of the change set before release found ten defects, all fixed and each covered by a test (section 10.5).

**Not verified:** a usage report that lists a five-hour (`session`) limit, since this account's report lists none; the collector on Linux and Windows; the timer over a long run.

---

## v0.1.29, 2026-12-06

**Three fixes to scanning and service startup**, found while bringing the budget connector up on a real machine (Issues #14, #15, #16). No schema change and no migration.

- **`serve` no longer hangs on a macOS privacy prompt (#16).** The server probes each project directory with `git rev-parse` to group sessions by repository. On macOS, a probe of Documents, Desktop, Downloads, iCloud Drive, a cloud-storage folder or an external drive blocks until someone answers a consent dialog, and after an upgrade the service sat for over two hours with its port closed. Now each probe is stopped after 3 seconds and logged at WARN with the directory's name, the listener binds before any probe runs, and no probe runs while a database write lock is held. Until the probes finish (normally well under a second), project names show as raw paths. A directory whose probe timed out stays a raw path until the next restart.
- **Two scans at once no longer fail with `database is locked` (#14).** Every write transaction now starts with `BEGIN IMMEDIATE`, so a second writer waits its turn (up to SQLite's 5 second busy timeout) and no longer fails the moment another process commits. A manual `tokenscale scan` beside a running `serve` is safe. Opening the database also stops writing when it has nothing to record, so `tokenscale mcp` starts while another process is writing.
- **Incremental scans are about 20 times faster on a large database (#15).** Every scan used to re-read every Bash tool use ever ingested to look for commits. It now keeps a high-water mark and reads only what arrived since the last scan. On a 132,000-event database a scan with one changed transcript went from 8.7 seconds to 0.3 to 0.5 seconds, and a scan with nothing changed takes 0.2 seconds. `serve` pays this once a minute. `scan --rescan` and `scan --rebuild` still read everything, and so does the first scan after this upgrade.
- **Commits whose result arrived late now get their SHA.** A scan that ran while `git commit` was still executing recorded the commit with no SHA and never revisited it. The row is now completed when the result is ingested. A row that already has a SHA is never rewritten.

**Schema: none.** The high-water mark is one row in the existing `_tokenscale_meta` table. Older binaries ignore it, so going back to v0.1.28 needs nothing; the forward-only rule from v0.1.27 is unchanged.

**Release gate (real-database smoke, on a copy):** scan timings as above, measured against v0.1.28 on the same data; `session_commits` compared row by row between the new incremental path and v0.1.28's full pass, 2,651 rows, zero differences; two `scan --rescan` processes run at once against one database both finished with no lock error and `quick_check` ok; with a stand-in `git` that never returns, the server answered on its port 0.02 seconds after start and `tokenscale mcp` and `tokenscale scan` both worked against the same database meanwhile.

**Not verified:** the timeout against a real macOS privacy prompt (the smoke used a stand-in that hangs the same way), and whether macOS asks again on every upgrade.

---

## v0.1.28, 2026-12-05

**Budget connector, phase 2: the connector.** Second of four phases in `docs/roadmap-budget-connector.md` (D4 through D12 signed off 2026-12-05). A running Claude Code thread can now ask what the subscription has left and what its work is costing. No schema change and no migration in this release.

- **`tokenscale mcp`**: an MCP server on stdin and stdout that Claude Code starts with each session. Four read-only tools: `budget_status` (both windows with percent used, time to reset, burn rate, projected percent at reset, a pressure level, and advice on subagent model and effort), `session_cost` (list-price cost by model, subagent share, metered fast-mode share), `usage_summary` (cost by model or project over recent days), and `model_rates` (alias prices and relative cost at the account's own token mix). Register with `claude mcp add --scope user tokenscale -- tokenscale mcp`.
- **`tokenscale hook`**: a Claude Code hook for `SessionStart` and `UserPromptSubmit`. It puts one short notice into the thread's context when a window crosses 70 or 90 percent, when a window becomes projected to run out before reset, or when the session passes a cost level, each said once, and it gives the thread its session id. Silent otherwise. Reads only the status line state files, runs in about 4 ms, never opens the database, always exits 0.
- **`[budget]` config section**: `window_warn_pct`, `window_critical_pct`, `session_cost_warn_usd`, `policy_note` (a sentence of operating policy repeated in the advice), `scan_floor_seconds`. As with any new config key, a config file that sets one is rejected by older binaries.
- **Advisory only.** The connector recommends and never switches a model or a setting. Window projections are percentages; a cost-denominated projection waits for calibration (phase 3).
- **Built against a data-source interface** (D12), not against SQLite, so the same tools can later sit over the engineering cost service. Responses carry a model's Steward tier when a source has tier assignments; the local source has none yet.
- **Protocol.** The server speaks MCP revision 2026-07-28 (no handshake, `server/discover`) and the earlier `initialize` handshake, on one process. Both were exercised against Claude Code 2.1.337.
- **Usage freshness.** The connector does not scan when the database was scanned within `scan_floor_seconds` (default 120), which a running `tokenscale serve` always satisfies. An incremental scan was measured at about 8 seconds on the maintainer's 2.3 GB database, too slow to run inside a tool call by default. See section 9 of the scoping doc.
- New crate `tokenscale-connector`. New store queries for grouped list-price usage and window history.

Release-gate results on a copy of the production database (132,317 events) are in section 9.3 of the scoping doc.

---

## v0.1.27, 2026-12-05

**Budget connector, phase 1: capture.** First of four phases in `docs/roadmap-budget-connector.md` (D1 through D3 signed off 2026-12-05). This release only collects; nothing in the dashboard or API changes yet. It ships first because the later phases (the MCP connector, calibration, forecasting) need weeks of the data it starts recording.

- **`tokenscale statusline`**: a Claude Code status line command that records subscription utilization, the five-hour and seven-day windows with their reset times, which Claude Code exposes nowhere else. It writes to a local JSONL spool, never opens the database, always exits 0, and runs in about 5 ms. It prints the model, session cost, both windows, and a `FAST` marker while fast mode is on. Setup is one line in `~/.claude/settings.json`; see "Subscription utilization capture" in the README.
- **`rate_limit_snapshots` table**, filled from the spool by `scan` and the `serve` auto-scan. One row per window per observation, with host and session, because utilization is account-wide while each machine reports only what its own sessions saw. `[ingest].statusline_spool_dirs` reads a second machine's synced spool.
- **Seven new `events` columns** from fields Claude Code already writes to its transcripts: `effort`, `speed` (`fast` marks metered fast-mode traffic), `service_tier`, `requested_model`, `thinking_tokens`, `is_sidechain` (subagent traffic), `entrypoint`. A field of an unexpected JSON type becomes NULL instead of failing the line.
- **`tokenscale backfill captures`** fills those columns for events ingested before this release, from each event's stored raw payload. Run it once after upgrading. It is resumable and a no-op when complete. It is a separate command, not part of the migration, because it rewrites every event row. Databases ingested with `store_raw = false` have no payload to read; `tokenscale scan --rebuild` is the elective path there.

**Schema: forward-only.** Migration `20261205000001_budget_capture` is additive (seven nullable columns, one new table), changes no existing value, and has no down migration. A v0.1.26 or older binary refuses to open a migrated database (exit code 3). Back up first if you may need to go back. A config file that sets `statusline_spool_dirs` is also rejected by older binaries, which do not know the key.

**Release gate (real-database smoke, on a copy):** migration applied in under a second on a 2.3 GB database; backfill filled 132,101 events in 21 seconds with token totals unchanged and `quick_check` ok; an independent row-by-row comparison of every backfilled and live-parsed row against its raw payload found zero mismatches; a full rescan of 3,701 transcripts accounted for the same line count as v0.1.26 with zero malformed lines.

**Also in this release: Research Sweep #4, factor file 0.8 to 0.9.** The tag was cut after the sweep landed on `main`, so the v0.1.27 binaries embed factor file 0.9 and pricing file 1.6. This entry sat under "Unreleased" when the tag was pushed and was moved here on 2026-12-05 to match what shipped.

The quarterly review found no measurement of any Claude 4.x or 5-generation model, so no current-generation input or output value moves. Decisions D-R2 to D-R10 were signed off 2026-12-05; the record is the 2026-12-05 entry in `docs/research-log.md`.

- **Reported energy falls for anyone using 1-hour prompt caching.** `wh_per_mtok_cache_write_1h` now equals the 5-minute value (1.25x input) on every Anthropic row. It was 2.0x input, copied from the price, but the price difference pays for retention time, not compute. On the maintainer's data, energy, CO2e and water fall 8.7 percent over the last 90 days and 9.1 percent all time. The rows are revised in place, so historical periods move as well.
- **Opus 4, Opus 4.1 and Opus 3 lowered** from the 3x price proxy (1,170 / 5,850 Wh per MTok) to 390 / 1,950 for Opus 4 and 4.1 and 600 / 2,970 for Opus 3, on the evidence of third-party relative estimates. Usage on those models reports 67 and 49 percent less energy. Still ESTIMATES, bands 50 and 60.
- **2023 grid rows** use AWS's disclosed 2023 figures: PUE 1.12 for Ohio and 1.13 for Oregon (was 1.15), on-site WUE 0.18 (was 0.15). Affects events dated 2023 only.
- **New reference grid row `reference-srtv`**: the Memphis, Tennessee grid (0.410 kg CO2e per kWh), where part of Claude's non-AWS capacity sits. Nothing uses it unless selected. The serving-mix caveat in the factor file is rewritten from primary sources; the default stays AWS-only because no traffic split is published.
- **Cache-read energy stays at 0.1x input**, with the evidence range (0.045x to 0.40x) now stated in the factor file and `docs/methodology.md` as the largest uncertainty for cache-heavy usage.
- **Tokenizer inflation factor** 1.175 to 1.30 on Opus 4.7 and later, now cited to Anthropic. Informational; no computation reads it.
- **Citations corrected**: the eGRID2023 release date, and first-party sources for the Opus 5.5 and Fable 5.2 notes. `pricing.toml` 1.5 to 1.6 is citation text only: no rate changed.

---

## v0.1.26, 2026-11-13

**Fable 5.2 and Mythos 5.2** (launched 2026-11-09; 8 / 40 USD per MTok, cache reads 0.025x) added to `pricing.toml` (1.4 to 1.5) and `environmental-factors.toml` (0.7 to 0.8), tracked by the drift detector, snapshot and fixture re-captured. Factor rows held flat versus the 5.1 flagships: the 20% price cut came with a speed claim, not a cost-to-run statement, so the Opus 5.5 precedent does not apply. Launch date from the deprecations page's launch-plus-one-year commitment, corroborated by press; no first-party post was indexed yet. Requested by the model-eval integration, whose phase-2c calibration moves to Fable 5.2.

---

## v0.1.25, 2026-11-12

**Release pipeline: arm64 macOS runner.** GitHub retired every `macos-14` runner image on 2026-11-02; cargo-dist 0.31 still selects it for `aarch64-apple-darwin`, so the v0.1.24 release run had its arm64 macOS job cancelled at start ("configuration macos-14-arm64-us-default is not supported") and never published. `dist-workspace.toml` now pins `aarch64-apple-darwin` to `macos-15` via `[dist.github-custom-runners]`, verified with `dist plan`. The v0.1.24 tag exists but has no GitHub Release or formula; v0.1.25 carries the same content (Sonnet 5.5 cache-read correction) plus this fix. First release signed and notarized with the rotated App Store Connect key and Developer ID certificate.

---

## v0.1.24, 2026-11-06

**Sonnet 5.5 cache-read correction (Issue #12).** Anthropic moved Sonnet 5.5 cache reads to 0.05x input (0.10 USD per MTok) on or about 2026-10-08; v0.1.23 carried 0.20. `pricing.toml` 1.3 to 1.4 adds a time-anchored row from the first observed date; the launch row is unchanged. Sonnet 5.5 cache-read costs since 2026-10-08 were 2x too high. Detector override, snapshot, and fixture updated; corrections-log entry in `docs/cost-methodology.md`. No schema change.

---

## v0.1.23, 2026-10-07

**Claude 5.5 generation and 5.1 flagships; Sonnet 5 price correction; drift detector revived.** Triggered by the first audit after the v0.1.22 upgrade, which showed Opus 5.5 and Fable 5.1 in use with no pricing or factor rows. Design pass and sign-off in `docs/roadmap-model-additions-5-5-generation.md`.

### Five models added (pricing 1.2 to 1.3, factors 0.6 to 0.7)

`claude-fable-5-1` and `claude-mythos-5-1` (2026-09-01, 10 / 50, cache read 0.25), `claude-opus-5-5` (2026-09-22, 4 / 20, cache read 0.20), `claude-sonnet-5-5` (2026-09-28, 2 / 10), `claude-haiku-5-5` (2026-10-07, under-100k-token tier 0.10 / 0.50; the over-100k tier is not applied until tier-aware pricing lands, Issue #11; the row is labeled PARTIAL RATE CARD). All rates sourced to Anthropic's pricing page on 2026-10-07; launch dates from the deprecations page's launch-plus-one-year commitments, the Opus 5.5 announcement, and press. Factor rows follow the file's pricing-proxy conventions: Fable 5.1, Mythos 5.1, Sonnet 5.5 held flat versus their predecessors; Opus 5.5 at 0.8x Opus 5 on Anthropic's efficiency framing; Haiku 5.5 held flat versus Haiku 4.5 despite its 10x price cut, per the Sweep #3 finding that the Haiku price proxy underestimates.

### Correction: Sonnet 5 stays at 2 / 10

Anthropic cancelled the planned 2026-09-01 increase to 3 / 15; the pre-encoded row is removed. Sonnet 5 usage since 2026-09-01 was priced 1.5x too high in v0.1.21 and v0.1.22. Entry in the `docs/cost-methodology.md` corrections log.

### Drift detector

GitHub had disabled the nightly schedule for inactivity (last run 2026-07-28); re-enabled. The detector now strips footnote markers from table cells, uses per-model cache-read multipliers (0.025x Fable 5.1 and Mythos 5.1, 0.05x Opus 5.5), no longer lets "Claude Opus 5" anchor on "Claude Opus 5.5", and tracks the five new models plus Sonnet 5. It now fetches the page's markdown source (`pricing.md`) instead of the rendered HTML, which on 2026-10-07 became a reordered current-lineup view that a fixed-order parser would have mis-read silently. Snapshot and fixture re-captured against the 2026-10-07 page; a live dry run exits 0 with all 13 tracked models matching.

### Lifecycle

Sonnet 4.5 deprecated 2026-09-30 (retires 2026-11-30); noted on its row. No schema migration in this release.

---

## v0.1.22, 2026-10-07

**Packaging and upgrade-path hardening** after a stale Homebrew install crash-looped under launchd (41,095 restarts, 529 MB log) against a database that newer builds had migrated. Full account and the on-demand service decision in `docs/packaging-and-service.md`.

### Fail-safe on a newer-than-binary database

Opening a database that a newer tokenscale migrated now prints which version migrated it and which migration is unknown, states that nothing was changed, names the fix (`brew upgrade tokenscale-cli`), and exits with code **3** (reserved). Every command that opens the database goes through the same path. The migrating version is recorded in a new `_tokenscale_meta` table after each successful migration run (`migrations/20261007000001_tokenscale_meta.sql`; forward-only, additive, one table, no existing rows touched; stated here, in the migration header, and in the runbook). Databases migrated before this release report "a newer version (not recorded)". Pinned by `unknown_applied_migration_maps_to_schema_newer_than_binary` and `fresh_database_records_the_migrating_version`.

### Release chain visibility

The release workflow failed for v0.1.19, v0.1.20, and v0.1.21 at macOS notarization (Apple: a developer agreement expired) and nobody noticed for six weeks, so no release or formula existed past 0.1.18. `release.yml` now opens or updates a `release-failure` issue when any release job fails, and the notarization step names the agreement fix in its error. Those three tags are superseded by this release rather than re-run.

### Homebrew service posture

tokenscale is on-demand by default; nothing runs at login unless the user opts in with `brew services start tokenscale-cli`. The opt-in service (tap repo `amend-formula.yml`) restarts only after a crash (`KeepAlive = {Crashed = true}`), at most once per 5 minutes (`ThrottleInterval = 300`), and logs at WARN. Caveats rewritten to lead with on-demand use. Homebrew 7's tap trust gate (`brew trust robarepruyn/tokenscale`) documented; it had silently blocked upgrades.

---

## v0.1.21, 2026-08-25

**Sweep #3: per-model energy anchors for historical Claude models (closes Issue #8).** The dedicated research pass the v0.1.20 sign-off deferred. Full audit trail in `docs/research-log.md` (Sweep #3 entry); sources in `docs/sources.md` A.4, C.1.1, C.4-C.6, D.5, G.4-G.6.

### Factor corrections from measurement (environmental-factors.toml 0.5 to 0.6)

Jegham et al. v6 directly measures three Claude models (3.7 Sonnet, 3.5 Sonnet, 3.5 Haiku); its absolute levels run ~4x this file's Couch/Google-anchored level, inside the 4-20x overstatement Oviedo et al. (Joule 2026) document for that estimate style, so the sweep imports the measured relative structure pinned at 3.7 Sonnet and keeps the file's level. Value moves (Wh/MTok in/out): 3.5 Sonnet (both snapshots) 200/990 to 365/1,260; 3.5 Haiku 70/330 to 170/1,750 (the material correction: measured less efficient per output token than Sonnet, overturning the 1/3-by-price proxy); Claude 3 Haiku 43/440, rescaled off the corrected nearer sibling. 3.7 Sonnet unchanged at 200/990 with its band narrowed 50 to 40. No measurement exists for any current-generation model (Fable 5, Opus 5, Sonnet 5, Opus 4.8); those rows are unchanged.

### Time-anchored per-region grid factors

AWS now publishes per-region annual PUE/WUE (data years 2024 and 2025), closing a gap flagged since v0.1. `grid_factors` becomes array-of-tables: each region carries its original 2023 best-effort row plus 2024 and 2025 data-year rows, resolved per event by the same `valid_from` anchoring the model factors use (the store queries already resolved grid rows this way; only the file format and in-memory struct were single-row). On-site water bands narrow 50 to 25 percent on disclosed rows; defaults move to the 2025 globals (PUE 1.14, WUE 0.12). Code: `EnvironmentalFactorsFile.grid_factors` is now `BTreeMap<String, Vec<GridFactors>>`, `lookup_grid` returns the latest row, sync writes one DB row per entry, and the dashboard picks the latest row per region for its current-factors panel.

### Corrections

- Jegham long-prompt convention was recorded as ~10,300 tokens; the paper defines 10,000 input + 1,500 output = 11,500. Corrected in `docs/sources.md` C.1.1 and `[defaults].long_prompt_token_count_assumption`.
- `docs/sources.md` C.1 claimed the paper "directly benchmarks older Sonnet/Opus generations"; it covers no Claude 3-era model. Corrected with verified coverage.
- A survey-stage framing of Llopis (arXiv:2606.10660) as a 10-40x critique of physical modeling was caught at verification: the claim targets spend-based EEIO factors. Recorded with that caveat in C.5.

### Serving-mix caveat

Anthropic's Google TPU deal (up to 1M TPUs, more than 1 GW during 2026) and xAI Colossus capacity mean the file's AWS-only serving assumption is increasingly incomplete. Caveat recorded on the provider block; apportionment filed as an open research question. No numeric change (no traffic split is disclosed).

No pricing value moves in this release, so no `docs/cost-methodology.md` corrections-log entry lands; factor-side changes are recorded in the research log per each document's charter.

---

## v0.1.20, 2026-08-25

**Full historical and current model coverage, model-ID normalization (D1), and nullable energy (D7).** The largest data change in the project's history: `pricing.toml` and `environmental-factors.toml` now carry every Anthropic model from Claude 1 through Opus 5 and Fable 5, each rate traced to a source or carrying a labeled estimate; model IDs normalize through an alias table so a form mismatch can no longer silently drop a model from cost and impact; and energy now distinguishes "zero" from "not disclosed". Design pass, sign-off, and smoke findings in `docs/roadmap-full-model-coverage.md` (D1 through D9, §5 release gate); codebase audit that scoped the code-side work in `docs/assessment-full-codebase-2026-06.md`.

### Full model universe (26 models)

`pricing.toml` (file_version 1.1 to 1.2) and `environmental-factors.toml` (0.4 to 0.5) now cover the complete Anthropic lineage: Claude 1.x and Instant, Claude 2.0/2.1, Claude 3 (Opus/Sonnet/Haiku), 3.5 and 3.7 Sonnet, 3.5 Haiku, the 4.x generation (Opus 4.6/4.7/4.8, Sonnet 4.6, Haiku 4.5), Opus 5, Sonnet 5, and Fable 5. 28 pricing rows across 26 canonical models (two models carry a second time-anchored row for a real mid-life price change: 3.5 Haiku on 2024-12-03, Sonnet 5 on 2026-09-01). Every rate is sourced to Anthropic's published pricing (live page or the archived Nov 2023 PDF at `www-cdn.anthropic.com`); the sole exception is Claude 1.x, which has no surviving primary card and ships as a clearly-labeled ESTIMATE at Claude 2.0 rates (D8a). Unpriced-but-used is not unfactored: environmental factors cover every model regardless of billability, via an interim pricing-proxy energy method whose uncertainty bands widen with era distance from the disclosed-data anchor, pending a dedicated research pass.

### D1: model-ID normalization (closes Issue #7)

New `model_aliases` table (`migrations/20260802000001_model_aliases.sql`) maps raw emitted IDs (dated pre-4.6 snapshots, dateless 4.6+ forms, `-latest` and convenience variants) to canonical row keys. All seven resolution sites (two aggregate joins across two files, two single-row helpers, the audit subquery, and the two in-memory lookups) resolve with `COALESCE(ma.canonical, events.model)`; `events.model` itself and every `GROUP BY` stay raw so display keys remain faithful to what the source emitted. Replace-on-startup sync from `pricing.toml`'s `[providers.<provider>.aliases]` table, same posture as pricing and factors; a startup gate rejects any alias whose raw key is also a canonical row. Pinned end to end by `event_emitting_alias_resolves_to_canonical_pricing_and_factors`. This also collapses the v0.1.19 duplicated dated-Haiku workaround to one canonical dated row plus one alias.

### D7: energy zero-vs-missing

`energy_wh` and `facility_wh` are now `Option<f64>` end to end (core cook, store queries, server payloads, frontend types). A window with no disclosed factor for any of its events renders an em-dash sentinel instead of a misleading 0 Wh. Aggregation surfaces `Some` only when at least one event has a real factor.

### D4: drift-detector scope

The nightly pricing-drift detector's tracking axis is now page presence: `TRACKED_MODELS` holds only models on the live pricing page (adds `claude-opus-5`), historical models are never tracked and cannot flip the run to exit-2, and the retired-skip mechanism stays as the standing defense for the next lifecycle pull. Snapshot fixture and page sample updated with the Opus 5 row.

### D9: frontend at scale

`modelDisplayName` now covers the full ID space: family-first (`claude-opus-5`, `claude-fable-5`), dated snapshots (`claude-haiku-4-5-20251001`), version-first historical IDs (`claude-3-5-sonnet-20241022` renders "Claude Sonnet 3.5"), Instant, bare early generations (`claude-2.1`), and named variants (`claude-mythos-preview`). Model ordering is now deterministic (family, then newest version first), which makes color assignment independent of window contents; family palettes widened to eight shades each so the full history gets distinct hues before the modulo wraps; fable and mythos families added. Coverage footnotes cap at a count plus list instead of rendering a wall of names in a 26-model window.

### Corrections (docs/cost-methodology.md)

Opus 4.6 `valid_from` 2025-09-01 corrected to 2026-02-05, Sonnet 4.6 to 2026-02-17 (both now sourced; the old conservative estimates were deliberately early). Zero numeric impact: rates are identical on both sides of each boundary and every observed event postdates the corrected dates, so the audit gate stays green.

### Schema posture

The `model_aliases` table is additive DDL with replace-on-startup sync (no rows touched, no backfill); it is not a forward-only data migration and warrants no three-place statement. The pricing and factor additions are replace-on-sync as always. No destructive change ships in this release.

### Smoke (§5 release gate)

Real-DB smoke against an isolated copy of the maintainer's production DB (48,293 events) passed clean: coverage resolves every emitted model to a priced and factored canonical row with only `<synthetic>` exempt; the non-synthetic event count equals the time-anchored pricing-join count (48,135 = 48,135, no fan-out from the alias join); and `audit pricing-launch-dates` exits 0 with zero pre-launch events. Unlike v0.1.13 through v0.1.19 this release surfaced no code bug in smoke; the three checks that would catch a D1 resolution error, a fan-out regression, or a launch-date slip all ran against the full production event set and are clean. One procedural finding recorded (sync runs on `serve`/`audit`, not `scan`); see §5.

---

**Quick-pass hardening** from the 2026-06-16 full-codebase assessment (`docs/assessment-full-codebase-2026-06.md`); mechanical, verified fixes only, ahead of the full-model-coverage workstream (`docs/roadmap-full-model-coverage.md`).

- **UNIQUE fan-out guard** (`migrations/20260616000001_unique_pricing_factor_rows.sql`): UNIQUE indexes on `pricing (provider, model, valid_from)`, `env_factors (provider, model, valid_from)`, `grid_factors (region, valid_from)`. Closes the silent double-count risk in the aggregate joins (two rows sharing a valid_from both matched the MAX-equality join). A TOML with duplicate rows now fails sync loudly instead; pinned by `sync_rejects_duplicate_model_valid_from_rows`. Real DB checked for existing duplicates before the migration was written (zero found).
- **Billable div-by-zero guard** (`crates/tokenscale-core/src/billable.rs`): a pricing row with non-positive input price now yields 0.0 derived multipliers instead of NaN/inf poisoning every billable sum. Pinned by `zero_input_price_yields_zero_derived_multipliers_not_nan`.
- **Seed-marker gate message fix** (`crates/tokenscale-cli/src/main.rs`): the bail message now lists the exact phrases the gate checks ("seed value", "assumed unchanged", "needs_review", "unverified") instead of a wrong superset that would mislead row authors.
- **Loud default warning** (`crates/tokenscale-store/src/factors_sync.rs`): a factor row missing `valid_from` still defaults to 1970-01-01 but now logs a per-row WARN instead of silently becoming "always in effect".
- **Drift-detector docstring** updated from the stale "four models tracked" scope note to the current TRACKED_MODELS + retired-skip reality.
- **Frontend display names** (`frontend/src/App.tsx`): `modelDisplayName` now handles single-part versions and dated pinned-snapshot IDs, so `claude-fable-5` renders "Claude Fable 5" and `claude-haiku-4-5-20251001` renders "Claude Haiku 4.5" instead of raw machine IDs. Version-first historical IDs stay raw pending the model-coverage workstream (D9).
- **Docs**: `docs/cost-methodology.md` assumption 2 rewritten; it still described the pre-v0.1.13 "current pricing applied retroactively" state that the same file's corrections log documents as fixed. Both cost lookup paths are per-event time-anchored; the remaining assumption is launch-date accuracy.

---

## v0.1.19, 2026-06-16

**Model additions (Fable 5 + Opus 4.8) plus subagent ingest.** Three changes that travel together: (1) pricing + environmental-factor coverage for two models that were used but unpriced/unfactored, (2) a walker fix so subagent transcripts are ingested at all, and (3) the bug that combination surfaced. See `docs/roadmap-model-additions-fable-opus48.md` for the full design pass (D1 through D5, sign-off, and the §8 smoke findings).

### Two models added

`claude-fable-5` and `claude-opus-4-8` are now in `pricing.toml` (file_version 1.0 to 1.1) and `environmental-factors.toml` (file_version 0.3 to 0.4). Rates web-sourced and verified against Anthropic's pricing page on 2026-06-16 (the same page the existing rows cite); while sourcing, the full rate card was re-verified and every pre-existing row is unchanged.

- **Opus 4.8** ($5/$25 in/out, identical to Opus 4.6/4.7; launched 2026-05-28, sourced). Environmental factors held flat to Opus 4.7 on the pricing-unchanged proxy.
- **Fable 5** ($10/$50 in/out, 2x Opus, the priciest GA model Anthropic shipped; launched 2026-06-09, disabled 2026-06-12 by a US export-control directive ~3 days later). Carries `status = "retired"`. Environmental factors are a pricing-as-proxy estimate (2x Opus 4.8) with a wide +/-55% band and an explicit zero-anchor note: Fable existed 3 days, so there is no Couch/Jegham analysis or first-party disclosure and none is expected. This is an honest estimate, not a measurement.

### Subagent ingest (walker recursion)

The walker (`crates/tokenscale-ingest-cc/src/walker.rs`) previously read only `<root>/<project>/*.jsonl` and never descended into `<project>/<session-id>/subagents/agent-*.jsonl`. Subagent token spend is real account usage that prior versions silently dropped. The walker now recurses within each project directory (stray root-level files are still skipped). **This shifts every model's historical totals upward** on the next scan as subagent usage is counted for the first time; it is a correctness improvement, not a regression. Backfills on the next scan (subagent files are simply new files the walker had never recorded); `--rebuild` remains the clean re-derivation path.

In the maintainer's corpus this took the scan from 60 files seen to 264, and total events from 36,910 to 42,899.

### Drift detector

`claude-opus-4-8` and `claude-fable-5` added to the detector's tracked set, snapshot, and fixture. Fable carries a retired-model guard: a model marked `status = "retired"` in pricing.toml that is absent from the live pricing page is logged and skipped rather than raising a ParseFailure, so a future delisting cannot cry-wolf (the v0.1.14 "cry-wolf kills trust" lesson). The live detector run is clean: pricing.toml matches Anthropic's page for all 6 tracked models.

### Smoke-test-surfaced fix during build (§8 release gate)

The gate held its five-for-five-plus pattern. Subagent ingest surfaced Haiku 4.5 usage under the dated Bedrock-style ID `claude-haiku-4-5-20251001` (1,202 events), which did not match the assumed-shortened `claude-haiku-4-5` key on the pricing and factor rows, so the usage rendered both unpriced and unfactored. Root cause: the rows were keyed on a convenience-shortened ID that real usage never emits.

Fixed with explicit `claude-haiku-4-5-20251001` alias rows (identical rates/factors) in both data files. Post-fix, the live `/usage/daily` reports `modelsWithoutPricing: []` and `modelsWithoutFactors: []` for the full window: every model in the corpus is now both priced and factored. General model-ID normalization (strip `-YYYYMMDD`, resolve variant forms) is the proper fix, tracked in [Issue #7](https://github.com/RobarePruyn/tokenscale/issues/7).

**Principle reinforced:** unpriced is not unfactored. Environmental impact (energy / water / CO2e) is captured for every model actually used, for every Anthropic model ever released, regardless of billability. A bare `sonnet` string (7 mentions) was investigated and is an `Agent` tool-call argument, not a usage event; the subagent that runs on Sonnet records its own usage under the resolved ID and factors normally, so no impact is lost.

### Tests

- Walker: `walker_recurses_into_subagent_subdirectories` (discriminating; fails against the old one-level walker).
- Drift detector: 3 new tests for the retired-model guard and `load_retired_model_ids` (20 Python tests green; live run clean).
- Factor + pricing rows validated through the real Rust parsers (the embedded-file load tests parse the actual on-disk files with the new rows).

Workspace tests green; no clippy warnings in changed Rust files (pre-existing lint debt, Issue #1, untouched).

### Data-sync posture

`pricing.toml` and `environmental-factors.toml` are replace-on-startup synced (not forward-only migrations): edit the file, restart, the next sync rewrites the table. No schema migration in this release. Subagent history ingests on the next scan.

---

## v0.1.18, 2026-05-26

**Phase 2, Tier 1 commit attribution.** First user-visible attribution layer on top of v0.1.17's tool-use ingest: a new `session_commits` table populated at scan time captures every `git commit` Bash invocation per session, with the SHA extracted from the tool_result content. A new endpoint `GET /api/v1/sessions/{session_id}/commits` returns those commits with per-row resolution status against the current tree.

This release also bundles the fix for Issue [#6](https://github.com/RobarePruyn/tokenscale/issues/6) (the v0.1.17 `--rebuild` semantic gap), so a one-time `tokenscale scan --rebuild` after upgrading deduplicates the tool tables that were retained across v0.1.17 rebuilds. **v0.1.17 users should run `tokenscale scan --rebuild` after upgrading** to dedupe `tool_uses`, `tool_results`, and `file_snapshots` rows that doubled under the v0.1.17 `--rebuild` semantic gap.

See `docs/roadmap-2-commit-attribution.md` for the full design pass (six D-decisions: D1 schema, D2 dual-regex SHA capture, D3 query-time SHA resolution, D4 project attribution plus /tmp filter, D5 diagnostic fields, D6 `--amend` handling). The scoping doc also captures the four documented D2 failure modes (commit-and-push-to-different-repos, multi-commit-then-push, push-refspec old/new ambiguity, new-branch push with no `<old>..<new>` range), the `recovery_source = none` semantic conflation as a known limitation, and the Phase 3 scoping input to evaluate splitting `none` into three sub-classes (committed-unlinkable, commit-failed, unknown) for the exact-but-partial honesty story.

### Schema (`migrations/20260526000001_session_commits.sql`)

One CREATE TABLE plus four indexes (one UNIQUE, three secondary, one partial). Same `(source, *_id) WHERE * IS NOT NULL` idiom v0.1.16 introduced. `(source, tool_use_id)` is the natural unique key per the v0.1.17 `tool_uses` UNIQUE shape; session_id is denormalised for query convenience.

### Commit extraction (the `commit_extract` module)

Three pure-function pieces wired together in `crates/tokenscale-store/src/commit_extract.rs`:

1. **`is_real_commit_command`**: the canonical filter from D-decision §1.1 of the scoping doc. shlex-tokenises each `&&` / `;` / `||` subcommand and checks for `["git", "commit"]` as the first two tokens. The naive `LIKE '%git commit%'` overcounts by 4.7x in the maintainer corpus (671 raw hits versus 143 real invocations); meta-mentions like sqlite queries, probe scripts, and `grep "git commit"` lines fail this filter.
2. **`extract_sha`**: primary regex `[<branch>( \(root-commit\))? <sha>]` covers 93.7% of clean commit invocations in the corpus. Push-refspec fallback regex `<old>..<new>  <local> -> <remote>` covers an additional 3.5% (the `git push` line when chained), lifting cumulative coverage to 97.2%.
3. **Flag detection**: `--amend` and the `| tail` truncation indicator (`output_head_truncated_by_command`) are detected by regex on the command text.

### Scan summary

`ScanSummary` gains one new field:

| Field | Meaning |
|---|---|
| `session_commits_inserted` | New `session_commits` rows that landed this scan. Re-scan of unchanged data lands 0 (INSERT OR IGNORE on `(source, tool_use_id)` UNIQUE). |

The CLI `tokenscale scan` summary line is unchanged in steady-state; the new count surfaces in tracing logs. The full `SessionCommitInsertSummary` (with the `bash_tool_uses_scanned`, `bash_tool_uses_filtered_out`, `session_commits_duplicates` breakdown) is logged at `debug` for operators inspecting scan output.

### HTTP surface

`GET /api/v1/sessions/{session_id}/commits` returns the per-session commit list. Each row carries:

- `tool_use_id`, `session_id`, `occurred_at`
- `sha: Option<String>` (the captured SHA; NULL for ~3.9% of real commit invocations where neither regex captures, breakdown per §1.11 of the scoping doc: 19 head-piped or new-branch-push cases, 3 real failures, 2 orphans, 1 testing-in-/tmp)
- `sha_resolves_in_tree: Option<bool>` (filled in at query time via batched `git cat-file --batch-check` against `project_resolved`; one git invocation per unique project)
- `cd_target_raw: Option<String>` (verbatim `cd "<path>"` target if present)
- `project_resolved: String` (cwd_resolver output; cd target preferred, project_id fallback)
- `recovery_source: "primary" | "push_refspec" | "none"`
- `output_head_truncated_by_command: bool`
- `is_amend: bool`

`?include_testing=true` surfaces /tmp testing commits which are filtered by default per D4a.

### Smoke-test-surfaced fixes during build (§9 release gate)

The §9 release-gate prediction held: real-DB smoke surfaced a bug that no test caught, in the canonical shlex-token-walk filter. The `split_subcommands` helper that walks `&&` / `;` / `||` separators was traversing heredoc body content as if it were shell, which allowed probe scripts (Python heredocs embedded inside `python3 <<'PY' ... PY` blocks) to slip past the filter when their body contained `git commit` substrings AND a separator (a `;` or `&&` in a Python expression).

**Fix in commit, pinned by tests.** The pre-fix `split_subcommands` returned `Vec<&str>` over the raw command string. The post-fix version first calls a new `strip_heredoc_bodies` helper that detects `<<MARKER`, `<<'MARKER'`, `<<"MARKER"`, and `<<-MARKER` patterns and skips body lines until the matching closer; then it splits the heredoc-stripped command on top-level separators. Five regression tests pin the fix; one is broad-pattern coverage and one is the discriminating test that fails without `strip_heredoc_bodies` (verified by bypass-patching the helper to a no-op during the §9 tag-gate sanity check):

- `probe_script_with_heredoc_python_body_does_not_pass_filter` (broad pattern; does not discriminate on its own because its body fragment has an unbalanced quote that shlex rejects)
- `discriminating_test_heredoc_body_with_amp_amp_git_commit_fragment_fails_filter` (the DISCRIMINATING test; balanced-quote fragment that shlex parses to `[git, commit, ...]`; fails without the fix)
- `strip_heredoc_bodies_handles_single_and_double_quoted_markers`
- `strip_heredoc_bodies_handles_unquoted_marker`
- `split_subcommands_does_not_split_on_separators_inside_heredoc_body`

**Empirical consequence on the scoping-doc baseline.** The probe report's "143 real commits" count (`docs/roadmap-2-probe-report.md` § 1.1) was an undercount because the Python probe script that produced it had the same heredoc-body-splitting bug. The maintainer's real corpus has 637 real `git commit` invocations once the v0.1.18 implementation runs against the rebuilt DB. The structural conclusions from the probe report all hold (narrow shape, dual-regex captures most, sample-dependency on `| tail`, /tmp filter useful) but the absolute scale shifts.

**Corrected empirical baseline against the rebuilt DB** (use these in Phase 3 scoping rather than the probe-report numbers):

| Metric | Probe-report value | v0.1.18 actual |
|---|---:|---:|
| Real commit invocations | 143 | 637 |
| SHA capture (combined) | 97.2% | 96.1% |
| recovery_source = primary | 93.7% | 90.9% |
| recovery_source = push_refspec | 3.5% | 5.2% |
| recovery_source = none | 2.8% | 3.9% |
| cd-prefix rate | 86.0% | 84.9% |
| is_amend rate | 2.1% (3 commits) | 0.5% (3 commits) |
| /tmp filter suppressed | 1 | 1 |
| `output_head_truncated_by_command` (operator pipe through tail) | 4.9% (the no-SHA subset) | 57.6% (all command-structure matches; full population) |

The is_amend count (3 commits) is identical between the two passes because none of the three `--amend` commands happened to have a heredoc-body-semicolon issue that would fragment them. The /tmp filter count is also stable at 1.

The `output_head_truncated_by_command` jump (4.9% to 57.6%) reflects a framing difference, not a bug: the probe-report counted the NO-SHA subset attributable to head-piping; the v0.1.18 implementation counts every commit whose command contains `| tail`, including the many where the commit's output was short enough that `| tail -3` or `| tail -5` kept the head. Cross-tabbing with `recovery_source` separates the operator-caused misses (head_truncated AND recovery_source=none) from operator-pipe-with-recovery. The flag is a risk signal about command structure, not an outcome signal about truncation; the dashboard can use it either way.

### Tests

7 new tests in `commit_data` + 12 unit tests in `commit_extract`, plus the §9 aggregation regression test (`aggregate_impact_by_bucket_numbers_unchanged_by_session_commits_inserts`) that pins session_commits against leaking into the cost/impact aggregation path. The shlex token-walk filter is canonical, not a one-off probe artifact; it lives in `commit_extract` as documented in §1.1 of the scoping doc.

### Issue [#6](https://github.com/RobarePruyn/tokenscale/issues/6) fix bundled

The destructive `--rebuild` path in `crates/tokenscale-cli/src/main.rs` now wipes all five CC-source tables (`events`, `tool_uses`, `tool_results`, `file_snapshots`, `session_commits`) in addition to `file_state`. v0.1.17 only wiped `events` and `file_state`, which left the three v0.1.17-added tables with retained rows from prior partial scans (UNIQUE-keyed; INSERT OR IGNORE silently kept the doubled-up state). The new WARN line reports per-table deletion counts.

For v0.1.17 users: re-running `tokenscale scan --rebuild --yes` after upgrading to v0.1.18 produces the clean wipe-and-reinsert that v0.1.17's `--rebuild` was supposed to do, dropping the retained stale rows.

### Forward-only

The `session_commits` table is forward-only: historical sessions whose tool_uses rows landed before v0.1.18 ships will not have `session_commits` rows. The ingest path populates this table only at scan time going forward. Stated in three places (this CHANGELOG, `migrations/20260526000001_session_commits.sql` header comment, `docs/roadmap-2-commit-attribution.md` §8) per the project pattern. Run `tokenscale scan --rebuild --yes` for the user-elective backfill (which now correctly wipes all five tables thanks to the Issue #6 fix).

### Sample-dependency caveat (exact-but-partial honesty)

Phase 2 commit attribution achieves **96.1% SHA capture** in the maintainer's corpus at the v0.1.18 baseline (637 real commit invocations). The 3.0% irreducible-miss rate from head-piped-without-recoverable-push cases (19 of 637) is attributable to project-specific maintainer command patterns, notably `| tail -N` piping of `git commit` output to compress for context-window reasons, plus new-branch pushes where the `git push` output carries no `<old>..<new>` range for the push-refspec fallback to match. The pattern is widespread across the maintainer's projects (per-project head-pipe rates range from 38% to 100% at the v0.1.18 baseline; see scoping doc §1.11) rather than concentrated in any single cohort. Other deployments will have different rates depending on their command patterns and feature-branch workflows; the dashboard surfaces this via `output_head_truncated_by_command: true` on affected rows so operators can identify which commits are head-cut by their own command structure. See `docs/roadmap-2-probe-5-report.md` for the original empirical evidence and `docs/roadmap-2-commit-attribution.md` §1.11 for the corrected v0.1.18 baseline.

### What this enables

- **Phase 3** (Tier 2 edit-survival): `list_session_file_edits` (v0.1.17 stub) plus a new `git blame` pass over the current tree. Phase 2's `project_resolved` populated at insert time is reusable.
- **Phase 4** (Tier 3 forward instrumentation): post-commit hook writing `Tokenscale-Session:` trailer becomes the exact-attribution path going forward. Tier 1's row-per-invocation shape is what the Phase 4 hook attaches to.
- **Per-project commit reports**: the `project_resolved` denormalisation plus the `session_id` index supports "all commits in project X across sessions" queries cheaply.

---

## v0.1.17 — 2026-05-24

**Phase 1.5 — tool-use ingest expansion.** No new dashboard features; this is plumbing for Phase 2 (Tier 1 commit attribution: which commits did CC author?) and Phase 3 (Tier 2 edit-survival: how much CC-authored code is still in the repo?).

Three new tables — `tool_uses`, `tool_results`, `file_snapshots` — capture data that v0.1.16's parser dropped: every `tool_use` block inside an assistant message's `content` array (Bash, Edit, Read, Write, TodoWrite, etc.), every `tool_result` inside a user message, and the `trackedFileBackups` dict from each `file-history-snapshot` line. **Forward-only**: historical events have no rows in these tables; run `tokenscale scan --rebuild` for a backfill.

### Schema (`migrations/20260524000001_tool_use_ingest.sql`)

Three CREATE TABLE statements + eight indexes, all additive. Same `(source, *_id) WHERE * IS NOT NULL` partial-UNIQUE idiom v0.1.16 introduced — re-scans dedup via `INSERT OR IGNORE`. `(source, uuid)` keying explicitly (not `(uuid)` alone) keeps the door open for Phase 1.5+ ingest expansions adding new sources.

### Parser changes

`ParseOutcome::Event(Box<Event>)` becomes `ParseOutcome::Records(Box<ParsedRecords>)` (D2 sign-off: one-to-many at parse). `ParsedRecords` carries the optional `Event` plus `Vec<ToolUse>`, `Vec<ToolResult>`, `Vec<FileSnapshot>` — any combination may be empty depending on line type. User lines and `file-history-snapshot` lines are now parsed (were dropped via the `JsonlLine::Other` catch-all in v0.1.16).

Linkage between `tool_use` and `tool_result` resolves at **query time** (D3 sign-off) via SQL JOIN on `(source, tool_use_id)`. Phase 0's empirical 100% linkage rate (every observed `tool_result` references a known `tool_use`) makes the JOIN reliable; parser stays pure.

### Scan summary

`ScanSummary` gains four new fields:

| Field | Meaning |
|---|---|
| `tool_uses_inserted` | New `tool_uses` rows landed this scan. Re-scan of unchanged file = 0 (INSERT OR IGNORE). |
| `tool_results_inserted` | Same shape for `tool_results`. |
| `file_snapshots_inserted` | Same shape for `file_snapshots`. **NOT per file-history-snapshot RECORD** — per `(snapshot_message_id, file_path)` row. CC's `trackedFileBackups` is an open set that re-emits on every snapshot; a session with N snapshots tracking K files lands N×K rows. |
| `tool_use_orphans` | **Addition 1 from sign-off.** Count of `tool_use` rows in the source whose `tool_use_id` has no matching `tool_result` (interrupted sessions). Phase 0 baseline: 5 on maintainer data. Not a release gate; non-zero growth is the loud signal that upstream CC behavior changed. |

The CLI `tokenscale scan` summary line is unchanged in steady-state; the new counts surface in tracing logs (`?summary` field of the "scan complete" INFO line).

### Smoke-test-surfaced fixes during build (§7 release gate)

Two bugs caught in real-DB smoke before tag — exactly the pattern §7 warned about. Fixed in this commit; pinned by tests.

1. **`UserMessage.content` shape mismatch.** Real CC user lines carry `content` either as a string (text-only input like `<task-notification>` blocks) OR as an array of typed blocks. My initial `Vec<MessageBlock>` was too strict and rejected 42 real user lines as `ParseOutcome::Malformed` against the maintainer's real DB (was 0 malformed in v0.1.16). Fixed with an `UserContent` untagged enum (`Text(String)` | `Blocks(Vec<MessageBlock>)`) — text-only lines degrade to Skip cleanly; tool-result lines parse as before. Real-DB smoke now reports `lines_malformed: 0` again.
2. **`FileHistorySnapshotPayload` schema-drift tolerance.** The pre-existing `realistic_session.jsonl` test fixture used a different snapshot shape than real CC data (top-level `timestamp` + `files` array vs. the real nested `snapshot.trackedFileBackups`). My initial implementation produced `Malformed` on the legacy shape. Made `messageId` and `snapshot` both `Option`-defaulted; missing-essential-field → `Skip` cleanly. Same posture as v0.1.16's `AssistantUsage::default()`.

The §7 release-gate prediction held: every schema-touching release in this arc has surfaced a real bug during smoke that no test caught (v0.1.13's `daily_handler` conflation, v0.1.14's `load_pricing_toml` + missing label, v0.1.15's `MIN(project_id)`, v0.1.16's pre-check inversion, v0.1.17's `UserContent` rigidity). **The bug-find is the expected outcome; the release isn't tagged until it's found.**

### Phase 2/3 query primitive stubs

`list_session_bash_calls` and `list_session_file_edits` ship as functional stubs in `tokenscale-store`. Bodies are real (Phase 2/3 will use them as-is), but **no handler exposes them in v0.1.17**. Phase 2/3 can build against the committed signatures.

### Tests

7 new tests across `tokenscale-store` + `tokenscale-ingest-cc/tests/fixture_sample_session.rs`:

- `tool_data::tests::insert_tool_data_lands_three_record_kinds`
- `tool_data::tests::insert_tool_data_is_idempotent_on_rescan`
- `tool_data::tests::count_tool_use_orphans_returns_unmatched_count`
- `tool_data::tests::list_session_bash_calls_joins_through_tool_use_id`
- `tool_data::tests::list_session_file_edits_filters_to_edit_and_write`
- `tool_data::tests::aggregate_impact_by_bucket_numbers_unchanged_by_tool_data_inserts` — **the §7 aggregation regression test**; pins that the new tables don't leak into cost/impact aggregation.
- `tests/fixture_sample_session.rs::sample_session_fixture_lands_expected_tool_data` — end-to-end against the new representative `sample-session.jsonl` fixture (Addition 4 from sign-off: fixtures live in files, not strings); covers all top-5 tool names + max=3 tool_use case + one orphan + one non-empty file-snapshot + cross-line linkage.

**209 workspace tests green** (was 202 in v0.1.16; +7).

### Forward-only

The three new columns are NULL/empty for every event ingested before v0.1.17 — no historical backfill at upgrade. Stated in three places (this CHANGELOG, migration file header comment, `docs/roadmap-1.5-tool-use-ingest.md` § 5) so a future maintainer doesn't mistake the empty-historical-rows for a missing backfill step. `tokenscale scan --rebuild` is the user-elective re-ingest path; the query-time linkage (D3) means rebuild file ordering doesn't matter.

### Real-DB smoke artifacts

Against maintainer's production DB (29 files, 3 freshly parsed during the smoke):

- `events_inserted: 19` / `events_duplicates: 13,558` (steady-state rescan posture)
- `uuid_duplicates_skipped: 0` (v0.1.16 invariant holds)
- `tool_uses_inserted: 18` / `tool_results_inserted: 18` (1:1 in this batch — no orphans landed this scan)
- `file_snapshots_inserted: 345` (delta; cumulative DB count is 147,379 across 1,141 distinct snapshot records, ~129 files per snapshot — CC's `trackedFileBackups` is an open set, this is the natural row count)
- `tool_use_orphans: 4` (within Phase 0's baseline of 5; the difference is partial scan coverage, not regression)
- `lines_malformed: 0` (post-UserContent-fix; was 42 before)

### What this enables

- **Phase 2** — Tier 1 commit attribution. `list_session_bash_calls` returns Bash invocations + results; filter for `git commit` and extract SHAs from result text.
- **Phase 3** — Tier 2 edit-survival. `list_session_file_edits` returns Edit/Write file paths per session; `git blame` the current tree to measure survival rate.
- **Phase 1.5 Addition 1 audit value** — orphan count surfaces upstream schema drift cheaply if CC's behavior ever changes.

---

## v0.1.16 — 2026-05-24

**Granular Attribution Phase 1 — ingest layer.** Companion to v0.1.15, separated by risk class per the Phase 1B sign-off. v0.1.15 shipped query-layer + presentation changes (sessions tab, cwd resolution, daily-handler fix); v0.1.16 ships the ingest-layer plumbing for future phases.

**No new dashboard features.** Parser now captures `gitBranch`, `uuid`, and `parentUuid` from Claude Code JSONL into the `events` table. A partial UNIQUE index on `(source, uuid) WHERE uuid IS NOT NULL` is the actual defense against the same-message-different-requestId duplicate case Phase 0 flagged as the load-bearing correctness concern. Historical events stay NULL — see "Forward-only" below.

### Schema (`migrations/20260523000001_parser_captures.sql`)

```sql
ALTER TABLE events ADD COLUMN git_branch  TEXT;
ALTER TABLE events ADD COLUMN uuid        TEXT;
ALTER TABLE events ADD COLUMN parent_uuid TEXT;

CREATE UNIQUE INDEX events_source_uuid_unique
    ON events (source, uuid)
    WHERE uuid IS NOT NULL;
```

Forward-only, additive only. Matches the existing partial-WHERE-index idiom from `20260428000001_initial.sql`. `(source, uuid)` not `(uuid)` alone — see `docs/roadmap-1b-ii-parser-captures.md` § 1 for the rationale (matches the existing `(source, request_id)` convention; safer once Phase 1.5 introduces additional ingest sources).

### Forward-only

The three new columns are **NULL for every event ingested before v0.1.16**. No re-parse step runs at upgrade — this is deliberate, not a missing backfill. Run `tokenscale scan --rebuild` if you want historical events backfilled (user-elective, not upgrade-time default). The partial UNIQUE index excludes NULL from uniqueness, so historical NULLs do not conflict with each other or with future captures.

Stated in three places (this CHANGELOG, the migration file header, and `docs/roadmap-1b-ii-parser-captures.md` § 5) so a future maintainer doesn't mistake NULL-historical-uuid for a missing backfill.

### Duplicate detection — skip-with-warning

Per Phase 1B sign-off § D2: storage + UNIQUE + skip-with-warning over fail-line-outright.

- **Pre-check in `tokenscale-store::insert_events`** (I1.5 Option A, see scoping doc): for each event with a non-NULL `uuid`, query the existing row's `request_id`. Distinguishes:
  - **Same uuid + same request_id** = "I rescanned an unchanged file." Normal, silent. Falls through to `INSERT OR IGNORE`, counts via the existing `skipped_duplicate` channel.
  - **Same uuid, DIFFERENT request_id** = "CC behavior change." Exceptional, loud. Skip + add the event's index to `summary.uuid_duplicate_indices` so the caller emits a per-event `WARN` log with the uuid, source, JSONL path, and line number.
- **SQL `UNIQUE` constraint stays as backstop** for races (two parallel scans inserting the same uuid simultaneously).
- **`ScanSummary.uuid_duplicates_skipped: usize`** is a new field, distinct from `events_duplicates` (the existing noisy rescan count). Steady-state value is `0` per Phase 0's empirical finding (27,388/27,388 lines, zero duplicates). Non-zero is the loud signal.

The user-facing `tokenscale scan` summary line gains a conditional clause:

```
Scan complete: 29 files seen, 3 parsed, 26 unchanged. 216 new events, 12911 duplicates skipped. 16704 non-assistant lines, 0 malformed.
```

becomes, when uuid duplicates are non-zero:

```
Scan complete: 29 files seen, 3 parsed, 26 unchanged. 216 new events, 12911 duplicates skipped (including 3 uuid duplicates — see logs). 16704 non-assistant lines, 0 malformed.
```

Zero uuid duplicates means the line reads exactly as before. **The signal is loud only when it fires.**

### Parser

`crates/tokenscale-ingest-cc::parser`'s `AssistantPayload` gains three new `#[serde(default, rename = "…")] Option<String>` fields. Missing fields → row emits with that field as NULL, parse succeeds, debug log surfaces missing uuids for schema-drift detection.

The JSONL schema for these fields is not documented upstream; the assumed shape is reverse-engineered from observed lines and consistent across all 27,388 lines in the maintainer's 48-file sample. See scoping doc § 2.

### Tests

13 new tests across the workspace:

- **5 parser tests** (`tokenscale-ingest-cc::parser::tests`): all three fields captured; each individually missing → NULL with others intact; missing all three → all NULL (pre-v0.1.16 JSONL shape regression).
- **6 ingest tests** (`tokenscale-store::tests`):
  - `duplicate_uuid_different_request_id_is_skipped_with_warning` — the load-bearing case; pre-check catches it, counts in `uuid_duplicate_indices`, doesn't increment `skipped_duplicate`.
  - `duplicate_uuid_same_request_id_is_a_silent_rescan_not_a_uuid_collision` — the smoke-test-surfaced regression; pre-check distinguishes rescan from CC behavior change.
  - `two_events_with_null_uuid_both_land` — partial UNIQUE index excludes NULL.
  - `unique_violation_does_not_abort_ingest_run` — middle-of-batch collision doesn't propagate as Err.
  - `same_uuid_different_source_both_land` (**Addition 3** per sign-off) — pins the `(source, uuid)` choice against a future refactor that might drop `source` from the key.
  - `null_uuid_event_round_trips_through_queries` — pre-v0.1.16 events query/aggregate cleanly post-migration.
- **2 existing test fixtures** (`InsertSummary` struct literals in `tokenscale-store::tests`) updated for the new `uuid_duplicate_indices` field.

`202` workspace tests green (was `189` pre-v0.1.16; +13).

### Smoke-test results on maintainer's real DB

- Migration `20260523000001` applied cleanly on top of v0.1.15-shape DB
- 22,769 total events: 22,553 historical (NULL uuid) + 216 new (all three captures populated)
- **0 uuid duplicates** detected in the entire 216-event new-ingest batch (Phase 0's finding holds in production)
- **0 duplicate uuids in the non-NULL subset** (UNIQUE partial index working)
- Scan summary's conditional uuid-duplicate clause correctly omits when count is zero

### Build-pass artifacts

- **`SELECT *` grep over the workspace**: 0 hits across `crates/`, `migrations/`, `.github/scripts/`. The "v0.1.15 binary cleanly ignores v0.1.16 columns" downgrade story is structurally guaranteed, not just empirically.
- **I1.5 path chosen**: Option A (`insert_events` returns `uuid_duplicate_indices: Vec<usize>`; scan caller owns the per-event provenance map and emits the final warning). Diff is smaller than Option B (no leak of ingest-only fields into the core `Event` struct); concerns stay where they belong (store owns dedup, scan owns file context).
- **Detector check**: `grep -rn "events\." .github/scripts/` returns 0 hits. The drift detector reads `pricing.toml` + the snapshot, never touches `events`. No detector changes required.

### Risk-class note

Bundling these schema changes with v0.1.15's user-visible work would have concentrated migration risk with cosmetic risk. The v0.1.13 lesson (the manual workflow_dispatch firing surfaced two real bugs from a single tag concentrating multiple schema-touching changes) argued for separation. v0.1.15 stayed "no migration / trivial downgrade"; v0.1.16 isolates the schema change with its own soak time. Both tags read as one coherent Phase 1 narrative across CHANGELOG entries.

### What this enables

The captures + UNIQUE don't surface anywhere in v0.1.16. They enable:

- **Phase 1.5** — tool-use / tool-result / file-history-snapshot ingest expansion (commit attribution Tier 1/2 prerequisites; `parentUuid` lets tool-call linkage reconstruct edit chains)
- **Phase 2+** — `git_branch` per-session reporting once a UI surface exists
- **Audit value** — if Claude Code ever starts producing same-uuid-different-requestId duplicates, the warning surfaces it at ingest time rather than letting totals silently inflate

---

## v0.1.15 — 2026-05-22

**Granular Attribution Phase 1 — user-visible layer.** Per-session reporting and cwd → git toplevel resolution for the project view. Companion release v0.1.16 follows with the ingest-layer changes (parser captures + UNIQUE constraint on uuid); the split is by risk class, not by incompleteness — see "Why two releases" below.

This release bundles three concerns: Phase 1A (per-session reporting, already present on `main` since `818f33a`), Phase 1B-i (cwd → git toplevel resolution), and Phase 1B-iii (a small `/api/v1/usage/daily` `modelsWithoutPricing` correctness fix surfaced during 1A smoke-testing).

### Added

- **`GET /api/v1/usage/sessions`** — per-session impact + cost endpoint (Phase 1A). Same window / provider / project filter surface as `/usage/daily`, but `GROUP BY events.session_id` instead of date bucket. Reuses the v0.1.13 per-event correlated-subquery pricing + factor joins; per-session numbers inherit time-anchoring verbatim. Includes `limit` + `offset` query params from day one for API forward-compat with future server-side pagination (default `limit=10000`, `offset=0` — effective no-op for any realistic 90-day window).
- **Sessions tab in the dashboard** — new third top-level view between Dashboard and Methodology. Sortable table over the fetched response (client-side; `DEFAULT_SESSION_LIMIT=10000`). Sortable columns: project, firstEventAt, lastEventAt, eventCount, totalTokens, costUsdTotal, energyWh. Null `costUsdTotal` renders as `—` matching the per-bucket missingness convention from v0.1.13. Lazy-loaded — pays nothing if the tab is never opened.
- **`truncateSessionId(s)` frontend helper** — single source of truth for the display rule (first 8 characters of the UUID). Matches `git` short-SHA convention and the prefix of `~/.claude/projects/<encoded-cwd>/<session-id>.jsonl` filenames so a user grepping a displayed prefix hits the right file. Full UUID lives in `title=` tooltips and the raw API response for grep against logs.
- **cwd → git toplevel resolver** (Phase 1B-i) — `tokenscale-server::cwd_resolver` module. Built at server startup from the DB's distinct `project_id` values via `git -C <cwd> rev-parse --show-toplevel`. Bidirectional in-memory map: forward (raw cwd → resolved name) for display, reverse (resolved → list of raw cwds) for expanding `?project=<resolved>` filters into the SQL `WHERE project_id IN (...)` clause. Graceful fallback: a cwd whose directory no longer exists on disk OR isn't a git repo maps to itself, matching pre-v0.1.15 dashboard behavior. See `docs/roadmap-1b-cwd-resolution.md` § D1 for the choice of query-time over ingest-time.
- **`/api/v1/projects` collapses raw cwds into resolved projects** — a single repo accessed from multiple subdirectories / worktrees now appears as one row in the project filter list with summed event counts and token totals. The "67 projects" fragmentation the maintainer's data exhibited is now down to ~30 (varies by user; collapse rate depends on how many distinct cwds map to the same toplevel). Worktrees count as distinct projects per § D4 — native `git rev-parse --show-toplevel` behavior; the A1 → A2 promotion (collapse worktrees to main repo) is a future one-line change if a user pattern emerges.
- **Per-session project attribution heuristic** — when a session spans multiple cwds (e.g. one event with `cd ~` plus events in a deep repo subdirectory), the session-row attributes to the LONGEST cwd seen (ties broken alphabetically). v0.1.15 smoke test surfaced that the maintainer's home directory is a git repo, so the original `MIN(project_id)` aggregation attributed lots of work to `/Users/<name>` instead of the actual repo. Longest-cwd-wins is more robust than alphabetic MAX (which fails on root-letter ASCII edge cases like `/private/...` beating `/Users/...`). Truly correct attribution = most-frequent cwd via window function; longest-wins is the v0.1.15 heuristic that handles the observed common case. Tracked for a future refinement.

### Changed

- **`modelsWithoutPricing` on `/api/v1/usage/daily`** (Phase 1B-iii correctness fix) — switched from time-anchored `pricing.lookup` to a structural "is this model in `pricing.toml` at all?" check. Previously, a model with `valid_from = 2026-04-16` queried over a window starting 2026-04-01 would appear in `modelsWithoutPricing` for the first 15 days even though the model IS priced (just not yet on those dates). Per-event missingness is already correctly surfaced via `eventsMissingPricing` per cell; this banner is the model-level "no row at all" signal. `sessions_handler` already shipped with the correct structural check (1A landing); both handlers now share the same `model_has_pricing_row` / `model_has_factor_row` helpers in `routes/usage.rs`. Per-event time-anchored pricing on `/usage/daily` is unaffected — only the model-list banner could over-flag.

### Why two releases

Phase 1B's parser changes (capturing `gitBranch` / `uuid` / `parentUuid` into `Event` + UNIQUE partial index on `uuid` as the actual defense against the duplicate-message concern from Phase 0) ship as **v0.1.16** instead of bundling here.

Rationale: parser changes carry ingest risk; cwd-resolution doesn't. The v0.1.13 lesson (the manual `workflow_dispatch` firing in v0.1.14 surfaced two real bugs from a single tag concentrating multiple schema-touching changes) argues for separating risk classes cleanly. v0.1.15 stays scoped to "query-layer and presentation-layer" — no migrations, no parser changes, downgrade trivial. v0.1.16 will carry the schema migration and parser captures with its own soak time before brew users see it.

This is not v0.1.15 being incomplete — it's the deliberate D5 split documented in `docs/roadmap-1b-cwd-resolution.md`. The two tags land in quick succession with a coherent narrative across both CHANGELOGs.

### Tests

- 8 sessions_query tests (Phase 1A's 6 + 2 new for the multi-cwd attribution: `multi_cwd_session_picks_most_specific_project` and `longest_cwd_wins_over_higher_ascii_root`). Both Additions called out in 1A signoff are present: per-session sum invariant + multi-model session aggregation.
- 6 cwd_resolver tests covering subdirectory collapse, missing-directory fallback, non-git directory fallback, worktree-as-project (D4 pinned), reverse lookup, and the empty-resolver default.
- All 13 server test fixtures updated to pass an empty resolver via `test_resolver()`.

### Smoke-tested against maintainer's production DB

- 26 sessions in 30-day window, 11 multi-model (42%) — per-token-type sum invariant exact to f64 precision across all sampled rows.
- 34 projects after collapse (varies; the resolver-served `/Users/Robare/...` paths fold into git toplevels; legacy `/Users/robarepruyn/...` paths from a different historical user-context fall back to raw because the path doesn't exist on disk, matching D1's graceful-fallback design).
- Top sessions attribute to the deepest work cwd (`/Users/Robare/.../Dev/tokenscale`, `LifeOps`, `platform`) rather than the home-directory git toplevel — longest-cwd-wins working as designed.
- `modelsWithoutPricing` empty on both `/usage/daily` and `/usage/sessions`.

189 workspace tests green (+6 from cwd_resolver).

### Sequencing

```
v0.1.15 (this release)
  ├─ Phase 1A — per-session reporting [landed on main 818f33a]
  ├─ Phase 1B-i — cwd → git toplevel resolution
  └─ Phase 1B-iii — daily_handler modelsWithoutPricing fix

v0.1.16 (next release)
  └─ Phase 1B-ii — parser captures gitBranch/uuid/parentUuid + UNIQUE partial index on uuid
     [forward-only schema migration; historical events stay NULL for new fields]

v0.1.17+ (future)
  └─ Phase 1.5 — tool-use / tool-result / file-history-snapshot ingest expansion
     [gates Phase 2 commit-attribution Tier 1 + Phase 3 edit-survival Tier 2]
```

Open queue past Phase 1: granular-attribution Phases 2 / 3 / 4, PUE uncertainty band, Winget manifest.

---

## v0.1.14 — 2026-05-19

The "prove the detector fires" release. v0.1.12 shipped the nightly pricing-drift-check workflow but every run since was against a known-correct `pricing.toml`, so only the exit-0 path had ever actually executed in production. A manual `workflow_dispatch` firing against a throwaway branch with deliberately-wrong rates surfaced **two real bugs** that the structural test layer alone could not have caught:

> 1. **The `pricing-divergence` label did not exist on the repo.** v0.1.12 wrote `gh issue create --label pricing-divergence …` into the workflow but the label itself was never created. `gh issue create --label` aborts hard if the label is missing. The first real drift event in production would have rung silently.
>
> 2. **The detector's `load_pricing_toml()` was broken under v0.1.13's multi-row schema.** v0.1.13 introduced `[[providers.…models."<id>"]]` (array-of-tables) and tomllib parses that as a `list` of dicts, not a single dict. The detector did `model["input_usd_per_mtok"]` directly and crashed with TypeError. The detector had been silently broken on `main` for the ~4 hours between v0.1.13 shipping and the firing exercise.

Both fixed and pinned with regression tests. The detector is now genuinely a safety net rather than a nominal one. Also closes [#2](https://github.com/RobarePruyn/tokenscale/issues/2) with three sum-invariant tests for `costUsdInput + … = costUsdTotal`, and lands the post-tag correction addendum noting that the `v0.1.13` tagged commit carries the superseded audit-scope figures (corrected on `main` in `7e230d7`).

### Added

- **`.github/scripts/tests/test_drift_detector_exit_codes.py`** — 14 end-to-end tests driving `pricing_drift_check.main()` through each non-clean exit path with monkeypatched fetch/load helpers, plus structural assertions on the workflow YAML's issue-creation step. The exit-2 test asserts full **disjointness** from the exit-1 issue path — a parse-failure run cannot leak the marker strings (`Pricing drift detected`, `INTERNAL`, `pricing.toml=$`, `Anthropic=$`, `Action: re-verify…`) that the workflow's bash heredoc would interpolate into an issue body. A false-positive drift alert is worse than a missed detection: the first cry-wolf kills trust.
- **`.github/scripts/tests/fixtures/negative_path/parse_failure_restructured.md`** — deliberately-broken page (column header renamed) for exercising the exit-2 path. Lives under `negative_path/` with a "DO NOT USE AS PRODUCTION REFERENCE" header; unreachable from the live detector path because the tests monkeypatch `fetch_live_page` directly.
- **`LoadPricingTomlSchemaCompat`** test class — end-to-end exercise of `load_pricing_toml()` against the live `pricing.toml`. Catches the exact bug the manual firing surfaced: a TOML schema change that no monkeypatched test would have seen.
- **Three sum-invariant tests in `crates/tokenscale-store/src/impact_query.rs`** ([#2](https://github.com/RobarePruyn/tokenscale/issues/2)):
  - `per_token_type_costs_sum_to_total` — single bucket, all five token types non-zero (1M of each at Sonnet 4.6 rates → $28.05 total).
  - `multi_row_per_type_sum_invariant_holds` — seven daily buckets, asserts the invariant per row.
  - `partial_cell_sums_priced_events_keeping_total_non_null` — partial pre-launch case: M-of-N events pre-date `valid_from`. Asserts `cost_usd_total` is `Some` (priced events only), `events_missing_pricing` is M, and the sum invariant holds with unpriced events contributing 0.

### Fixed (caught by the manual firing exercise)

- **`load_pricing_toml()`** now walks both single-table (v0.1.12 schema) and multi-row array-of-tables (v0.1.13 schema) forms. For multi-row entries, picks the row with the latest `valid_from` — that's the rate currently live and what Anthropic's page reflects. Historical rows are intentionally not compared against the live page. `LoadPricingTomlSchemaCompat` pins the loader against future schema breaks.
- **`pricing-drift-check.yml` workflow** runs `gh label create --force pricing-divergence …` immediately before `gh issue create`. Idempotent: creates if absent, updates description if present. The `pricing-divergence` label was also created in the repo manually so the next firing succeeds even on older workflow checkouts.

### Documentation

- **`docs/cost-methodology.md`** — appended "Post-tag correction (2026-05-19)" paragraph inside the v0.1.13 corrections-log entry, recording that the tagged commit (`611d970`) carries the superseded "four real models / 21,133 events" figures and that the correct numbers (three priced models with events, 21,077 priced events) landed on `main` in `7e230d7`. The v0.1.13 tag was deliberately not moved; this addendum makes the trail visible to anyone reading the corrections log from `main`.
- **`pricing-drift-check.yml`** has a new named CI step, `Negative-path detector tests`, running the new test suite alongside the existing `Unit tests for the parser` step.

### Manual workflow_dispatch firing (captured)

One real end-to-end firing executed by hand against a throwaway branch (`test/drift-detector-firing-v0.1.14`, since deleted) with Opus 4.7 rolled back to the v0.1.0-era $15/$75 rates. Three runs total:

1. **Run [26126818352](https://github.com/RobarePruyn/tokenscale/actions/runs/26126818352)** — exited non-zero from `gh issue create` because the `pricing-divergence` label was missing. Caught the label bug.
2. **Run [26126969964](https://github.com/RobarePruyn/tokenscale/actions/runs/26126969964)** — issue opened, but the body was a Python `TypeError` traceback. Caught the multi-row loader bug.
3. **Run [26138183080](https://github.com/RobarePruyn/tokenscale/actions/runs/26138183080)** — after both fixes, the detector produced a correct drift report with all five fields named (input / output / cache_read / cache_write_5m / cache_write_1h) and both numbers each. Dedup logic correctly appended to the existing issue rather than opening a new one.

Captured drift report from run 3 (the comment on issue #3, now closed):

```
::error::Pricing drift detected — pricing.toml is stale or inconsistent.

  · claude-opus-4-7 input: pricing.toml=$15.0, Anthropic=$5.0
  · claude-opus-4-7 output: pricing.toml=$75.0, Anthropic=$25.0
  · claude-opus-4-7 cache_read: pricing.toml=$1.5, Anthropic=$0.5
  · claude-opus-4-7 cache_write_5m: pricing.toml implies $18.75 (input $15.0 × 1.25), Anthropic publishes $6.25
  · claude-opus-4-7 cache_write_1h: pricing.toml implies $30.00 (input $15.0 × 2.0), Anthropic publishes $10.0

Action: re-verify against the source URL, update pricing.toml, recapture pricing-rate-card.snapshot.json, and tag a new release. See docs/cost-methodology.md → Drift detector for the runbook.
```

The detector is now proven to fire correctly. The bash heredoc works at runtime as the structural YAML test asserted; the runbook is preserved; the source URL interpolates correctly; dedup against an existing open issue activates as designed.

### Out of scope

- **Pre-existing lint debt** ([#1](https://github.com/RobarePruyn/tokenscale/issues/1) — 2 clippy errors on `factors.rs:309` + `pricing.rs:644`, 6 frontend `setState-in-effect` errors) is a separate cleanup tracked there, intentionally not folded into this release. v0.1.14 stays scoped to "detector negative-path proof + closing test debt."
- **Granular-attribution roadmap Phase 0** is the next workstream, after v0.1.14.

---

## v0.1.13 — 2026-05-18

The cost-side time-anchoring release. Mirrors what `environmental-factors.toml` already did per event onto `pricing.toml`: every event's cost now resolves through a per-event `valid_from` lookup, so a future rate change adds a new row dated to the announcement rather than overwriting history. Closes the v0.1.0 placeholder convention where every row carried `valid_from = "2026-04-28"` (tokenscale's own ship date, not Anthropic's launch dates) — the cost-side analog of the seed-value bug that v0.1.11 fixed on the rate side.

> **Historical cost figures DO NOT shift retroactively.** Every model's input, output, cache-read, and cache-write rates are unchanged from v0.1.12. The release moves the time-dimension, not the dollar values. Every event in this dashboard's history that was priced in v0.1.12 — with the single window-wide rate — resolves to the same dollar amount in v0.1.13 via per-event time-anchoring, because every ingested event falls on or after its model's true launch date. The maintainer's release-gate audit confirmed this: exactly zero pre-launch events across the three priced models with events in the audit DB (Opus 4.6, Opus 4.7, Sonnet 4.6 — Haiku 4.5 had no events in this DB and is absent from the audit table), covering 21,077 priced events; 56 `<synthetic>` admin-API aggregate events correctly excluded as unpriced. See [`docs/cost-methodology.md`](docs/cost-methodology.md)'s new 2026-05-18 v0.1.13 corrections-log entry for the dated audit-trail entry, including the per-model launch-date table and provenance classifications.

### Changed

- **`pricing.toml` — multi-row schema + backfilled launch dates.** Each model now lives as `[[providers.<provider>.models."<id>"]]` (array-of-tables) rather than a single `[providers.<provider>.models."<id>"]` table. v0.1.13 ships exactly one row per model — future rate corrections add a new row with a later `valid_from` rather than overwriting the existing one. Each row gains a `launch_date_source` field carrying the URL or rationale backing the date. The four `valid_from` values:
  - `claude-opus-4-7`: `2026-04-16` (sourced: Anthropic `whats-new-claude-4-7` + GitHub `changelog/2026-04-16-claude-opus-4-7-is-generally-available`).
  - `claude-opus-4-6`: `2025-09-01` (conservative estimate from Bedrock ID `anthropic.claude-opus-4-6-v1`; start-of-month per D3 conservative-dating rule).
  - `claude-sonnet-4-6`: `2025-09-01` (conservative estimate; same D3 treatment).
  - `claude-haiku-4-5`: `2025-10-01` (sourced from Bedrock model ID `claude-haiku-4-5-20251001`).
- **`pricing.toml`** also gains top-level `file_version = "1.0"` and `file_published = "2026-05-18"`, mirroring `environmental-factors.toml`. Surfaced through `/api/v1/health → pricing.file_version` / `file_published` so the dashboard banner can show "pricing v1.0".
- **DB-side per-event time-anchored pricing.** `aggregate_impact_by_bucket` joins each event to its authoritative `pricing` row via a correlated subquery on `valid_from` (identical pattern to the env-factors join already in place). Per-token-type cost SUMs (`cost_usd_input`, `cost_usd_output`, `cost_usd_cache_read`, `cost_usd_cache_write_5m`, `cost_usd_cache_write_1h`) flow through `ImpactByBucketRow` → `ModelImpact` to the frontend, where the Cost (USD) view's stack-by-token-type chart reads them directly. The pre-launch case — an event whose `occurred_at` predates every `valid_from` for its `(provider, model)` pair — resolves to `costUsdTotal = null` and renders as "—" in the dashboard, matching the env-side missingness convention for CO₂e / water. `events_missing_pricing` is published alongside `eventsMissingEnvFactor` so the dashboard footer can show "X events without pricing data."

### Removed (PUBLIC API CHANGE)

- **`pricingByModel` removed from `GET /api/v1/usage/daily`.** The window-wide per-model rate dict (`{ "claude-opus-4-7": { "input_usd_per_mtok": 5.00 }, ... }`) is gone. It was fundamentally incompatible with multi-row time-anchored pricing — rates can change mid-window, so any single value would have been a lie. The frontend's Cost (USD) view, counterfactual-cost totals, per-model cost-share legend annotations, and cache-savings stat all rewired to consume the new per-bucket-row `tokens.impact.costUsd*` fields. **External consumers of this endpoint must update**: read `tokens.impact.costUsdTotal` (or the per-token-type fields) per bucket-row instead of multiplying token counts by the window-wide rate. Cost figures are now pre-computed in SQL with per-event resolution; clients no longer need to know rates.

### Added

- **`tokenscale audit pricing-launch-dates` CLI subcommand.** Reports per-(provider, model) pre-launch counts against the on-disk `pricing.toml` after syncing it into the DB. Exits non-zero when ANY priced model has events whose date predates its earliest `valid_from` — designed to gate v0.1.13+ release tags in CI / release-checklist runs. Distinguishes the two failure modes:
  - **Priced pair with pre-launch events** — the wrong-launch-date regression. Fails the gate.
  - **Unpriced model** — pair has no `pricing.toml` row at all (e.g. the `<synthetic>` admin-API aggregate, or a new model added to events before `pricing.toml`). Reported separately, does NOT fail the gate.
- **`launch_date_source: Option<String>`** on `ModelPricing`. TOML-only provenance (not stored in the DB pricing table — same convention as `display_name`). Required for new rows going forward.
- **`/api/v1/health → pricing.file_version` / `file_published`** — both `Option<String>`, mirroring the env-side fields. Frontend `HealthResponse` type updated accordingly.

### Downgrade note

**Downgrading from v0.1.13 → v0.1.12 requires reverting `pricing.toml` to single-row form.** v0.1.13's multi-row array-of-tables schema (`[[providers.anthropic.models."claude-opus-4-7"]]`) is forward-compatible with the parser (v0.1.11+'s `PricingFile::parse` accepts both single-table and array-of-tables forms via untagged-enum deserialization), but v0.1.12's parser only accepts the single-table form. Anyone running `brew unpin && brew switch tokenscale-cli @0.1.12` after taking v0.1.13 must also restore the v0.1.12-shape `pricing.toml` from git history (or accept that v0.1.12 will fail to start with the v0.1.13-shape file). The DB-side `pricing` table is forward-only — v0.1.12 wouldn't read or write `pricing` rows at all (the table was provisioned in v0.1.0's initial migration but never populated until v0.1.13), so downgrading does not require a DB migration.

### Design decisions worth re-stating (locked in the v0.1.13 plan + signoffs)

- **Five-phase atomic ship**: Phases A (in-memory multi-row TOML), B (DB sync), C (per-event SQL aggregation), D (backfilled launch dates), E (file_version + file_published) all in one v0.1.13 tag. Splitting them would have made the "no historical numbers move" claim harder to verify across releases.
- **D3 conservative-dating rule** applied to genuine estimates only — Opus 4.6 and Sonnet 4.6 are dated to `2025-09-01` (start-of-month per D3) and explicitly labeled as estimates in `launch_date_source`. Sourced rows (Opus 4.7, Haiku 4.5) carry their exact dates; D3 does NOT apply to sourced rows.
- **D4 missingness semantic**: pre-launch events render as "—" in the dashboard, not as `$0.00`. Same convention as CO₂e / water when no env factor is available for a region.
- **D6 API change**: `pricingByModel` removal called out above as a breaking change, intentional rather than incidental. The dict's window-wide single-rate shape was structurally incompatible with the per-event time-anchored model that this release is built around.
- **D7 rollback path**: forward-only DB migrations + replace-on-startup `pricing` sync absorb data corrections (wrong launch date, rate typo) without ceremony — edit `pricing.toml`, restart, the next sync rewrites the table. A wrong launch date is recoverable with a single-line edit + a `tokenscale audit pricing-launch-dates` re-run before tagging the patch.

### Sequencing remaining

- Source first-party Anthropic launch dates for Opus 4.6 and Sonnet 4.6 (currently conservative estimates); tighten those `valid_from` dates and update `launch_date_source` in a fast-follow.
- Wire the audit subcommand into release-tag CI as a hard gate so the next pricing-data release can't ship if it would create pre-launch events.

---

## v0.1.12 — 2026-05-18

The drift-detector release. Ships the nightly CI check that compares `pricing.toml` against Anthropic's published rate card and opens a GitHub Issue when they diverge. Closes the "documented trigger with no detection mechanism" gap from v0.1.11: the next time Anthropic changes any Opus / Sonnet / Haiku per-token price, the detector flags it within 24 hours instead of letting historical numbers silently drift until a maintainer manually re-checks.

Also corrects the Haiku-percentage text in the v0.1.11 in-app notice from "about 20% understated" to **"about 25% understated"** — Haiku went $0.80 → $1.00 input and $4.00 → $5.00 output, both 25% increases. Users who upgraded to v0.1.11 in the brief window before v0.1.12 will see the corrected text on upgrade.

### Added

- **`.github/workflows/pricing-drift-check.yml`** — nightly cron (02:00 UTC) + `workflow_dispatch` for manual runs. Runs parser unit tests first, then the live check. On drift: opens a `pricing-divergence`-labelled GH Issue with the diff inline and fails the workflow.
- **`.github/scripts/pricing_drift_check.py`** — Python (stdlib only) detector. Fetches `https://platform.claude.com/docs/en/about-claude/pricing`, normalizes HTML, slices to the `Model pricing` section, validates per-row base + cache rates against `pricing.toml`, validates cache multipliers against Anthropic's prose, and runs an internal-consistency check that `cache_read_usd_per_mtok == input_usd_per_mtok × 0.1`. Exit codes — `0` clean plus three failure modes split deliberately: `1` real drift, `2` parse failure (warn-only), `3` network failure (warn-only).
- **`.github/scripts/tests/test_pricing_drift_check.py`** — 17 unit tests covering parser pinning. Explicit test cases prove the parser does NOT contaminate from Fast Mode (`$30 / $150` for Opus), Batch (`$2.50 / $12.50` for Opus), or Data Residency (1.1×) — the three highest-risk false-positive sources on Anthropic's page.
- **`pricing-rate-card.snapshot.json`** — repo-root checked-in fixture. Captured 2026-05-18 against the source URL. The detector warns when this file is older than 90 days, prompting a maintainer re-capture. Future variant can use it as an offline-fallback when the live fetch fails.
- **`docs/cost-methodology.md` → "Drift detector" section** — full design rationale, exit-code semantics, runbook for handling `pricing-divergence` issues, explicit list of what's deliberately out of V1 scope (no auto-bump of `file_status`, no dashboard surface, no new-model detection).

### Changed

- **In-app notice text and CHANGELOG v0.1.11 entry** — `"about 20% understated"` → `"about 25% understated"` for Haiku. Three locations: `crates/tokenscale-server/src/notices.rs` (the live notice constant); `CHANGELOG.md` v0.1.11 header paragraph; `CHANGELOG.md` v0.1.11 effect-summary line. The cost-methodology corrections-log table already said 25%, no change needed there.

### Design decisions worth re-stating (all locked in v0.1.11 task 5 sign-off)

- **Source URL**: `https://platform.claude.com/docs/en/about-claude/pricing`. Pinned to the dedicated developer reference page, not the marketing landing page (`claude.com/pricing#api`) and not the model overview (`models/overview`).
- **Where it runs**: CI nightly cron only. Never `tokenscale serve` startup — local-first architecture, no privacy surface to Anthropic's web property on every user start.
- **Failure response**: drift opens a GH Issue + fails workflow (red X). Parse / network failures stay green-with-warning so a page restructure doesn't generate false-positive drift alerts.
- **No auto-bump** of `pricing.toml` `file_status` on drift. Auto-bumping would brick every running instance the moment Anthropic touched a price.
- **Cache validation**: `cache_read_usd_per_mtok` (absolute in `pricing.toml`) compared directly against Anthropic's column. Cache writes (multipliers) checked via `input × multiplier == Anthropic's absolute column`.
- **Parser pinned to base rates** — the load-bearing guard against the Fast Mode false-positive. The fixture-based tests prove the pinning works.

### Sequencing remaining

- **v0.1.13**: 6b cost-side time-anchoring. Promotes `valid_from` on `pricing.toml` rows to actually drive per-event lookup; mirrors the environmental-factor path. The structural fix the detector is the alarm for.
- Then: PUE uncertainty band, Winget manifest, granular-attribution roadmap Phase 0.

---

## v0.1.11 — 2026-05-18

The pricing-correctness release. **Three of four model rows in `pricing.toml` carried wrong API rates from v0.1.0 through v0.1.10** — Opus 4.7 and 4.6 were 3× overstated, Haiku 4.5 was ~25% understated. Root cause was a seed comment ("pricing assumed unchanged from Opus 4 family") plus a `file_status = "needs_review"` that was never flipped. v0.1.11 corrects the rates, removes the bug pattern, and adds a production-gate that refuses to start with unverified data so this class of bug cannot ship again.

> **This is a data correction, not a methodology change.** Historical Opus-attributed counterfactual cost and "Estimated savings vs raw API rates" figures **drop by roughly 3× on upgrade**. Haiku-attributed cost rises ~25%. Sonnet figures are unchanged. The full dated correction entry lives in [`docs/cost-methodology.md`](docs/cost-methodology.md)'s new "Corrections log" section.

### Changed (the actual fix)

- **`pricing.toml`** — Opus 4.7 and 4.6 corrected from $15/$75 to **$5/$25** input/output per MTok. Haiku 4.5 corrected from $0.80/$4.00 to **$1.00/$5.00**. Sonnet 4.6 unchanged ($3/$15). Cache-read rates (stored as absolute USD/MTok) recomputed alongside: Opus → $0.50, Haiku → $0.10. Cache-write multipliers (stored as multipliers of input) unchanged. Every row's seed-marker `notes` field removed. The file's header comment block rewritten from "needs review" to "production rates verified 2026-05-18." `file_status` flipped to `"production"`.

### Added (defensive infrastructure so this can't happen again)

- **`PricingFile::has_seed_markers()`** in `tokenscale-core`. Scans every row's `notes` for phrase-level markers (`"seed value"`, `"unverified"`, `"needs_review"`, `"assumed unchanged"`) that uniquely identify the v0.1.0–v0.1.10 bug pattern. Phrase-level not word-level — `"medium response assumed at 1,500-2,000 tokens"` in legitimate methodology prose does NOT trip the gate.
- **`EnvironmentalFactorsFile::has_seed_markers()`** — same gate for env factors. Symmetric enforcement.
- **CLI startup gate** (`command_serve`) — replaces the existing `warn!` log lines with `anyhow::bail!`. The server refuses to start if either file has `file_status != "production"` OR `has_seed_markers() == true`. v0.1.0–v0.1.10 was a soft warning; v0.1.11 is a hard error. No bypass flag — flip `file_status` in your local fork if you need to dev against unverified data.
- **Unit tests** pinning the production gate against the real repo `pricing.toml` (`the_real_repo_pricing_file_passes_production_gate`) and against the literal v0.1.0–v0.1.10 buggy notes phrasing (`has_seed_markers_detects_each_phrase`). `cargo test` fails before the binary builds if either condition reappears in the repo.

### Audit trail

- **`docs/cost-methodology.md`** — new "Corrections log" section dating this correction. Append-only, parallel to `docs/research-log.md` on the environmental side. Carries: what was wrong, the corrected rates, root cause, effect on historical figures, deferral of the effective-date question to 6b, and a list of the defensive changes shipped alongside.
- **`docs/request-for-research.md`** 6b entry gains an "Effective-date guidance for the v0.1.11 corrections" subsection. When time-anchoring lands, the corrected rates must be dated to each model's actual launch (Opus 4.7 early 2026, Opus 4.6 Sep 2025, Haiku 4.5 Oct 2025), NOT to v0.1.11's release date. Calling out the failure mode where a future contributor stamps every row with today's date and recreates the same bug at a smaller scale.

### Added (in-app notice)

- **`/api/v1/notices` + `/api/v1/notices/{id}/dismiss`** endpoints. Server-side notice catalog (compile-time constants in `crates/tokenscale-server/src/notices.rs`) with active-filter logic (not-dismissed AND not-past-expiry). Persistent dismissal state in `<config-dir>/dismissed-notices.toml`.
- **`ReleaseNoticeBanner`** in the frontend — amber strip rendering server-active notices at the top of the dashboard, above the existing environmental + pricing banners. Optimistic dismiss (banner disappears on click immediately; POST to record dismissal happens in the background).
- **First notice: `pricing-correction-v0.1.11`** with the wording you signed off on, 90-day expiry (active 2026-05-18 → 2026-08-16), linking to the cost-methodology corrections log. Always-show (any user on v0.1.11 sees it once), simplified render condition decoupled from the v0.1.0 pricing-review banner's dismissal state.

### NOT in this release (deferred to v0.1.12)

- **Drift detector** — nightly CI workflow that compares `pricing.toml` against Anthropic's published rate card. The detector's first finding (this bug) made it clear that the correctness fix should ship first as its own coherent release. v0.1.12 will land the detector with the three additions you specified: cache-rate coverage via input-multiple validation, parser pinned to base-rate columns (not Fast Mode / Batch / US 1.1x multiplier), and source URL targeting Anthropic's dedicated pricing page.

### Sequencing

- **v0.1.11** (this release): correction + audit trail + production gate + in-app notice.
- **v0.1.12**: drift detector.
- **v0.1.13**: 6b cost-side time-anchoring (the core fix that makes pricing changes audited and historical numbers stable).

---

## v0.1.10 — 2026-05-16

The dashboard-credibility release. Folds in the full meta-review pass against the dashboard UX and the cost-side methodology gap. No methodology numbers change; every value visible to the user becomes more honestly *displayed* (precision matched to uncertainty, brackets making the band the primary cue, framing that doesn't oversell) and the cost side gets its first proper paper trail.

### Changed (dashboard precision + framing)

- **False precision killed across the board.** New `roundToSigFigs(value, sigFigs)` + `sigFigsForUncertainty(pct)` helpers route the environmental formatters through precision-matched-to-band rounding. `499.92 kWh ± 40%` becomes `~500 kWh`, `134.98 kg CO₂e ± 43%` becomes `~130 kg CO₂e`, `74.99 L ± 64%` becomes `~75 L`. Mapping: <5% → 4 sig figs, 5–15% → 3, ≥15% → 2.
- **± badges now show the value bracket.** All three environmental KPIs render as `~rounded (low – high) ± pct%`. Bracket recomputes from the post-rounding value each render, so the indirect-water toggle correctly shows the new bracket when flipped.
- **Counterfactual cost drops cents** via `formatRoundedDollars` — `(approx)` and ".94 cents" were saying the same imprecision twice. Subscription / other-charges cards keep cents (exact from CSV imports).
- **"Net value" → "Estimated savings vs raw API rates"**, with a caveat directly under the headline (`Assumes API list rates, no volume or enterprise discounts.`) — green-tinted positive number no longer reads as guaranteed savings.

### Added (information that should have been visible)

- **Cache-accounting strip** under the financial row. Shows `cache_read / (input + cache_read + cache_write_5m + cache_write_1h)` percentage AND the estimated dollar savings (`cache_read × 0.9 × input_rate`, summed across models). Cache writes are deliberately in the denominator — they're paid-for cache that isn't (yet) amortizing, and including them surfaces a low-amortization pattern as a low percentage. The single most informative top-line metric for Claude Code users.
- **Equation strip** below the financial cards: `$X (counterfactual) − $Y (subs) − $Z (other) = $W (savings)`. Annotates the cards with the underlying arithmetic.
- **Consumer-apps disclaimer lifted ABOVE the environmental cards** (was buried in fine print below the chart). Honest framing comes BEFORE the kWh number, not after.
- **Last-scanned timestamp on the dashboard** (next to the chart title), so users don't have to click into Methodology to check data freshness.
- **Per-option tooltips on the Counting toggle** (Raw / Cost-weighted / Cost (USD)). Hover each for the precise definition.
- **Family-aware chart colors.** Models in the same family (Opus 4.6 + Opus 4.7) now get adjacent shades of one hue; different families get different hues. Opus = blue shades, Sonnet = green shades, Haiku = amber shades.
- **Per-series cost-share % in the chart legend**, regardless of view mode. Legend shows `Sonnet 4.6 — 72% of cost` even when the chart is in Raw view, so users see relative cost contribution at a glance.

### Removed

- **Provider dropdown hidden.** "All providers" implied multi-provider data when only Claude Code is ingested today; the consumer-apps disclaimer already states scope. Re-introduce when a second provider lands; the `providerFilter` state is preserved (hard-set to `'all'`) so the diff to revive it is trivial.

### Added (cost-side credibility)

- **`docs/cost-methodology.md`** — short companion to the environmental methodology page. Documents the four load-bearing cost-side assumptions: (1) API list rates only, (2) current pricing applied retroactively to all historical events (not time-anchored — load-bearing call-out), (3) flat-daily subscription pro-rating, (4) cache reads billed at 10% of input.
- **New "Cost" tab** in the dashboard's Methodology page rendering the above doc. Sits alongside Environmental / Bibliography / Research log / Open questions.
- **"How is this computed? (4 assumptions)" disclosure** under the financial row. Inline summary of the four assumptions + link to the full doc on GitHub and to the in-app Cost tab. Brand-protection placement: visible on the dashboard, not buried two clicks away.

### Research

- **"Cost-side time-anchoring + Cost Methodology audit trail"** added as an open item in [`request-for-research.md`](docs/request-for-research.md), with a **hard trigger**: must land before the next time Anthropic changes any model's per-token price. Today, `PricingFile::lookup()` ignores `valid_from` and applies the current rate to every historical event. The moment a price changes, every historical counterfactual silently shifts. The lightweight doc + disclosure in v0.1.10 is a stopgap; the time-anchored lookup is the real fix.

### Roadmap

- **`docs/roadmap-granular-attribution.md`** — captured granular-attribution roadmap prompt (per-project / per-thread reporting → commit-attribution Tiers 1/2/3 → forward instrumentation via post-commit hook). Queued explicitly after this meta-review release + the existing Open queue. First action when picked up: Phase 0 investigation (dedup correctness, ingest coverage, project-key resolution, cwd → git toplevel).

### Notably NOT in this release

- **Cost-side time-anchoring itself** — see the open research entry above. v0.1.10 documents the gap; v0.1.x closes it.
- **Granular attribution** — captured in the roadmap, sequenced after the existing Open queue (PUE / Winget / 6b cost-side / All-view clip).

---

## v0.1.9 — 2026-05-16

The macOS notarization release. Every macOS binary the release pipeline produces is now **signed with the Developer ID Application cert and notarized by Apple** — first launch on a user's Mac no longer triggers the "cannot verify developer" Gatekeeper block dialog, and the verified-developer fingerprint matches across both apple-silicon and intel builds.

> **v0.1.8 was never released** — the initial tag landed without `allow-dirty = ["ci"]` in dist-workspace.toml, so dist's plan-job CI-drift check rejected the manual notarization edit before any artifacts could be built. Fixed in v0.1.9. Skipped tag retained for audit clarity.

### Added

- **"Sign + notarize macOS binaries" step** in `.github/workflows/release.yml` `build-local-artifacts` job. Runs only on `apple-darwin` matrix entries. Decodes six Apple/notarization secrets, imports the Developer ID Application cert into a temporary keychain, signs the `tokenscale` binary with `--options runtime --timestamp`, submits to Apple's notarization service via `xcrun notarytool submit --wait`, repacks the tarball with the signed binary, recomputes the `.sha256` sidecar, and patches `dist-manifest.json` so the Homebrew formula publish job picks up the post-notarization checksum.
- **`RELEASING.md` walkthrough** for retrieving and configuring the six secrets: `APPLE_TEAM_ID`, `MACOS_CERTIFICATE`, `MACOS_CERTIFICATE_PASSWORD`, `APP_STORE_CONNECT_KEY_ID`, `APP_STORE_CONNECT_ISSUER_ID`, `APP_STORE_CONNECT_PRIVATE_KEY`.
- **CUSTOMIZATIONS section in `dist-workspace.toml`** inventorying every manual edit to the dist-generated release.yml — currently just the notarization step. Re-running `dist generate --mode=ci` will wipe the step; the inventory tells future-me what to re-apply.

### Why this is a manual workflow edit

Cargo-dist 0.31 doesn't have first-class macOS notarization support — [open feature request](https://github.com/axodotdev/cargo-dist/issues/1121). Rather than fork dist or wait, we splice the sign+notarize cycle into the generated workflow as a self-contained step between `dist build` and the artifact upload. When dist gains native support, the manual step gets dropped and the customization inventory becomes empty again.

### What stapling does and does not do

The notarization ticket lives on Apple's servers — `xcrun stapler` can only attach it to `.app` / `.dmg` / `.pkg` bundles, not bare Mach-O binaries. So tokenscale's CLI doesn't carry an embedded ticket. **First-launch on a user's Mac with network access**: Gatekeeper fetches the ticket from Apple, sees "Verified Developer: Robare Pruyn", and launches. **First-launch offline**: Gatekeeper falls back to checking the code signature only, which still works because we sign with `--timestamp`. Subsequent launches don't re-check.

If we ever need stapled binaries (truly offline first-launch for air-gapped environments), the path is to wrap the binary in a signed-and-notarized `.pkg` installer — a separate distribution channel alongside the existing tarballs.

---

## v0.1.7 — 2026-05-16

The full-water-footprint release. Ships **indirect (off-site, power-plant cooling) water** alongside the existing direct-DC-cooling water — closing the open research item from Sweep #2 and giving users the complete Ren et al. 2024 scope-1 + scope-2 water picture. Opt-in via a new toggle to preserve continuity; existing dashboards default to direct-only.

### Added

- **`indirect_water_l_per_kwh`** field per `[grid_factors.*]` block in `environmental-factors.toml` v0.3, with matching `indirect_water_uncertainty_range_pct`. Per-subregion values:
  - SRVC (us-east-1): **2.39 L/kWh** ±35% — direct quote from Ren et al. 2024 Table 1 Virginia row
  - RFCW (us-east-2): **1.85 L/kWh** ±35% — computed from eGRID 2023 fuel mix × Macknick 2012 recirculating-tower coefficients
  - NWPP (us-west-2): **9.50 L/kWh** ±60% — direct quote from Ren et al. 2024 Washington row (hydro-dominated; wider band reflects reservoir-evaporation methodology dispute)
  - CAMX (reference): **3.20 L/kWh** ±50% — computed via fuel mix × Macknick
- **"Include indirect water" toggle** on the dashboard's Water KPI. Defaults OFF; when checked, the Water stat card switches to "Water (direct + indirect)" and shows the combined total with sum-quadrature uncertainty. Tooltip surfaces the breakdown ("direct X L + indirect Y L per Ren et al. 2024").
- **Indirect water row in the FactorProvenancePanel** alongside the existing direct-water row, with its own ± band and source link.
- **`combineSumUncertaintyPct` helper** for fractional-uncertainty-of-a-sum math. Direct and indirect water are independent (different physical systems — DC cooling vs power-plant cooling), so quadrature of absolute σ is the right combination rule.
- **Migration `20260516000001_grid_factor_indirect_water.sql`** — additive `indirect_water_l_per_kwh` and `indirect_water_uncertainty_range_pct` columns on `grid_factors`. Promotes Sweep #2's per-region values from in-memory snapshot into the schema so per-event compute can carry them through the aggregate path natively.

### Changed

- **`GridFactors` struct, `FactorsProvenance`, and `EnvironmentalImpact`** in `tokenscale-core` gain indirect-water fields. `ModelImpact` payload (`/api/v1/usage/daily`) carries `indirectWaterL` and `indirectWaterUncertaintyPct` alongside the existing `waterL` / `waterUncertaintyPct`.
- **`aggregate_impact_by_bucket` SQL** projects `indirect_water_l_raw` and `grid_indirect_water_uncertainty_pct` per (bucket, model) cell. Same time-anchoring as every other grid factor.
- **`/api/v1/factors/active`** `GridFactorEntry` gains `indirect_water_l_per_kwh`, `indirect_water_uncertainty_range_pct`, and `source_url_indirect_water` so the provenance panel can render the new row.

### Research

- **Sweep #2: indirect water** logged in [`docs/research-log.md`](docs/research-log.md) with full methodology, source corpus (Ren et al. 2024, Macknick 2012 NREL, eGRID 2023 fuel-mix tables), and the per-region computation showing why hydro-heavy NWPP carries the widest band. "Indirect water (power-plant cooling) methodology" moved Open → Resolved in [`docs/request-for-research.md`](docs/request-for-research.md).
- Methodology page section "Water — direct vs indirect" rewritten to describe both scopes, the toggle UX, and the unresolved hydro-attribution dispute.

### Why default to OFF

For SRVC, turning on indirect water jumps reported water from 0.057 L to ~1 L per typical session (a ~17× change). For NWPP it's ~64×. Flipping the default would re-baseline every existing dashboard overnight; opt-in lets users discover the magnitude on their terms and read the methodology before committing. The toggle copy and tooltip educate. A future release may flip the default once users have had a chance to internalize the numbers.

### Notably NOT in this release

- **Hydro attribution refinement.** Macknick's 100%-to-power attribution is contested; literature gives 5×–10× range. We use as-published with widened bands for hydro-heavy regions. A future sweep could refine.
- **Recycled-water credits.** Some AWS datacenters (e.g., Loudoun County) use recycled wastewater; not yet modeled separately from fresh-water draw.

---

## v0.1.6 — 2026-05-15

The per-day-rate chart release. The dashboard's main chart now plots a **per-day rate** instead of per-bucket sums, eliminating the bucket-size-driven peak jumps that made the 1y and All views look like usage suddenly inflated 7× / 30× compared to 30d / 90d. The visual discontinuity at every preset transition is gone, and the chart finally communicates intensity-over-time honestly regardless of zoom.

### Changed

- **Chart y-axis is now a per-day rate.** Each bucket's value is divided by the number of window-days it covers (1 for daily, 7 for full weekly buckets, 28–31 for monthly, and partial counts for the first/last bucket when the user's window clips the bucket calendar — e.g. mid-May yields 15 days for the in-progress May bucket, not 31). Cumulative totals in the stat cards (energy, CO₂e, water, counterfactual cost) are unchanged — only the chart shape is normalized.
- **Chart title reflects the rate semantics**: "Token usage per day · daily" / "Token usage per day · weekly average" / "Token usage per day · monthly average". The cadence suffix tells the user how much each data point is smoothed, since bucket size no longer drives peak height but still drives visible variance.
- **Tooltip values now carry a `/day` suffix** ("1.2B tokens/day", "$45.67/day"). Removes ambiguity at hover.

### Why this matters

A chart titled "Weekly token usage" with bars that are 7× taller than the daily equivalent was visually lying: peak height read as "intensity" but a 7-day sum is mechanically bigger for the same usage rate. The v0.1.1 fix patched 30d ↔ 90d by keeping them both daily; this release fixes the same problem at every preset transition by changing what the chart actually measures. The full audit:

| view | granularity | bucket | prior peak | per-day rate |
|---|---|---|---|---|
| 90d  | daily   | 1 day  | ~1B    | ~1B/day   |
| 1y   | weekly  | 7 days | ~2.8B  | ~400M/day |
| All  | monthly | ~30 d  | ~6B    | ~400M/day |

Same data, comparable peaks across all three views.

### Notably NOT in this release

- **Auto-clipping the All-view to first-event date.** The 2022-12-01 lower bound is intentional (ChatGPT launch — "earliest possible LLM usage"). With rate normalization, the empty leading space no longer distorts the y-axis, so the visual cost is much smaller; we keep the honest absolute timeline.

---

## v0.1.5 — 2026-05-15

The run-it-as-a-service release. No code changes — purely installer- and docs-side polish, but a meaningful UX win: post-install messages now tell every brew / Scoop user exactly how to start the dashboard, and `brew services start tokenscale-cli` works out of the box for set-and-forget background operation.

### Added

- **`def caveats` + `service do` blocks** on the Homebrew formula. After `brew install tokenscale-cli`, users see how to run the dashboard (`tokenscale serve`) or register it as a managed background service (`brew services start tokenscale-cli`) right in the install output. The service block declares `keep_alive true`, so the dashboard auto-restarts on crash and auto-starts on login. Logs land in `$(brew --prefix)/var/log/tokenscale.log`.
- **`notes` block on the Scoop manifest** — same UX on Windows. Post-install message covers `tokenscale serve` and the NSSM recipe for running as a Windows service.
- **README "Running as a service" section** — covers macOS (`brew services`), Linux (`systemd` user unit, with a ready-to-paste unit file), and Windows (NSSM). All three platforms get a recipe that takes less than a minute to set up.

### How it's wired

dist 0.31's Homebrew installer doesn't expose hooks for `caveats` or `service` — they're not in `HomebrewInstallerLayer`. To work around that without losing dist's zero-touch publishing, the Homebrew tap repo (`RobarePruyn/homebrew-tokenscale`) gets its own GitHub Actions workflow (`.github/workflows/amend-formula.yml`) that fires whenever dist commits a new formula version, splices the two blocks in before the closing `end` of the class, and commits the amended formula. Sentinel markers bracket the injected region for idempotent strip-and-replace on re-runs.

### Migration note for existing v0.1.4 users

The formula amendment was applied to the live v0.1.4 formula before this tag, so the simplest path is:

```bash
brew update && brew reinstall tokenscale-cli
brew services start tokenscale-cli
```

(`brew upgrade` would no-op since the binary is unchanged; `reinstall` is what picks up the new caveats + service block.) Then open `http://127.0.0.1:8787` and the dashboard's running without a terminal open.

---

## v0.1.4 — 2026-05-15

The honest-headline release. Combines model and grid uncertainty into a single per-metric `± X%` badge on every environmental KPI — the v0.4 follow-on v0.1.3 explicitly deferred — and propagates grid uncertainty all the way through the DB compute path so per-event impact carries it natively rather than as a render-time afterthought.

### Added

- **Combined `± %` badges in the environmental stat row.** Each KPI now shows its own quadrature-combined uncertainty:
  - **Energy (facility)**: model-factor band only (PUE folds in — no separate band tracked).
  - **CO₂e**: √(model² + grid_co2e²) — e.g. Sonnet 4.6 (±35%) on SRVC (±15% CO₂e) → **±38%**.
  - **Water**: √(model² + grid_water²) — e.g. Sonnet 4.6 (±35%) on any AWS region (±50% water) → **±61%**.
- **`tokenscale_core::combine_uncertainty_pct(model, grid)`** — public quadrature helper used by both the per-event compute path (`compute_impact`) and the bucket-aggregate SQL path (`aggregate_impact_by_bucket::cook`). Single source of truth for the math, so the two redundant compute paths stay in lockstep.
- **`co2eUncertaintyPct`** and **`waterUncertaintyPct`** fields on the daily-endpoint `ModelImpact` payload, alongside the existing `maxUncertaintyPct` (now energy-only). All three are per-(bucket, model) cells; the frontend reduces to max across visible cells for the headline badges.
- **Migration `20260515000001_grid_factor_uncertainty.sql`** — additive `co2e_uncertainty_range_pct` and `water_uncertainty_range_pct` columns on the `grid_factors` table. Both nullable, populated on next factor-file sync. v0.1.3 ran the in-memory snapshot only; v0.1.4 promotes uncertainty into the schema so it can flow through per-event compute.

### Changed

- **`FactorsProvenance`** gains `grid_co2e_uncertainty_pct` and `grid_water_uncertainty_pct` fields for symmetry with `model_factor_uncertainty_pct`. Per-event audit trail now carries every band that fed the combined badge.
- **`aggregate_impact_by_bucket` SQL** projects `MAX(gf.co2e_uncertainty_range_pct)` and `MAX(gf.water_uncertainty_range_pct)` alongside the existing `MAX(ef.uncertainty_range_pct)`. Quadrature runs in Rust (`RawImpactByBucketRow::cook`) so the SQL stays portable.
- **`factors_sync`** propagates the two new uncertainty fields from `environmental-factors.toml` into `grid_factors` on every startup. **`factors_lookup`** reads them back into the canonical `GridFactors` struct so single-row lookups carry them too.

### Research

- **Training-cost amortization** added as an aspirational open question in [`docs/request-for-research.md`](docs/request-for-research.md). Full lifecycle (training + inference) accounting per the Strubell 2019 / Patterson 2021 / Luccioni 2022 framing. Gated on Anthropic publishing Claude training compute or a defensible third-party estimate; the numerator-scope question (final run vs full envelope) is called out explicitly.

### Notably NOT in this release

- **Per-region WUE values from AWS.** Water bands stay at ±50% across all AWS regions until AWS publishes per-region WUE; tracked separately in `request-for-research.md`.
- **PUE uncertainty as a separate band.** Currently folded into the model uncertainty; honest improvement would carry it explicitly through the quadrature.

---

## v0.1.3 — 2026-05-12

Two feature additions + the first quarterly research sweep, all driven by closing the loop on items the v0.1.2 docs flagged as future work.

### Added

- **Per-value factor provenance panel** (methodology page v0.2). A new **"Sources for these numbers"** disclosure below the environmental stat row. When expanded, shows three sections:
  - Methodology identifier + link to the source paper + factor file version.
  - Per-model factor rows for the **models visible in the current chart** — display name, confidence tag, model uncertainty ±%, valid_from, source_doc, expandable notes.
  - The configured region's grid factor row — eGRID subregion, CO₂e/water/PUE values with inline uncertainty bands, link to EPA source.
- **`GET /api/v1/factors/active` endpoint** — reads the in-memory factor-file snapshot and serves every (provider, model) row + every grid row + the configured region + methodology metadata. ~5KB payload, fetched once on mount.
- **Scoop bucket** at [RobarePruyn/scoop-tokenscale](https://github.com/RobarePruyn/scoop-tokenscale) — Windows users can now `scoop bucket add tokenscale https://github.com/RobarePruyn/scoop-tokenscale && scoop install tokenscale`. Hand-maintained because `dist` v0.31 doesn't have native Scoop support yet, but uses Scoop's `autoupdate` block tied to GitHub Releases — `scoop update` propagates new tokenscale releases with zero maintainer action per release.

### Research

- **Sweep #1: grid-factor uncertainty bands** (first quarterly sweep, see [`docs/research-cadence.md`](docs/research-cadence.md)). Pulled 4 years of EPA eGRID CO₂e data (2019/2020/2022/2023) for the four subregions tokenscale tracks, computed YoY variance + std dev, and established honest ± bands per subregion. New `co2e_uncertainty_range_pct` field on each `[grid_factors.*]` block in `environmental-factors.toml`:
  - SRVC: **±15%** · RFCW: **±20%** · NWPP: **±20%** · CAMX: **±20%**
- New `water_uncertainty_range_pct = 50` across all AWS regions, honestly reflecting the gap between AWS's global WUE and any specific datacenter's real water draw (AWS publishes no per-region WUE).
- Factor file `file_version` bumped from `0.1` to `0.2`. Full audit trail in [`docs/research-log.md`](docs/research-log.md).
- "Grid-factor uncertainty bands" moved from Open → Resolved in [`docs/request-for-research.md`](docs/request-for-research.md).

### Changed

- `GridFactors` struct in `tokenscale-core::factors` gains `co2e_uncertainty_range_pct` and `water_uncertainty_range_pct` optional fields. Schema is back-compat — `schema_version` stays at 1.
- `GET /api/v1/factors/active` response includes the new uncertainty fields per grid row; FactorProvenancePanel displays them inline next to the CO₂e and water values.

### Notably NOT in this release

- **Aggregate stat-row `± X%` badge still reflects only model uncertainty.** Combining model + grid uncertainty into the headline badge is a deliberate v0.4 follow-on; v0.3 keeps the decomposition visible (model bands in the stat row, grid bands in the sources panel) so users can see both before we collapse them.
- **Per-event compute math does NOT use grid uncertainty.** The DB schema for `grid_factors` doesn't carry the uncertainty fields yet; per-event impact stays exact (point-estimate) compute. Display-only for now.

---

## v0.1.2 — 2026-05-11

The credibility-deepening release. Ships the **methodology / transparency page** the CHARTER named as required-not-optional from day one — every number on the dashboard now has a one-click trail to its source, methodology, and derivation.

### Added

- **`docs/methodology.md`** — narrative walkthrough of how every environmental number gets computed. Covers Google's comprehensive methodology adoption, per-token energy math, PUE/CO₂e/water formulas, the eGRID subregion vs state distinction, uncertainty surfacing, structurally-invisible consumer surfaces, and how factor refreshes propagate.
- **Methodology page** in the dashboard (`Methodology` nav button in the header). Four tabs:
  - **Methodology** — the new narrative doc.
  - **Bibliography** — renders `docs/sources.md`. Every factor source with confidence tag, access date, and summary.
  - **Research log** — renders `docs/research-log.md`. Audit trail of past sweeps.
  - **Open questions** — renders `docs/request-for-research.md`. What the next sweep should address.
- **`GET /api/v1/docs/<slug>`** endpoint that serves the four bundled markdown docs. Bundled via `include_str!` at compile time so the page works offline. Slug-restricted to the user-facing docs (other repo docs stay out of the API surface).
- **`react-markdown` + `remark-gfm`** for rendering. Hand-rolled `.prose-tokenscale` CSS for typography consistent with the rest of the dashboard.

### Changed

- Header gains a Dashboard / Methodology nav switcher. Pricing-review banner now suppresses on the methodology view (it's dashboard-contextual).

---

## v0.1.1 — 2026-05-11

Polish release on top of v0.1.0. No new features; quality-of-life fixes around the dashboard's wider-window views and the install/setup path now that pre-built binaries are the recommended way in.

### Added

- **`docs/research-cadence.md`** — documents how the environmental-factor model gets refreshed (quarterly default + ad-hoc triggers, what a sweep produces, how it distributes to users, the maintainer review checklist). Names the discipline that keeps factor data credible over time.
- **`docs/request-for-research.md`** — open questions for the next research sweep: grid-factor uncertainty bands, indirect-water methodology, tokenizer-change inflation factor verification, non-US eGRID coverage, methodology-choice re-verification.
- **`CHANGELOG.md`** (this file).

### Changed

- **README leads with `brew install`** and the other pre-built installers; build-from-source flow moved to a "Building from source" section for contributors. Reflects that the project actually ships as a binary now.
- **Auto-granularity thresholds retuned** from 60/365 to 120/730 days. The 90d view now stays on daily buckets (previously crossed into weekly), making 30d → 90d a visually continuous extension rather than a sudden 7× peak jump from bucket-size change.
- **Chart title reflects actual granularity** — "Weekly token usage" / "Monthly cost (USD)" / etc. — instead of always saying "Daily" regardless of bucket size.
- **Subscriptions panel** — divider line above the "Imported subscription charges" section is suppressed when there are no manual entries to separate from. Small visual cleanup.

### Fixed

- **`~/` paths in `claude_code_roots` now expand to the user's home directory.** Configs following the README example (`["~/.claude/projects", "~/.claude-synced/laptop/projects"]`) previously failed silently — TOML stored the paths verbatim, the walker tried to open a directory literally named `~`, and the scan skipped both roots without surfacing an error in the UI. The fix is a small `expand_tilde` helper applied to every configured root.

### Release pipeline

- First release fully validated through the pipeline. `dist` v0.31.0 with the GitHub-build-setup hook that runs `npm ci && npm run build` in the `frontend/` directory before `cargo build`. Homebrew tap auto-published to `RobarePruyn/homebrew-tokenscale`. Two CI bugs surfaced and fixed during v0.1.0 (npm working-directory key was stripped by dist's inlining, and the tap repo needed an initial commit before the publish job could checkout main); both fixed inline.

---

## v0.1.0 — 2026-05-11

Initial public release. The bones of the project are in place: ingest Claude Code session logs, compute environmental impact against versioned factor data, surface everything in a local-first dashboard, and ship as a one-command install on five platforms.

### Added

- **Phase 1: dashboard core**.
  - Claude Code JSONL ingest crate (`tokenscale-ingest-cc`) reading `~/.claude/projects/<project>/<session>.jsonl` with idempotent delta scans keyed by `(mtime_ns, len)` per file and request-id / content-hash dedup at the events table.
  - SQLite schema with versioned migrations, `sources`-table-keyed multi-provider design.
  - axum HTTP server with embedded React + Tailwind + Recharts SPA via `rust-embed`. Endpoints: `/api/v1/health`, `/usage/daily`, `/usage/by-model`, `/projects`, `/sessions/recent`, `/subscriptions`, `/billing/charges`.
  - Dashboard with filters (provider, models, token types, projects, date range), view modes (Raw / Cost-weighted / Cost (USD)), stacked-by-model and stacked-by-token-type chart variants, three KPI stat cards.
  - Subscription tracking — manually-declared subscriptions with date-range pro-rating, "Net value" calculation against counterfactual API cost.
- **Phase 2: environmental impact compute path**.
  - `environmental-factors.toml` v0.1 production file with 17 (provider, model) tuples across Anthropic / Google / OpenAI / DeepSeek / Meta / Mistral plus 3 AWS region grid factors anchored to EPA eGRID2023.
  - Google "comprehensive methodology" (Elsworth et al. 2025, arXiv:2508.15734) as the canonical compute path: per-token energy × PUE → facility energy → CO₂e and water as facility-level multipliers.
  - Per-event, time-anchored factor resolution — each event resolves to the env_factors row whose `valid_from <= occurred_at`. Honest sums across `valid_from` boundaries inside a bucket.
  - `[inference]` config block with `default_inference_region` for grid attribution. Back-compat reads the legacy top-level field with a deprecation warning.
  - Environmental impact block on every daily-endpoint response — energy / facility energy / CO₂e / water plus provenance counters (events using fallback PUE, events missing env_factor). Stat row + environmental banner in the dashboard.
- **Phase 2: billing data ingest via Stripe CSV import**.
  - `billing_charges` table with line-item-level granularity, `(source, external_id)` dedup, idempotent re-imports.
  - Two-step preview/commit endpoints. Preview shows parsed rows with auto-categorization and detects conflicts against manually-declared subscriptions. Commit accepts re-categorized rows + a list of manual subscription IDs to dismiss in the same transaction (avoids double-counting when CSV subscriptions duplicate manual entries).
  - Dashboard import panel — drop a CSV or paste, preview with inline category overrides + conflict resolution, commit.
- **Multi-machine ingest** — `[ingest].claude_code_roots` accepts a list of paths so multiple synced JSONL directories scan in one pass. README documents Syncthing as the recommended cross-platform sync tool.
- **Auto-scan in `serve`** — background tokio task re-runs scan every `scan_interval_seconds` (default 60), so the dashboard refreshes as Claude Code activity lands without manual `tokenscale scan`.
- **Distribution pipeline** — `dist` v0.31.0 generates prebuilt binaries for macOS (Apple Silicon + Intel), Linux (x86_64 + aarch64), and Windows (x86_64) on every tagged release. Three installer types: `curl | sh`, PowerShell, and a Homebrew formula auto-published to a separate tap repo. Full release process documented in `RELEASING.md`.

### Documentation

- `CHARTER.md` — project scope, governance, distribution model, framework-extractable design lens.
- `docs/architecture.md` — high-level system design.
- `docs/decisions.md` — running ADR log; 12 entries covering language choices, schema decisions, ingest model, sqlx offline mode, factor model design, time-anchoring SQL, per-event resolution, `[inference]` config block, `view=` parameter drop, multi-machine sync via Syncthing, manual CSV import as default billing path, and the renamed `cargo-dist` → `dist`.
- `docs/sources.md` — bibliography of every factor source with confidence tags and access dates.
- `docs/research-log.md` — audit trail of the v0.1 factor sweep.
- `docs/data-sources.md` — per-ingest-source documentation; honest acknowledgment of which surfaces are structurally invisible to any external tool (iOS, Android, desktop apps, `claude.ai` web).
- `README.md` with quick-start, install commands, dashboard tour, configuration reference, and multi-machine setup walkthrough.

### Known limitations

- Anthropic Admin API ingest exists in design but isn't built; requires an organization account, which most individual-tier users don't have.
- Consumer chat surfaces (Claude iOS / Android / desktop apps, `claude.ai` web) have no per-user usage feed and are structurally invisible to the dashboard's token-tracking view. Their subscription cost IS captured via billing imports.
- Linux distro packaging (APT / DNF / RPM), Scoop bucket, Winget manifest, and macOS notarization are not yet automated. Prebuilt `.tar.xz` archives serve those platforms in the interim.
