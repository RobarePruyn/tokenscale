# tokenscale — Data Sources

> **Status:** scaffold. Fleshed out per ingest path as it lands.
>
> See [`sources.md`](sources.md) for the bibliography of the **factor model**. This document is about the **ingest surfaces** — the data tokenscale reads to produce events.

## Source registry

`tokenscale` models each ingest source as a row in the `sources` table, joined to events through `events.source REFERENCES sources(kind)`. The seed rows are:

| `kind`         | `provider` | `display_name`                | Phase | Status         |
| -------------- | ---------- | ----------------------------- | ----- | -------------- |
| `claude_code`  | anthropic  | Claude Code (local JSONL)     | 1     | In progress    |
| `admin_api`    | anthropic  | Anthropic Admin API           | 2     | Not yet wired  |
| `codex`        | openai     | Codex (local session files)   | v0.1.33 | Live         |
| `openai_api`   | openai     | OpenAI API (organization usage and costs) | unreleased | Built; bucket totals, not events (section 1c) |

Each further provider is a new row in `sources` and a new crate under `crates/`. Every cost path joins prices on `sources.provider`, so no query changes for a new provider. OpenAI's organization usage and cost endpoints are planned as source `openai_api` (D32 of `roadmap-openai-codex-source.md`).

---

## 1. Claude Code JSONL session logs

**Path.** `~/.claude/projects/<project-id>/<session-id>.jsonl`. Each line is a JSON object representing one turn (or one message within a turn — schema confirmation pending; see "Open questions" below).

**Crate.** [`tokenscale-ingest-cc`](../crates/tokenscale-ingest-cc).

**Idempotency model.**

1. Track each file's last-seen mtime in the database. On re-scan, files unchanged since the last run are stat()'d and skipped without parsing.
2. If a JSONL line carries a `request_id`, dedupe on `(source = 'claude_code', request_id)`.
3. If a line is missing a `request_id` (older Claude Code revisions), compute a SHA-256 over a deterministic projection of the row — `occurred_at || model || token counts || session_id || project_id` — and dedupe on `(source, content_hash)`.

**Schema-drift tolerance.** Unknown JSON fields are ignored. Missing optional fields default sensibly. Missing required fields skip the line, log a structured warning, and do not crash the scan.

**What we extract per line:**

- `occurred_at` — turn timestamp.
- `model` — the model identifier as written by Claude Code.
- Token counts: `input_tokens`, `output_tokens`, `cache_read_tokens`, `cache_write_5m_tokens`, `cache_write_1h_tokens`. Missing counts default to 0.
- `session_id`, `project_id` — recovered from the file path if not present in the JSON.
- `request_id` — if present.
- The full raw JSON line — stored in `events.raw` unless `ingest.store_raw = false`.

**Open questions** _(answered before the parser is finalized; check a real session file)_:

- Confirm the exact JSON keys for token counts in current Claude Code releases.
- Confirm whether one JSONL line corresponds to one assistant turn, one message exchange, or something else.
- Confirm whether `request_id` is consistently present in current Claude Code releases or whether it's introduced at a known version.

These get resolved by inspecting a real `~/.claude/projects/.../*.jsonl` file before the parser is locked in. The result feeds back into this document.

---

## 1b. Codex session files (v0.1.33)

**Path.** `~/.codex/sessions/YYYY/MM/DD/rollout-<time>-<thread id>.jsonl`, and `~/.codex/archived_sessions`. Configurable with `[ingest] codex_roots`.

**Crate.** [`tokenscale-ingest-codex`](../crates/tokenscale-ingest-codex). Decisions D25 to D27 of [`roadmap-openai-codex-source.md`](roadmap-openai-codex-source.md).

**What becomes an event.** Each `token_usage_record` line: one model response. Its `usage` object covers that response alone. The same line's `turn_token_usage` and `thread_token_usage` are running totals and are never stored; a fork's thread total starts at its parent's.

**Field mapping.**

| Event column | From |
|---|---|
| `request_id` | `response_id` (the dedupe key) |
| `input_tokens` | `input_tokens - cached_input_tokens - cache_write_input_tokens` |
| `cache_read_tokens` | `cached_input_tokens` |
| `cache_write_5m_tokens` | `cache_write_input_tokens` (a 30-minute write, priced at 1.25x input) |
| `output_tokens`, `thinking_tokens` | `output_tokens`, `reasoning_output_tokens` (a subset of output) |
| `session_id` | `thread_id` |
| `project_id`, `git_branch` | the latest `turn_context` cwd, else `session_meta`; the git branch from `session_meta` |
| `speed`, `service_tier`, `effort`, `entrypoint` | `fast` when the tier is `priority`; the tier as written; reasoning effort; `originator` |

**What is never stored.** The raw line, prompts, responses, tool output, thread titles, previews and the sign-in file. A chat folder Codex names from the first message (`~/Documents/Codex/<date>/<words>`) is stored as `~/Documents/Codex`. Without raw lines, a parser fix can repair only the responses whose session files are still on disk.

**Limit readings (v0.1.34).** Each `token_count` message carries `rate_limits`: the account's limit state after that response. Each window in it (`primary`, `secondary`) becomes one `rate_limit_snapshots` row with provider `openai` and source `codex_session`, timed at the message. The window is named by its length: 300 minutes is `five_hour`, 10,080 is `seven_day`, anything else `unknown` with the length as its scope. `plan_type`, `credits` and the limit-reached flags are not stored. The budget tools report these readings in their own `openai` section and never mix them with Claude's (D29, D30).

