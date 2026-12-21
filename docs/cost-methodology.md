# tokenscale — Cost methodology (short)

Companion to [`methodology.md`](methodology.md). That page covers the **environmental** side in depth; this one is the **cost** side. Shorter because the cost math is simpler — but the assumptions baked into it are load-bearing for the headline "Estimated savings vs raw API rates" number, so they need to be visible, not buried.

Cost and environmental data now have audit-trail parity: versioned `pricing.toml` with `file_version`/`file_published`, per-event time-anchored pricing (v0.1.13), the corrections log below, and the nightly drift detector. The original gap analysis lives in [request-for-research.md](request-for-research.md)'s "Cost-side time-anchoring + audit trail" entry for the historical record.

---

## What the dashboard reports

Four cost-side numbers, three of them dollar amounts and one of them a derived percentage:

- **Counterfactual API cost** — what these tokens would have cost if paid at Anthropic's published API list rates.
- **Subscriptions paid in window** — manually-declared subscriptions pro-rated over their overlap with the window, plus any imported billing rows tagged `subscription`.
- **Other charges in window** — imported billing rows not tagged subscription (overage, one-time, refunds).
- **Estimated savings vs raw API rates** — counterfactual − (subscriptions + other charges). The headline number, tinted emerald when positive.

Cache savings (the "Cache hits" strip below the cards) is derived from the same data but tracked separately because it's a *discount* the user is already getting on their actual bill, not a comparison to a counterfactual.

---

## Four assumptions you should know about

### 1. API list rates, no volume / enterprise / batch discount

