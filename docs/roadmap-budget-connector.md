# Budget connector: real-time usage, cost, and subscription utilization for Claude Code threads

**Status**: SIGNED OFF 2026-12-05. D1 through D3 ("ready for phase 1") are built as v0.1.27; build findings in section 8. D4 through D11 signed off as recommended ("all four items are approved"), with D12 added and signed off the same day. Phase 2 (D4 through D7, D12) is built as v0.1.28; build findings, including three places where the build departs from the decision text, in section 9. Phase 3 waits on three weeks of snapshots.

**Trigger**: maintainer question of 2026-12-05: how far is tokenscale from giving a running Claude Code thread real-time usage and cost, so it can make informed choices about models and tasks against weekly and monthly subscription utilization, and forecast likely cost and time for a task. Proposed form: an MCP-style connector.

**Companions**: `docs/spec-engineering-cost-service.md` (the signed-off service spec; this feature is a local-agent capability and does not change its section 8 sequence, see D11), `docs/roadmap-1b-ii-parser-captures.md` (precedent for adding parser captures), `docs/cost-methodology.md` (list-price cost definition used throughout).

**Short answer**: cost is close, utilization needs one new capture path, forecasting is the real work. Four phases, the first of which should ship early because the later ones need the data it collects.

## 1. Empirical baseline

### 1.1 What Claude Code exposes (documentation fetched 2026-12-05)

| Surface | What it carries | Limits | Source |
|---|---|---|---|
| Status line stdin JSON | `rate_limits.five_hour` and `rate_limits.seven_day`, each with `used_percentage` (0 to 100) and `resets_at` (epoch seconds); `session_id`; `model`; `fast_mode`; `effort.level`; `cost.total_cost_usd`; `cost.total_duration_ms` (accumulates across resumes, excludes time the session is not running); `context_window.*` | Subscribers only; present only after the first API response; each window can be absent; a window is dropped once its reset passes; behind a gateway `rate_limits.spend_limit` appears instead | code.claude.com/docs/en/statusline.md |
| Hooks input | `session_id`, `transcript_path`, `cwd`, `effort`, `permission_mode` | No rate-limit data, no cost data; `model` only on `SessionStart` and not always | code.claude.com/docs/en/hooks.md |
| Hooks output | `hookSpecificOutput.additionalContext` on `SessionStart`, `UserPromptSubmit`, `PreToolUse`, and others; 10,000 character cap | Cannot set the session model; `PreModelSwitch` can only gate a requested switch | same |
| OpenTelemetry | cost and token metrics | Nothing about subscription limits | code.claude.com/docs/en/monitoring-usage.md |
| Out-of-session utilization API | none documented | `/usage` draws on an internal endpoint with no documented URL, auth, or schema; not a foundation | code.claude.com/docs/en/costs.md |
| MCP server environment | `CLAUDE_PROJECT_DIR` | No session id, cwd, or model on tool calls | code.claude.com/docs/en/mcp.md |
| Subagent model selection | Agent tool `model` parameter (aliases), then the agent definition, then `CLAUDE_CODE_SUBAGENT_MODEL`, then the parent's model | Chosen by the thread itself, not by a hook or MCP server | code.claude.com/docs/en/sub-agents.md |

The status line command runs once at session start and after each assistant message, debounced at 300 ms, and an in-flight run is cancelled when a newer update arrives. That sets the capture design: quick, and safe to kill at any point.

Consequences. The status line is the only utilization source, it reports percentages and not allowances, and it only reports while a session is open. The connector can inform and recommend; it cannot switch the session model. The thread can act on a recommendation only for subagents.

### 1.2 What the maintainer's history shows (production database, read-only, 90 days to 2026-12-05)

| Measure | Value |
|---|---|
| Sessions | 220 |
| List-price cost, total | 15,791 USD |
| Session cost p10 / p50 / p90 / p99 | 0.56 / 5.12 / 82.94 / 1,457.76 USD |
| Share of cost in the top 10 percent of sessions | 90 percent |
| Session wall-clock p50 / p90 | 6.6 minutes / 20.9 days |
| Sessions using more than one model | 33 |
| Weekly list-price cost, last nine ISO weeks | 658 to 2,753 USD |

By dominant model: Fable 5.1 66 sessions (p50 14.57, p90 145.99 USD), Opus 5.5 113 sessions (p50 3.24, p90 15.94), Fable 5.2 26 sessions (p50 5.12, p90 208.37).

Three findings shape the design.

1. Cost is extremely heavy-tailed. A median-based forecast would be wrong where it matters; any estimate must be a range with an explicit upper band, and the valuable signal is "is this likely to be one of the expensive ones".
2. Wall-clock session duration is unusable. Sessions are resumed across days, so first-to-last timestamp measures calendar span. Timeline forecasting needs an active-time measure derived from inter-event gaps (D9).
3. Week-to-week cost varies about fourfold, so a weekly budget projection from a trailing average will be loose. Burn rate inside the current window is a better short-horizon signal than history.

### 1.3 Transcript fields present and not captured

Sampled from the newest raw event: `effort`, `perTurnEffort`, `message.usage.speed`, `message.usage.service_tier`, `requestedModel`, `message.usage.output_tokens_details.thinking_tokens`, `isSidechain`, `entrypoint`, `message.usage.server_tool_use.*`.

`speed` matters most. Fast mode bills as pay-as-you-go outside the subscription, so without it the connector cannot separate subscription-covered usage from metered spend. `effort` and `isSidechain` are the natural forecast features: same project and model at a different effort level is a different cost distribution, and subagent traffic is where the thread has a model choice.

### 1.4 Current tokenscale and local configuration

