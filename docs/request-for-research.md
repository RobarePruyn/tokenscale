# tokenscale — Open Research Questions

Open questions the maintainer (or Cowork research agent, when that lands) should pick up in the next quarterly sweep — or sooner if any of them get answered by external publication.

See [`research-cadence.md`](research-cadence.md) for the process around how these get worked. See [`research-log.md`](research-log.md) for past sweep outcomes.

Format: each entry has a status, the question, why it matters, what good answers look like, and pointers for where to start looking.

---

## Open

### Energy per token in fast mode

**Status**: Open (filed 2026-12-12, D-R15).

**Question**: Does a token served in fast mode (up to 2.5x higher output tokens per second, priced at 2x) cost more energy than one served at standard speed, and by how much?

**Why it matters**: tokenscale gives fast-mode events the standard energy factor, because no source in `sources.md` addresses energy at higher output speed. Anthropic does not say how fast mode is served. If it runs at smaller batch sizes, energy per token would rise; the size of the effect is unknown.

**What good answers look like**: a first-party statement on how fast mode is served; or a measurement of energy per output token against tokens per second on production-style serving, covering batch size and speculative decoding.

**Starting points (leads, not yet read for this question)**: arXiv 2504.17674 (energy of inference optimizations, including speculative decoding); arXiv 2601.22362 (quantization, batching and serving strategies).

### Energy per server-side web search

**Status**: Open (filed 2026-12-12, D-R16).

**Question**: What is the energy of one server-side web search (the search backend, excluding the model tokens that read its results)?

**Why it matters**: The workload view (D21) wants a reference line for a web search, and the tool boundary (`methodology.md`) excludes search-backend energy for want of a figure. The commonly cited 0.3 Wh per Google search comes from Google's 2009 blog post: over 17 years old, for a different system, and not a source this project can cite as current. No reference line is shown until this is answered. Claude Code transcripts report zero server-side searches even when the WebSearch tool ran (1,206 calls on the maintainer's data), so the count of searches is itself a lower bound.

**What good answers look like**: a dated first-party or peer-reviewed per-query energy figure for a production search engine, with its boundary stated (index serving only, or including crawling and indexing amortized).

### Claude serving-mix apportionment (AWS vs Google TPU vs SpaceX Colossus vs others)