Counterfactual cost uses the per-million-token rates published in [`pricing.toml`](https://github.com/RobarePruyn/tokenscale/blob/main/pricing.toml), which mirror Anthropic's posted API list rates. No volume tiers are modeled. No enterprise discount is applied. The batch API's 50% discount isn't modeled either: no ingest path records batch traffic, so the `batch` modifier dimension exists but carries no rows.

Since v0.1.32 the list rate is adjusted per event for the premiums Anthropic publishes as multipliers: fast mode, US-only inference, and the Haiku 5.5 long-prompt tier. See "Price modifiers" below.

If you have an enterprise contract that gives you a different rate, the counterfactual over-states what the API would actually cost you, which in turn over-states your subscription savings. The number is still a defensible upper bound — your real API cost is at most the list-rate counterfactual, often less.

### 2. Per-event time-anchored pricing, only as good as its launch dates

Since v0.1.13 the cost side resolves each event against the pricing row whose `valid_from` is the latest date at or before `event.occurred_at`, symmetric with the environmental side. This holds on both code paths: the DB aggregation (per-event correlated subquery in `aggregate_impact_by_bucket` and the sessions rollup) and the in-memory `PricingFile::lookup(provider, model, as_of_date)`. A future Anthropic rate change adds a new dated row rather than rewriting history, so historical counterfactual numbers stay stable across pricing sweeps.

The assumption that remains: **the `valid_from` dates are only as accurate as their sources.** Sourced rows carry exact launch dates; conservative-estimate rows are deliberately biased earlier (the D3 dating rule), which can only under-split rate eras, never silently drop events. An event predating every row for its model resolves to no price and renders as the missing-value placeholder rather than a wrong dollar figure. Data corrections to rates themselves (as in the 2026-05-18 entry below) still shift history, because fixing a wrong number is the point.

(This section previously described the pre-v0.1.13 state, where a single window-wide rate applied retroactively to all events. That gap was closed by v0.1.13; see the corrections log below for the audit trail. Section rewritten 2026-06-16.)

#### Price modifiers (v0.1.32, D18 and D19)

Some prices depend on how a request ran, not only on its model and date. `pricing.toml` carries these as `[[providers.anthropic.modifiers]]` entries, synced into the `pricing_modifiers` table. Each is a set of four multipliers (input, output, cache read, cache write) on the base row of each listed model, for events that carry one dimension value, from a dated `valid_from` on:

| Dimension | Matches an event when | Rows in v1.7 |
|---|---|---|
| `speed = fast` | `events.speed` is `fast` | Opus 4.6 and 4.7 at 6x; Opus 4.8, Opus 5, Opus 5.5 and Fable 5.2 at 2x |
| `inference_geo = us` | `events.inference_geo` is `us` | 1.1x on every Claude 4.6 and later model |
| `prompt_tier = over_100k` | input + cache read + cache writes exceed 100,000 | Haiku 5.5 at 5x |
| `batch = batch` | `events.service_tier` is `batch` | none (reserved) |

An event's rate is the base rate times the product of every modifier that matches it, so a fast US-only request pays 2.0 x 1.1. Each modifier resolves its own `valid_from` the same way the base row does. Every row needs a dated statement for its `valid_from`, quoted in `valid_from_source`; the loader refuses a row without one, and refuses an unknown dimension, an alias in place of a model key, or a non-positive multiplier.

A fast-mode event whose model and date have no fast-mode row is priced at the standard rate and counted as `events_fast_premium_unsourced`. The budget connector adds a note when that count is nonzero, and the dashboard API returns it as `eventsFastPremiumUnsourced`. The one current gap is Mythos 5.2: the pricing page lists its fast rate (16 / 80 per MTok, 2x), but no dated statement says when it began, so it has no row.

All four pricing paths (the impact aggregate, the session list, and the budget connector's usage cells and latest request) build their cost from one set of SQL fragments in `crates/tokenscale-store/src/cost_sql.rs`. A test prices one fixture through every path and requires the same total.

#### OpenAI prices for Codex (v0.1.33, D28)

Codex usage is priced from `[providers.openai]` in `pricing.toml`, at OpenAI's API list rates, the same counterfactual as for Claude Code: what the tokens would cost through the API, not what a ChatGPT plan charges. Every row has a dated price at release (API changelog and launch posts, accessed 2026-12-15).

| Model | From | Input | Cached input | Output |
|---|---|---|---|---|
| GPT-6.3 Astra | 2026-12-11 | 8.00 | 0.40 | 40.00 |
| GPT-6.2 Astra | 2026-11-17 | 8.00 | 0.40 | 40.00 |
| GPT-6.2 Sol | 2026-11-17 | 2.00 | 0.10 | 10.00 |
| GPT-6.1 Sol | 2026-09-29 | 2.00 | 0.10 | 10.00 |
| GPT-6 Sol | 2026-09-22 | 2.00 | 0.20 | 10.00 |
| GPT-6 Luna | 2026-09-22 | 0.10 | 0.01 | 0.50 |
| GPT-6 Astra | 2026-09-03 | 10.00 | 1.00 | 50.00 |

- **Cache writes**: 1.25x input for the default 30-minute lifetime (held in the `cache_write_5m_multiplier` column) and 2.5x for 12 hours (in `cache_write_1h_multiplier`, unused while Codex reports no lifetime). OpenAI's Enterprise rate card says "Codex does not charge for cache writes"; they are priced at list here anyway, so the figure stays an API counterfactual. Every Codex response seen so far reports zero cache writes.
- **Fast mode** (Codex records it as `priority`; the API returns the tier as `fast` and the usage API reports `fast-tier`): 2x every rate on today's pricing page, for every model above. GPT-6 Astra has a dated published statement of it (launch post, 2026-09-03) and a modifier row from that date. GPT-6.3 Astra and GPT-6 Luna have no published date; their row starts on 2026-12-21, the first day OpenAI's costs API is known to have billed them at 2x (see the corrections log). Fast requests on the other models, and on these two before that day, are priced at Standard and counted as `events_fast_premium_unsourced`.
- **Long context** (over 272,000 input tokens: 2x input, 1.5x output) is not applied. The Enterprise rate card says it "Does not apply to Codex when you sign in with ChatGPT".
- **Unpriced**: GPT-6.1 Terra and GPT-5.6 Luna, for want of a release-day price. Their events count as missing pricing.
- **Not checked nightly.** The drift detector reads Anthropic's page only. The OpenAI rows were checked by hand on 2026-12-15; extending the detector is phase 4 of the roadmap.

### 3. Subscription pro-rating: flat daily

Manually-declared subscriptions are pro-rated as `monthly_usd × overlap_days / 30`, where `overlap_days` is the number of days the subscription's `[from, to]` overlaps the dashboard's window. No billing-cycle alignment, no leap-year correction, `30` is hard-coded as `AVERAGE_DAYS_PER_MONTH`. Cheap and intuitive; less correct than aligning to actual billing dates.

CSV-imported subscription charges use their published dates as-is (no further pro-rating). The import preview deduplicates against manual entries so you don't double-count.

### 4. Cache reads billed at 10% of input

The "Cache hits" strip's `~$Y saved` figure assumes Anthropic's published cache-read price of 10% of the input rate, so `savings = cache_read_tokens × 0.9 × input_usd_per_mtok / 1_000_000`, summed across visible models. Cache writes are billed at 1.25× (5m) or 2× (1h) of input — those costs are real and counted in the counterfactual; only cache *reads* save you money.

---

## What's NOT in the cost picture

- **Volume / enterprise / batch discount modeling** — list rates only.
- **Anthropic Admin API ingest** — designed but unbuilt; would let users with org-tier accounts cross-check imported billing against actual API spend.
- **Multi-currency** — USD only. CSV imports in other currencies are not converted.
- **Bedrock / Vertex AI** — third-party hosting markups aren't separated from list rates.
- **ChatGPT plan charges for Codex**: Codex usage is priced at OpenAI's API list rates. A ChatGPT plan's fee is recorded as a subscription, like a Claude plan.

---

## Time zone for daily aggregation

UTC. All `date(occurred_at)` extraction in the SQL aggregation uses UTC YYYY-MM-DD. This matches how the environmental side aggregates and how Anthropic's billing month-boundaries land in practice.

---

## Corrections log

This section dates every correction applied to the cost factor file (`pricing.toml`). It is the cost-side analog to `docs/research-log.md`. Append-only; never rewrite or delete an entry.

### 2026-12-21: Fast mode for GPT-6.3 Astra and GPT-6 Luna, from the bill

**What changed**: `pricing.toml` 1.8 to 1.9. One modifier entry (two rows): Fast mode at 2x on every rate for GPT-6.3 Astra and GPT-6 Luna, valid from 2026-12-21. No base rate changed. Signed off by the maintainer 2026-12-21.

**Source**: a usage test on 2026-12-21 (20 API requests, 10 per model, two of them asking for service tier `priority`) compared with OpenAI's organization usage and costs APIs the same day. Token counts agreed exactly (per model: 11,390 input of which 8,412 cached and 2,868 cache writes, and 91 and 376 output). The Standard line items implied exactly the base rates in this file. The Fast line items were exactly double on input and output: 16 and 80 USD per MTok for GPT-6.3 Astra, 0.20 and 1.00 for GPT-6 Luna. No Fast request that day carried cached or cache-write tokens; the 2x on those rates is from the pricing page read the same day.

**Why this date**: a search of the launch posts, the API changelog, the pricing page and the Fast mode guide on 2026-12-21 found no dated statement that Fast mode is available for either model. The bill is dated, first-party evidence of the rate on one day, so the row starts that day. It is a lower bound: Fast mode very likely applied earlier, and the date should move back if a published statement is found. This is the only row in the file whose `valid_from` equals the file's publication date, the pattern the v0.1.11 rule guards against; here the date is an observation, recorded as one in the row.

**Impact**: none today. No Codex event on the maintainer's database is in Fast mode (135 responses, all Standard). From this version a Fast Codex request on either model on or after 2026-12-21 is priced at 2x instead of being counted as unsourced.

**Also learned, no file change**: OpenAI's input count includes cached and cache-write tokens, as the Codex ingest assumes. The usage API does not break out reasoning tokens. Requests refused with HTTP 429 for lack of credit appear in neither the usage nor the costs API.

### 2026-12-15: v0.1.33, OpenAI prices for Codex

**What changed**: `pricing.toml` 1.7 to 1.8. A new `[providers.openai]` block with seven models and one Fast-mode modifier; see "OpenAI prices for Codex" above. No Anthropic row changed.

**Why**: Codex usage is ingested from v0.1.33 (`roadmap-openai-codex-source.md`, D28).

**Impact**: no change to any Claude figure. On the maintainer's database, the 22 Codex responses of 2026-12-14 (GPT-6.3 Astra) price at 1.47 USD.

**Not written**: GPT-6.1 Terra and GPT-5.6 Luna rows; Fast-mode rows for every model but GPT-6 Astra; long-context rates.

### 2026-12-12: v0.1.32, price modifiers (fast mode, US-only inference, Haiku 5.5 long prompts)

**What changed**: `pricing.toml` 1.6 to 1.7. No base rate changed. Eight modifier entries (22 rows) were added; see "Price modifiers" above. Sources, all accessed 2026-12-12: the pricing page; the release notes (dated entries for Opus 4.7, Opus 4.8, Opus 5.5, Opus 5 and Fable 5.2 fast mode); the Opus 4.8 launch post of 2026-05-28 ("Pricing for fast mode is $10 per million input tokens and $50 per million output tokens", and "three times cheaper than it was for previous models"); the Haiku 5.5 launch post of 2026-10-07 (prices up to and over 100k); and the repo's own 2026-05-18 capture of the pricing page ("6x standard rates", $30 / $150, for Opus 4.6 and 4.7). Web archive snapshots were not used.

**Why**: fast mode, US-only inference and the Haiku 5.5 tier were priced at the standard rate on every path (findings A2, A5 and A6 in `roadmap-usage-schema-cost-energy.md`).

**Impact**: on the maintainer's database, all-time list-price cost rose $71.32 (0.2 percent). The 139 fast-mode events of 2026-06-02 moved from $41.79 to $112.72: Opus 4.7 at 6x ($7.28 to $43.70) and Opus 4.8 at 2x ($34.51 to $69.02). 21 Haiku 5.5 requests over 100k moved from $0.10 to $0.50. No event carries `inference_geo = us`, so the residency premium moves nothing today. Energy is unaffected: modifiers are prices only (fast-mode energy is an open question, D-R15).

**Not written, for want of a dated source**: Mythos 5.2 fast mode; Opus 4.6 fast mode and US-only inference before 2026-05-18 (their release-note entries were read only in summary); Claude Mythos Preview residency; batch.

### 2026-11-06: v0.1.24, Sonnet 5.5 cache-read price change (Issue #12)

**What changed**: `pricing.toml` 1.3 to 1.4. A second time-anchored `claude-sonnet-5-5` row from 2026-10-08 carries cache read 0.10 USD per MTok (0.05x input); the launch row (2026-09-28, cache read 0.20) stays. Input and output are unchanged.

**Why**: Anthropic's pricing page extended footnote 2 (0.05x cache reads) from Opus 5.5 to Sonnet 5.5. The page showed 0.20 when v1.3 was captured on 2026-10-07; the revived nightly detector flagged 0.10 on 2026-10-08 and opened Issue #12. The effective date is the first observation, not an announcement, and the row says so.

**Impact**: Sonnet 5.5 cache-read tokens from 2026-10-08 onward were priced 2x too high in v0.1.23. Cache reads are typically the largest token class in Claude Code sessions, so Sonnet 5.5 session costs since October drop noticeably on upgrade. Energy rows are unaffected.

**Note**: the detector did its job on its first night back. The month between the alert and this fix is a process gap (nobody was reading the issue tracker), not a tooling one.

### 2026-10-07: v0.1.23, Sonnet 5 pre-encoded price increase removed; five models added

**What changed**: `pricing.toml` 1.2 to 1.3. The `claude-sonnet-5` row with `valid_from = "2026-09-01"` at 3 / 15 USD per MTok (cache read 0.30) was removed. Anthropic's pricing page now states that the introductory 2 / 10 price "is now the standard price" and that "the previously scheduled increase to $3/$15 ... on September 1, 2026 will not occur." The surviving row (2 / 10, cache read 0.20, `valid_from = "2026-06-30"`) is unchanged.

**Why it was wrong**: v1.2 (2026-08-02) encoded the pre-announced increase as a future-dated row, which was correct on the day it was written and became wrong when Anthropic cancelled the increase. There is no mechanism that would have caught it: the drift detector did not track Sonnet 5 (the v0.1.20 D4a deferral) and its nightly schedule had been disabled by GitHub for inactivity since 2026-07-28.

**Impact**: any Sonnet 5 usage dated 2026-09-01 or later was priced 1.5x too high (input, output, and cache read) in every v0.1.21 and v0.1.22 dashboard until this release. The maintainer's database has no Sonnet 5 events after 2026-07-03, so no figure moved there. Other users' historical Sonnet 5 cost since September drops by one third on upgrade; impact figures are unaffected (energy rows never used the 3 / 15 price).

**Lesson applied**: future-dated pricing rows are a liability when the announced change can be withdrawn. Prefer adding the row when the change takes effect, or track the model in the detector so the withdrawal is caught the night it is published. Sonnet 5 is tracked as of this release and the detector schedule is re-enabled.

**Also in v1.3 (additions, not corrections)**: `claude-fable-5-1`, `claude-mythos-5-1`, `claude-opus-5-5`, `claude-sonnet-5-5`, `claude-haiku-5-5` (under-100k-token tier only; see Issue #11), all sourced to the pricing page on 2026-10-07; Sonnet 4.5 lifecycle note (deprecated 2026-09-30). Design pass: `docs/roadmap-model-additions-5-5-generation.md`.

### 2026-05-18 — v0.1.13: time-anchoring backfill + multi-row schema

**What changed**: `pricing.toml` rewritten in multi-row form (array-of-tables per model) with each row's `valid_from` rewritten from the v0.1.0 placeholder `2026-04-28` to the model's actual launch date. Adds a `launch_date_source` field per row carrying the URL or rationale backing the date. Also adds top-level `file_version = "1.0"` and `file_published = "2026-05-18"`.

**No rate change**: every model's input / output / cache-read rate and the two cache-write multipliers are unchanged from v0.1.12. This release moves the time-dimension, not the dollar values. Historical cost figures in the dashboard do not shift retroactively — every event that was priced in v0.1.12 (which was "always, with the single window-wide rate") still resolves to the same dollar amount in v0.1.13, because every event in this user-base's history falls on or after its model's true launch date.

**Per-model dates and provenance**:

| Model | v0.1.13 `valid_from` | `launch_date_source` | Classification |
|---|---|---|---|
| `claude-opus-4-7` | `2026-04-16` | `whats-new-claude-4-7` (Anthropic, first-party) + dated GA confirmation on `github.blog/changelog` | **Sourced — exact.** D3 conservative-dating rule does not apply. |
| `claude-opus-4-6` | `2025-09-01` | Bedrock ID `anthropic.claude-opus-4-6-v1` (~Sep 2025) + D3 conservative-date rule | **Conservative estimate.** Start-of-month per D3 (bias earlier than best guess, never later). Replace with first-party source if/when one becomes available. |
| `claude-sonnet-4-6` | `2025-09-01` | Roadmap doc §3 "~Sep 2025" + D3 conservative-date rule | **Conservative estimate.** Same D3 treatment as Opus 4.6. |
| `claude-haiku-4-5` | `2025-10-01` | Bedrock model ID `claude-haiku-4-5-20251001` encodes the date | **Sourced — exact** from Bedrock ID convention. |

**Why the gap between Opus 4.7's launch date (2026-04-16) and the v0.1.0 placeholder (2026-04-28) matters**: the placeholder was set to tokenscale's own v0.1.0 ship date — convenient but a lie about Anthropic's history. A future re-derivation reading the rewritten file would have concluded those models had no published price before late April 2026, a smaller version of the v0.1.0–v0.1.10 seed-value bug. Backfilling to real launch dates closes that gap.

**Why two rows carry conservative-estimate provenance**: Anthropic doesn't always publish exact launch dates and we couldn't source Opus 4.6 / Sonnet 4.6 dates to a first-party announcement before v0.1.13's cutoff. Per D3 in `docs/roadmap-cost-time-anchoring.md`, conservative dating biases each guess earlier than the best estimate — an over-early `valid_from` produces only zero or near-zero pre-launch "errors" (events can't actually predate their model), whereas an over-late one silently drops real events from the cost view. Both rows' `launch_date_source` field labels them as estimates so a future maintainer can replace them with a stronger source without misreading the file's current confidence level.

**Pre-release gate**: `tokenscale audit pricing-launch-dates` (a new v0.1.13 CLI subcommand) reports per-(provider, model) pre-launch counts against the on-disk `pricing.toml`. v0.1.13 ran the gate against the maintainer's production DB: 21,077 events across three priced models with events present (Opus 4.6, Opus 4.7, Sonnet 4.6 — Haiku 4.5 has a priced row in `pricing.toml` but no events in this DB and is absent from the audit table), plus 56 events on the `<synthetic>` admin-API aggregate pseudo-model. Result: **exactly zero** pre-launch events for the three priced models that had events. The 56 `<synthetic>` events are correctly bucketed as "unpriced model" (no pricing row exists for the admin-API aggregate), excluded from the gate per design.

**Post-tag correction (2026-05-19)**: this entry as committed in the `v0.1.13` tag (`611d970`) overstated the audit scope as "four real models" / "21,133 events." Both figures were wrong: the audit actually covered three priced models — Opus 4.6, Opus 4.7, Sonnet 4.6 (Haiku 4.5 has a priced row in `pricing.toml` but had no events in the audit DB and was absent from the audit table) — and 21,077 priced events, with 56 `<synthetic>` admin-API aggregate events correctly excluded as unpriced. Corrected on `main` in commit `7e230d7`, one commit after the `v0.1.13` tag. The tag was deliberately not moved — retagging a published release is the wrong direction for an audit-trail document, and the published GitHub release notes carry the corrected figures. This addendum records the post-tag correction so a reader checking out the `main` branch sees the trail of the meta-correction.

**Defensive infrastructure shipped alongside**:

- `pricing.toml`'s schema gained `launch_date_source: Option<String>` on `ModelPricing` and top-level `file_version` / `file_published` (mirroring the env side).
- `crates/tokenscale-store/src/audit.rs` runs the per-event time-anchored audit as a one-shot SQL query.
- `crates/tokenscale-cli/src/main.rs` exposes `tokenscale audit pricing-launch-dates` — non-zero exit when any priced model has pre-launch events. Designed to slot into CI release gates.
- DB-side time-anchored pricing arrives via the per-event correlated subquery in `aggregate_impact_by_bucket` (Phase C). The frontend-visible `pricingByModel` window-wide dict is removed in v0.1.13 — see CHANGELOG → API changes.

---

### 2026-05-18 — Opus 4.7 / 4.6 + Haiku 4.5 rate corrections

**What was wrong**: `pricing.toml` carried wrong API rates for three of four tracked models since v0.1.0:

| Model | Wrong rate (v0.1.0 – v0.1.10) | Correct rate | Effect on dashboard |
|---|---|---|---|
| `claude-opus-4-7` | $15 / $75 input/output per MTok | **$5 / $25** | Opus-attributed counterfactual cost dropped ~3× |
| `claude-opus-4-6` | $15 / $75 | **$5 / $25** | Opus-attributed counterfactual cost dropped ~3× |
| `claude-haiku-4-5` | $0.80 / $4.00 | **$1.00 / $5.00** | Haiku-attributed cost rose ~25% |
| `claude-sonnet-4-6` | $3 / $15 | $3 / $15 (no change) | — |

Cache-read rates (stored as absolute USD/MTok) recomputed alongside the input rates: Opus 4.7/4.6 → $0.50 (10% of $5); Haiku 4.5 → $0.10 (10% of $1).

**Root cause**: Each row in `pricing.toml` had a `notes` field marking it as a seed value (`"Seed value — pricing assumed unchanged from Opus 4 family. Verify."`) and the file's `file_status = "needs_review"`. Neither marker had teeth — the only enforcement was a soft `warn!` log line at startup that the server ignored. The "Opus 4 family pricing is stable" assumption baked into the seed comments was wrong from the 4.5 generation onward — Anthropic dropped Opus pricing from $15/$75 to $5/$25 starting with Opus 4.5. tokenscale's Phase 1 seed values were never re-verified before shipping.

**Effect on historical net-value figures**: because `PricingFile::lookup()` does not consult `valid_from` (the cost-side time-anchoring gap — see [request-for-research.md](request-for-research.md)'s 6b entry), the corrected rates apply retroactively to every event in history. Users with Opus-dominated usage will see their **counterfactual API cost drop by roughly 3×** on upgrade to v0.1.11, and "Estimated savings vs raw API rates" will drop proportionally. This is a data correction, not a methodology change.

**Effective-date question (deferred to 6b)**: $5/$25 was the real Anthropic price for the entire life of Opus 4.6 and 4.7; stamping it `valid_from = "2026-05-18"` (the v0.1.11 release date) when 6b time-anchoring lands would make a future re-derivation conclude those models had no published price before May 2026 — a smaller version of the seed-value bug. When 6b implements time-anchoring, the corrected rates must be dated to each model's actual launch. The 6b RFR entry carries this note.

**Defensive changes shipped alongside the fix**:

- `pricing.toml` `file_status` flipped to `"production"`.
- `PricingFile::has_seed_markers()` + `EnvironmentalFactorsFile::has_seed_markers()` added in `tokenscale-core`. Both scan every row's `notes` field for phrase-level markers (`seed value`, `unverified`, `needs_review`, `assumed unchanged`) that uniquely identify the bug pattern without false-tripping on legitimate methodology prose like `"medium response assumed at 1,500-2,000 tokens"`.
- CLI startup (`command_serve`) `bail!`s when either gate fails. The v0.1.0–v0.1.10 mechanism was a `warn!` log line; v0.1.11 makes it a hard error. The server refuses to start with unverified data.
- Unit tests in `crates/tokenscale-core/src/pricing.rs` (`the_real_repo_pricing_file_passes_production_gate`, `has_seed_markers_detects_each_phrase`) pin the gate against the live `pricing.toml` and against the literal buggy phrasing — `cargo test` would fail before the binary builds if either condition reappeared.

**Discoverable in-app**: the dashboard's "How is this computed? (4 assumptions)" disclosure links here; users who notice their headline dropped can trace the correction in three clicks.

---

## Drift detector

The companion to the cost-side time-anchoring item on the [open research queue](request-for-research.md). The time-anchoring fix (6b) closes the gap that lets a pricing change retroactively rewrite historical numbers; the **drift detector** is the alarm that tells the maintainer the moment any tracked rate has shifted away from what Anthropic publishes. Both ship together: the detector raises the alarm, the time-anchoring fix makes historical numbers stable. Until 6b lands, the detector at least guarantees no silent drift.

### Source URL

`https://platform.claude.com/docs/en/about-claude/pricing` — Anthropic's dedicated developer reference page for API pricing. This URL was deliberately picked over alternatives:

- **`claude.com/pricing#api`**: marketing landing page. Subscription tiers + a link to the reference page, but no per-model rate table.
- **`platform.claude.com/docs/en/about-claude/models/overview`**: the model comparison page. Has a pricing column but as informational metadata, not as the canonical rate-card source.
- **`platform.claude.com/docs/en/about-claude/pricing`**: the canonical reference. Includes the full `Model pricing` table plus separate sections for Prompt caching, Fast Mode, Batch, Data Residency.

**Fetch target (2026-10-07):** the detector fetches the page's markdown source at the same path plus `.md`, not the rendered HTML. On 2026-10-07 the rendered page became a current-lineup view with a two-level header, a description cell between the model name and its prices, and reordered columns (input, output, 5m write, 1h write, cache read). A fixed-cell-order parser would have assigned rates to the wrong columns without raising, which is worse than the parse failure it did raise. The markdown source keeps the documented column order and lists every model, including legacy rows, and matches the test fixture's shape.

**Cache-read range (2026-12-19, Issue #18):** on 2026-12-18 the Prompt caching table changed its cache-read row from "0.1x base input price" to "0.025x to 0.1x base input price" and moved the per-model exceptions into a table below it (Fable 5.2, Mythos 5.2, Fable 5.1 and Mythos 5.1 at 0.025x; Opus 5.5 and Sonnet 5.5 at 0.05x; all other models 0.1x). No rate changed: every per-model price on the page still matched `pricing.toml`. The detector had read the first number in the row, 0.025, as the default multiplier. It now reads the upper bound of a range. This was a parser fix, so `pricing.toml` and the Corrections log are unchanged.

### What the detector validates

1. **Per-model base rates**. `input_usd_per_mtok` and `output_usd_per_mtok` in `pricing.toml` must match the `Base Input Tokens` and `Output Tokens` columns of Anthropic's `Model pricing` table.
2. **Per-model cache rates**. `cache_read_usd_per_mtok` (stored as absolute USD/MTok in `pricing.toml`) must match the `Cache Hits & Refreshes` column. Cache writes are stored as multipliers (`cache_write_5m_multiplier = 1.25`, `cache_write_1h_multiplier = 2.0`); the detector verifies that `input × multiplier` matches Anthropic's `5m Cache Writes` and `1h Cache Writes` columns.
3. **Cache multipliers themselves**. Anthropic's prose says cache_read = 0.1x base input, cache_write_5m = 1.25x, cache_write_1h = 2x. If Anthropic ever changes those constants, the detector catches it via the `EXPECTED_CACHE_MULTIPLIERS` comparison.
4. **Internal consistency** (cache_read only). For every row, `cache_read_usd_per_mtok` must equal `input_usd_per_mtok × 0.1`. This catches the case where a maintainer updates the input rate but forgets to recompute the absolute cache_read value.

#### Why there's no equivalent "internal consistency" check for cache writes

`cache_write_5m_multiplier` and `cache_write_1h_multiplier` are stored as **multipliers** (1.25, 2.0) — primary values, not derived from `input_usd_per_mtok`. There's nothing for them to fall out of sync with internally; an assertion like `cache_write_5m_multiplier == 1.25` would just be comparing a constant to itself. The genuine drift risks for write rates are caught two other ways:

- **Wrong multiplier in `pricing.toml`** (e.g. someone types `1.5` by mistake): caught by check #2 — `input × multiplier` will no longer equal Anthropic's `5m Cache Writes` column.
- **Anthropic changes the multiplier convention** (e.g. 1.25x → 1.5x globally): caught by check #3 — `EXPECTED_CACHE_MULTIPLIERS` no longer matches Anthropic's prose, and check #2 also fires for every row.

A future reader looking for a gap here should not find one. The asymmetry between `cache_read` (one internal check) and the cache writes (no internal check) is a consequence of their different storage formats, not an oversight.

### Parser pinning — what the detector deliberately ignores

Anthropic's pricing page contains multiple price tables. The parser pins to the **base / global-routing** rates and explicitly ignores:

- **Fast Mode** (under `### Fast mode pricing`) — `$30 / $150` for Opus, 6× standard. A naive parser that locked onto the first `$X / MTok` near a model name would silently flag every Opus row as drifted.
- **Batch processing** (under `### Batch processing`) — 50% off, `$2.50 / $12.50` for Opus 4.7.
- **Data Residency** (under `### Data residency pricing`) — 1.1× multiplier for US-only inference.
- **Cloud platform pricing** (Bedrock / Vertex AI) — partner-operated; different pricing structure entirely.

Pinning is enforced via slicing: the parser only reads the content between `Model pricing` and `Cloud platform pricing`. The fixture-based test suite (`.github/scripts/tests/test_pricing_drift_check.py`) includes Fast Mode, Batch, and Data Residency sections in the test fixture and asserts that none of their numbers contaminate the result.

### Where it runs

**GitHub Actions cron, nightly at 02:00 UTC.** Never at `tokenscale serve` startup. The dashboard is local-first; reaching out to Anthropic's web property on every user start would be both a privacy surface (the user's IP hits Anthropic) and a slow-start cost. Detection lives entirely in CI; users find out about drift through release notes once the maintainer publishes a fix.

### Failure modes

Exit codes — `0` success plus three deliberately-split failure modes. The split exists so the wrapping workflow can react differently to drift vs. detector-degradation; collapsing it into a single non-zero would lose that signal.

| Exit code | Meaning | Workflow response |
|---|---|---|
| **0** | Clean. Rates match across all tracked models. | Workflow green. |
| **1** | Real drift detected. `pricing.toml` and Anthropic's published rates disagree. | Workflow opens a `pricing-divergence`-labelled GH Issue with the diff inline, then **fails the workflow** (red X on main, email to maintainer). De-duplicates against an existing open issue. |
| **2** | Parse failure. The detector ran but couldn't extract rates — Anthropic likely restructured the page. | Workflow stays **green** with a console warning. Failing on parse-uncertainty would generate false-positive drift alerts every time Anthropic adjusted page copy. The right response is to update the detector's parser. |
| **3** | Network failure. Couldn't fetch the page at all. | Workflow stays **green** with a warning. Retry tomorrow. |

### Snapshot fallback

`pricing-rate-card.snapshot.json` at the repo root is a checked-in record of Anthropic's rates as of the last manual capture. Two roles:

1. **Staleness check**: if the snapshot is older than 90 days, the detector emits a warning on every run reminding the maintainer to re-verify. 90 days aligns with the quarterly research-sweep cadence.
2. **Offline-fallback (future)**: not used in V1, but the file shape is stable enough that a future variant could compare `pricing.toml` against the snapshot when the live fetch fails, for at-least-internal-consistency detection without network.

To re-capture: open the source URL, copy the rates into the snapshot file, update `captured_at` to today's date, commit. The detector will pick up the new date on the next nightly run.

### Runbook — what to do when the workflow opens a `pricing-divergence` issue

1. **Re-verify against the source.** Open `https://platform.claude.com/docs/en/about-claude/pricing` and confirm the rates the detector reports as upstream are what Anthropic actually publishes. If the page looks unchanged but the detector still flags drift, this is a parser issue — exit 2 territory — and the fix is to update `.github/scripts/pricing_drift_check.py`, not `pricing.toml`.
2. **Update `pricing.toml`.** Correct each flagged row. Cache-read rates are absolute; cache-write multipliers stay at 1.25 / 2.0 unless Anthropic announced a change to those constants.
3. **Re-capture `pricing-rate-card.snapshot.json`** from the live page, updating `captured_at` to today.
4. **Add a dated correction entry to the [Corrections log](#corrections-log)** above. Append-only — this is the audit trail.
5. **Tag a new release** so the corrected file ships to users. Pricing changes are user-visible (counterfactual cost shifts), so the release notes should call out the magnitude of the change.
6. **Close the issue** once the new release lands and the next nightly detector run reports clean.

### What the detector deliberately does NOT do (V1 scope)

- **Auto-bump `pricing.toml` file_status to `needs_review`.** Would brick every running tokenscale instance the moment Anthropic touched a price; brittle. Manual maintainer action stays in the loop.
- **Surface drift on the user-facing dashboard.** That's part of the 6b time-anchoring workstream (the dashboard already has the cost-methodology panel; drift surface can be added there once it can also describe which historical events are affected). V1 keeps drift detection between maintainer and CI.
- **Detect new models.** The detector iterates `TRACKED_MODELS` only — a constant in the script. New-model alerting is a v2 enhancement: useful, but a separate problem from "did existing rates drift."

---

## Where to follow up

- Cost methodology asymmetry: tracked in [`request-for-research.md`](request-for-research.md) as "Cost-side time-anchoring + audit trail."
- Per-model pricing source: [`pricing.toml`](https://github.com/RobarePruyn/tokenscale/blob/main/pricing.toml) (run `tokenscale info pricing` to see what's loaded).
- Subscription tracking format: README's "Configuration" section.
