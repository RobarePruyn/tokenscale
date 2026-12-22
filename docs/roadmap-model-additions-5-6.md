# Model additions: Claude Opus 5.6 and Claude Sonnet 5.6

**Status**: SIGNED OFF 2026-12-22 ("Approved", D1 to D5 as recommended). Built the same day, unreleased; see section 4.

**Trigger**: Anthropic launched both models on 2026-12-21. A frontier model launch is an ad-hoc trigger in `docs/research-cadence.md`, and the standing rule is that every model used gets pricing and factor rows keyed on the ID it emits. The maintainer's database has no events for either model yet (checked 2026-12-22 04:28 UTC; the newest models seen are `claude-fable-5-2` and `claude-opus-5-5`), so no displayed number is wrong today. The rows should be in place before the first event arrives.

**Companions**: `docs/roadmap-model-additions-5-5-generation.md` (v0.1.23, the previous pass of this kind and the precedent for every choice below).

## 1. Empirical baseline (primary sources fetched 2026-12-22)

Pages read: the pricing page, the models overview, the model-deprecations page, the launch post (https://www.anthropic.com/news/claude-opus-5-6, "Introducing Claude Opus 5.6 and Claude Sonnet 5.6", published Dec 21, 2026; the Sonnet URL serves the same post) and the API release notes entry of December 21, 2026.

### 1.1 Rates and IDs

| Model | API ID | Launch | Input / output USD per MTok | Cache read | 5m / 1h cache write | Evidence for the date |
|---|---|---|---|---|---|---|
| Claude Opus 5.6 | `claude-opus-5-6` | 2026-12-21 | 4 / 20 | 0.20 (0.05x) | 5 / 8 (1.25x / 2x) | launch post dated Dec 21, 2026; release notes entry "December 21, 2026"; deprecations page "Not sooner than December 21, 2027" |
| Claude Sonnet 5.6 | `claude-sonnet-5-6` | 2026-12-21 | 2 / 10 | 0.10 (0.05x) | 2.50 / 4 (1.25x / 2x) | same three sources |

- Rates are identical to Opus 5.5 and Sonnet 5.5. The launch post says Opus 5.6 "is available at the same price" and Sonnet 5.6 "is priced the same per token". The release notes state 4 / 20 and 2 / 10.
- Pricing page footnote 2 now reads: "Cache hits and refreshes on Claude Opus 5.6, Claude Opus 5.5, Claude Sonnet 5.6, and Claude Sonnet 5.5 are priced at 0.05x the base input price."
- The models overview gives no dated snapshot ID for either model; the ID and the alias are the same string. Bedrock uses `global.anthropic.claude-opus-5-6` and `global.anthropic.claude-sonnet-5-6`.
- The launch-plus-one-year pattern of every 5-generation commitment holds again.

### 1.2 Modifiers

- **Fast mode.** The pricing page's Fast mode table lists "Claude Opus 5.6 | $8 USD / MTok | $40 USD / MTok", which is 2x, the same as Opus 5.5. It adds: "For Claude Opus 5.6, these prices apply on Claude Models on Google Cloud (Anthropic managed)." The release notes of 2026-12-21 launch Fast mode for Opus 5.6 on Google Cloud only. Sonnet 5.6 is not in the table. No first-party page read verbatim says when Fast mode reaches the Claude API for Opus 5.6.
- **US-only inference.** "For Claude 4.6 and later models, specifying US-only inference through the `inference_geo` parameter incurs a 1.1x multiplier on all token pricing categories." Both models are covered by that sentence; neither is named.
- **Batch.** 2 / 10 and 1 / 5, the usual 50%. The file has no batch modifier (the dimension is reserved; no ingest path records batch), so nothing to add.
- **Long context.** No prompt-length tier for either model; the 1M window is at standard pricing.

### 1.3 Compute and energy statements

None. The launch post and the release notes contain no sentence about compute to serve, energy, or per-token efficiency, unlike the Opus 5.5 post ("requires less compute to serve"). What the post does say is about cost per task, which moves with how many tokens a task uses, not with energy per token:

- "At default effort, Opus 5.6 outperforms Opus 5.5 at a similar or lower cost per task."
- Sonnet 5.6 "costs around 10% more at default levels in Claude Code."
- Release notes: "On Claude Sonnet 5.6, thinking is always on and the default effort is `medium`."

Nothing read says the tokenizer or token counts changed.

Not read verbatim: the last quarter of the launch post (its Availability section) was cut off by the fetch. The pricing page and release notes cover the same ground for rates and IDs.

### 1.4 Lifecycle changes since `pricing.toml` 1.9

- Opus 4.5 (`claude-opus-4-5-20251101`): Deprecated 2026-11-23, retirement 2027-01-22, replacement Opus 5.6 or Opus 5.5.
- Sonnet 4.5: the deprecations page now shows Retired (2026-11-30), replacement Sonnet 5.6. The file's row still says deprecated with retirement to come.
- Opus 5.5, Sonnet 5.5, Opus 5, Sonnet 5: Active, commitments unchanged.

## 2. Decisions (all signed off as recommended, 2026-12-22)

### D1. Pricing rows

Add `claude-opus-5-6` and `claude-sonnet-5-6` with the rates in 1.1, `valid_from` 2026-12-21, `source_url` the pricing page, `source_accessed_at` 2026-12-22, and the three date sources quoted in `launch_date_source`. No aliases, because no dated ID exists.

### D2. Pricing modifiers

- Add `claude-opus-5-6` and `claude-sonnet-5-6` to the US-only inference list (1.1x).
- Add a Fast mode entry for `claude-opus-5-6` at 2x from 2026-12-21, with a note that on that date the price applied on Google Cloud only. **Recommended: add it now.** The price is published, a Claude Code event marked fast on this model can only be billed at that price once it exists, and without the entry such an event would be priced at half. The alternative is to wait for the Claude API announcement; the cost of waiting is an underpriced window, and the cost of adding early is nothing, since no event can carry the flag before the feature exists.

### D3. Environmental-factor rows (no measurement or compute statement exists for either)

- **Opus 5.6: held flat versus Opus 5.5** (288 / 1,440 Wh per MTok in / out; cache read 29, cache writes 360), band 45, tokenizer inflation factor carried over. Same price, no compute statement. Labeled ESTIMATE.
- **Sonnet 5.6: held flat versus Sonnet 5.5** (195 / 965; cache read 20, cache writes 244), band 40, same treatment. Same price. The "10% more at default levels" figure is tokens per task and is already counted, because we multiply by the tokens each event reports.

The alternative considered and not recommended is widening the bands (for example to 50 and 45) because two generations now rest on one price proxy with no fresh anchor. The 5.5 pass kept the predecessor's band for a same-price successor (Sonnet 5.5); doing otherwise here would be a methodology change and belongs in a quarterly sweep, not a data pass. `docs/request-for-research.md` gets an open question for it.

### D4. Drift detector

Track both models. Give each the 0.05x cache-read override (footnote 2). Check that the display-name boundary keeps "Claude Opus 5.5" and "Claude Opus 5" from anchoring on the "Claude Opus 5.6" row, and the same for Sonnet. Re-capture `pricing-rate-card.snapshot.json` and the test fixture against the 2026-12-22 page.

### D5. Lifecycle notes and packaging

- Record the Opus 4.5 deprecation and the Sonnet 4.5 retirement on their rows. No numeric change.
- `pricing.toml` 1.9 to 1.10, `environmental-factors.toml` 0.9.1 to 0.10, a research-log entry for the factor rows, `docs/sources.md` and `docs/request-for-research.md` updates, CHANGELOG.
- No schema migration in this pass.
- **Ship in v0.1.36 together with OpenAI phase 3**, which is committed and unreleased. That release already has a migration, so its smoke on a copy of the production database is owed anyway and covers both: the two models must appear in `model_rates` with the rates above, the unpriced and unfactored set must stay `{<synthetic>}`, and the pre-launch audit must stay at zero.

## 3. Gates carried forward

Every rate traces to a quoted source. Both factor rows are labeled ESTIMATE. No em-dashes in repo prose. Smoke on a copy is the gate; the dev build never runs against the live database.

## 4. As built and smoke findings (2026-12-22, unreleased)

Built as decided, with no departures. `pricing.toml` 1.10 (44 pricing rows across 42 models, 28 modifier rows), `environmental-factors.toml` 0.10 (46 model rows), detector, snapshot, fixture, research-log entry, `docs/sources.md` A.6, an open question in `docs/request-for-research.md`, CHANGELOG.

Checks:

- `cargo test --workspace`: 425 passed, 0 failed. Detector unit tests: 39 passed. The detector run against the live pricing page exits 0, with both new models matched.
- Display-name boundary (D4): the live run reads 4 / 20 / 0.20 for Opus 5.6 and Opus 5.5 and 5 / 25 / 0.50 for Opus 5 from their own rows, and the same holds for the three Sonnet rows. No change to the matcher was needed.

Smoke on a fresh copy of the maintainer's production database (147,522 events), dev build, copy deleted afterwards:

1. **Migration.** The one pending migration (OpenAI phase 3) applied with its automatic backup.
2. **Pricing.** Both models are in `pricing` at 4 / 20 / 0.20 and 2 / 10 / 0.10 from 2026-12-21. `pricing_modifiers` holds the Fast row for Opus 5.6 and the US-only rows for both.
3. **Audit.** `audit pricing-launch-dates` exits 0: 14 priced pairs, zero events before their pair's launch, and the one unpriced pair is `<synthetic>`.
4. **Factors.** After `serve` started, `env_factors` holds 288 / 1,440 band 45 and 195 / 965 band 40 for the two models.
5. **Aliases.** `model_rates` now maps `opus` to Claude Opus 5.6 and `sonnet` to Claude Sonnet 5.6, because each alias takes the newest priced model of its family. The rates and relative costs are unchanged. What Claude Code resolves an alias to is its own decision, as the tool's note already says.
6. `quick_check` ok.

Seen and not part of this pass: the daily endpoint lists `gpt-6.3-astra` under models without factors. That is the known gap D-R18 of `docs/roadmap-openai-codex-source.md` covers.

Not done: the eval mocks under `plugin/evals/mocks/` still show Opus 5.5 for the `opus` alias; they are regenerated from the released connector at release time.

**Update, 2026-12-22 18:55 UTC.** The first `claude-opus-5-6` events reached the maintainer's database at 07:12 UTC, after the baseline check in the Trigger paragraph: 141 events in 16 sessions by 18:55 UTC. The installed v0.1.35 has no row for the model, so `session_cost` shows those events at 0.00 USD and they carry no impact figure. Token counts are right. Cost and impact are computed when asked, from the pricing and factor tables, so the events are priced and factored from the moment a build with these rows syncs; nothing needs re-reading.
