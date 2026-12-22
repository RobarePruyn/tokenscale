# tokenscale — Research Log

This log is the audit trail for every research run that produces or updates the factor model. Each entry captures the question being investigated, the sources consulted, what was found, and what was committed to `environmental-factors.toml`.

Newest entries appear at the top.

---

## 2026-12-22: model additions, Claude Opus 5.6 and Claude Sonnet 5.6

### Question

Anthropic launched Opus 5.6 and Sonnet 5.6 on 2026-12-21. Neither is in the maintainer's usage yet. What energy values should their rows carry?

### Methodology

Pricing-proxy conventions of this file, applied from the nearest sibling. Inputs, all read 2026-12-22: the launch post (sources A.6), the API release notes entry of December 21, 2026, the pricing page, the models overview and the model-deprecations page. No search for third-party measurements was run in this pass: the models are one day old, and Sweep #4 (2026-12-05) found no measurement of any 5-generation model.

### Findings and values

- Opus 5.6: same 4 / 20 rate card as Opus 5.5 ("available at the same price"). The post makes no statement about compute to serve, unlike the Opus 5.5 post. Held flat at 288 / 1,440 Wh per MTok (in/out), band 45.
- Sonnet 5.6: same 2 / 10 as Sonnet 5.5 ("priced the same per token"). Held flat at 195 / 965, band 40.
- The post's cost claims are per task: Opus 5.6 "at a similar or lower cost per task", Sonnet 5.6 "around 10% more at default levels in Claude Code". Those follow from tokens used per task, which each event's token counts already carry. They are not per-token energy signals and were not applied.
- Nothing read says the tokenizer changed; the inflation factor of 1.30 is carried over.
- Not read verbatim: the last quarter of the launch post (its Availability section), cut off by the fetch.

### What changed in `environmental-factors.toml`

file_version 0.9.1 to 0.10: two new rows as above. No existing value changed.

### Carry-forward

- Both rows now stand on a chain of price proxies from Opus 5 and Sonnet 5 with no fresh anchor. Whether a same-price successor should carry a wider band than its predecessor is an open question in `docs/request-for-research.md`, for the next quarterly sweep.
- First measurement of any 5.x model: revisit these with the rest of the generation.

---

## 2026-12-12: factor file 0.9.1, comment only

Not a sweep. An outside review (2026-12-11) found the `[defaults]` key `output_to_input_energy_ratio = 4` at odds with this log's "5x" for the file (Sweep #4, finding 4). No code reads the key; the rows carry their own ratios (5.0x Opus and Fable, 4.95x Sonnet, 4.71x Haiku 4.5 and 5.5). The comment now says so. No value changed. Recorded as A10 in `docs/roadmap-usage-schema-cost-energy.md`, which also records D-R11 to D-R17 (energy-model structure), signed off 2026-12-12.

---

## 2026-12-05: Sweep #4, quarterly review (measurements, serving mix, eGRID, disclosures, tokenizer, literature)

Status: research complete. The maintainer signed off D-R2 to D-R10 on 2026-12-05, all as recommended, and they were applied the same day: `environmental-factors.toml` 0.8 to 0.9, `pricing.toml` 1.5 to 1.6. Released in v0.1.27. The heading uses a colon where earlier entries used a dash, per the house rule on dashes.

### Question

Seven questions, from `request-for-research.md` and the Sweep #3 carry-forward:

1. Does any first-party or third-party energy measurement exist for a Claude 4.x or 5-generation model?
2. Does the Jegham et al. live dashboard carry Claude entries newer than February 2025?
3. What is the Claude serving mix across AWS, Google TPU and xAI Colossus, and how should grid and PUE factors be apportioned?
4. Has EPA published eGRID2024?
5. Have AWS, Google or Anthropic published updated PUE, WUE or carbon figures?
6. Is there a primary source for the Opus 4.7 tokenizer inflation factor?
7. Anything else material in the LLM-impact literature since 2026-08-25?

### Methodology

Seven research runners, one per question, each required to return URL, access date and verbatim figure for every claim. Every figure this entry relies on was then re-read from its primary source by the sweep owner (direct fetch of the page or file, or a browser session where the host refuses plain fetches: SEC EDGAR and the Power BI dashboard). Items a runner reported that were not independently opened are listed separately at the end of Findings and are not used for any proposal. Effect sizes were computed against the maintainer's usage database, opened read-only, using file version 0.8.

Baseline for effect sizes (IT energy before PUE, file version 0.8): last 90 days (2026-09-06 on) 1,933 kWh; all time 3,257 kWh. Share by token type, last 90 days: cache reads 59.4 percent, 1-hour cache writes 23.1, output 8.8, 5-minute cache writes 8.7, uncached input under 0.1. Fable 5.1 and 5.2 are 70 percent of the 90-day total, Opus 5.5 is 22 percent, Opus 5 is 7 percent, Haiku 5.5 is 0.01 percent.

### Source corpus (this cycle)

All accessed 2026-12-05. Full citations in docs/sources.md at the anchors given.

- Anthropic final prospectus, Form 424B4, filed 2026-11-19 (A.5).
- Anthropic launch posts for Opus 5.5 (2026-09-22), Haiku 5.5 (2026-10-07), Fable 5.2 and Mythos 5.2 (2026-11-09) (A.6).
- Anthropic compute announcements: Amazon (2026-04-20), Google and Broadcom (2026-04-06), SpaceX (2026-05-06), Series H (2026-05-28) (A.7).
- Anthropic tokenizer statements: Opus 4.7 launch post, pricing page, token-counting page, Opus 5.5 and Haiku 5.5 migration guides (A.8).
- Anthropic voluntary-commitments page, "Last updated July 23, 2026" (A.4, re-verified as A.9).
- SpaceX Form S-1/A no. 2 (D.6).
- AWS per-region PUE and WUE page and its downloadable figures file (D.5, re-verified); Google data center efficiency page (D.7); Elsworth et al. arXiv:2508.15734 (B.1.1, still v1).
- EPA eGRID data page, summary tables rev2 PDF, known-issues page (E.1, E.2.1, E.4).
- Jegham et al. arXiv:2505.09598 (still v6), its Power BI dashboard and its data repository (C.1.2).
- CLEER technical report and dataset, Sustainable AI Group, 2026-09-29 (C.10).
- Vartziotis et al. arXiv:2611.20873 (C.7); Pizzini Cavagna et al. arXiv:2611.03330 (C.8); Cho et al. arXiv:2605.27787 v2, EMNLP 2026 (C.9); Llopis-Garcia arXiv:2606.10660 v4, now published (C.5, updated); Masanet arXiv:2610.04735 (F.5.4).
- Claude Code Camp tokenizer measurement, 2026-04-16 (G.7).

### Findings

**Q1. Claude 4.x and 5-generation measurements: none exists.** No first-party or third-party measurement of any Claude 4.x or 5.x model was found. What is new:

1. Anthropic's prospectus contains no energy or emissions data. In the full text, "emission", "greenhouse", "Scope 1", "gigawatt", "renewable", "PUE" and "per query" each occur zero times.
2. Opus 5.5 now has a first-party compute statement. The launch post says: "Opus 5.5 requires less compute to serve than Opus 5, and its pricing reflects that," with the per-token price "20% less than Opus 5." The 2026-10-07 entry applied 0.8x from the price cut; this sentence is the first-party support for reading that cut as a compute signal. The same post confirms the 40 percent figure is per task ("costs less per token than Opus 5 and uses fewer tokens per task, which nets out to a 40% drop in costs").
3. Fable 5.2 has no equivalent statement. The first-party post (not indexed when the v0.8 row was written) says the models "generate outputs up to 30% faster than Claude Fable 5.1 and Claude Mythos 5.1, and they're available at a lower price." Speed and price only, so the held-flat decision stands, now on a first-party citation.
4. Haiku 5.5 has no compute statement either. The post says "On average, it now costs around 75% less to run," and its footnote defines that as price and tokens per task. Held flat stands. On the maintainer's usage the row carries 0.01 percent of energy, so the decision the 2026-10-07 entry named as most likely to need revision is also the one with the least effect.
5. A new third-party dataset, CLEER (Jegham, Koh, Gamazaychikov, Luccioni; Sustainable AI Group; 2026-09-29), publishes per-session energy estimates for 15 Claude models from Opus 3 to Fable 5 and Opus 5. These are proxy estimates (open models measured on GPUs, closed models projected from them), not measurements, and the dataset states "Per-token energy intensities are not published." It has no rows for Opus 5.5, Sonnet 5.5, Haiku 5.5, Fable 5.1, Fable 5.2 or any Mythos model; releases are quarterly and the next is named 1226. The data licence is CC BY-NC 4.0 and the dashboard terms prohibit using the data to "train, benchmark, or validate a competing energy-estimation methodology or dataset without written permission." For that reason no CLEER figure is reproduced in this repository and none is proposed for the factor file; see D-R6.

**Q2. Jegham dashboard: yes, but stale and not usable as structure.** The dashboard and its data repository carry Claude 4 Opus, 4.1 Opus, 4 Sonnet, 4.5 Sonnet and 4.5 Haiku. Nothing newer: no Opus 4.5 or later, no Sonnet 4.6, no 5-generation model. The paper is still v6. The repository's last automated data commit is 2026-07-07, and the dashboard's "Last Refresh" stamp is a page clock, not a data date. Two things make the post-February-2025 entries unsuitable for the Sweep #3 treatment (import ratios against a pin):

1. Same-day ratios between the newer models are unstable. Haiku 4.5 against Sonnet 4.5, medium prompt, is 1.05 on 2025-11-15, 0.59 on 2026-01-15 and 0.81 on 2026-07-07 (repository snapshots of those dates). The estimates are latency-driven and every Claude model is assigned the same hardware class ("Large").
2. One signal is stable across all three snapshots: Opus 4 and Opus 4.1 sit at about 0.9x to 2.0x a Sonnet-class model (4 Sonnet, 4.5 Sonnet or 3.7 Sonnet, same day, all three prompt sizes; 27 of the 33 comparisons fall between 1.2x and 1.9x), never near the 5.85x the file carries (1,170 against 200 Wh/MTok input). See D-R7.

**Q3. Serving mix: still no traffic split, but the AWS-only assumption is now contradicted by primary sources.**

1. Anthropic describes compute as one pool: "The fungible pool can support all workloads dynamically, including research, model development, serving customers, and internal usage of Claude," and "We train and serve Claude natively across four major chip families (AWS Trainium, Google TPUs, NVIDIA GPUs, and AMD GPUs)" (prospectus).
2. The SpaceX arrangement is confirmed and large. Anthropic, 2026-05-06: "We've signed an agreement with SpaceX to use all of the compute capacity at their Colossus 1 data center," giving "more than 300 megawatts of new capacity (over 220,000 NVIDIA GPUs) within the month," and "This additional capacity will directly improve capacity for Claude Pro and Claude Max subscribers." The prospectus: "we agreed to spend an aggregate of up to $120.5 billion over terms extending into 2029, consisting of approximately $3.1 billion in the aggregate per month once all capacity has been delivered, which we expect in December 2026." For scale, the prospectus reports cost of revenue of $4,812 million and research and development of $19,240 million for the nine months ended 2026-09-30.
3. Colossus power is gas-heavy by the operator's own description. SpaceX S-1/A: "COLOSSUS II is capable of operating entirely by our self-built behind-the-meter gigawatt-scale natural gas power plant," and "At COLOSSUS, our grid power capabilities are designed to purchase power from the grid as available, and to rely on our behind-the-meter, self-generated power and Megapack installations when grid power is curtailed." Colossus is in Memphis, Tennessee, which is eGRID subregion SRTV: 903.3 lb/MWh, against 596.3 for SRVC (us-east-1). No PUE or WUE is published for either site.
4. AWS remains the stated primary: "We continue to choose AWS as our primary training and cloud provider for mission-critical workloads" (2026-04-20), with "over one million Trainium2 chips to train and serve Claude."
5. The Google capacity is later than the file's caveat says. Anthropic, 2026-04-06: "multiple gigawatts of next-generation TPU capacity that we expect to come online starting in 2027." The prospectus says of the Broadcom TPU leases: "a portion of which began to come online in 2026, with additional capacity expected to come online starting in 2027." The file's "more than a gigawatt online during 2026" needs rewording.
6. First-party API routing is not tied to a provider. The data-residency documentation says of the default: "Inference may run in any available geography for optimal performance and availability."
7. Anthropic's own planned sites add another gas exposure: "certain of our planned data center facilities rely on dedicated on-site natural gas-fired generation" (prospectus).

Direction of the error is therefore known (the file understates CO2e for any share served from Memphis) and its size is not. Illustration only: a 30 percent share served on the SRTV grid average, the rest on us-east-1, raises CO2e per kWh from 0.270 to 0.312, which is 16 percent. Behind-the-meter gas would be higher than the grid average; no sourced figure is adopted here.

**Q4. eGRID2024: not released.** EPA's data page (last updated 2026-11-24) is headed "eGRID with 2023 Data" and states: "No further information is available regarding EPA's publication of further eGRID iterations." Every grid value in the file was re-read from the rev2 summary tables and matches. Correction to our own record: eGRID2023 was released 1/15/2025, with Revision 2 on 6/12/2025; the 2025-09-29 date in docs/sources.md E.2.1, in the 2026-04-28 entry below, and in the factor file's grid header is wrong. No value is affected.

**Q5. Vendor disclosures: no carried value has changed.** AWS global and per-region PUE and WUE for data years 2024 and 2025 match the file exactly; 2025 is still the latest year. Google: "In 2025, the average annual power usage effectiveness for our global fleet of data centers was 1.09." Elsworth et al. is still v1. Anthropic publishes no PUE, WUE, carbon or per-query figure. One addition: the AWS figures file carries per-region PUE for 2022 and 2023 (2023: N. Virginia 1.15, Ohio 1.12, Oregon 1.13) and a 2023 global WUE of 0.18, which the file's 2023 rows record as "NOT disclosed". See D-R8.

**Q6. Tokenizer: primary source found; the file's attribution is wrong and its value is low.**

1. The range is Anthropic's. The Opus 4.7 launch post says the same input can map to more tokens, roughly 1.0 to 1.35 times "depending on the content type".
2. The Caylent post the file credits contains no range and no measurement.
3. Anthropic's current central statement is 30 percent. Pricing page: "This tokenizer produces approximately 30% more tokens for the same text," applying to "Claude 4.7 and later models and Claude Mythos Preview"; "Claude Sonnet 4.6 and earlier models use the previous tokenizer."
4. An independent measurement on Claude Code content agrees: weighted 1.325x across seven real samples through the token-counting endpoint (8,254 to 10,937 tokens); English prose alone 1.20, dense JSON 1.13, Chinese and Japanese 1.01.
5. The field `tokenizer_token_count_inflation_factor` is not read anywhere in the code, so no reported number depends on it today.

**Q7. Literature: the material new work is on cached context.**