**Rejected records.** A usage record with no response id or time, or with cached plus cache-write tokens above input, or reasoning above output, is counted and skipped, never clamped.

**Other machines.** List a synced copy of another machine's `~/.codex/sessions` in `codex_roots`. The copy carries whole session files, prompts included, between the machines; TokenScale itself stores only the numbers.

---

## 1c. OpenAI API usage and cost

**Source kind:** `openai_api`, provider `openai`. Decisions D36 to D41 in `roadmap-openai-codex-source.md`.

**Read by:** `tokenscale collect openai-api`, and nothing else. `serve`, `scan`, the MCP server and the hook never call OpenAI.

**Endpoints:** `GET /v1/organization/usage/completions` (hourly buckets, grouped by project, key, model, service tier and batch flag) and `GET /v1/organization/costs` (daily buckets, grouped by project and line item). Both need an organization admin key; one limited to reading usage is enough and is what should be used.

**The key.** Read from the environment variable `OPENAI_ADMIN_KEY` when the command starts. There is no config setting and no argument for it, and it is not written to the database, a file or a log. Supply it from a password manager at the moment the command runs. With 1Password and a template file holding `OPENAI_ADMIN_KEY=op://<vault>/<item>/credential`:

```
op-env --strict --tpl ~/.config/tokenscale/openai-admin.tpl -- tokenscale collect openai-api
```

Run that hourly from a launchd agent or a systemd timer of your own. With no key the command exits 2 and touches nothing. A request that OpenAI fails (HTTP 5xx or 429) or does not answer within 120 seconds is tried up to four times; if a page still cannot be read the command exits 1 and stores nothing, and the next run covers the same hours. A first run can reach back with `--days 90` (up to 180).

**What is stored.** `api_usage_buckets`: one row per hour and group, with the request count and five token counts that never overlap (uncached input, cached input, 30-minute cache writes, 12-hour cache writes, output). OpenAI's `input_tokens` is the sum of the first four. Reasoning tokens are inside output and not reported apart. `api_cost_lines`: one row per UTC day, project and line item, with the amount billed and the list amount.

**Totals, not requests.** These are bucket totals that OpenAI may still be adding to, so each read replaces the last 48 hours of usage and 7 days of cost. They are not `events` and do not appear in any per-request view, in the dashboard, or in energy figures (no factor exists for the GPT-6 models).

**Not stored:** user ids, e-mail addresses, and the organization's and projects' names, which the endpoints return. A project can be given a label of your own in `[openai_api] project_labels`.

**Not in this data:** Codex under a ChatGPT sign-in (section 1b covers it), and requests OpenAI refused. Usage types other than completions (embeddings, images, audio, tool calls) have no token rows; their cost is still in `api_cost_lines`.

**Reported by:** `usage_summary` with `source: "openai_api"`, or `tokenscale budget usage-summary --source openai_api`. The billed cost is real money and is kept apart from every other figure in TokenScale, which is a list-price estimate.

## 2. Anthropic Admin API _(Phase 2)_

**Endpoints.**

- `GET /v1/organizations/usage_report/messages` — token-level usage with `request_id`, `workspace_id`, `api_key_id`, `model`.
- `GET /v1/organizations/cost_report` — invoice-line-item-level cost.

**Auth.** Admin API key (distinct from a regular API key — this is a separate credential issued from the Anthropic Console).

**Reference.** <https://docs.anthropic.com/en/api/admin-api/usage-cost/get-messages-usage-report>

**Crate.** [`tokenscale-ingest-api`](../crates/tokenscale-ingest-api) — placeholder in Phase 1.

---

## What is **not** ingested

- Any data Anthropic does not publish. There is no public per-request region attribution, no per-request energy or water metric, no per-request datacenter assignment. Where `tokenscale` shows region- or impact-derived metrics, the underlying assumption is documented and user-configurable.
- Logs from other LLM providers in v1.
- File contents Claude Code touched on disk during a session — `tokenscale` ingests only the JSONL session logs, not the artefacts those sessions produced.

### Structurally invisible consumer surfaces

The following are **inaccessible by design** to any external tool, including a future version of `tokenscale`:

- **Claude iOS app** — chat data lives in the app's iOS sandbox container; not readable from outside the app without jailbreak. iOS encrypted backups also do not expose it readably.
- **Claude Android app** — same reasoning as iOS (per-app sandboxing).
- **Claude desktop apps (Mac / Windows)** — primarily thin clients around `claude.ai`; conversation data is server-side and not exposed to local readers.
- **`claude.ai` web** — session data lives server-side at Anthropic; the only access path is the authenticated browser session itself. Scraping is rejected on ToS / account-safety / brittleness grounds (see `decisions.md`).

These surfaces ALL contribute to a Pro / Max / Team subscriber's billed usage. **Their COST is fully captured** via the billing-CSV import path (`source = "stripe_csv"`, future `"anthropic_admin"`) — the subscription line items in `billing_charges` cover everything Anthropic charges for. What's missing is **per-conversation, per-token granularity** for those surfaces.

**This is a structural limitation of Anthropic's product surface, not a `tokenscale` gap to close.** Anthropic does not currently expose any consumer-side usage feed (web, iOS, Android, desktop app); ChatGPT, Gemini, and Mistral are the same. The dashboard surfaces this honestly in a footnote rather than fabricating data we don't have.

If Anthropic ever ships a per-user consumer usage API (analogous to the Admin API but for consumer products), it would slot into `tokenscale` as a new source — same pattern as adding any other ingest path: row in `sources`, new crate under `crates/`, ingester emits `Event` rows that flow through the existing pipeline.