- Ingest runs on `scan` or on the `serve` auto-scan interval; `serve` is on-demand by policy, so nothing is continuously fresh.
- `subscriptions` table exists and is empty; no table holds utilization.
- No `/api/v1` route returns a single session's running cost keyed for a live caller.
- `~/.claude/settings.json` has no `statusLine`, has `SessionStart` and `Notification` hooks, and registers no MCP servers. Nothing to coexist with on the status line.
- The maintainer's config already scans two transcript roots: this machine's and a synced copy of the laptop's. Laptop events are therefore in this database. Laptop utilization snapshots are not, until the laptop runs the status line command into a synced spool (D1).

### 1.5 Operating policy the connector serves (maintainer, 2026-12-05)

Mediacast agentic coding runs on subscriptions. Metered API spend is allowed when necessary for a mission-critical sprint, or for work responding to a security issue, a critical sales item, or a customer failure. Otherwise work is meant to progress as forecast, minimizing expense where possible unless the expense is offset by explicit booked revenue.

What that means for the design:

- The default objective is to stay inside the subscription windows using the least expensive model that meets the task. Subscription calibration (D8) therefore keeps its place ahead of gateway spend limits.
- When a window is projected to run out, the advice is to downshift or defer, not to switch to metered spend, unless the work falls in one of the four exception categories or is revenue-offset.
- "Progress as forecast" makes the forecast the baseline that actual usage is judged against, so D9 is a requirement of the policy and not an optional refinement.
- Metered spend is the exception and should be attributable to its reason. How an exception is declared and recorded is an open question (section 5); it is also a new attribution dimension for the service spec.

## 2. Shape of the solution

Three small parts, each useful alone.

1. **Capture.** A status line command records utilization snapshots as Claude Code reports them.
2. **Connector.** `tokenscale mcp`, a stdio MCP server in the existing binary, answers questions about budget, cost, and (later) estimates.
3. **Nudge.** A prompt hook injects a one-line budget notice when a threshold is crossed, so the thread learns of pressure without having to ask.

Flow: status line writes snapshots to a spool; scan ingests the spool with the transcripts; the connector reads the database (after a cheap incremental scan) and the latest spool entry.

## 3. Decisions

### D1. Capture path

Options: (a) a shell script as the status line command writing a file; (b) a `tokenscale statusline` subcommand that reads the stdin JSON, appends a snapshot, and prints the status line text.

**Recommendation: (b), writing to an append-only JSONL spool plus a `latest.json`, never to the database directly.** The status line runs frequently and must return in milliseconds; the production database is 2.3 GB and a writer there would contend with scans. Append only when a value changed. The subcommand prints a compact line (model, session cost, both windows) so the status line earns its place on screen.

### D2. Storage

New table `rate_limit_snapshots` (`observed_at`, `session_id`, `window`, `used_pct`, `resets_at`, `model`, `reported_session_cost_usd`, `cc_version`, `host`), ingested from the spool by scan, unique on (`observed_at`, `session_id`, `window`).

**Recommendation: as above.** Forward-only, additive migration; no existing row changes. Stated here, and to be stated in the migration header and CHANGELOG. `host` is included because utilization is account-wide while snapshots are per machine (see D8).

As built: the column is named `limit_window` (`window` is an SQL keyword), and the row also carries `project_dir`, `fast_mode`, `effort`, the session's reported duration and API duration, and the three gateway spend-limit fields. All come free in the same status line document and are what calibration (D8) and forecasting (D9) will join on.

### D3. Parser captures

Add event columns `effort`, `speed`, `service_tier`, `requested_model`, `thinking_tokens`, `is_sidechain`, `entrypoint`.

**Recommendation: add all seven in one migration, nullable, populated going forward and backfilled by rescan from the transcripts.** (Backfill mechanism changed during the build; see section 8.1.) Forward-only, additive. `service_tier` was already identified as missing in the service spec, so this closes that gap too. Real-database smoke is a release gate.

### D4. Connector form

Options: (a) stdio MCP server as a CLI subcommand; (b) HTTP MCP endpoint on `serve`.

**Recommendation: (a).** Claude Code starts and stops it with the session, which matches the on-demand posture; (b) would require `serve` to be running. The server opens the database read-only except for one bounded incremental scan per call, rate-limited to a floor interval, so answers are current without a daemon.

### D5. Tool surface

Keep it to five tools with compact responses, each carrying `as_of` and a staleness flag.

| Tool | Returns | Phase |
|---|---|---|
| `budget_status` | both windows: used percent, time to reset, burn rate, projected percent at reset, confidence | 2 |
| `session_cost` | running list-price cost, tokens by model, subagent share, metered (fast) share | 2 |
| `usage_summary` | cost and tokens by model or project over a period | 2 |
| `model_rates` | current price rows and relative cost of the model aliases | 2 |
| `estimate_task` | cost and active-time range for a described task, with the analog sessions it used | 4 |

**Recommendation: as above; no write tools.**

### D6. Session identity

The MCP server is not told which session is calling. Options: (a) infer from the newest snapshot for `CLAUDE_PROJECT_DIR`; (b) have a hook inject the session id into context so the thread passes it as a tool argument; (c) both.

**Recommendation: (c), with the argument authoritative and inference as the fallback.** Inference alone is wrong when two sessions share a project directory, which worktrees make common here.

### D7. Nudge hook

Options: (a) inject budget state on every prompt; (b) inject only when a threshold is crossed; (c) no hook, tools only.

**Recommendation: (b).** Thresholds: a window above 70 percent, or projected to exhaust before reset, or a session past a configurable cost. Every-prompt injection taxes context on the sessions that need it least. The hook also supplies the session id for D6 once per session.

### D8. Calibration from percent to cost

Anthropic reports percentages only. Joining snapshot deltas to the list-price cost of events between them yields an empirical cost per percentage point, per window, per model family.