1. Vartziotis et al. (arXiv:2611.20873, preprint) analyze a Claude Code trace of nearly one billion tokens and find "94.8% of all API-reported tokens are cached-context reads" (rendered from the paper's markup) and "For every generated token, approximately 260 cached tokens are read." Their cache-aware analytical estimator gives "approximately 250 kWh for the workload, compared with approximately 10 kWh from the output-based estimator EcoLogits," with the caveat "Neither estimator has been validated on long cached contexts." For a typical request they put the cached tokens at 3.7 Wh of attention reads against 9.3 Wh if processed as fresh input, a ratio of 0.40.
2. Pizzini Cavagna et al. (arXiv:2611.03330, under review) fit a model to measured H100 traces: "prefix caching removes most of the prefill cost (−93%), but not KV-cache cost, so even a cached agentic request costs 4.8× more." In their agentic scenario each additional output token costs 11.8x what it costs at chat length.
3. Cho et al. (arXiv:2605.27787 v2, EMNLP 2026) is the only measured split found. Regression coefficients in mJ per token (uncached input, cached input, output): 30.50, 1.36, 967 on one configuration; 6.43, 0.54, 660 on a second; 33.97, 2.04, 3,512 on a third. Cached input is therefore 0.045x to 0.084x of uncached input; output is 32x to 103x of uncached input. Single GPU, low concurrency, open models, GPU energy only.
4. Reading these against the file: the file's cache-read ratio (0.1x input) sits inside the evidence range of 0.045x (measured, small scale) to 0.40x (analytical, unvalidated). The file's output-to-input ratio (5x) is far below every low-batch measurement, but uncached input is under 0.1 percent of the maintainer's energy, so that ratio barely matters here. What does matter is that 91 percent of the maintainer's reported energy rests on cache-read and cache-write ratios that follow pricing. The 1-hour cache-write ratio (2.0x input) has no support in any source: the papers that model cache writes treat them as prefill plus a KV write, with retention excluded. See D-R3 and D-R4.
5. Llopis-Garcia is now peer-reviewed (Sustainable Production and Consumption 70 (2026) 320-347). The spend-based overstatement figure changed from "10-40x" in v1 to "1.7 to 12.3 times" in v4.
6. Masanet (arXiv:2610.04735) quantifies the hydro attribution problem the file flags: a hydropower factor from gross evaporation fully allocated to power is "84 liters/kWh", against "4.32 liters/kWh" for net evaporation with equal allocation, and 85 percent of reviewed studies do not disclose their basis. The file discloses its basis (Macknick, full allocation) and widens the band; no change proposed, and the best-practice wording is worth adopting in docs/methodology.md.
7. Methodology standing: Elsworth et al. unrevised, Oviedo et al. unrevised and uncontested, Jegham et al. unrevised. No vendor published a new per-query figure. The comprehensive methodology remains the right canonical choice this cycle.

**Reported by runners, not independently opened, not used for any proposal:** Ruf and Detyniecki arXiv:2610.19819 (HotCarbon 2026; output-to-input energy ratio); Horswill et al. arXiv:2609.33965 (Greenpixie methodology); Davis et al., Environmental Research Communications 8(11) 115032 (water-use reporting standard); Manya et al. arXiv:2608.12350 (latency-based, Opus 4.7 and Haiku 4.5); Artificial Analysis output-speed pages for Haiku 5.5 and Opus 5.5; third-party reports that EPA has paused eGRID (Union of Concerned Scientists, 2026-08-03; Climate Action Reserve memo, 2026-05-14) and an unofficial eGRID2024 rebuilt from EPA's public code (Cornerstone Sustainability Data Initiative, 2026-03-17); Google 2026 Environmental Report; Amazon 2025 Sustainability Report; Epoch AI and Measured AI capacity estimates for Anthropic-linked sites.

### Decisions (signed off 2026-12-05, all as recommended)

Sign-off: the maintainer approved D-R2 through D-R10 as recommended on 2026-12-05. The options are kept below as they were proposed, for the record. Numbering continues from D-R1 (Sweep #3). Effects are on the maintainer's reported IT energy unless stated; CO2e and water move in proportion.

**D-R2. Tokenizer inflation factor.** Options: (A) keep 1.175 and correct the citation only; (B) 1.30, Anthropic's stated central value; (C) 1.325, the measured value for Claude Code content (seven samples, secondary). Recommendation: B, citing the pricing page as primary and the launch post for the 1.0 to 1.35 range, on every row from Opus 4.7 on. ESTIMATE retained: Anthropic gives no method. Effect: none on any reported number; the field is unused in code.

**D-R3. Energy of 1-hour cache writes.** Today `wh_per_mtok_cache_write_1h` is 2.0x input and `wh_per_mtok_cache_write_5m` is 1.25x input, copied from the price multipliers. The price difference pays for retention time; the compute to write a prefix is the same for either lifetime. Options: (A) keep 2.0x; (B) set the 1-hour value equal to the 5-minute value, 1.25x input; (C) set both to 1.0x input. Recommendation: B, applied in place to every Anthropic row with caching (the Sweep #3 precedent for in-place revision). ESTIMATE: derivation from first principles, no measurement of write cost exists; bands unchanged. Effect: last 90 days minus 8.7 percent (167 kWh of 1,933); all time minus 9.1 percent (296 kWh of 3,257). Option C would be minus 13.3 percent on the 90-day window.

**D-R4. Energy of cache reads.** Options: (A) keep 0.1x input, record the evidence range (0.045x measured at small scale to 0.40x analytical) in the file header and docs/methodology.md, and state that the per-row band does not cover it; (B) 0.05x following Cho et al., minus 30 percent on the 90-day window; (C) move toward the analytical models, plus 59 percent at 0.2x and plus 178 percent at 0.4x. Recommendation: A. The one measurement supports a value at or below 0.1x, the two models argue for more, and neither is production scale. Sub-option A2, not recommended yet: raise `uncertainty_range_pct` on cache-dominated rows above 60. The schema has one band per row, not per token type; filed as a new question.

**D-R5. Serving mix.** Options: (A) keep AWS-only and rewrite the caveat with the primary facts above; (B) A, plus add a reference grid row for the Memphis grid (SRTV, 903.3 lb/MWh, 0.410 kg/kWh, PUE and water null as on the existing CAMX reference row) so a user can select it and the Sources panel can show the comparison; (C) introduce a blended default with assumed provider shares. Recommendation: B. No traffic split exists, so any blend would be invented, but the Colossus arrangement, its tie to Pro and Max subscriber capacity, and its power supply are all primary-sourced and should be visible. Effect: none on default numbers. Documented sensitivity: plus 16 percent CO2e at a 30 percent SRTV share.

**D-R6. CLEER dataset.** Options: (A) record its existence, coverage, method and licence only, reproduce no figure, propose nothing from it; (B) A, and request written permission from Sustainable AI Group to use model-to-model ratios, then revisit when the 1226 release lands; (C) import ratios now under a non-commercial reading of the licence. Recommendation: B. Whether this project counts as non-commercial is the maintainer's call, and the dashboard terms separately restrict validating another methodology. A private comparison was made for the maintainer during this sweep and is deliberately not recorded here.

**D-R7. Opus 4, Opus 4.1 and Opus 3 rows.** The file sets these to 3x the Opus 4.5 anchor (1,170 / 5,850 Wh/MTok) because they were priced 3x. Jegham repository snapshots on three dates put Opus 4 and 4.1 at about 0.9x to 2.0x a Sonnet-class model, which on the file's Sonnet level (200 / 990) is 180 to 400 input and 890 to 1,980 output. Options: (A) keep; (B) set Opus 4 and Opus 4.1 to the Opus 4.5 anchor, 390 / 1,950, the top of that range, band 50; set Opus 3 to 600 / 2,970 (3.0x the 3.7 Sonnet pin, from the 2025-11-15 snapshot's 2.6x to 3.2x), band 60. Recommendation: B. ESTIMATE, same reasoning as Sweep #3: the absolute scale of the source is disputed, its ratios are imported against the file's level. Effect on the maintainer: none (no events on these models). For any user with 2025 Opus usage: minus 67 percent on Opus 4 and 4.1, minus 49 percent on Opus 3.

Two notes added when D-R7 was applied. First, a correction: the range as first proposed read 1.05x to 2.0x, which left out the lowest short-prompt comparisons (0.89x and 0.93x against 4 Sonnet on 2025-11-15). The corrected range is wider at the bottom, so the adopted value, already the top of the range, is more likely high than low; the recommendation does not change. Second, terms: the repository README limits the dataset to research and informational use and requires written permission for commercial use, redistribution or inclusion in commercial products or services (`sources.md` C.1.2). D-R7 uses the snapshots as evidence for a ratio and sets values that are the file's own anchors (the Opus 4.5 row, and a multiple of the 3.7 Sonnet pin); no repository figure enters the factor file. Whether that use sits inside the terms is the maintainer's call. Raised at application; the maintainer confirmed the same day (2026-12-05) that tokenscale is free, not a commercial product and exists for research purposes, so the use stands.

**D-R8. AWS 2023 grid rows.** Options: (A) leave the 2023-01-01 rows on the 2024 global figures; (B) use the disclosed 2023 values: PUE 1.12 for Ohio and 1.13 for Oregon (N. Virginia stays 1.15), and the 2023 global WUE of 0.18 in place of 0.15 on all three. Recommendation: B. Primary, already in hand. Effect on the maintainer: none (earliest event 2026-04). For 2023 events: facility energy and CO2e minus 2.6 percent in Ohio and minus 1.7 percent in Oregon; on-site water plus 20 percent.

**D-R9. Note and citation corrections with no numeric effect.** (a) Opus 5.5 note: add the first-party "requires less compute to serve" sentence. (b) Fable 5.2 and Mythos 5.2 notes: replace "per press" with the first-party post; same for `launch_date_source` on the two rows in `pricing.toml`. (c) Anthropic provider caveat: reword the Google timing and add the SpaceX facts. (d) Grid header: correct the eGRID2023 release date. (e) Opus 4.7 note: credit the tokenizer range to Anthropic, not Caylent. Recommendation: adopt all five.

**D-R10. Unofficial eGRID2024.** Options: (A) stay on eGRID2023 until EPA publishes; (B) adopt the third-party rebuild. Recommendation: A. The rebuild has not been reviewed by EPA and was not independently verified in this sweep; the reported average change (about 3 percent) is inside every CO2e band the file carries. Revisit if EPA formally discontinues the dataset.

No change is proposed for Haiku 5.5, Sonnet 5 and 5.5, Opus 4.5 through Opus 5, or the Fable and Mythos energy values.

### What changed in `environmental-factors.toml`

Applied 2026-12-05 after sign-off. File version 0.8 to 0.9.

- D-R3: `wh_per_mtok_cache_write_1h` set equal to `wh_per_mtok_cache_write_5m` on all 28 Anthropic rows that carry cache values (25 moved; the three D-R7 rows were set directly). Measured on the same data before and after, the maintainer's IT energy goes from 1,937.7 to 1,769.9 kWh over the last 90 days (minus 8.7 percent) and from 3,262.2 to 2,965.8 kWh all time (minus 9.1 percent).
- D-R7: Opus 4 and Opus 4.1 to 390 / 1,950 Wh/MTok (cache read 39, writes 488), band 45 to 50. Opus 3 to 600 / 2,970 (cache read 60, writes 750), band stays 60. Notes rewritten with the derivation.
- D-R2: `tokenizer_token_count_inflation_factor` 1.175 to 1.30 on the 14 rows from Opus 4.7 on, with the source stated in the Anthropic header comment.
- D-R8: 2023-01-01 grid rows. PUE 1.15 to 1.12 (Ohio) and 1.15 to 1.13 (Oregon); N. Virginia stays 1.15 and now cites the regional figure. On-site WUE 0.15 to 0.18 on all three. Source URLs moved to the current AWS page.
- D-R5: serving-mix caveat on the Anthropic provider block rewritten from the primary sources above. New grid row `reference-srtv` (SRTV, 903.3 lb/MWh, 0.410 kg/kWh; PUE and water unset). Its CO2e band is 15, derived as in Sweep #1 from eGRID 2019, 2020, 2022 and 2023 (955.6, 839.2, 938.6, 903.3 lb/MWh; range 12.8 percent of the mean, standard deviation 4.9 percent), rounded up. The band covers the grid's year-to-year variation only, not the gap between the grid mix and a site that can run on its own gas plant.
- D-R4: no value change. The Anthropic header comment now states the cache conventions, the evidence range for cache reads (0.045x to 0.40x of input) and that the per-row band does not cover it. `docs/methodology.md` says the same.
- D-R9: (a) Opus 5.5 note now quotes the launch post. The earlier note's quotation ("costs 40% less to run than Opus 5") is not the post's wording and its reading of the 40 percent figure as including the cache-read cut was wrong: the post attributes it to a lower per-token price and fewer tokens per task. The applied step (0.8x, the per-token price move) is unchanged. (b) Fable 5.2 and Mythos 5.2 notes cite the first-party post. (c) Provider caveat, as under D-R5. (d) Grid header carries the correct eGRID2023 release dates. (e) Opus 4.7 note credits the tokenizer range to Anthropic.
- D-R10: no change; the grid header records that eGRID2024 has not been published.
- `disclosure_status_accessed` on the Anthropic block moved to 2026-12-05.

`pricing.toml` 1.5 to 1.6: `launch_date_source` on the Fable 5.2 and Mythos 5.2 rows now cites the launch post. No rate, multiplier or date changed.

D-R6 changes no file. The permission request to Sustainable AI Group is the maintainer's to send; a draft was prepared 2026-12-05. Sustainable AI Group publishes no email address: its terms (Section 9) direct questions to the contact form on its site.

Checks run: `cargo test -p tokenscale-core` (57 passed, including the tests that load both real files and the pricing production gate) and the factor lookup and sync tests in `tokenscale-store` (9 passed, in-memory databases). The production database was opened read-only for the before and after totals and was not otherwise touched; it picks up the new factors on the next `tokenscale serve` start with a rebuilt binary.

### Resolved from `request-for-research.md`

- "Jegham et al. live dashboard: post-Feb-2025 Claude entries": resolved (answer above).
- "Anthropic tokenizer-change inflation factor verification": primary source found; the value change is D-R2.

Updated, still open: serving-mix apportionment. Newly filed: cache-read and cache-write energy ratios; eGRID continuity; CLEER releases and licence.

### Carry-forward

- CLEER release 1226: check for 5.5-generation and Fable 5.1 / 5.2 rows, subject to D-R6. No permission request or reply is on record as of 2026-12-05.
- Haiku 5.5: still held flat with no measurement; negligible on the maintainer's usage.
- eGRID2024: check EPA's data page each sweep; the page currently promises nothing.
- Serving mix: watch for any traffic or inference-capacity split, and for a PUE or WUE figure for Colossus.
- Cache energy: watch for a production-scale measurement of cached-prefix reads; this is now the largest single uncertainty in the maintainer's numbers.

---

## 2026-10-07 — Model additions: Claude 5.5 generation and 5.1 flagships (v0.1.23)

### Question

Five models appeared on Anthropic's pricing page since Sweep #3 (Fable 5.1, Mythos 5.1, Opus 5.5, Sonnet 5.5, Haiku 5.5); two of them were already in the maintainer's usage with no factor rows. What energy values should their rows carry?

### Methodology

Pricing-proxy conventions of this file, applied from the nearest sibling, with the launch posts and pricing page as the only inputs (fetched 2026-10-07). A search for third-party measurements of any 5-generation model found none; the Sweep #3 finding that no measurement exists for Fable 5 or Opus 5 still holds for their successors.

### Findings and values

- Fable 5.1, Mythos 5.1: same 10 / 50 rate card as Fable 5; held flat at 720 / 3,600 Wh per MTok (in/out), band 55. The 0.025x cache-read price is a caching-infrastructure price, not a compute signal.
- Opus 5.5: Anthropic's launch post says it "costs 40% less to run than Opus 5" and generates output "more than 30% faster", with a 20% price cut to 4 / 20. Applied 0.8x Opus 5 (288 / 1,440), band 45, following the file's Opus 4.5 precedent for efficiency-framed price cuts. The 40% figure was not used: it includes the cache-read cut (60% cheaper reads), which is pricing, not energy.
- Sonnet 5.5: same 2 / 10 as Sonnet 5; held flat (195 / 965), band 40.
- Haiku 5.5: priced 10x below Haiku 4.5 for prompts under 100k tokens. Deliberately held flat at Haiku 4.5's Couch anchor (70 / 330) with band 55 rather than scaled to 7 / 33: Sweep #3 showed the Haiku price proxy underestimated 3.5 Haiku's output energy about 5x against measurement, and a tiered price is a positioning signal. Recorded as the decision most likely to need revision when any 5.5-generation measurement appears.
- Sonnet 5 note corrected: the introductory 2 / 10 price is now permanent (pricing page, 2026-10-07); the energy value was never tied to the price and is unchanged.

### What changed in `environmental-factors.toml`

file_version 0.6 to 0.7: five new rows as above; Sonnet 5 note rewritten. No existing numeric value changed.

### Carry-forward

- First measurement of any 5.x model: revisit Haiku 5.5 first, then Opus 5.5's 0.8x step.
- Tier-aware pricing (Issue #11) is a cost-side item but affects how Haiku 5.5 events are grouped; no factor-side action.

---

## 2026-08-25 — Sweep #3: per-model energy anchors for historical Claude models (Issue #8)

### Question

Can the interim pricing-as-proxy energy values for pre-4.5 Claude models (shipped in v0.1.20's full-coverage backfill) be replaced or corrected with direct measurements, and has any new evidence emerged for the current generation (Fable 5, Opus 5, Sonnet 5, Opus 4.8)?

### Methodology

Two parallel evidence passes: (1) a deep-read of Jegham et al. arXiv:2505.09598 at its latest version, extracting every Claude number and the exact prompt-size conventions from the v6 full text (HTML and PDF cross-checked); (2) a survey for post-April-2026 evidence: Anthropic disclosures, third-party measurements of new models, Google anchor revisions, methodology critiques, and datacenter-efficiency disclosures. Every load-bearing claim from the survey was re-verified against its primary source before ingestion (the Oviedo and Llopis numbers against their arXiv abstracts, the AWS values against the AWS sustainability page).

### Source corpus (this cycle)

Jegham et al. v6 (2025-11-24); Oviedo et al., Joule (2026) 102430 / arXiv:2509.20241; Llopis arXiv:2606.10660; TokenPowerBench arXiv:2512.03024; Hausfather (The Climate Brink, 2026-08-05); mdodkins gist (2026-03-09); gwittebolle/claude-carbon; Bloomberg (2026-08-12); AWS sustainability per-region PUE/WUE disclosure; Anthropic voluntary-commitments page; Google Cloud Gemini disclosure (unchanged). Full citations in docs/sources.md A.4, C.1.1, C.4-C.6, D.5, G.4-G.6.

### Findings

1. **Jegham v6 covers exactly three Claude models** (3.7 Sonnet, 3.5 Sonnet, 3.5 Haiku), nothing older, nothing newer than Feb 2025. The "may cover this model directly" hedges on Claude 3-era rows resolve to no.
2. **Prompt-size convention corrected**: long prompt = 10,000 input + 1,500 output = 11,500 tokens, not the ~10,300 previously recorded. `[defaults].long_prompt_token_count_assumption` and sources.md C.1.1 both corrected.
3. **Per-token 3-point solves** from the paper's three prompt configurations: 3.7 Sonnet 146.6 in / 2,724.3 out Wh/MTok; 3.5 Sonnet 266.9 / 3,464.0; 3.5 Haiku 126.1 / 4,822.2.
4. **Level conflict resolved in favor of Couch/Google**: Jegham absolutes run ~4x the file's Couch-derived level, and Oviedo et al. (Joule 2026, Microsoft; verified verbatim) find such estimates "overstated by 4-20x", with a 0.31 Wh/query frontier median that corroborates Google's 0.24 Wh anchor. Decision (D-R1, signed off 2026-08-25): keep the Couch-scale level, import Jegham's relative structure, pinned at 3.7 Sonnet.
5. **The material correction is 3.5 Haiku**: measured LESS efficient per output token than 3.5 Sonnet, overturning the 1/3-of-Sonnet pricing proxy. Row moves 70/330 to 170/1,750 Wh/MTok (in/out). Claude 3 Haiku rescales off the corrected sibling: 18/83 to 43/440.
6. **3.5 Sonnet rows move** 200/990 to 365/1,260 (both snapshots; Jegham does not distinguish them). 3.7 Sonnet stays 200/990 as the pin, band narrowed 50 to 40.
7. **No measurement exists for any current-generation model** (Fable 5, Opus 5, Sonnet 5, Opus 4.8, Mythos). The only source naming Fable (claude-carbon) uses the same 2x-Opus pricing extrapolation this file does. Rows unchanged.
8. **Anthropic still discloses nothing** through 2026-08 (Bloomberg 2026-08-12; transparency page re-checked). Google's 0.24 Wh anchor is unrevised.
9. **AWS now publishes per-region PUE/WUE** (data years 2024 and 2025). Grid factors became array-of-tables with time-anchored per-region rows; on-site water band narrowed 50 to 25 percent; defaults updated to the 2025 globals (PUE 1.14, WUE 0.12).
10. **Serving mix has shifted**: Google TPU deal (up to 1M TPUs, more than 1 GW during 2026) and xAI Colossus capacity mean the AWS-only assumption increasingly misstates Claude serving. No traffic split is disclosed; caveat recorded in the file, apportionment question filed in request-for-research.md.

### Methodology decisions worth recording

1. **Relative structure over absolute levels when methodologies conflict.** When a benchmark's absolute scale is disputed (Oviedo) but its internal ratios come from a uniform procedure, import the ratios against the file's anchored level rather than mixing scales. Applied via the 3.7 Sonnet pin.
2. **Verification discipline paid for itself twice**: the survey's framing of Llopis as a "10-40x overestimate" critique of physical modeling was wrong (it targets spend-based EEIO factors); and the recorded Jegham long-prompt token count was paraphrase drift. Both caught by re-reading primary sources before ingestion.
3. **Pin choice biases toward the present**: pinning at 3.7 Sonnet (nearest to the Couch 4.5-generation anchor) preserves the predecessor-equivalence chain and lets older models get worse, matching the measured direction of serving-efficiency improvement.

### What changed in `environmental-factors.toml`

file_version 0.5 to 0.6. Model rows: claude-3-5-sonnet (both snapshots) 200/990 to 365/1,260; claude-3-5-haiku 70/330 to 170/1,750; claude-3-haiku 18/83 to 43/440 (all Wh/MTok in/out, cache fields rescaled on the file's input-derived convention); claude-3-7-sonnet values unchanged, band 50 to 40. Grid factors: array-of-tables migration; six new time-anchored per-region rows (2024 and 2025 data years for us-east-1/us-east-2/us-west-2); water bands 50 to 25 on disclosed rows; defaults to 2025 globals. `long_prompt_token_count_assumption` 10,300 to 11,500. Serving-mix caveat on the Anthropic provider block.

### What this changes for users

Environmental figures for 3.5-era Sonnet and Haiku usage rise materially (output-token energy 1.3x and 5.3x respectively); 2024-onward events in modeled AWS regions get slightly lower facility water. Cost figures do not move; no pricing value changed, so no corrections-log entry lands in docs/cost-methodology.md (Issue #8 anticipated one, but that log is the audit trail for `pricing.toml`; factor-side changes are recorded here, per each document's own charter).

### Resolved from `request-for-research.md`

None closed this sweep; two added (serving-mix apportionment; Jegham live-dashboard monitoring).

### Carry-forward

- Fable 5 / Opus 5 / Sonnet 5 / Opus 4.8 measurements: nothing exists; re-check quarterly.
- Jegham's companion live dashboard reportedly ingests new models daily; check for post-Feb-2025 Claude entries next sweep.
- eGRID2024: still pending; all CO2e rows remain eGRID2023.
- Serving-mix apportionment (AWS vs Google TPU vs xAI Colossus): blocked on any disclosure of traffic split.

---

## 2026-05-15 — Sweep #2: indirect (off-site / power-plant) water

### Question

`request-for-research.md` flagged that v0.1 reported only **direct** water (on-site DC cooling). For thermoelectric-heavy grids the **indirect** water (cooling at the upstream power plants generating the electricity our datacenter draws) is often the larger of the two. Add a per-region `indirect_water_l_per_kwh` to the factor file and surface it as an opt-in dashboard view.

### Methodology

Adopted Ren et al. 2024 "Making AI Less Thirsty" (Communications of the ACM, [arXiv:2304.03271](https://arxiv.org/abs/2304.03271)) as the canonical framing — they define scope-1 (on-site) vs scope-2 (off-site) water, and publish per-state EWIF (electricity water-intensity factor, L/kWh) figures for US datacenter locations.

For tokenscale's four tracked subregions, two regions map directly to Ren's published state values; for the other two we computed EWIF from eGRID 2023 fuel-mix × Macknick 2012 NREL per-fuel water-consumption coefficients (recirculating-cooling tower medians):

| eGRID subregion | Region | Method | Value (L/kWh) | Uncertainty |
|---|---|---|---|---|
| SRVC | us-east-1 (Virginia) | Ren VA direct quote | **2.39** | ±35% |
| RFCW | us-east-2 (Ohio) | eGRID×Macknick computed | **1.85** | ±35% |
| NWPP | us-west-2 (Oregon/Washington) | Ren WA direct quote (hydro-dominated) | **9.50** | ±60% |
| CAMX | reference (California) | eGRID×Macknick computed | **3.20** | ±50% |

### Source corpus (this cycle)

- **Ren et al. 2024 "Making AI Less Thirsty"** — Table 1 per-state EWIF values for US datacenter locations including Virginia (2.385 L/kWh), Washington (9.501 L/kWh), Iowa (3.104), Texas (1.287). US average 3.142 L/kWh.
- **Macknick et al. 2012, NREL TP-6A20-50900** "A Review of Operational Water Consumption and Withdrawal Factors for Electricity Generating Technologies" — Table 2 non-renewable + Table 1 renewable, recirculating-cooling-tower median values per fuel type:
  - Nuclear (tower): 672 gal/MWh = **2.54 L/kWh**
  - Natural Gas Combined Cycle (tower): 198 gal/MWh = **0.75 L/kWh**
  - Coal generic (tower): 687 gal/MWh = **2.60 L/kWh**
  - Hydro (aggregated in-stream + reservoir): 4,491 gal/MWh = **17.0 L/kWh** (contested — see "Methodology decisions" below)
  - Wind: 0; Solar PV: 26 gal/MWh = 0.10 L/kWh
  - Biomass steam (tower): 553 gal/MWh = 2.09 L/kWh
  - Geothermal binary (tower): 3,600 gal/MWh = 13.6 L/kWh; flash freshwater 10 gal/MWh = 0.04 L/kWh
- **eGRID2023 summary tables** Table 2 Subregion Resource Mix — generation percentage by fuel for SRVC, RFCW, NWPP, CAMX:
  - SRVC: 10.5% coal · 0.1% oil · 39.3% gas · 0.2% other fossil · 39.9% nuclear · 1.4% hydro · 2.1% biomass · 0.5% wind · 6.0% solar
  - RFCW: 25.0% coal · 0.3% oil · 37.8% gas · 0.7% other fossil · 28.4% nuclear · 1.0% hydro · 0.3% biomass · 5.5% wind · 0.8% solar
  - NWPP: 16.4% coal · 0.2% oil · 24.8% gas · 0.3% other fossil · 3.1% nuclear · **38.7% hydro** · 1.0% biomass · 11.6% wind · 3.1% solar · 0.7% geothermal
  - CAMX: 2.1% coal · 0.0% oil · 42.9% gas · 0.7% other fossil · 8.0% nuclear · 14.1% hydro · 2.2% biomass · 6.6% wind · **20.1% solar** · 3.6% geothermal

### Findings — raw computation for RFCW (representative)

EWIF_RFCW = Σ (fuel_share × per_fuel_L_per_kWh)
= 0.250 × 2.60  (coal)
+ 0.003 × 1.00  (oil)
+ 0.378 × 0.75  (gas)
+ 0.007 × 2.00  (other fossil)
+ 0.284 × 2.54  (nuclear)
+ 0.010 × 17.0  (hydro)
+ 0.003 × 2.09  (biomass)
+ 0.055 × 0     (wind)
+ 0.008 × 0.10  (solar)
= **1.85 L/kWh**

CAMX computed similarly = 3.20 L/kWh (hydro share dominates despite gas-heavy generation; geothermal binary share also contributes ~0.14).

### Methodology decisions worth recording

1. **Hydro attribution is contested.** Macknick's 4,491 gal/MWh median for hydropower attributes ALL reservoir evaporation to power generation. Reservoirs serve multi-purpose (irrigation, drinking water, flood control, recreation), so 100% power attribution is debatable. Different conventions give 5×–10× range. We use Macknick's number as-published but widen uncertainty bands for hydro-heavy regions (NWPP ±60%, CAMX ±50%) to reflect this. SRVC and RFCW have low hydro share (1-2%) so the methodology dispute contributes little.

2. **Two regions use Ren's published state values directly** (Virginia for SRVC; Washington for NWPP) rather than our fuel-mix-weighted computation. Ren's numbers are peer-reviewed against a slightly different per-fuel coefficient set; using their direct values keeps the headline numbers traceable to a single citable paper. The other two regions compute from Macknick because Ren doesn't publish Ohio or California EWIF.

3. **No fallback for indirect water.** Unlike `water_l_per_kwh` (which falls back to `defaults.fallback_wue_l_per_kwh` when the grid row is null), indirect water is fundamentally region-specific. A global default would be misleading — the regional grid mix is the whole point. When a future grid_factors row doesn't publish indirect water, the dashboard shows "indirect water not available for this region" rather than falling back.

4. **Default UI behavior: indirect water OFF.** Flipping default ON would jump SRVC water from 0.057L to ~1L on existing dashboards — a 17× change with no user prompt. We ship the data, expose a toggle, and let users opt in. Future release may flip the default once users have had a chance to understand the magnitude.

### What changed in `environmental-factors.toml`

- **`file_version` bumped 0.2 → 0.3.**
- Each `[grid_factors.*]` block gained `indirect_water_l_per_kwh` and `indirect_water_uncertainty_range_pct` fields, plus a `source_url_indirect_water = "https://arxiv.org/abs/2304.03271"` pointer.
- Schema is back-compat — `schema_version` stays at 1; the two new fields are nullable.

### What this changes for users

The dashboard's Water KPI gains a checkbox: **"Include indirect water (off-site power-plant cooling, per Ren et al. 2024)"**. When checked:
- The displayed value becomes direct + indirect (a ~17× jump for SRVC, ~13× for RFCW, ~64× for NWPP, ~22× for CAMX-served regions).
- The ± band combines model and BOTH grid water uncertainties via quadrature of the sum.
- Tooltip shows the breakdown ("direct X L + indirect Y L per Ren et al. 2024").
- The Sources panel grows a "Indirect water: 2.39 L/kWh ± 35%" row alongside the existing direct-water row.

Per-event compute carries indirect water through the database aggregate path — same time-anchoring as every other factor row.

### Resolved from `request-for-research.md`

- "Indirect water (power-plant cooling) methodology" moved from Open → Resolved.

### Carry-forward

- **Per-region WUE values from AWS** would tighten the *direct* water band (currently ±50%). Tracked separately.
- **Hydro attribution methodology** could be refined with a less-contested coefficient (e.g., 10-20% of reservoir evaporation attributed to power generation, per recent literature). Currently using Macknick as-published.
- **Geothermal binary-vs-flash mix per region** — California is mostly flash (low water); my current 4 L/kWh estimate for CAMX geothermal might be too high. Future sweep should refine.

---

## 2026-05-12 — Sweep #1: grid-factor uncertainty bands

### Question

`request-for-research.md` flagged that v0.1 reported only model-side uncertainty in the dashboard's `± X%` cell badge. Grid factors (`co2e_kg_per_kwh`, `water_l_per_kwh`, `pue`) carry their own uncertainty — annual EPA methodology variability, secular grid decarbonization between the eGRID year and the event's actual year, and the gap between subregion-average and a specific datacenter's real mix. Establish honest per-subregion bands.

### Methodology

Pulled total-output CO₂e emission rates (lb/MWh) from four eGRID releases — 2019, 2020, 2022, and 2023 — for the four subregions tokenscale tracks (SRVC, RFCW, NWPP, CAMX). eGRID2019 data sourced via [SIMAP](https://unhsimap.org/cmap/resources/electricity2019) in kg/kWh and converted; eGRID2020 and eGRID2022 from EPA's published summary tables PDFs; eGRID2023 from our existing v0.1 anchors. The 2019 source publishes CO₂-only rates rather than CO₂e — added a +0.5% adjustment per typical CH₄+N₂O contribution observed in the 2020-2023 deltas.

Computed for each subregion: arithmetic mean, range (max − min), range as % of mean, and sample standard deviation as % of mean. Range captures the secular drift plus any methodology change; std dev captures the year-to-year noise.

### Source corpus (this cycle)

Primary sources newly added or used:

- EPA eGRID2020 Summary Tables (PDF, January 2022 release): <https://www.epa.gov/system/files/documents/2022-01/egrid2020_summary_tables.pdf>
- EPA eGRID2022 Summary Tables (PDF, January 2024 release): <https://www.epa.gov/system/files/documents/2024-01/egrid2022_summary_tables.pdf>
- SIMAP electricity factors 2019 (Univ. of New Hampshire Sustainability Indicator Management & Analysis Platform): <https://unhsimap.org/cmap/resources/electricity2019>

### Findings — raw data

| Subregion | 2019 CO₂e | 2020 CO₂e | 2022 CO₂e | 2023 CO₂e | Range | Range % | StdDev % |
|---|---|---|---|---|---|---|---|
| SRVC | 678.7 | 626.3 | 625.9 | 596.3 | 82.4 | **13.0%** | 4.7% |
| RFCW | 1072.9 | 990.8 | 1005.9 | 916.1 | 156.8 | **15.7%** | 5.6% |
| NWPP | 718.8 | 603.8 | 605.9 | 635.3 | 115.0 | **17.9%** | 7.3% |
| CAMX | 455.5 | 515.5 | 499.3 | 430.0 | 85.5 | **18.0%** | 7.2% |

(All values in lb CO₂e per MWh. 2019 values are CO₂-only with +0.5% adjustment to approximate CO₂e.)

### What changed in `environmental-factors.toml`

- Bumped `file_version` from `"0.1"` to `"0.2"`. Schema is back-compat (new fields are optional, schema_version stays at 1).
- New `co2e_uncertainty_range_pct` field on each `[grid_factors.*]` block:
  - SRVC: **±15%** (range observed; coastal SE has lowest variance)
  - RFCW: **±20%** (range observed widened for coal-heavy sub-area variance)
  - NWPP: **±20%** (hydro-precipitation-driven variance)
  - CAMX: **±20%** (high renewables share + day-to-day mix variability)
- New `water_uncertainty_range_pct = 50` on every AWS region. AWS publishes only a global WUE figure; specific-datacenter water draw can differ substantially with climate. ±50% honestly reflects the "global-to-regional" application gap.
- Inline comments on each row trace the band back to this sweep's analysis.

### What this changes for users

The `/api/v1/factors/active` endpoint now returns `co2e_uncertainty_range_pct` and `water_uncertainty_range_pct` per grid row. The dashboard's `FactorProvenancePanel` displays these inline next to the CO₂e and water values when the user clicks "Sources for these numbers". The aggregate stat-row `± X%` badge still reflects only model uncertainty — combining model + grid uncertainty into the headline badge is a deliberate v0.3 follow-on so users can see the decomposition before we collapse it.

### Carry-forward

- Adding a fifth+ year of data (eGRID2021, possibly historical pre-2019) would tighten the std-dev estimate. Not blocking; current bands are conservative-enough for v0.2.
- AWS publishing per-region WUE would let us drop the ±50% water band to something defensible. Tracked as ongoing in `request-for-research.md`.
- Indirect water (power-plant cooling per Ren et al.) is still missing. Next sweep target.

### Resolved from `request-for-research.md`

- ✅ "Grid-factor uncertainty bands" — partially resolved. CO₂e bands established; water + PUE bands are honest "global-to-regional gap" placeholders pending per-region vendor disclosure.

---

## 2026-04-28 — v0.1 broadened factor model derivation

### Question

Produce the first production version of `environmental-factors.toml` covering as broad a set of frontier and open-weight LLMs as defensibly possible, plus AWS-region grid factors for the regions hosting Anthropic inference. Replace the placeholder file in the repo with real values where they're defensible, with explicit `null` and uncertainty flagging where they're not.

### Methodology

Adopted Google's "comprehensive methodology" from Elsworth et al. 2025 (arXiv:2508.15734) as the canonical approach: energy = active accelerator + host CPU/RAM + idle capacity + PUE-weighted facility overhead. Carbon and water are facility-level multipliers applied downstream. The choice has two consequences:

1. We do **not** count "active GPU only" estimates as authoritative. Where a third-party number was derived that way, we either inflate by the Google-reported 2.4× ratio with explicit note, or set the value `null` and flag.
2. Per-token energy is the canonical unit. Where a vendor publishes per-prompt energy (Google), we convert using a documented prompt-token assumption (1,500 tokens median) and flag the conversion with a wide uncertainty band.

### Source corpus (this cycle)

Primary sources newly added or used:

- Elsworth et al. 2025, "Measuring the environmental impact of delivering AI at Google Scale," arXiv:2508.15734 (Aug 2025). The technical paper behind Google's Aug 2025 disclosure. Methodology backbone.
- Jegham et al. 2025 v6, "How Hungry is AI?" arXiv:2505.09598. Per-long-prompt energy for ~30 frontier models including LLaMA family, DeepSeek-R1, o3, GPT-4.1 nano, GPT-5.
- Li, Yang, Islam, Ren 2024, "Making AI Less 'Thirsty'," published in Communications of the ACM. Foundational water-footprint methodology distinguishing direct (DC cooling) and indirect (power-plant cooling) water.
- EPA eGRID2023 summary tables (released 2025-09-29). Subregion-level CO₂e emission rates extracted directly: SRVC 596.3 lb/MWh, RFCW 916.1 lb/MWh, NWPP 635.3 lb/MWh, CAMX 430.0 lb/MWh, RFCE 599.2 lb/MWh.
- AWS Sustainability data centers page. Global 2024 PUE 1.15, global 2024 WUE 0.15 L/kWh.
- Microsoft Azure 2024 disclosure: WUE 0.30 L/kWh, new zero-water cooling design.
- Mistral Le Chat per-query environmental disclosure (1.14 gCO₂e + 45 mL water per 400-token response; energy not disclosed).
- Sam Altman blog (June 2025): ChatGPT median ~0.34 Wh.
- Epoch AI: GPT-4o estimated at ~0.3 Wh per query.

Secondary / supporting:

- Couch, "Electricity use of AI coding agents" (Jan 2026) — already in v0.1 as the Anthropic 4.5-class anchor.
- Vellum, Box, Caylent benchmarking analyses for Opus 4.6/4.7 relative-efficiency claims.
- AI Commission, MIT Technology Review for non-disclosure status reporting on OpenAI GPT-5.

Full bibliography in `docs/sources.md`.

### Coverage delivered

`environmental-factors.toml` v0.1 now includes per-token Wh values for 17 distinct (provider, model) tuples across five providers:

- **Anthropic:** Opus 4.5, 4.6, 4.7; Sonnet 4.5, 4.6; Haiku 4.5
- **Google:** Gemini Apps median text prompt (composite — Google does not break out by Gemini Pro/Flash/Flash-Lite individually)
- **OpenAI:** GPT-4o, GPT-5, o3, GPT-4.1 nano
- **DeepSeek:** R1 (DeepSeek-own-infra deployment)
- **Meta (LLaMA):** 3.1 8B, 3.2 1B, 3.2 3B, 3.1 405B
- **Mistral:** Large 2 (Le Chat default)

Plus three AWS region grid_factors blocks (us-east-1, us-east-2, us-west-2) anchored on eGRID2023, plus one reference block (CAMX) for cross-comparison.

### What's anchored vs estimated

**Direct primary anchors (confidence: anchored):**

- Google Gemini 0.24 Wh / 0.03 gCO₂e / 0.26 mL median text prompt — Elsworth et al. 2025
- LLaMA 3.1 8B (0.443 Wh), 3.2 1B (0.552 Wh), 3.2 3B (0.707 Wh), 3.1 405B (25.202 Wh) per long prompt — Jegham v6
- DeepSeek-R1 29.075 Wh per long prompt + 200 mL water + 17 gCO₂e — Jegham v6
- GPT-5 ~18 Wh per medium response, o3 33+ Wh per long prompt — Jegham v6
- GPT-4o ~0.3 Wh per query — Epoch AI + Altman corroboration
- Mistral 1.14 gCO₂e + 45 mL water per 400-token response — Mistral disclosure
- AWS PUE 1.15, WUE 0.15 L/kWh — AWS 2024 disclosure
- eGRID2023 CO₂e per kWh for SRVC, RFCW, NWPP — EPA
- Anthropic 4.5-class per-token rates — Couch (secondary anchor; rests on Google Gemini anchor)

**Estimates (confidence: extrapolated, with explicit derivation notes):**

- Anthropic Opus 4.6, Opus 4.7, Sonnet 4.6 — predecessor-equivalent on per-token energy with relative-efficiency adjustments cited from vendor and third-party blog posts. Pricing is unchanged for all three vs their predecessors, supporting the predecessor-equivalent assumption.
- Anthropic Haiku 4.5 — derived from Sonnet 4.5 / 3 (pricing-as-proxy) cross-checked against Couch's analysis.
- Mistral Large 2 energy — back-derived from Mistral's published CO₂e using assumed European grid intensity. Heavy uncertainty.
- Per-token apportionment of vendor-published per-prompt values — uses documented input/output ratio assumptions (60/40 chat, 40/60 long-prompt, 30/70 reasoning) with explicit notes.
- Output-vs-input per-token energy ratio (4:1) — derived from Couch's analysis and general LLM-serving cost knowledge.

**Genuinely unknown (set to `null`, flagged for next research cycle):**

- Cache write rates for non-Anthropic providers (different cache pricing models, not researched in this cycle)
- AWS per-region WUE breakdowns (AWS does not disclose; flagged)
- AWS per-region PUE breakdowns (AWS publishes global + best-region only; flagged)
- Indirect water (power-plant cooling) per region — Ren et al. methodology supports computing this, but v0.1 only models direct WUE
- Per-model breakdown for Google Gemini variants (Pro vs Flash vs Flash-Lite); Google publishes a composite median only

### Methodology decisions worth recording

1. **Comprehensive over active-only.** Adopted Google's comprehensive methodology as canonical. This means our energy numbers are roughly 2.4× higher than naive "active GPU only" estimates derived from FLOPs or theoretical utilization. Documented in `defaults.methodology` and at `tokenscale-core::compute_impact`.
2. **Per-token rather than per-prompt.** All factor values normalized to Wh per million tokens (Wh/MTok), with token-type breakdown (input, output, cache_read, cache_write_5m, cache_write_1h). Where a primary source publishes per-prompt only, we convert with a documented assumption.
3. **Subregion grid intensity over state intensity.** eGRID subregion is the EPA-recommended grain for grid-interconnection accounting; we use it as canonical. State-level emission rates are recorded as sanity-check cross-references — notable gap for Oregon, where NWPP subregion (0.288 kg/kWh) is significantly higher than OR state (0.166 kg/kWh) due to inclusion of carbon-intensive ID/MT/WY portions.
4. **Estimates use predecessor anchors with relative-efficiency adjustments where published.** Per the user's 2026-04-28 directive: when extrapolating to a model with no direct measurement, search for vendor or third-party relative-efficiency claims and cite them rather than copy-from-predecessor naively. Applied to Opus 4.6/4.7 and Sonnet 4.6.
5. **Uncertainty range is per-value, not file-level.** Each model entry carries `uncertainty_range_pct`. Direct anchors are ±30%; estimates are ±35–60% depending on derivation chain length.

### What we should monitor for the next research cycle

- **Anthropic environmental disclosures.** Continued non-disclosure as of 2026-04-28; check whether anything changes.
- **Jegham et al. v7 or successor.** The paper has already revised through v6; the model cohort and absolute numbers shift between versions. Each cycle should re-pull the latest version and update.
- **Google Gemini per-model breakdown.** The current 0.24 Wh figure is for the median text prompt across all Gemini Apps text serving. If Google publishes per-model (Pro vs Flash vs Flash-Lite) at any point, that's a major upgrade to coverage.
- **AWS per-region PUE / WUE.** Not currently disclosed; the next research cycle should check.
- **eGRID2024 release.** EPA typically releases the next year's data ~18-24 months after the data year. eGRID2024 (data year 2024) is likely to land mid-2026.
- **Indirect water modeling per Ren et al.** v0.2 enhancement — incorporate power-plant cooling water, varies by grid mix and plant type.
- **OpenAI / GPT-5 disclosure.** OpenAI declined as of August 2025; check whether anything shifts.
- **Methodology critiques of Elsworth/Jegham.** Any peer-reviewed critique or revision of the methodologies we're now leaning on.
- **Newer Claude generations (Opus 4.8+, Sonnet 4.7+).** When they release, look for any vendor or third-party relative-efficiency claims that let us anchor the new values without naive copy-from-predecessor.

### Outcome

Committed to `environmental-factors.toml` (repo root). Cowork master copy retained at `<Cowork>/repo-staging/environmental-factors.toml` as the audit-trail reference for this proposal.