**Status**: Open (filed Sweep #3, 2026-08-25; updated Sweep #4, 2026-12-05). Narrowed, not resolved.

**Question**: What fraction of Claude inference runs on each provider's infrastructure, and how should grid and PUE factors be apportioned across them?

**Why it matters**: The factor model assumes `inference_provider = "aws"` for all Anthropic usage. Sweep #4 established from primary sources that this is no longer a safe central assumption, and that the error has a known direction for CO2e (understated).

**What Sweep #4 established** (citations in `sources.md` A.5, A.7, D.6):

- Anthropic describes its compute as one fungible pool, served "natively across four major chip families (AWS Trainium, Google TPUs, NVIDIA GPUs, and AMD GPUs)" and routed dynamically. No provider split of traffic or inference capacity is published anywhere.
- SpaceX Colossus is confirmed: all of Colossus 1 (more than 300 MW, over 220,000 GPUs) from May 2026, described by Anthropic as capacity for Claude Pro and Claude Max subscribers, with spend of up to $120.5 billion into 2029 and full delivery expected December 2026.
- Colossus power is gas-heavy by the operator's own filing (grid power backed by behind-the-meter generation at Colossus; Colossus II able to run entirely on a self-built gas plant). The Memphis grid is eGRID subregion SRTV, 903.3 lb/MWh against 596.3 for SRVC. No PUE or WUE is published.
- AWS is still named the primary training and cloud provider. The large Google and Broadcom TPU tranche starts in 2027, with a portion online in 2026.
- Anthropic's own planned sites include dedicated on-site gas generation.

**What is still missing**:

- Any traffic share, inference-capacity share, or statement of which products are served from which provider.
- A PUE or WUE figure for Colossus or Colossus II, and a sourced emission rate for their behind-the-meter generation.
- Site-level grid mapping for the Google TPU capacity that serves Claude.

**What good answers look like**: a disclosed share with a date; failing that, a provider's own statement tying a product (Claude Code, the first-party API) to named sites. A capacity-based estimate can now be built from dollar commitments in the prospectus, but dollars per unit of compute differ by chip family, so it would carry a deep-extrapolation band (above 60 percent).

**Decision**: D-R5, signed off 2026-12-05. The AWS-only default stays, the caveat in the factor file was rewritten from the primary sources, and a Memphis reference grid row (`reference-srtv`) was added. No blended default.

---

### Cache-read and cache-write energy ratios

**Status**: Open (filed Sweep #4, 2026-12-05).

**Question**: What do cached-prefix reads and cache writes actually cost in energy, relative to uncached input, at production scale and at agentic context lengths?

**Why it matters**: At filing the file set cache reads to 0.1x input and cache writes to 1.25x (5-minute) and 2.0x (1-hour) input, all three copied from price multipliers. D-R3 has since set the 1-hour value equal to the 5-minute value. On the maintainer's usage they carry 91 percent of reported energy (cache reads 59 percent, cache writes 32 percent), so they outweigh every model-level estimate in the file. The per-row uncertainty band does not cover this.

**Where Sweep #4 left it** (citations in `sources.md` C.7 to C.9):

- One measurement exists (Cho et al., EMNLP 2026): cached input at 0.045x to 0.084x of uncached input, on single-GPU, low-concurrency, open-model serving.
- Two analytical models (Vartziotis et al.; Pizzini Cavagna et al.) argue the cost of a cached context is paid at every decode step and scales with output tokens times context length, not with the cached-token count. For one typical Claude Code request Vartziotis et al. put cached reads at 0.40x of fresh input. Neither model is validated on long cached contexts.
- No source measures or models a cost difference between 5-minute and 1-hour cache writes.

**What good answers look like**:

- A measured cached-read energy per token on production-style batched serving, at context lengths above 50,000 tokens.
- Evidence on whether a flat per-cached-token factor is the right structure at all, or whether the factor should depend on output tokens and context length.
- A schema answer: whether `uncertainty_range_pct` should become per token type, so the cache terms can carry a wider band than output.

**Decisions**: D-R3 and D-R4, signed off 2026-12-05. The 1-hour write value now equals the 5-minute value; the cache-read ratio stays at 0.1x with the evidence range stated in the factor file and in methodology.md. The question stays open until a production-scale measurement exists.

---

### eGRID continuity

**Status**: Open (filed Sweep #4, 2026-12-05).

**Question**: If EPA does not publish eGRID2024, what should the file's CO2e rows be anchored on?

**Why it matters**: Every CO2e value in the file is eGRID2023. EPA's data page, last updated 2026-11-24, lists only 2023 data and states: "No further information is available regarding EPA's publication of further eGRID iterations." The usual January release did not happen in 2026. Grid intensity drifts a few percent a year, so the rows age.

**Starting points**:

- https://www.epa.gov/egrid/detailed-data (check each sweep).
- An unofficial eGRID2024 rebuilt from EPA's public code has been reported (Cornerstone Sustainability Data Initiative). Not verified in Sweep #4 and not reviewed by EPA.
- EIA state-level and balancing-authority emissions data as an alternative primary source.

**Triggers for action**: EPA publishes eGRID2024; EPA formally discontinues eGRID; or two further sweeps pass with no release, at which point the bands on the CO2e rows should widen.

**Decision**: D-R10, signed off 2026-12-05: stay on eGRID2023.

---

### CLEER dataset: quarterly releases and licence

**Status**: Open (filed Sweep #4, 2026-12-05).

**Question**: Can the CLEER estimates for Claude models be used as relative structure for the factor file, and does the next release cover the models the maintainer actually uses?

**Why it matters**: CLEER (Sustainable AI Group, first release 2026-09-29) is the first third-party source with estimates for current-generation Claude models, from Opus 3 to Fable 5 and Opus 5. They are proxy estimates, not measurements, published per session and not per token. The release has no rows for Opus 5.5, Sonnet 5.5, Haiku 5.5, Fable 5.1 or Fable 5.2, which together are over 90 percent of the maintainer's recent energy.

**Blocker**: the data is CC BY-NC 4.0, and the dashboard terms prohibit using it to "train, benchmark, or validate a competing energy-estimation methodology or dataset without written permission." No CLEER figure is reproduced in this repository.

**Next steps**: D-R6, signed off 2026-12-05: the maintainer requests written permission from Sustainable AI Group, and no CLEER figure is used until it is granted; check the release named 1226 for new model rows; re-read the licence and terms at that time. The methodology report is CC BY 4.0 and can be cited freely (`sources.md` C.10).

---

### eGRID coverage for non-US AWS regions

**Status**: Open. v0.1 covers us-east-1, us-east-2, us-west-2 only.

**Question**: What grid-intensity equivalents to eGRID exist for non-US AWS regions where Anthropic might run inference (eu-west-1 Ireland, ap-northeast-1 Tokyo, etc.)?

**Why it matters**: Users outside the US can't currently configure their `default_inference_region` to a non-US AWS region and get honest CO₂e numbers. The `grid_factors` table only carries US subregions; everything else falls back to defaults.

**What good answers look like**:

- New `[grid_factors.*]` rows for the major AWS regions: eu-west-1, eu-central-1, ap-northeast-1, ap-southeast-1, ap-southeast-2, eu-north-1.
- For each, the equivalent of an eGRID subregion code: in EU it's ENTSO-E zones; in Japan it's TEPCO/KEPCO/etc.; in Australia it's AEMO regions.
- Source URLs and methodology notes explaining what "subregion" means for that country (every country defines this differently).

**Starting points**:

- ENTSO-E published carbon intensity data (Europe).
- [Electricity Maps](https://app.electricitymaps.com/) — has region-by-region annual data with API access.
- AWS's own region pages occasionally list carbon-intensity context.

---

### Methodology — confidence in the "comprehensive" methodology choice over time

**Status**: Open ongoing. v0.1 chose Google's August 2025 "comprehensive methodology" (Elsworth et al. 2025) as the canonical approach. We should periodically verify that's still the right call.

**Question**: As the LLM impact research field evolves, does Google's comprehensive methodology remain the most defensible single methodology to standardize on — or has a peer-reviewed alternative shifted the consensus?

**Why it matters**: This is the methodological foundation. Switching it later would require recomputing every impact number in the dashboard, retroactively. We should make sure the foundation is still correct each year rather than discovering after years that we anchored on a now-superseded methodology.

**Triggers for action**:

- Anthropic publishes their own methodology (currently unannounced).
- A consensus emerges in academic literature for a non-Google methodology.
- Google publishes a v2 of their methodology that materially shifts the approach.

**Last checked**: Sweep #4, 2026-12-05. Elsworth et al. is still v1 and Google's 2025 per-prompt figure is unrevised; Oviedo et al. and Jegham et al. are unrevised; no vendor published a new per-query methodology; Llopis-Garcia's token-based accounting method is now peer-reviewed and is compatible with the comprehensive boundary. The choice stands.

---

### Cost-side time-anchoring + Cost Methodology audit trail

**Status**: Open. **HARD TRIGGER: must land before the next time Anthropic changes any model's per-token price.**

**Question**: Promote `pricing.toml`'s already-present `valid_from` field to actually drive per-event time-anchored pricing lookup, with a versioned audit trail mirroring the environmental factor file. Today, `PricingFile::lookup(provider, model)` ignores the date and returns whatever single row matches `(provider, model)` — so the current pricing is applied retroactively to every event in history.

**Why it matters**: This is a credibility-of-the-tool issue, not a feature request. The whole environmental side is built on "every number traces to a source" and "factors resolve to the row authoritative at the event's timestamp." The cost side is the headline of the net-value calculation, and it currently has neither property. The asymmetry is documented (in [`docs/cost-methodology.md`](cost-methodology.md) and in the dashboard's "How is this computed?" disclosure), but documentation is a stopgap. The moment Anthropic changes a price, every historical counterfactual silently shifts and a public methodology-forward tool cannot have that happen undisclosed.

**What good answers look like**:

- `PricingFile::lookup(provider, model, as_of_date)` time-anchored against `valid_from` per-event, mirroring `lookup_environmental_factors`.
- `pricing.toml` carries a `file_version` and supports multiple rows per `(provider, model)` keyed by `valid_from` (the schema already has the field; the loader needs to accept multiple rows).
- A parallel **Cost Methodology** section in the dashboard's Methodology page covering: pricing source, refresh cadence, tier assumption, retroactive-pricing fix (this item), subscription pro-rating rule, cache discount math. v0.1.10 ships a short version of this doc; 6b expands it to environmental-page parity.
- An audit trail of past pricing changes (analog to `research-log.md`) so any historical price shift is visible.

**Triggers for action**:

- **Anthropic changes any model's published per-token price.** This is the hard deadline.
- The pricing review checklist (`pricing_review_pending = true` in `pricing.toml`) catches a deferred refresh that would touch historical numbers.

**Starting points**:

- [`crates/tokenscale-core/src/pricing.rs`](../crates/tokenscale-core/src/pricing.rs) — `PricingFile::lookup` is the load-bearing call site. Currently ignores date.
- [`crates/tokenscale-store/src/factors_lookup.rs`](../crates/tokenscale-store/src/factors_lookup.rs) — `lookup_environmental_factors` is the model for what the time-anchored pricing lookup should look like.
- [`crates/tokenscale-store/src/impact_query.rs`](../crates/tokenscale-store/src/impact_query.rs) — the SQL aggregate path uses correlated subqueries on `valid_from` for env factors. Pricing would need an analogous structure.
- Server-side pricing was originally loaded once at startup from the embedded `pricing.toml`. The promotion is: TOML → DB tables (analogous to `env_factors` / `grid_factors`) → per-event lookup at compute time.

#### Effective-date guidance for the v0.1.11 corrections

When time-anchoring is implemented, the rates corrected in v0.1.11 (see [`cost-methodology.md`](cost-methodology.md)'s 2026-05-18 correction log) must be dated to each model's **actual launch date**, NOT the v0.1.11 release date. $5/$25 was the real Anthropic API price for the entire life of Opus 4.6 and 4.7; stamping it `valid_from = "2026-05-18"` would make a future re-derivation conclude those models had no published price before that date — a smaller version of the same seed-value bug v0.1.11 just closed.

Specifically, when 6b lands:

- `claude-opus-4-7`: $5/$25 valid from its actual launch (check Anthropic's release notes — likely early 2026).
- `claude-opus-4-6`: $5/$25 valid from its actual launch (Sep 2025 per the docs Bedrock IDs).
- `claude-haiku-4-5`: $1.00/$5.00 valid from its actual launch (Oct 2025 per the Bedrock ID `claude-haiku-4-5-20251001`).
- `claude-sonnet-4-6`: $3/$15 valid from its actual launch (no rate change, but the row's `valid_from` should match the model's release date for consistency).

This is **the** point where the seed-bug pattern can quietly re-enter the codebase — a contributor who reads 6b's "promote `valid_from` to drive lookup" instruction and stamps every row with today's date would technically pass the gate but would still be undisclosed-retroactively-wrong for any future cross-reference. Do not let that happen.

#### Companion item: pricing-rate-card divergence detection

The hard trigger above ("must land before the next Anthropic price change") is documented but has no detection mechanism. A documented trigger with no detector depends on a human noticing — exactly the failure mode the trigger exists to prevent. Anthropic could change Opus or Sonnet per-token pricing and the historical net-value numbers would drift silently in the gap before the next maintainer-initiated pricing review.

**Self-enforcing fix**: a CI check (nightly cron, not user-startup) that compares the rates in `pricing.toml` against Anthropic's published rate card and warns on divergence. Converts "hope someone notices" into a GitHub Actions alarm. This item is independently useful even before the time-anchoring fix lands: if 6b takes time to design and ship, the detector at least tells the maintainer the *moment* historical numbers go stale.

**Implementation sketch**:

- Nightly GH Action that fetches Anthropic's published rate card (e.g. parse `https://docs.anthropic.com/...` pricing page, or a stable JSON endpoint if one exists). Failure modes: page restructuring, network errors, parse mismatches — the action should fail open (warn, don't block) on parse uncertainty.
- Compare each `input_usd_per_mtok` / `output_usd_per_mtok` / `cache_*_usd_per_mtok` in `pricing.toml` against the parsed rate card.
- On divergence: open a GitHub Issue tagged `pricing-divergence` with the affected models + before/after rates, ping the maintainer, and (optionally) bump `[pricing] file_status` from `production` to `review_pending` so the dashboard's banner surfaces it to users.
- Fallback if Anthropic's pricing page is too brittle to scrape reliably: a hand-maintained `pricing-rate-card.snapshot.json` committed to the repo, with a nightly check that the snapshot timestamp is < 90 days old AND a per-quarter prompt to re-verify against the live page. Less automated but more robust.
- **NOT user-startup**: every user start should NOT hit Anthropic's web property. The dashboard is local-first; networked checks at startup would violate that and add a privacy surface. Keep detection on the CI side, propagate via release tagging or a banner refresh.

**Why file together with the time-anchoring fix**: the detector is the trigger; the fix is the resolution. Wiring them in one item (or as siblings) ensures the implementer doesn't ship one without the other and rebuild the same gap a year later.

**Triggers for action**:

- Same as parent (next Anthropic price change), but with this companion landed, the maintainer doesn't have to notice — the CI does.

**Starting points**:

- `.github/workflows/` — the amend-formula workflow in the homebrew-tokenscale tap is a working precedent for "GH Action that compares one source-of-truth file against another and surfaces drift."
- [`pricing.toml`](../pricing.toml) — the file the detector compares against. Already has `valid_from` / `accessed_at` / `file_status` plumbing that the detector can update.

---

### Amortized model-training cost (energy / CO₂e / water) per served token

**Status**: Open — aspirational. The dashboard today only reports **inference-side** impact. A model's training run consumed energy, CO₂e, and water that is logically attributable to every token the model serves over its lifetime; including it would make tokenscale's lifecycle picture complete.

**Question**: Can we add a per-token *amortized training cost* (energy / CO₂e / water) that, when added to the per-token inference cost, gives a full-lifecycle impact figure? As global usage of a model grows, the per-token amortized share naturally drops.

**Why it matters**: Inference-only numbers systematically *under-state* a model's full environmental footprint. Frontier-class models have non-trivial training footprints (BLOOM-176B: ~25 tCO₂e training-run, ~50 tCO₂e full-envelope per Luccioni 2022); ignoring them means the dashboard tells only part of the story. The amortization framing is academic-consensus (Strubell 2019, Patterson 2021, Luccioni 2022).

**What good answers look like**:

- A `[providers.<p>.models.<m>.training]` block in `environmental-factors.toml` carrying `training_energy_kwh`, `training_co2e_kg`, `training_water_l`, `cumulative_tokens_served` (as of a `valid_at` date), and a `training_amortization_confidence` tag.
- A computed per-token amortization (`training_*` / `cumulative_tokens_served`) summed with the existing inference per-token factors when an "Include amortized training cost" toggle is on.
- Honest acknowledgment of three load-bearing data gaps: **(a)** Anthropic has not published Claude training compute — confidence on third-party FLOPs estimates will be `low_speculative` and uncertainty bands will be wide (±100% is realistic); **(b)** `cumulative_tokens_served` is unpublished by every provider — we will have to Fermi-estimate from subscriber counts × usage assumptions; **(c)** the numerator question — what counts in "training cost"? Conventional definition is the final successful run; honest definition is +failed runs +data prep +embodied GPU carbon, which is ~3–5× larger per Luccioni 2022's BLOOM-2 envelope analysis. We should pick a position and label it explicitly.

**Triggers for action**:

- Anthropic publishes Claude training compute or LCA numbers.
- A reliable third-party estimate of Claude training compute lands (peer-reviewed or audited).
- The aggregate amortized envelope across the frontier-model field becomes well-enough characterized that the headline number isn't dominated by guesswork.

**Starting points**:

- [Strubell et al., "Energy and Policy Considerations for Deep Learning in NLP"](https://aclanthology.org/P19-1355/) — original amortization framing.
- [Patterson et al., "Carbon Emissions and Large Neural Network Training"](https://arxiv.org/abs/2104.10350) — Google's methodology, includes amortization formulas.
- [Luccioni et al., "Estimating the Carbon Footprint of BLOOM"](https://arxiv.org/abs/2211.02001) — full lifecycle including failed runs and embodied carbon. BLOOM-2 envelope analysis is the gold standard reference.
- Hugging Face's `codecarbon` and the AI Energy Score initiative for open-model training-cost estimates.

---

### Bands for same-price successors (Opus 5.6, Sonnet 5.6)

**Status**: Open, raised 2026-12-22 by the Opus 5.6 and Sonnet 5.6 additions (`docs/roadmap-model-additions-5-6.md`, D3).

**Question**: When a model launches at its predecessor's price with no compute statement, its row is held flat and keeps the predecessor's uncertainty band. Opus 5.6 now stands two proxy steps from Opus 5, and Sonnet 5.6 two from Sonnet 5, with no measurement anywhere in the 5 generation. Should each further proxy step widen the band, and by how much?

**Why it matters**: A band that does not grow with distance from the last anchor understates what we do not know. A rule that widens it without evidence is arbitrary in the other direction.

**What good answers look like**: a measurement of any 5.x model, which would replace the question; failing that, evidence from earlier generations of how far same-price successors moved in measured energy per token.

---

## Resolved

(Move entries here when they're answered in `research-log.md`.)

### Prompt-length-tiered pricing (Haiku 5.5)

**Status**: Resolved by v0.1.32, 2026-12-12 (D18). Filed 2026-10-07; implementation tracked as Issue #11.

**Question**: How should tokenscale represent and apply per-request price tiers keyed on prompt length, now that Claude Haiku 5.5 charges 5x more for prompts over 100,000 tokens?

**Why it matters**: the pricing schema has one rate per (provider, model, valid_from). v0.1.23 ships the under-100k tier only, so long-context Haiku 5.5 requests are underpriced 5x. We already record per-event input and cache token counts, so the tier is computable; the open questions are representation (second rate set on the row vs a tier table) and whether Anthropic's threshold counts cached tokens as part of the prompt.

**Decision**: D18 (`roadmap-usage-schema-cost-energy.md`, signed off 2026-12-12): a time-anchored `prompt_tier` modifier row, not a second rate set. The pricing page settles the threshold question: the prompt "counts all of its input tokens, including cache reads and cache writes", and a request over it "pays the higher prices even when part of its prompt is a cache hit". Shipped in v0.1.32: a `prompt_tier = "over_100k"` modifier on `claude-haiku-5-5` from its launch, 2026-10-07, at 5x on every category, sourced to the launch post's "prompts up to / over 100k" price column. On the maintainer's database it moved 21 requests from $0.10 to $0.50.
---

### Jegham et al. live dashboard: post-Feb-2025 Claude entries

**Status**: Resolved by Sweep #4, 2026-12-05. See [research-log.md](research-log.md).

**Resolution**: Yes. The dashboard and its data repository carry Claude 4 Opus, 4.1 Opus, 4 Sonnet, 4.5 Sonnet and 4.5 Haiku. Nothing newer: no Opus 4.5 or later, no Sonnet 4.6, no 5-generation model. The repository's last automated data commit is 2026-07-07; the paper is still v6. Ratios between the newer models swing widely from one daily snapshot to the next, so they are not imported as structure. The one stable signal, that Opus 4 and 4.1 sit at about 0.9x to 2.0x a Sonnet-class model and not at the 5.85x the file carried, was adopted as D-R7 (signed off and applied 2026-12-05).

**Remaining**: none for the dashboard. The same lead author's successor work is tracked under "CLEER dataset" above.

### Anthropic tokenizer-change inflation factor verification

**Status**: Resolved by Sweep #4, 2026-12-05 (primary source found). The value change, 1.175 to 1.30, was signed off as D-R2 and applied 2026-12-05. See [research-log.md](research-log.md).

**Resolution**: The 1.0 to 1.35 range is Anthropic's own (Opus 4.7 launch post, 2026-04-16), not Caylent's; the Caylent post contains no range and no measurement. Anthropic's current documentation gives a central value: "approximately 30% more tokens for the same text," for Claude 4.7 and later models and Claude Mythos Preview. An independent measurement on Claude Code content found a weighted 1.325x. The file's 1.175 is the midpoint of a range Anthropic never offered as a central value; D-R2 proposes 1.30. The field is not read by any code path today.

**Remaining**: per-language variation is real and unmodeled. Measured ratios are about 1.0 for Chinese and Japanese, about 1.35 for Spanish, 1.2 to 1.4 for English prose, and 1.1 for dense JSON. One factor per model cannot represent that; revisit if per-task comparisons across model generations are ever surfaced.

### Grid-factor uncertainty bands (CO₂e portion)

**Status**: Partially resolved by Sweep #1, 2026-05-12. See [research-log.md](research-log.md).

**Resolution**: Per-subregion `co2e_uncertainty_range_pct` bands now ship in `environmental-factors.toml` v0.2, derived from year-over-year variance across eGRID 2019 / 2020 / 2022 / 2023 plus a buffer for the subregion-to-datacenter mix gap:
- SRVC: ±15% · RFCW: ±20% · NWPP: ±20% · CAMX: ±20%

`water_uncertainty_range_pct = 50` applied across all AWS regions, reflecting the global-to-regional WUE application gap (AWS publishes no per-region WUE).

**Remaining**: Combining model + grid uncertainty into the dashboard's headline `± X%` cell badge is a deliberate v0.3 follow-on — kept separate in v0.2 so users can see the decomposition before we collapse it. Per-region WUE values from AWS would let us tighten the water band; tracked separately.

### Indirect water (power-plant cooling) methodology

**Status**: Resolved by Sweep #2, 2026-05-15. See [research-log.md](research-log.md).

**Resolution**: Per-subregion `indirect_water_l_per_kwh` ships in `environmental-factors.toml` v0.3:
- SRVC: 2.39 L/kWh ±35% (Ren et al. 2024 VA direct quote)
- RFCW: 1.85 L/kWh ±35% (eGRID×Macknick computed)
- NWPP: 9.50 L/kWh ±60% (Ren et al. 2024 WA direct quote, hydro-dominated)
- CAMX: 3.20 L/kWh ±50% (eGRID×Macknick computed)

Dashboard adds a "Include indirect water" toggle on the Water KPI. When enabled, displayed water = direct + indirect with quadrature-of-sum uncertainty; tooltip shows the breakdown.

**Remaining**: Hydro attribution methodology is contested (Macknick uses 100% reservoir-evaporation attribution to power generation; literature gives 5×–10× range). Currently using Macknick as-published with widened bands for hydro-heavy regions. A future sweep could refine the hydro coefficient or split reservoir vs run-of-river.