**Recommendation: build it, with two guards.** First, utilization is account-wide: it includes claude.ai chat and any machine whose transcripts are not synced here, which this database does not see. (The laptop's transcripts are synced here, so its usage is visible once its events arrive; see 1.4.) Deltas with no matching local events are attributed to "elsewhere", not smeared into the rate. Second, no cost-denominated projection is exposed until three weeks of snapshots exist; until then `budget_status` reports percent and burn rate only. Whether metered fast-mode traffic moves the windows is an open question to settle from the data (section 5).

### D9. Forecasting method

**Recommendation: analog estimation with ranges, gated on a backtest.** Define active time as the sum of inter-event gaps under five minutes. For sessions observed from v0.1.27 on, Claude Code's own `cost.total_duration_ms` is recorded with each snapshot and is a direct active-time measure; the gap-based definition remains necessary for history and as a cross-check. Estimate from prior sessions matched on project, dominant model, and effort; return p50 and p90 with the sample size, and decline when the sample is under a minimum. Before exposing the tool, backtest on the existing history and record the hit rate of the p90 band in this doc. Given the tail in 1.2, the tool's main job is flagging likely-expensive work, not point prediction. Task-kind labels do not exist; classifying sessions by tool-use mix is a candidate feature, deferred until the backtest shows it is needed. Model-eval's per-model results are a secondary input for cross-model ratios.

### D10. Posture

**Recommendation: advisory only.** The connector recommends a subagent model alias and effort and states what the main model is costing; it never attempts to switch anything. When Steward tier rows exist, recommendations stay inside the tier policy.

### D11. Relationship to the service spec

**Recommendation: ship as a local feature on SQLite, independent of spec section 8, and do not push snapshots to the service by default.** Utilization of a personal subscription is per-person data; the service spec's budgets concern metered spend. Revisit when the agent push exists. The D3 columns do belong in the service row shape and should be added to the spec when this is signed off.

### D12. Backend-agnostic tool contract, with policy in the answer

Added 2026-12-05 after the maintainer asked whether this work will serve coordination of agentic coding at Mediacast. As first scoped, the connector was a personal tool over one machine's SQLite file and would have needed rewriting for a team.

**Decision (signed off 2026-12-05, "agreed on the scope change"):** the connector's tools are defined against a data-source interface, not against SQLite. Phase 2 ships one implementation, the local database. The service's `/api/v2` becomes a second implementation when it exists, with no change to tool names, arguments, or response shapes. Responses that name a model also carry its Steward tier when tier rows are available, and `budget_status` states which regime applies (subscription window or metered spend) so an agent's reasoning follows the policy in 1.5 without knowing where the numbers came from.

### D13. A reading is dated by when its values were last known current

Added 2026-12-07 after the connector's first real use showed a days-old percentage reported as current (10.1).

A status line redraws on timers and repeats whatever its session last heard from Anthropic. The time a snapshot was written therefore says nothing about how current its values are, and until v0.1.30 that time was the only one stored.

**Decision (signed off 2026-12-07, "Step 0 (date a reading by when its values last changed) is agreed"):** every reading carries `fresh_at`, the moment its values were last known to be current, beside `observed_at`, the moment it was written. Age, staleness, burn rate and projection all count from `fresh_at`.

- A status line snapshot is current only when its session shows API activity since the snapshot before it: a window is new or reads differently, or the session's API time or cost rose. A redraw with nothing moved keeps the earlier `fresh_at`. So does a window dropping out of the status line (Claude Code drops one when its reset time passes) and a counter going down (a resumed session starting over).
- The first snapshot ever seen from a session has nothing to compare against, so its age is unknown (`fresh_at` is NULL). That is the case of a session already running when the status line was installed.
- A usage report (D14) is read from Anthropic on request, so it is current when it is read.
- Unknown age is never treated as fresh. A reading of unknown age is reported with status `unverified`, never drives a hook notice, never enters burn-rate history, loses to any reading of known age for the same window, and sets the overall pressure only when no reading of known age exists at all.
- Rows stored before v0.1.30 have no `fresh_at` and stay that way. Nothing is backfilled, because nothing in them says when their values were current.

As built, two times are kept: `values_changed_at` (when a value last differed, the literal wording of the decision) and `fresh_at` (when the values were last confirmed). Age counts from `fresh_at`. The two are the same for a status line that only redraws. They differ for a usage report that returns the same figure twice: the second read confirms the figure, and calling it as old as its last change would report a correct, just-read 45 percent as stale. This is a reading of the decision, not its letter, and is listed in 10.6 for review.

### D14. Usage report collector

Added 2026-12-07. The maintainer's work happens in the VS Code extension, where the status line does not run, so D1's capture path sees almost none of it (10.1). The maintainer ruled out moving work to a terminal and specified this route instead, with its requirements.

Claude Code prints the account's limits when run as `claude -p "/usage"` with stream-JSON output. The call makes no model request (10.2).

**Decision (route and requirements specified by the maintainer 2026-12-07):**

- A collector command, `tokenscale collect`, runs that call, parses `usage_report`, and records a reading with its source named (`usage_report`) and its age per D13.
- Triggers: a timer that reads about every 10 minutes and only while Claude Code has been in use on the machine recently, and a throttled background start from the existing hooks. A hook never waits on a read.
- Mapping: `weekly_all` is the seven-day window, `session` the five-hour window, `weekly_scoped` a new per-model weekly window (`seven_day_model`, with the model's display name as its scope).
- Pressure follows the row Claude Code marks `is_active`, or the highest percent when none is marked.
- The format is treated as unstable: tolerant parsing, the raw report kept, the Claude Code version stored with each reading, and a clear status and reason when a read fails. No silent fallback to stale values.
- Every run checks that the call used zero tokens and reports it if that changes.
- Unchanged constraints: no Keychain token and no undocumented account endpoint; hooks and the status line do not open the database; percentages only by default, and the extra-usage credit figure is not surfaced as money.

How each point was built, what was measured, and the choices this left open are in section 10 (10.6 lists the choices).

## 4. Phasing

| Phase | Content | Release shape |
|---|---|---|
| 1 | D1, D2, D3: capture, storage, parser columns | One release, schema-touching, real-database smoke gate. Ships first to start the data clock. |
| 2 | D4, D5 (four tools), D6, D7 | One release; setup documented for `settings.json` |
| 2.5 | D13 freshness, D14 usage report collector, and the first-use requests in 10.3 | One release (v0.1.30), schema-touching, real-database smoke gate |
| 3 | D8 calibration; cost-denominated `budget_status` | After three weeks of readings of known age, which begin with v0.1.30 |
| 4 | D9 backtest, then `estimate_task` | After the backtest result is recorded here |

## 5. To verify before or during build

- Status line invocation frequency and a measured runtime for the subcommand on this machine.
- That `rate_limits` is present for the plan in use on both machines, and how it behaves on `/clear` and resume.
- Whether fast-mode (metered) traffic moves the subscription windows; needed for D8.
- Whether `PreToolUse` on the Agent tool exposes the requested `model`, which would let the nudge be specific at spawn time.
- That a stdio server and a concurrent `scan` coexist cleanly on the WAL database at its current size.
- How a metered-spend exception (1.5) is declared and recorded: by whom, at what grain (session, task, sprint), and where the booked-revenue offset comes from. D5 has no write tools, so this is either a hook-supplied tag, a config-declared sprint window, or a later decision to add one write tool.

## 6. Out of scope

- Changing the session model, or any automatic routing.
- Calling the undocumented usage endpoint. D14 reads the same figures through the documented `claude` command line, under the user's own login, and touches no token.
- Environmental impact in connector responses (the data is there; add on request).
- Any dashboard work.
- Tier-aware pricing (Issue #11) and log rotation (Issue #9), which stay in the deferred queue.

## 7. Sign-off

- D1, D2, D3: signed off 2026-12-05 as recommended. Built as v0.1.27.
- D4 through D11: signed off 2026-12-05 as recommended.
- D12: added and signed off 2026-12-05.
- D13: signed off 2026-12-07. Built as v0.1.30.
- D14: route and requirements given by the maintainer 2026-12-07, with the instruction to build. Built as v0.1.30. The choices made inside that brief without separate sign-off are listed in 10.6 and await review.

## 8. Phase 1 build findings (v0.1.27)

### 8.1 Backfill reads the stored raw payload, not the transcripts

D3 proposed backfilling by rescan. That cannot work, for two reasons found in the code and the data. Event inserts are `INSERT OR IGNORE`, so a rescan skips every row that already exists and never updates it. And the database reaches back to 2026-04-06 while the oldest transcript still on disk is from 2026-05-26.

Every event in the maintainer's database has its raw payload stored (`store_raw = true`), so `tokenscale backfill captures` reads `events.raw` and runs it through the live parser. A backfilled row is therefore identical to one ingested by v0.1.27. It is a separate command, not part of the migration: it rewrites every event row, which should not happen implicitly when a database is opened. Databases ingested with `store_raw = false` have nothing to read; `scan --rebuild` is the elective path, the same posture as the v0.1.16 captures.

Forward-only: migration `20261205000001_budget_capture` is additive and has no down migration. Stated here, in the migration header, and in the CHANGELOG.

### 8.2 What the full transcript sample showed (161,263 assistant lines, 3,556 files)

| Field | Values observed |
|---|---|
| `effort` | high 65%, medium 31%, xhigh 1.5%, low under 0.1%, absent 3% |
| `speed` | standard 81%, absent or null 19%, fast 143 lines |
| `isSidechain` | true on 43% of lines |
| `entrypoint` | claude-vscode 88%, cli 10%, sdk-cli 1.3%, claude-desktop 0.2% |
| `requestedModel` | present from Claude Code 2.1.296 (2026-10-13); differs from the served model only by the `[1m]` context suffix |
| `thinking_tokens` | present from 2.1.245 (2026-08-25) |

Subagent traffic is a large share: 30% of events and 15% of output tokens in the database. That is the traffic where a thread has a model choice, so D10's advisory lever is worth having. Fast-mode use is negligible in this history: 139 events, all on 2026-06-02.

Two fields seen and deliberately not captured, as candidates for later: `message.usage.inference_geo` (`global` on 60% of lines), which bears on the serving-region assumption in the environmental model, and `advisorModel`.

### 8.3 Release-gate smoke (copy of the production database, 2.3 GB, 132,101 events)

| Check | Result |
|---|---|
| Migration | applied in under one second |
| Backfill | 132,101 events in 21.5 s; database grew 10 MB; second run a no-op |
| Token totals before and after | identical |
| `PRAGMA quick_check` | ok |
| Independent comparison of every row's seven columns against its raw payload (Python, not the Rust parser) | 0 mismatches, including rows parsed live after the backfill |
| Full rescan of 3,701 transcripts, v0.1.26 versus this build, on separate copies | same total line count accounted for, 0 malformed in both |
| Status line command | 4.5 ms median, 5.1 ms worst of 200 runs; exits 0 on garbage input, empty input, and an unwritable spool directory |
| Spool ingest | readings land once; unchanged file skipped; re-read on growth dedupes |
| v0.1.26 binary against the migrated copy | refuses, exit code 3 |

No code bug surfaced in the smoke. One behavior was changed because of it: the host label is the first DNS label of the host name, since macOS reported a fully qualified name that varies by network.

### 8.4 Section 5 items, status

- Status line frequency and runtime: documented cadence in 1.1; runtime measured above. Closed.
- `rate_limits` present on both machines, and behavior on `/clear` and resume: open until the status line is configured and real snapshots exist.
- Whether fast-mode traffic moves the windows: open; needs real snapshots. Little history to test against (8.2).
- `PreToolUse` exposure of the Agent `model` parameter: the hooks reference (read 2026-12-05) lists the subagent tool as `Agent` and its input as carrying `subagent_type` and an optional `model`, and `PreToolUse` can return `additionalContext`. Read from a summary of the page, not verbatim, and not exercised. Not used in phase 2; open as a phase 4 option for a spawn-time nudge.
- Stdio server beside a concurrent scan: closed, with a finding. See 9.2.

### 8.5 Owed now that D11 is signed off

Add the seven capture columns to the `usage_events` row shape in `docs/spec-engineering-cost-service.md`. Done with v0.1.28 (`service_tier` was already there; the other six were added beside it).

## 9. Phase 2 build findings (v0.1.28)

No schema change and no migration. New crate `tokenscale-connector`; subcommands `tokenscale mcp` and `tokenscale hook`; config section `[budget]`.

### 9.1 Protocol: two eras, written by hand

The MCP specification's latest revision when this was built is 2026-07-28. It removes the `initialize` handshake: every request carries its protocol version and client capabilities in `params._meta`, the client learns the server from `server/discover`, and every result carries `resultType`. Claude Code asks stdio servers for that revision first and falls back to the handshake.

The server answers both on one process, which the specification allows: a request with a protocol version in `_meta` is served under 2026-07-28, one without under the handshake revisions (2025-11-25 back to 2024-11-05). It is about 250 lines with no SDK dependency. That was a choice: the surface is four read-only tools, and an SDK's support for a revision this new could not be established from documentation.

Verified against Claude Code 2.1.337 in a one-shot session, with the wire traffic logged: by default the client sent `server/discover`, `tools/list` and `tools/call` under 2026-07-28; with `MCP_PROTOCOL_NEGOTIATION=legacy` it sent `initialize` (2025-11-25), `notifications/initialized`, `tools/list` and `tools/call`. Both runs returned correct tool results to the model.

Tool results are one text block holding compact JSON. No `outputSchema` is declared, so no `structuredContent` is owed; that keeps each answer to one copy in the thread's context (1,700 to 2,700 characters per call in the smoke).

### 9.2 Departure from D4: the connector does not scan on every call

D4 said the server would run "one bounded incremental scan per call, rate-limited to a floor interval". Measured on a copy of the production database, an incremental scan with one changed transcript takes about 8 seconds (two runs: 8.2 s and 7.9 s). Most of that is not parsing: the scan ends by re-running commit extraction over every Bash tool use in the database (93,068 rows, 1.9 s for one statement alone) and an orphan count, whatever changed. That cost is not new, `serve` pays it every `scan_interval_seconds`, but it is too slow to put inside a tool call.

As built:

- `budget_status` never scans. It reads the status line's per-session state files directly and ingests the spool (a `stat` per file) for burn-rate history. Measured: 1 to 10 ms.
- The usage tools ask the database when a transcript was last ingested. If that is within `budget.scan_floor_seconds` (default 120, deliberately above `serve`'s 60), the connector does not scan and reports that time as `as_of`. A running `serve` therefore means the connector never scans. Measured: 65 to 160 ms per call.
- Only when the last scan is older than the floor does the connector scan, once per floor interval per process. A failure leaves `stale: true` and a note, and the tool still answers.

Concurrency, tested by running `scan --rescan` on the copy while calling tools:

- Reads beside a writer: no errors, 10 to 100 ms. WAL does what it should.
- Two writers (the connector forced to scan with the floor at 0 while the rescan ran): the connector's scan completed, and the other process's scan **died with `database is locked` (SQLite code 5)**. The cause is in the existing write path, not the connector: `insert_events` opens a deferred transaction, reads (the uuid pre-check), then writes, and SQLite refuses to upgrade that read to a write when another connection has committed in between. `busy_timeout` does not apply to that case. Any two scanners can hit it today, for example a manual `tokenscale scan` beside `serve`.
- The connector's design avoids being the second writer in the normal case (it does not scan while `serve` is scanning), and treats its own scan failure as staleness. The underlying fix is to open write transactions with `BEGIN IMMEDIATE`; that touches the release-gated ingest path and is proposed as its own change, not folded into this release.

Two follow-ups proposed from this section, both built in v0.1.29: `BEGIN IMMEDIATE` on every write transaction (Issue #14), and incremental end-of-scan commit extraction (Issue #15). Measured on the same copy after the change: 0.3 to 0.5 seconds for an incremental scan with one changed transcript, and two concurrent `scan --rescan` processes both finish. The scan-floor policy above stays as built: `budget_status` still must not wait on a scan, and with `serve` running the connector still has no reason to scan. A third finding from the first production start, `serve` hanging before it binds when a `git` probe waits on a macOS privacy prompt (Issue #16), is fixed in the same release.

Choices made in v0.1.29 without a separate decision record, listed here for review: the 3 second probe limit; the listener binding before the cwd resolver is built (project names are raw paths for the first moments after start); the commit-extraction high-water mark stored in `_tokenscale_meta`, with no migration; and completing a `session_commits` row that has no SHA when its result is ingested later (a row with a SHA is never rewritten).

### 9.3 Release-gate smoke (copy of the production database, 132,317 events, backfilled)

| Check | Result |
|---|---|
| Server start to first response | 6 ms |
| `budget_status` | 1 to 10 ms; simulated readings assessed correctly (46 percent with half the window gone: projected 92, pressure `watch`) |
| `session_cost`, this session | 65 ms; 739 events, seven models, subagent share 1.7 percent of cost |
| `usage_summary`, 30 days by model and 90 days by project | 95 and 160 ms; 30-day subagent share 22.5 percent of cost |
| `model_rates` | 75 ms; at the account's 30-day token mix (97.6 percent cache read) opus is 27 times haiku, fable 41 times |
| Session inference from `CLAUDE_PROJECT_DIR` | resolved the right session; `resolved_by` reports which path was used |
| Both protocol eras on one process; exit on stdin close | pass, exit code 0 |
| Hook: session start, quiet prompt, warn crossing with session cost, repeat prompt | id announced once, silent, one notice, silent |
| Hook on garbage, empty input, missing spool directory | prints nothing, exit 0 |
| Hook runtime | 4.0 ms median, 5.2 ms worst of 200 |
| Workspace tests | 313 pass (276 before); clippy warning count unchanged at 29 |

The production database and `~/.claude/settings.json` were not touched. Subagent shares read 0 on a database that has not had `tokenscale backfill captures` run; the tools say so in a note instead of reporting a silent zero.

### 9.4 Other departures and choices, for review

- **D5 "staleness flag"**: for `budget_status`, `stale` means the newest reading is more than 15 minutes old (or the spool could not be read); for the usage tools it means the last attempt to bring usage current failed. `as_of` is the newest reading's time and the last scan's time respectively.
- **D7 thresholds**: 70 percent as decided, plus a second notice at 90 (`window_critical_pct`). The session cost default is $25 at list price, repeated at each doubling; a default had to be chosen and this one is a guess to be tuned against real sessions. Notices are remembered per window instance in a small file beside the session state, so each is said once; a session start (which includes `/clear` and compaction) restates standing pressure because the context that held the earlier notice may be gone.
- **D7 projection in the hook** uses the window's average rate only, since the hook reads no history. `budget_status` prefers the recent burn rate when at least ten minutes (five-hour window) or two hours (seven-day window) of readings exist. Neither projects from the average until a tenth of the window has elapsed.
- **D10 recommendation** is a fixed table from pressure level to subagent alias and effort (`sonnet` at watch, `haiku` at high and critical). It is not informed by task or by Steward tiers; tiers attach through the data-source interface when they exist.
- **Policy (1.5)**: the operator's sentence is configuration (`budget.policy_note`), repeated verbatim in `budget_status` and in hook notices. Nothing about Mediacast is compiled into the open-source tool. The built-in advice says that moving work to metered spend is the operator's decision. How an exception is declared and recorded remains open (section 5).
- **Alias mapping in `model_rates`**: each alias maps to the newest priced model of its family. Claude Code decides what an alias resolves to; the tool says so.
- **D12**: the interface is the `BudgetDataSource` trait. The tool tests run against an in-memory implementation with no database, which is the evidence that the tools do not depend on SQLite.
- **Pricing sync**: `tokenscale mcp` syncs the pricing file into the database at start, as `serve` does and under the same refusals, because someone who only scans would otherwise get zero costs.

### 9.5 Section 5 items, status after phase 2

- `rate_limits` on both machines, `/clear` and resume behavior, and whether fast-mode traffic moves the windows: still open; they need the status line configured and real snapshots.
- Whether `session_id` changes on `/clear`, resume, or compaction: not documented. The hook does not depend on the answer: it announces whatever id each `SessionStart` carries.
- Metered-spend exception declaration: open.


## 10. Phase 2.5 build findings (v0.1.30)

One migration, `20261207000001_reading_sources`. New subcommands `tokenscale collect` and `tokenscale budget`; new config section `[collector]`.

Forward-only: the migration adds five columns to `rate_limit_snapshots`, replaces that table's unique index with one that includes the scope, adds the table `usage_report_captures` and one index on `events`. It rewrites no existing value and has no down migration. Stated here, in the migration header, and in the CHANGELOG.

### 10.1 What the first real use showed

A long-running coordination session used the connector for a day and reported back. Checked against the database:

- `budget_status` reported the seven-day window at 18 percent with a recent timestamp. The figure was about two days old. Only three sessions had ever written a status line snapshot, all three were idle terminal sessions that had been open since before the status line was configured, and each kept redrawing what it had last heard.
- The burn rate it reported, 0.75 percent per hour, was not a rate. The three sessions said 9, 9 and 18 at the same instant, and the difference between sessions was read as movement over time.
- Nearly all of the account's work, 88 percent of assistant lines by entrypoint (8.2), runs in the VS Code extension, which has no status line. No amount of waiting would have produced live readings from D1 alone.
- The account's binding limit was not one the status line reports at all: a per-model weekly limit, at 60 percent when the all-models figure was 43.

D13 is the answer to the first two, D14 to the last two. An earlier note in this project said calibration (D8) could begin around 2026-12-26. That was wrong: no reading of known age existed before v0.1.30, so the three weeks start when the collector is switched on.

### 10.2 The usage report call, measured (Claude Code 2.1.337, 2026-12-07)

The call:

```
claude -p "/usage" --max-turns 1 --output-format stream-json --verbose \
  --strict-mcp-config --mcp-config '{"mcpServers":{}}' \
  --no-session-persistence --settings '{"disableAllHooks":true}'
```

It prints an `assistant` line whose `usage_report.rate_limits.limits` lists each limit (`kind`, `percent`, `resets_at`, `scope`, `severity`, `is_active`) and whose `extra_usage` block says whether extra usage is on. A `result` line gives the turn count, token counts and cost of the call, and the `system` line gives the Claude Code version.

| Question | Measured |
|---|---|
| Does it cost anything | Zero turns, zero tokens in every class and cost 0, in every run made so far. The collector checks this on each run. |
| How long | 2.9 to 3.3 seconds wall, about 3 seconds of CPU. Almost all of it is the `claude` program starting. |
| Does it fire the user's hooks | Without the last two flags, yes: `SessionStart` hooks ran, `tokenscale hook` among them, and a transcript was written. With `--settings '{"disableAllHooks":true}'` and `--no-session-persistence`, no hook ran and no transcript was written. Claude Code still creates an empty project folder for the working directory, holding only an empty `memory` folder. |
| Same from a service manager | Yes, run as a launchd job: same output, login state intact, no API key involved. Two differences from a shell: the job's `PATH` is `/usr/bin:/bin:/usr/sbin:/sbin`, which does not contain `claude`, and its working directory is `/`. The collector therefore resolves an absolute path (`[collector] claude_path`, else `PATH`, else `~/.local/bin`, `~/.claude/local`, `/opt/homebrew/bin`, `/usr/local/bin`) and sets its own working directory. |
| Why no `session` row | The report listed `weekly_all` and `weekly_scoped` only, including while a session on the account was making requests at that moment. So the row is not absent merely because no five-hour window was open. Either no five-hour limit applies to this account at present or the report leaves it out, and nothing in the report distinguishes the two. The connector says exactly that: the five-hour window is returned with status `not_reported` and that reason, not dropped and not carried forward from an old status line reading. |

Three guards keep the collector from feeding on itself or polluting the counts. The two flags above stop hooks and transcripts at the source. The collector also sets `TOKENSCALE_USAGE_PROBE=1` in the call's environment, and `tokenscale hook` and `tokenscale statusline` do nothing when they see it, so a future Claude Code that ignored the flag still could not recurse through tokenscale. And every read is throttled and holds a lock file, so two triggers at once produce one read. The call runs in its own empty directory under the spool, so nothing it might write lands in a real project. If a read ever reports a turn or a token, the collector records the figures, marks itself `suspended`, and reads nothing more until someone runs `tokenscale collect --force`; `budget_status` reports the suspension and its reason.

### 10.3 What was built for the first-use requests

| Request | As built | Data |
|---|---|---|
| Never drop a window silently | `budget_status` always returns the five-hour and seven-day windows. Each window has a `status`: `ok`, `stale` (known age over 15 minutes), `unverified` (age unknown), `reset_since_observation`, `not_reported` (the newest usage report does not list it) or `no_reading`, with a `status_reason` in words when it is not `ok`. | New columns |
| Limits not covered | Per-model weekly limits arrive through D14 as `seven_day_model` with a `scope`. `extra_usage` reports only whether it is switched on. A note says other caps may exist that no source shows. Unknown `rate_limits` blocks from the status line are kept under their own names instead of being discarded. | New columns |
| Clearer projections | Each window gives the projection on both bases (`projected_pct_at_reset_recent_burn`, `projected_pct_at_reset_window_average`), the rate that would land at 90 percent at reset (`sustainable_burn_pct_per_hour`), and which basis its pressure rests on (`pressure_basis`). `pressure_driver` names the window that sets the overall pressure and why. | None |
| Usage by session over hours | `usage_summary` takes `group_by: "session"` and `hours` or `since`. Session rows carry the project, up to three other projects touched and a count of the rest, models, subagent share, and first and last event times. | Already ingested; one new index |
| Recent-period session cost | `session_cost` takes `hours` or `since`, and reports request counts, mean cost per request for the main thread, and the context size and cost of the latest main-thread request. | Already ingested |
| Family names in `models` | `model_rates` accepts alias names in `models` without error. | None |
| `<synthetic>` | Entries Claude Code writes with a placeholder model are counted apart and reported as non-billable, not as missing a price. | None |
| A command-line equivalent | `tokenscale budget status`, `session-cost`, `usage-summary` and `model-rates` print the same JSON as the tools. The hook's session-id line names the fallback. | None |
| Where guidance lives | Durable guidance moved into the MCP server's `instructions` (2,190 characters, under the 4,096 Claude Code keeps), since tool descriptions are deferred and only names and instructions load at session start. | None |

Declined or deferred, with reasons: a series for the current window and cost per percent wait for readings of known age (phase 3). Cost per user prompt is not offered because prompts are not ingested; cost per model request is. `outputSchema` and `structuredContent` are not adopted: Claude Code's documentation does not say how it presents them, and sending both would put two copies of each answer in context (9.1). The hook cannot tell whether the tools are loaded in its session (its input lists no MCP servers), so it states the command-line fallback unconditionally, once per session.

### 10.4 Release-gate smoke (copy of the production database, 2.4 GB, 135,085 events)

| Check | Result |
|---|---|
| Migration | applied in 0.2 seconds; `quick_check` ok |
| v0.1.29 binary against the migrated copy | refuses, exit code 3 |
| `tokenscale collect` against the real `claude` | 3.0 seconds; two limits read (seven-day 45 percent, seven-day Fable 63 percent, marked active); zero turns and tokens; no transcript, no hook fired |
| Same, from a launchd job | found `claude` at `~/.local/bin/claude` with the service manager's bare `PATH`; same result |
| Hook with the collector on | returns in 6.1 ms median, 7.9 ms worst of 100; when a read is due the hook still returns at once and the detached read lands about 3 seconds later |
| Timer inside `serve` | first tick skipped as "read recently"; a later tick read |
| A budget tool when the last read is over the floor | reads first: 3.3 seconds, and the Fable figure moved 63 to 64 between two reads nine minutes apart |
| A read that fails (bad `claude_path`) | `collect` exits 1; `budget_status` shows `usage_report.status: failed` with the reason and a note giving the time of the last good read; window ages keep counting from that read |
| Spool ingest | version 1 lines from v0.1.29 and version 2 lines both ingest. v0.1.29 skips version 2 lines without error (read from its code, and its service ran beside the smoke), and a spool file is re-read whole the next time it grows |
| The old 18 percent reading | superseded: the newer usage report lists the seven-day window, and the five-hour window is `not_reported` |
| `budget status`, `session-cost`, `usage-summary` by session over 24 hours | 15, 16 and 47 ms median |
| `usage-summary` over 30 days, `model-rates` | 213 and 214 ms median |
| MCP over stdio, handshake era | instructions 2,190 characters; tool descriptions 234 to 768; answers 1,500 to 3,200 characters, and about 6,000 for a 24-hour summary by session with ten rows |
| Workspace tests | 364 pass; clippy warning count unchanged at 29 |

The production database was not touched. The collector smoke did write to the production spool directory, which is where a collector writes: a handful of version 2 spool lines and the collector's own state. v0.1.29 ignores those lines, and v0.1.30 will ingest them as the real readings they are.

One design fault surfaced in the smoke and was fixed before release. The spool only received a line when a value changed, so the database could not tell a value that held still from a stretch in which nothing was read, and the burn calculation placed the last known value at the start of its lookback whatever its age. A rise during an unread weekend would have been charged to the last 24 hours. Now a source that keeps confirming an unchanged value writes one line every 30 minutes, and the burn rate's baseline is the last reading before the lookback at that reading's own time, so the rate after a gap is the average since the last reading and never more.

### 10.5 Independent review before release

The change set was read by a second reviewer that had the code and the intent but not the author's conclusions. It found defects the tests and the smoke had not, all fixed before release and each now covered by a test:

- A window dropping out of the status line counted as activity, so an idle session's remaining figure was stamped current. This was the fault D13 exists to remove, surviving in one path.
- A usage report with no readable limits was recorded as a good read listing nothing, which would have set every other reading aside and reported all windows as `not_reported`. It is now a failed read with its reason, and what was known before stands with its true age.
- The rule that a usage report sets aside windows it does not list also applied to gateway spend limits, which a report never lists. It now applies to the subscription windows only.
- A reading of unknown age could set the overall pressure and the recommendation.
- A forced run that failed lifted a suspension. A suspension now ends only with a run that read the report and is known to have used no tokens, and the zero-token check is made even when the report cannot be read.
- `claude_path = "~/..."` was not expanded, so the example in the starter config did not work.
- A run read the collector's status before taking the lock and could overwrite a newer success with older figures. The status is now read under the lock.
- A probe stopped at its deadline left any process it had started running. The probe now leads its own process group and the group is stopped.
- A failing `claude` was retried at the full rate and could hold a tool call for the full timeout. Failures now double the interval between reads, up to 30 minutes, and a read started by a tool call is stopped after 15 seconds.
- `since` accepted any past date; it is now held to the same 366 days as `days`.

Not changed: two processes that both find the same abandoned lock file can both take it over. The window is the instant between one removing the file and creating its own, after a run has died, and the worst outcome is two reads instead of one.

### 10.6 Choices made without sign-off, for review

- **Two times, not one (D13).** `fresh_at` and `values_changed_at` are both kept and age counts from `fresh_at`, as explained under D13.
- **The collector is off by default.** `[collector] enabled = false`. It starts another program on a timer under the operator's Claude Code login, and that should be chosen, not inherited from an upgrade. `tokenscale collect` works by hand either way.
- **The timer lives inside `tokenscale serve`**, which is the launchd job on a Homebrew install, not in a second property list. "Recently active" is read from the scanner: the timer reads only when a transcript changed within `active_within_minutes` (30). For a machine that does not run `serve`, `tokenscale collect --min-interval N` is safe to call from any external timer.
- **A tool reads on demand.** When a tool that reports windows is called and the last read is older than `refresh_floor_seconds` (120), it reads first. That call takes about 3 seconds longer and returns current figures. With the timer and the hook also running, most calls find a recent read and wait for nothing.
- **Self-suspension** when a read uses a turn or a token, until a forced run reads cleanly.
- **A report with no readable limits is a failed read**, not a statement that no limit applies.
- **Backoff and a shorter limit for tool-started reads** (10.5): doubling up to 30 minutes after failures; 15 seconds for a read a tool call waits on, against `timeout_seconds` (60) for the timer.
- **Pressure when no row is marked active.** The decision says "the highest percent". As built, the fallback is the highest pressure level, then the highest percent among those. The two differ when a window at a lower percent is closer to running out (a window at 70 percent with six hours left is in less trouble than one at 60 percent two days into its week). When Claude Code marks a row, that row decides, as specified.
- **A newer usage report supersedes older readings of windows it does not list.** Otherwise a days-old status line figure for the five-hour window would sit beside current weekly figures. This holds for the five-hour, seven-day and per-model windows only.
- **A reading of unknown age does not set the overall pressure** while any reading of known age exists. Alone, it still does, flagged as unverified: a possibly old 95 percent is better acted on than ignored.
- **Names and rounding.** The per-model window is `seven_day_model` with `scope` set to the model's display name; window identity is the pair. Reset times from the usage report are rounded to the minute, because the report's sub-second part differs from read to read and would make each read look like a new window.
- **Raw report kept in two places.** Each spooled report is stored in `usage_report_captures` with host and Claude Code version, and the last raw output of the call is kept beside the collector's status. The raw report contains the extra-usage credit figure; no tool reads or returns it.
- **A confirmation line every 30 minutes** for an unchanged value that is still being read, and the burn baseline rule that goes with it (10.4).
- **One new index**, `events (session_id, occurred_at)`, for the session queries.
- **Spool format version 2.** v0.1.30 reads both versions. v0.1.29 and older skip version 2 lines.

### 10.7 Not verified, and open

- Whether the report ever lists a `session` row on this plan. The mapping to the five-hour window is built and unit-tested against a constructed report, not against a real one.
- Whether the `/usage` output keeps its shape across Claude Code versions. The parser reads by path and tolerates missing fields; an unrecognised `kind` is counted in `rows_skipped` and reported, not guessed at.
- The collector on Linux and Windows. The code has no macOS-only path, but only macOS was exercised.
- The timer over a long run. One tick was observed reading; a day of ticks was not.
- Section 5 items still open: whether fast-mode traffic moves the windows, and how a metered-spend exception is declared.

