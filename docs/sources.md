# tokenscale — Sources

**Status:** v0.2 (broadened multi-provider sweep, water deep dive)
**Last updated:** 2026-12-05 (Sweep #4 additions: A.5 to A.9, C.1.2, C.7 to C.10, D.6, D.7, E.4, F.5.4, G.7; C.5, D.5 and E.2.1 revised)

## Confidence tags

- **`primary`** — first-party vendor disclosure, peer-reviewed publication, or government dataset.
- **`secondary`** — third-party analyses, preprints not yet peer-reviewed, blog posts, news reporting that summarizes primary work.
- **`superseded`** — formerly authoritative, now displaced by newer or better-sourced material. Retained for traceability; do not cite for factor values.

All access dates are the date the URL was last loaded by the research agent. URLs are recorded so any reader can re-verify the claim themselves.

---

## A. Anthropic environmental disclosures

### A.1 Anthropic Transparency Hub (voluntary commitments)

- **URL:** https://www.anthropic.com/transparency/voluntary-commitments
- **Org:** Anthropic
- **Access date:** 2026-04-28
- **Confidence:** `primary`
- **Summary:** Anthropic's public-facing transparency page, listing voluntary commitments around safety, security, and disclosures.
- **Contribution to factor model:** Confirms what Anthropic *does* publish at company level. As of access date, the page does **not** contain per-query, per-token, or per-model energy / water / carbon figures. Contains no Scope 1/2/3 emissions disclosure. This is the load-bearing citation for the project's stance that Anthropic-specific numerics are "not disclosed."

### A.2 Anthropic FMTI 2025 report (Stanford CRFM)

- **URL:** https://crfm.stanford.edu/fmti/December-2025/company-reports/Anthropic_FinalReport_FMTI2025.html
- **Org:** Stanford Center for Research on Foundation Models (CRFM); reports on Anthropic
- **Access date:** 2026-04-28
- **Confidence:** `secondary` (third-party assessment of Anthropic's disclosures)
- **Summary:** The Foundation Model Transparency Index assessment of Anthropic, December 2025 release.
- **Contribution to factor model:** Independent confirmation of what Anthropic does and does not disclose. Useful as a corroborating reference when stating that per-query environmental data is not published by Anthropic.

### A.3 Anthropic-Amazon expanded compute partnership announcement

- **URL:** https://www.anthropic.com/news/anthropic-amazon-compute
- **Org:** Anthropic
- **Access date:** 2026-04-28
- **Confidence:** `primary`
- **Summary:** Anthropic announcement of expanded compute commitments with AWS, including up to 5 GW of new capacity and use of Trainium2–Trainium4 hardware.
- **Contribution to factor model:** Establishes that Claude inference runs primarily on AWS infrastructure — the basis for using AWS PUE/WUE values as the data center efficiency factor.

---

### A.4 Continued non-disclosure through August 2026 (Bloomberg; grid-cost commitment)

- **URLs:** https://www.bloomberg.com/news/features/2026-08-12/spacex-openai-anthropic-quiet-on-emissions-in-post-esg-era (2026-08-12); https://www.anthropic.com/transparency/voluntary-commitments (fetched 2026-08-25); https://simonwillison.net/2026/Feb/12/covering-electricity-price-increases/
- **Access date:** 2026-08-25 (Sweep #3)
- **Confidence:** `secondary` (press) over `primary` (the transparency page itself)
- **Summary:** As of August 2026 Anthropic has published no audited sustainability report and no Scope 1/2/3 emissions data (Bloomberg; June 2026 confidential IPO filings carry none). The transparency page added one energy-adjacent commitment (2026-02-12): covering consumer electricity price increases from its data centers and paying for interconnection grid upgrades. No PUE/WUE/carbon/per-query figures anywhere.
- **Contribution to factor model:** Extends the A.1 non-disclosure baseline through 2026-08; the load-bearing gap stands.

### A.5 Anthropic final prospectus (Form 424B4, 2026-11-19)

- **URL:** https://www.sec.gov/Archives/edgar/data/2130357/000162828026074944/anthropicpbc-424b4.htm (public S-1 filed 2026-10-26; EDGAR CIK 2130357)
- **Access date:** 2026-12-05 (Sweep #4; read in a browser, since EDGAR refuses undeclared automated clients)
- **Confidence:** `primary`
- **Summary:** Anthropic's IPO prospectus. Contains no energy, emissions, PUE, WUE or per-query figure: in the full text "emission", "greenhouse", "Scope 1", "gigawatt", "renewable", "PUE" and "per query" each occur zero times. It does describe compute sourcing: "We train and serve Claude natively across four major chip families (AWS Trainium, Google TPUs, NVIDIA GPUs, and AMD GPUs)"; "The fungible pool can support all workloads dynamically, including research, model development, serving customers, and internal usage of Claude." Commitments stated: Amazon at least $110.0 billion (May 2026 to April 2036); Google at least approximately $121.3 billion (April 2026 to July 2033); Microsoft $47.2 to $49.2 billion (November 2026 to June 2033); SpaceXAI "up to $120.5 billion over terms extending into 2029, consisting of approximately $3.1 billion in the aggregate per month once all capacity has been delivered, which we expect in December 2026"; Broadcom TPU leases of approximately $161.2 billion, "a portion of which began to come online in 2026, with additional capacity expected to come online starting in 2027." Power: "certain of our planned data center facilities rely on dedicated on-site natural gas-fired generation." Nine months ended 2026-09-30: cost of revenue $4,812 million, research and development $19,240 million; "Substantially all of cost of revenue consists of compute and infrastructure costs associated with customer-serving workloads."
- **Contribution to factor model:** Extends the non-disclosure baseline (A.1, A.4) through 2026-11. Primary evidence that Claude is served from a multi-provider pool, which the file's AWS-only assumption does not model. Also confirms Fable and Mythos are one underlying model in two configurations, supporting identical factor rows.

### A.6 Anthropic launch posts: Opus 5.5, Haiku 5.5, Fable 5.2 and Mythos 5.2, Opus 5.6 and Sonnet 5.6

- **URLs:** https://www.anthropic.com/news/claude-opus-5-5 (2026-09-22); https://www.anthropic.com/claude-haiku-5-5 (2026-10-07); https://www.anthropic.com/claude-fable-and-mythos-5-2 (2026-11-09); https://www.anthropic.com/news/claude-opus-5-6 (2026-12-21, one post for Opus 5.6 and Sonnet 5.6)
- **Access date:** 2026-12-05 (Sweep #4); the Opus 5.6 and Sonnet 5.6 post 2026-12-22, its first three quarters only
- **Confidence:** `primary` for what Anthropic states; none of it is an energy measurement
- **Summary:** Opus 5.5: "Opus 5.5 requires less compute to serve than Opus 5, and its pricing reflects that"; "Input and output tokens are $4 and $20 per million, 20% less than Opus 5"; "It costs less per token than Opus 5 and uses fewer tokens per task, which nets out to a 40% drop in costs"; "generates output more than 30% faster than Opus 5." Haiku 5.5: "On average, it now costs around 75% less to run," defined in a footnote as price (90 percent lower up to 100,000 tokens, 50 percent lower above) net of a tokenizer that "uses slightly more tokens per task"; no compute statement. Fable 5.2 and Mythos 5.2: "They generate outputs up to 30% faster than Claude Fable 5.1 and Claude Mythos 5.1, and they're available at a lower price"; no compute statement.
- **Contribution to factor model:** First-party support for the Opus 5.5 row's 0.8x step (a per-token price cut that Anthropic attributes to compute). First-party basis for holding Fable 5.2 and Haiku 5.5 flat: a price and speed claim without a compute claim is not treated as an energy signal.

### A.7 Anthropic compute announcements (2026)

- **URLs:** https://www.anthropic.com/news/anthropic-amazon-compute (2026-04-20; see also A.3); https://www.anthropic.com/news/google-broadcom-partnership-compute (2026-04-06); https://www.anthropic.com/news/higher-limits-spacex (2026-05-06); https://www.anthropic.com/news/series-h (2026-05-28); https://platform.claude.com/docs/en/manage-claude/data-residency
- **Access date:** 2026-12-05 (Sweep #4)
- **Confidence:** `primary`
- **Summary:** Amazon: "up to 5 gigawatts (GW) of capacity for training and deploying Claude"; "nearly 1GW total of Trainium2 and Trainium3 capacity coming online by the end of 2026"; "we currently use over one million Trainium2 chips to train and serve Claude"; "We continue to choose AWS as our primary training and cloud provider for mission-critical workloads." Google and Broadcom: "multiple gigawatts of next-generation TPU capacity that we expect to come online starting in 2027." SpaceX: "We've signed an agreement with SpaceX to use all of the compute capacity at their Colossus 1 data center"; "more than 300 megawatts of new capacity (over 220,000 NVIDIA GPUs) within the month"; "This additional capacity will directly improve capacity for Claude Pro and Claude Max subscribers." Series H: "AWS remains our primary cloud provider and training partner"; GPU capacity in "Colossus 1 and Colossus 2." Data residency, default setting: "Inference may run in any available geography for optimal performance and availability."
- **Contribution to factor model:** The dated facts behind the serving-mix caveat on the Anthropic provider block. No traffic or inference-capacity split is given in any of them.

### A.8 Anthropic statements on the Opus 4.7 tokenizer

- **URLs:** https://www.anthropic.com/news/claude-opus-4-7 (2026-04-16); https://platform.claude.com/docs/en/about-claude/pricing; https://platform.claude.com/docs/en/build-with-claude/token-counting; https://platform.claude.com/docs/en/models/opus-5-5/migration-guide; https://platform.claude.com/docs/en/models/haiku-5-5/migration-guide
- **Access date:** 2026-12-05 (Sweep #4)
- **Confidence:** `primary` (Anthropic gives no measurement method)
- **Summary:** The launch post introduces the updated tokenizer and gives the range as roughly 1.0 to 1.35 times, "depending on the content type." The pricing page gives a central value: "Claude 4.7 and later models and Claude Mythos Preview use a newer tokenizer that contributes to their improved performance on a wide range of tasks. This tokenizer produces approximately 30% more tokens for the same text. The exact increase depends on the content and workload shape. Claude Sonnet 4.6 and earlier models use the previous tokenizer." The token-counting page and the Haiku 5.5 migration guide repeat "approximately 30 percent more tokens"; the Opus 5.5 migration guide repeats "roughly 1x to 1.35x."
- **Contribution to factor model:** The primary source for `tokenizer_token_count_inflation_factor`, which earlier revisions credited to a Caylent post that contains neither the range nor a measurement. Establishes which rows carry the factor (Opus 4.7 and everything later).

### A.9 Anthropic voluntary-commitments page, re-verified

- **URL:** https://www.anthropic.com/transparency/voluntary-commitments ("Last updated July 23, 2026")
- **Access date:** 2026-12-05 (Sweep #4)
- **Confidence:** `primary`
- **Summary:** Unchanged since A.4. The only energy item is the commitment to cover consumer electricity price increases and pay for interconnection upgrades. No emissions, PUE, WUE or per-query figure.
- **Contribution to factor model:** Carries `disclosure_status = "not_disclosed"` through 2026-12-05.

## B. Comparable vendor disclosures (anchor points)

### B.1 Google: "Measuring the environmental impact of AI inference" (Gemini per-prompt disclosure)

- **URL:** https://cloud.google.com/blog/products/infrastructure/measuring-the-environmental-impact-of-ai-inference/
- **Org:** Google Cloud (with co-publication by Google Research)
- **Author/Date:** Google, published 2025-08-21
- **Access date:** 2026-04-28
- **Confidence:** `primary`
- **Summary:** Google's first quantitative disclosure of per-prompt environmental impact for the median Gemini Apps text prompt — 0.24 Wh energy, 0.03 gCO₂e carbon, 0.26 mL water — with methodology covering machine energy, idle compute, datacenter overhead via Google's fleetwide PUE (1.09), and water via fleetwide WUE.
- **Contribution to factor model:** The single richest first-party anchor we have for an LLM-class system at production scale. Even though it's Google not Anthropic, it sets the order of magnitude for a frontier-model "median text prompt" and provides a transparent methodology template. The 33× / 44× year-over-year efficiency improvement claim Google makes also sets an expectation for how fast these numbers move.

### B.1.1 Elsworth et al. (2025), "Measuring the environmental impact of delivering AI at Google Scale" — companion technical paper

- **URL:** https://arxiv.org/abs/2508.15734
- **Authors:** Cooper Elsworth, Keguo Huang, David Patterson, Ian Schneider, Robert Sedivy, Savannah Goodman, Ben Townsend, Parthasarathy Ranganathan, Jeff Dean, Amin Vahdat, Ben Gomes, James Manyika
- **Submitted:** 2025-08-21 (v1)
- **DOI:** https://doi.org/10.48550/arXiv.2508.15734
- **License:** CC BY 4.0
- **Access date:** 2026-04-28
- **Confidence:** `primary` (preprint, but co-authored by Google Research and Google Cloud Infrastructure leadership; methodology is fully disclosed)
- **Summary:** The technical companion to Google's Aug 2025 blog post. Defines Google's "comprehensive methodology" — accounting for active accelerator power, host system energy, idle machine capacity, and data center overhead — and applies it to median Gemini Apps text prompts. Shows that the comprehensive method is roughly 2.4× higher than active-accelerator-only estimates (0.24 Wh vs 0.10 Wh).
- **Contribution to factor model:** **This is the methodological backbone of tokenscale's `compute_impact` math.** It defines what "energy per prompt" should include and provides the canonical framing we adopt in `tokenscale-core`. The 2.4× ratio is also a useful sanity check whenever we encounter a third-party number derived from active GPU only.

### B.2 MIT Technology Review coverage of Google's Gemini disclosure

- **URL:** https://www.technologyreview.com/2025/08/21/1122288/google-gemini-ai-energy/
- **Org:** MIT Technology Review
- **Access date:** 2026-04-28
- **Confidence:** `secondary`
- **Summary:** Independent reporting on Google's August 2025 Gemini environmental disclosure, with framing on what the numbers do and do not cover.
- **Contribution to factor model:** Useful for sanity-checking how the disclosure was received by independent technical press. Not a numerical anchor.

### B.3 "Is Google's reveal of Gemini's impact progress or greenwashing?" (Towards Data Science)

- **URL:** https://towardsdatascience.com/is-googles-reveal-of-geminis-impact-progress-or-greenwashing/
- **Org:** Towards Data Science (independent)
- **Access date:** 2026-04-28
- **Confidence:** `secondary`
- **Summary:** Critical analysis of Google's Gemini disclosure, examining what the methodology does and does not cover (notably its exclusion of image/video prompts, training amortization, and supply-chain emissions).
- **Contribution to factor model:** Methodology critique we should reference whenever we adopt a Google-style accounting approach. Important reminder that "median text prompt" is a narrow surface.

---

### B.4 OpenAI / Sam Altman — ChatGPT median energy claim

- **URL:** https://blog.samaltman.com/the-gentle-singularity (host: Sam Altman blog, June 2025)
- **Org:** OpenAI (CEO statement)
- **Access date:** 2026-04-28
- **Confidence:** `secondary` (CEO blog post; methodology not disclosed; not a vendor technical disclosure)
- **Summary:** Sam Altman, June 2025: "the average ChatGPT query uses about 0.34 watt-hours" of electricity. No methodology, no breakdown by model.
- **Contribution to factor model:** Anchor for "average ChatGPT" energy used by Couch, Epoch AI, and others. Use cautiously — it's a CEO statement with no methodology. Treat as order-of-magnitude only and corroborate with Epoch AI's independent estimate (B.5) and Jegham et al.'s benchmarks (C.1).

### B.5 Epoch AI — "How much energy does ChatGPT use?"

- **URL:** https://epoch.ai/gradient-updates/how-much-energy-does-chatgpt-use
- **Org:** Epoch AI (independent research institute)
- **Access date:** 2026-04-28
- **Confidence:** `secondary` (independent estimate, methodology shown)
- **Summary:** Estimates GPT-4o consumes approximately 0.0003 kWh (0.3 Wh) per query, closely aligning with Altman's 0.34 Wh claim.
- **Contribution to factor model:** Independent corroboration of OpenAI's GPT-4o-class energy. Use as anchor for the "median text query" energy band for OpenAI models.

### B.6 OpenAI GPT-5 disclosure non-status

- **URL:** https://aicommission.org/2025/08/openai-will-not-disclose-gpt-5s-energy-use/
- **Access date:** 2026-04-28
- **Confidence:** `secondary` (third-party reporting on OpenAI's non-disclosure stance)
- **Summary:** OpenAI publicly declined to disclose GPT-5 energy use. Independent estimate via Jegham et al.: ~18 Wh per medium response.
- **Contribution to factor model:** Confirms that OpenAI, like Anthropic, does not publish per-model energy. All OpenAI factor values rest on Jegham et al. and Epoch AI estimates.

### B.7 Mistral — "Le Chat" environmental impact disclosure

- **URL:** https://www.devsustainability.com/p/mistrals-environmental-impact (third-party summary; primary Mistral disclosure linked from there)
- **Org:** Mistral AI (with David Mytton third-party analysis)
- **Access date:** 2026-04-28
- **Confidence:** `primary` for the Mistral-disclosed values; `secondary` for the surrounding methodology critique
- **Summary:** Mistral published per-query CO₂e and water for a 400-token Le Chat response: 1.14 gCO₂e and 45 mL water. **Mistral did NOT publish per-query energy (Wh).** Model size for Mistral Large 2 not disclosed.
- **Contribution to factor model:** Anchor for Mistral models' carbon and water footprint. Energy for Mistral is a derived estimate using comparable-class models.

### B.8 Microsoft Azure data center water disclosure (2024)

- **URL:** https://datacenters.microsoft.com/sustainability/efficiency/
- **Org:** Microsoft
- **Access date:** 2026-04-28
- **Confidence:** `primary`
- **Summary:** Microsoft 2024 disclosure: average global data center WUE 0.30 L/kWh (down from 0.49 in 2021, a 39% improvement). New zero-water cooling design (introduced August 2024) avoids ~125M L/year per datacenter. Microsoft tracks at global and operating-geography level (Americas, APAC, EMEA), with localized fact sheets in 28 regions.
- **Contribution to factor model:** Reference value for Azure-hosted models (relevant for OpenAI, since OpenAI primarily runs on Azure). Useful comparator for AWS WUE.

---

## C. Peer-reviewed and preprint inference-energy studies

### C.1 Jegham et al. (2025), "How Hungry is AI? Benchmarking Energy, Water, and Carbon Footprint of LLM Inference"

- **URL:** https://arxiv.org/abs/2505.09598
- **Authors:** Nidhal Jegham, Marwan Abdelatti, Chan Young Koh, Lassad Elmoubarki, Abdeltawab Hendawi
- **Submitted:** v1 2025-05-14; **latest:** v6 2025-11-24
- **DOI:** https://doi.org/10.48550/arXiv.2505.09598
- **License:** CC BY 4.0
- **Access date:** 2026-04-28
- **Confidence:** `primary` (preprint, but methodology is transparent and benchmarks are reproducible from public API data)
- **Summary:** An infrastructure-aware benchmarking framework that estimates per-prompt energy, water, and carbon for 30 frontier LLMs by combining public API performance data with company-specific environmental multipliers and inferred hardware configurations. Per the v6 abstract, the most energy-intensive models exceed 29 Wh per long prompt, and the framework includes Claude-family models in the comparison cohort.
- **Contribution to factor model:** The richest cross-vendor inference benchmark we have. Use it for the measured relative structure among the Claude models it covers and to import its methodology treatment of inferred hardware and company-specific PUE/WUE multipliers.
- **Claude coverage (verified against v6 full text, Sweep #3 2026-08-25):** exactly three models: Claude 3.7 Sonnet, Claude 3.5 Sonnet (single Jun-2024 entry; snapshots not distinguished), Claude 3.5 Haiku (Table 4). The paper does NOT cover Claude 3 Opus/Sonnet/Haiku or anything after Feb 2025 from Anthropic; a prior revision of this entry claimed direct coverage of "older Sonnet/Opus generations", which was wrong. Absolute levels carry the Oviedo et al. (C.4) overstatement caveat; see C.1.1 for how the factor model uses these numbers.
- **Note:** Multiple revisions through v6 — the model cohort and absolute numbers shift between versions, so any value cited from this paper must reference a specific arXiv version (e.g., v6) rather than the unversioned identifier.

### C.2 Fernandez et al. (2025), "Energy Considerations of Large Language Model Inference and Efficiency Optimizations" (ACL 2025)

- **URL:** https://arxiv.org/abs/2504.17674 (preprint); https://aclanthology.org/2025.acl-long.1563/ (ACL anthology)
- **Submitted:** 2025-04-24; ACL 2025 long paper
- **Access date:** 2026-04-28
- **Confidence:** `primary` (peer-reviewed, ACL 2025)
- **Summary:** Argues that FLOP-based and theoretical-GPU-utilization estimates of inference energy underestimate real-world consumption by 2–6× due to memory, I/O, and kernel-launch overheads. Reports up to 73% energy reduction from inference optimizations applied appropriately, with strong context-dependence (batch size, draft-model speculation tradeoffs).
- **Contribution to factor model:** Methodological warning. Any factor value we derive from FLOPs or theoretical GPU utilization should be flagged as a likely under-estimate. This paper is the basis for our preference for empirical, vendor-disclosed, or API-token-based methods over derived-from-FLOPs methods.

### C.1.1 Specific values from Jegham et al. v6 used in this factor model

**Prompt-size conventions (corrected Sweep #3, 2026-08-25):** the paper's Section 4.2 defines short = 100 input + 300 output tokens, medium = 1,000 + 1,000, long = 10,000 input + 1,500 output = 11,500 total tokens. An earlier revision of this section stated "roughly 10,300 tokens" for the long prompt; that was paraphrase drift from the paper's word-count gloss (~7,000 words in, ~1,000 out) and is wrong as a token count.

**Claude per-query energy, Table 4 (mean Wh):**

| Model | Short | Medium | Long |
| --- | --- | --- | --- |
| Claude 3.7 Sonnet | 0.950 | 2.989 | 5.671 |
| Claude 3.5 Sonnet | 0.973 | 3.638 | 7.772 |
| Claude 3.5 Haiku | 0.975 | 4.464 | 8.010 |

**Per-token derivation (Sweep #3):** with three (input, output, energy) points per model, solve E = fixed + b x input + c x output exactly. Results: 3.7 Sonnet 146.6 in / 2,724.3 out Wh/MTok; 3.5 Sonnet 266.9 / 3,464.0; 3.5 Haiku 126.1 / 4,822.2. The negative fixed terms for 3.5 Sonnet/Haiku show the underlying relationship is nonlinear, so these are interpolations across the 100-10,000 input-token range, not physical marginal costs. The factor model imports only the RATIOS between these models, pinned at 3.7 Sonnet on the Couch-scale level (see G.1 and C.4); Jegham's absolute levels run ~4x the Couch level, inside the 4-20x overstatement band Oviedo et al. document for this estimate style.

**Non-Claude reference values (per long prompt) retained from the earlier revision:**

| Model | Wh per long prompt | Notes |
| --- | --- | --- |
| LLaMA 3.1 8B | 0.443 | Most efficient model in the cohort; floor reference |
| LLaMA 3.2 1B | 0.552 | Note: differs from 8B due to architecture/serving differences, not just parameter scaling |
| LLaMA 3.2 3B | 0.707 |  |
| LLaMA 405B | 25.202 | Steep param-scale cost |
| GPT-4.1 nano | (most efficient OpenAI-class baseline cited) | Reference for "70× more" comparison statements |
| o3 (OpenAI) | >33 Wh per long prompt | Reasoning model; high overhead |
| GPT-5 (OpenAI) | ~18 Wh per medium response | Higher than all benchmarked except o3 and DeepSeek-R1 |
| DeepSeek-R1 | 29.075 Wh | ~65× more than the most efficient model |
| Claude Sonnet 4.5 (Couch's blended derivation) | ~3 Wh per long prompt (derived) | Cross-validated against Couch's per-token rates |

**Per-token derivation:** to convert per-long-prompt values to Wh/MTok for `environmental-factors.toml`, we divide by the assumed token count of the long prompt (~10,300 tokens) and scale to per-million-token. Example: DeepSeek-R1 at 29.075 Wh / 10,300 tokens × 1,000,000 = 2,823 Wh/MTok blended. We then apportion to input vs output using a typical 7:1 input-to-output ratio for long prompts. **All of this derivation is documented inline in `environmental-factors.toml`.**

### C.1.2 Jegham et al. live dashboard and data repository

- **URLs:** dashboard linked as "Live Dashboard" from https://arxiv.org/html/2505.09598v6 (Power BI; readable only in a browser); data repository https://github.com/Nidhal-Jegham/HowHungryisAIRepo (daily files under `output/`)
- **Access date:** 2026-12-05 (Sweep #4; repository snapshots of 2025-11-15, 2026-01-15 and 2026-07-07 read directly)
- **Confidence:** `secondary` (latency-based estimates from Artificial Analysis speed data; not peer-reviewed in this form)
- **Terms:** the repository README states the dataset is "for research and informational use only" and that commercial use, redistribution or inclusion in commercial products or services requires written permission.
- **Summary:** Carries Claude 4 Opus, 4.1 Opus, 4 Sonnet, 4.5 Sonnet and 4.5 Haiku in addition to the models in the paper. Nothing newer. Last automated data commit 2026-07-07. Every Claude model is assigned the hardware class "Large", so differences between them come from latency alone, and same-day ratios move widely: Haiku 4.5 against Sonnet 4.5 on the medium prompt is 1.05, 0.59 and 0.81 on the three snapshot dates. Opus 4 and 4.1 sit at about 0.9x to 2.0x a Sonnet-class model (4 Sonnet, 4.5 Sonnet or 3.7 Sonnet) across all three dates and all three prompt sizes, with 27 of 33 comparisons between 1.2x and 1.9x; Opus 3 sits at 2.6x to 3.2x 3.7 Sonnet on 2025-11-15.
- **Contribution to factor model:** Answers the Sweep #3 carry-forward question. Not imported as general structure, because of the instability above. The stable Opus signal is the basis of decision D-R7 (research-log.md, Sweep #4; signed off 2026-12-05), which uses the ratios as evidence and reproduces no repository figure in the factor file.

### C.3 Patterson et al. (2021), "Carbon Emissions and Large Neural Network Training"

- **URL:** https://arxiv.org/abs/2104.10350
- **Authors:** David Patterson, Joseph Gonzalez, Quoc Le, et al. (Google + UC Berkeley)
- **Access date:** 2026-04-28
- **Confidence:** `primary` (foundational methodology paper, widely cited)
- **Summary:** Foundational paper on how to account for ML-system carbon emissions, distinguishing training versus inference, geographic-grid effects, processor choice, and datacenter efficiency factors. Identifies that carbon footprint can vary by 100–1000× depending on model architecture, datacenter, and processor choices.
- **Contribution to factor model:** Methodological backbone for thinking about which factors actually matter. Older (2021) and training-focused, but the general factor-decomposition framework — energy × grid carbon intensity × datacenter PUE × WUE — is what we apply.

---

### C.4 Oviedo et al. (2026), "Energy Use of AI Inference, Efficiency Pathways, and Test-Time Scaling" (Microsoft; Joule)

- **URL:** https://arxiv.org/abs/2509.20241 (v1 2025-09-24, v2 2026-06-09); Joule (2026) 102430
- **Access date:** 2026-08-25 (verified against the arXiv abstract, not a secondary summary)
- **Confidence:** `primary` (peer-reviewed, Joule; Microsoft infrastructure authors)
- **Summary:** Bottom-up estimate of production-scale inference energy. Verbatim: "widely cited estimates are overstated by 4-20x"; "For frontier-scale models (>200B parameters) on H100 nodes, we estimate a median energy of 0.31 Wh/query"; test-time scaling at 15x typical query length raises the median 13x to 3.91 Wh; "8-20x line-of-sight energy reductions" across models, serving systems, and hardware.
- **Contribution to factor model:** The load-bearing counterweight to Jegham-style absolute levels. Its 0.31 Wh/query frontier median corroborates Google's 0.24 Wh comprehensive median (B.1), which is the level this file's Couch-derived Claude anchors scale from. Sweep #3 used it to justify importing Jegham's relative structure while rejecting Jegham's absolute level.

### C.5 Llopis (2026), "Accounting for AI Inference in Corporate GHG Inventories" (four-tier Scope 3 methodology)

- **URL:** https://arxiv.org/abs/2606.10660 (submitted 2026-06-09)
- **Access date:** 2026-08-25
- **Confidence:** `secondary` (single-author preprint, SOMA AI)
- **Summary:** Four-tier corporate accounting framework from token-based physical estimation down to spend-based EEIO fallback. Claims spend-based EEIO factors overestimate AI inference emissions "by 10-40x relative to physically derived alternatives."
- **Caveat recorded at ingestion:** the 10-40x claim targets generic EEIO spend-based factors, NOT physical per-query modeling; it is not a critique of Jegham or Elsworth and must not be cited as one. Uses ML.ENERGY Leaderboard v3, EPA eGRID 2023, Ember 2023.
- **Update, Sweep #4 (2026-12-05):** now v4 (2026-11-18) and peer-reviewed: Llopis-Garcia, "Accounting for Purchased Artificial Intelligence Inference in Corporate Greenhouse Gas Inventories: A Token-Based Method," Sustainable Production and Consumption 70 (2026) 320-347, https://doi.org/10.1016/j.spc.2026.11.003. Confidence becomes `primary`. The spend-based overstatement is restated as "1.7 to 12.3 times" (was 10-40x in v1); the mid-class factor is "0.039 kg" CO2e per million billed tokens at the world-average grid; published per-query estimates for a frontier-class model "bracket it at 0.7 to 1.6 times"; and the paper states "accuracy against metered energy is untested." Cite v4 figures, not v1.

### C.6 Jegham et al. TokenPowerBench-adjacent scaling prior (2025, AAAI'26)

- **URL:** https://arxiv.org/abs/2512.03024 (Dec 2025)
- **Access date:** 2026-08-25
- **Confidence:** `secondary` for Claude purposes (open models only; no Anthropic measurement)
- **Summary:** First open benchmark decomposing LLM inference power across prefill/decode at GPU/node/system level; LLaMA-3 energy per token grows ~7.3x across a 70x parameter growth (1B to 70B).
- **Contribution to factor model:** A measured prior for how sublinearly energy scales with parameter count; relevant when reasoning about up-tier extrapolations like the Fable 2x-Opus pricing proxy (a 2x price need not mean 2x energy).

### C.7 Vartziotis et al. (2026), "Re-Reading Is Not Free: Token Traces and Cache-Aware Energy Estimation for LLM Agents in Software Engineering"

- **URL:** https://arxiv.org/abs/2611.20873 (v1, 2026-11-16)
- **Access date:** 2026-12-05 (Sweep #4; full text)
- **Confidence:** `secondary` (preprint; energy is modeled, not measured, and the authors say so)
- **Summary:** Token trace of one engineer's Claude Code use, 9 June to 18 August 2026, nearly one billion tokens. Cached-context reads are 94.8 percent of all API-reported tokens and "For every generated token, approximately 260 cached tokens are read." A cache-aware analytical estimator gives "approximately 250 kWh for the workload, compared with approximately 10 kWh from the output-based estimator EcoLogits, a 25-fold difference largely driven by cached-context reads. Neither estimator has been validated on long cached contexts." For a typical request the cached tokens cost 3.7 Wh as attention reads against 9.3 Wh if processed as fresh input (GPU energy, low bound). Boundary excludes idle serving capacity and cache retention.
- **Contribution to factor model:** The closest published analog to this project's own workload. Evidence that the cache-read term dominates agentic energy and that its true ratio to fresh input may exceed the file's 0.1x. Not a replacement value.

### C.8 Pizzini Cavagna et al. (2026), "The SIMPLE Law for Energy Cost of LLM Inference"

- **URL:** https://arxiv.org/abs/2611.03330 (v2, 2026-11-16; under review)
- **Access date:** 2026-12-05 (Sweep #4; full text)
- **Confidence:** `secondary` (preprint; analytical law fitted to measured H100 traces of an 8B open model)
- **Summary:** "Moving to agentic serving raises energy per request by 13.0×, as both prefill and KV-cache terms grow with input length; prefix caching removes most of the prefill cost (−93%), but not KV-cache cost, so even a cached agentic request costs 4.8× more." In the agentic scenario (68K context, 247 output tokens) the KV-cache term is 86 percent of remaining energy and one more output token costs 11.8x its chat-length cost.
- **Contribution to factor model:** Structural support for C.7: the energy of an output token rises with the context it attends to, which a context-independent per-token factor cannot express. Absolute values are for a small open model and are not transferable.

### C.9 Cho et al. (2026), "Long Live the Librarian! A Persistent Search Sub-Agent for Energy-Efficient Multi-Agent Software Engineering Systems"

- **URL:** https://arxiv.org/abs/2605.27787 (v2, 2026-08-31; EMNLP 2026 main conference)
- **Access date:** 2026-12-05 (Sweep #4; full text, Table 2)
- **Confidence:** `primary` (peer-reviewed; measured), with narrow scope
- **Summary:** Regression of measured per-request GPU energy on uncached input, cached input and output tokens, vLLM with prefix caching, single GPU. Coefficients in mJ per token (uncached, cached, output): 30.50, 1.36, 967 (Qwen 35B-class on A100); 6.43, 0.54, 660 (same model on B200); 33.97, 2.04, 3,512 (27B dense on B200). Cached input is 0.045x to 0.084x of uncached input; output is 32x to 103x.
- **Contribution to factor model:** The only measured cached-versus-uncached split found to date. Supports a cache-read ratio at or somewhat below the file's 0.1x. Low concurrency inflates the output coefficient, so the output ratio is an upper-side figure and is not imported.

### C.10 CLEER: Closed-model Latent Energy Estimation Range (Sustainable AI Group, 2026)

- **URLs:** report https://reports.sustainableaigroup.com/CLEER-Tech-Report (version CLEER-Text-0926, 2026-09-29; Jegham, Koh, Gamazaychikov, Luccioni); data https://github.com/sustainableaigroup/CLEER; terms https://sustainableaigroup.com/cleer_tos
- **Access date:** 2026-12-05 (Sweep #4)
- **Confidence:** `secondary` (technical report, not peer-reviewed; proxy estimates for closed models, direct measurement for open ones)
- **Licence:** methodology CC BY 4.0. Data CC BY-NC 4.0: "Commercial use is not permitted without separate written permission from Sustainable AI Group." The dashboard terms also prohibit using the data to "train, benchmark, or validate a competing energy-estimation methodology or dataset without written permission."
- **Summary:** Measures open models on current GPUs, matches each closed model to open "donor" models, and projects energy from Artificial Analysis speed data. Publishes per-session energy for 51 models over six workloads, 15 of them Claude models (Opus 3, Opus 4 through 4.8, Opus 5, Sonnet 4 through 5, Haiku 3.5 and 4.5, Fable 5), each with a confidence score. The schema states "Per-token energy intensities are not published" and token counts behind the workloads are not published. No rows for Opus 5.5, Sonnet 5.5, Haiku 5.5, Fable 5.1, Fable 5.2 or Mythos. Quarterly releases; the next is named 1226.
- **Contribution to factor model:** None yet, by decision D-R6 (Sweep #4, signed off 2026-12-05): no CLEER figure is reproduced in this repository or used in the factor file unless Sustainable AI Group grants written permission; revisit at release 1226. Recorded because it is the first third-party source to cover current-generation Claude models at all, and because it supersedes the latency-only method of C.1.

## D. Datacenter infrastructure references

### D.1 AWS Sustainability — Data Centers (PUE, WUE, water-positive program)

- **URL:** https://aws.amazon.com/sustainability/data-centers/
- **Org:** Amazon Web Services
- **Access date:** 2026-04-28
- **Confidence:** `primary`
- **Summary:** AWS's published data center efficiency metrics. Reports a 2024 global PUE of 1.15, and progress against the 2030 water-positive commitment (53% in 2024, up from 41% in 2023).
- **Contribution to factor model:** The PUE multiplier we apply to per-token compute energy to get total facility energy. AWS-global is the conservative default; we should also track region-specific PUE where AWS publishes it.

### D.2 2024 Amazon Sustainability Report — AWS summary

- **URL:** https://sustainability.aboutamazon.com/2024-amazon-sustainability-report-aws-summary.pdf
- **Org:** Amazon
- **Access date:** 2026-04-28
- **Confidence:** `primary`
- **Summary:** The AWS-specific section of Amazon's 2024 sustainability report. Source document for the global PUE 1.15 figure and details of regional performance (Americas best site at 1.05, Asia Pacific at 1.07).
- **Contribution to factor model:** Authoritative, citable source for AWS PUE values.

### D.3 Amazon Sustainability — Water Positive Methodology (March 2026)

- **URL:** https://sustainability.aboutamazon.com/water-positive-methodology.pdf
- **Org:** Amazon
- **Access date:** 2026-04-28
- **Confidence:** `primary`
- **Summary:** Updated methodology document for AWS's water-positive accounting, March 2026.
- **Contribution to factor model:** Anchor for our water-usage factor and an audit reference if anyone asks how we derive mL-per-token water values.

### D.3.1 AWS 2024 disclosed WUE (global)

- **URL:** https://aws.amazon.com/sustainability/data-centers/ (also referenced in 2024 Amazon Sustainability Report)
- **Access date:** 2026-04-28
- **Confidence:** `primary`
- **Summary:** AWS 2024 global data center WUE: **0.15 L/kWh** of IT load. 17% improvement from 2023, 40% improvement since 2021. AWS does **not** publish per-region WUE values. Notable regional context: Umatilla, Oregon AWS data centers donate up to 96% of cooling water to local farmers; 18 Loudoun County, Virginia data centers use recycled wastewater.
- **Contribution to factor model:** **Canonical water-per-kWh value for all AWS regions in v0.1.** We apply 0.15 L/kWh uniformly across us-east-1, us-east-2, us-west-2 because per-region WUE is not disclosed. Flagged as a gap in `# UNKNOWN` notes; next research cycle should check whether AWS adds per-region disclosure.

### D.4 AWS Bedrock cross-region inference for Claude (region documentation)

- **URL:** https://docs.aws.amazon.com/bedrock/latest/userguide/inference-profiles-support.html
- **Org:** Amazon Web Services (Bedrock documentation)
- **Access date:** 2026-04-28
- **Confidence:** `primary`
- **Summary:** Documents which AWS regions support Claude inference. As of access date, the US Anthropic Claude geographic profile routes between us-east-1, us-east-2, and us-west-2.
- **Contribution to factor model:** Establishes that Claude inference for US users runs in us-east-1 (N. Virginia), us-east-2 (Ohio), and us-west-2 (Oregon) — the regions whose grid carbon intensity values we should be tracking.

---

### D.5 AWS per-region PUE/WUE disclosure (data years 2024 and 2025)

- **URL:** https://sustainability.aboutamazon.com/products-services/aws-cloud
- **Access date:** 2026-08-25 (Sweep #3)
- **Confidence:** `primary` (first-party operator disclosure; ISO-principles PUE methodology stated on page)
- **Summary:** AWS now publishes per-region annual PUE and WUE. Global 2025: PUE 1.14 (2024: 1.15), WUE 0.12 L/kWh (2024: 0.15). Regions this file models: N. Virginia PUE 1.15/1.15 and WUE 0.12/0.06 (2024/2025); Ohio 1.13/1.12 and 0.10/0.06; Oregon 1.12/1.12 and 0.16/0.12.
- **Contribution to factor model:** Closes the "per-region NOT disclosed" gap flagged since v0.1. Sweep #3 added time-anchored 2024 and 2025 rows per region in `environmental-factors.toml` and narrowed the on-site water band from 50 to 25 percent.
- **Re-verified, Sweep #4 (2026-12-05):** all values unchanged; 2025 is still the latest data year. The page's downloadable figures file (https://sustainability.aboutamazon.com/content/dam/sustainability-marketing-site/12-the-cloud/aws-pue-wue.csv) also carries per-region PUE for 2022 and 2023 (2023: N. Virginia 1.15, Ohio 1.12, Oregon 1.13; 2022: 1.16, 1.12, 1.13) and global WUE of 0.19 (2022) and 0.18 (2023). Per-region WUE starts in 2024. The file's 2023 rows predated this and used global 2024 figures until D-R8 (signed off 2026-12-05) moved them to these values.

### D.6 SpaceX Form S-1/A no. 2: Colossus and Colossus II power and the Anthropic agreement

- **URL:** https://www.sec.gov/Archives/edgar/data/1181412/000162828026040364/spaceexplorationtechnologib.htm
- **Access date:** 2026-12-05 (Sweep #4; read in a browser)
- **Confidence:** `primary` (operator's own registration statement)
- **Summary:** "in May 2026, we entered into Cloud Services Agreements with Anthropic PBC" for capacity across Colossus and Colossus II; "Compute capacity provided includes approximately 325,000 NVIDIA GPUs"; "COLOSSUS and COLOSSUS II collectively provide approximately 1.0 gigawatt of compute power." Power: "COLOSSUS II is capable of operating entirely by our self-built behind-the-meter gigawatt-scale natural gas power plant"; "At COLOSSUS, our grid power capabilities are designed to purchase power from the grid as available, and to rely on our behind-the-meter, self-generated power and Megapack installations when grid power is curtailed." Colossus is in Memphis, Tennessee; Colossus II is in Memphis and Southaven, Mississippi. The filing defines Power Usage Effectiveness but states no value, and gives no water figure.
- **Contribution to factor model:** Primary evidence on how the non-AWS GPU capacity serving Claude is powered. Basis for the Memphis (eGRID SRTV) reference row added under D-R5 (`reference-srtv`).

### D.7 Google data center efficiency page (2025 fleet PUE)

- **URL:** https://datacenters.google/efficiency/
- **Access date:** 2026-12-05 (Sweep #4)
- **Confidence:** `primary`
- **Summary:** "In 2025, the average annual power usage effectiveness for our global fleet of data centers was 1.09." Quarterly and trailing-twelve-month values are published per campus. Google publishes no WUE.
- **Contribution to factor model:** Confirms the 1.09 fleet PUE noted on the Google provider block is current.

## E. Grid carbon intensity references

### E.1 EPA eGRID (Emissions & Generation Resource Integrated Database)

- **URL:** https://www.epa.gov/egrid
- **Org:** US Environmental Protection Agency
- **Access date:** 2026-04-28
- **Confidence:** `primary`
- **Summary:** Authoritative US dataset for power-sector emission rates by grid subregion. As of access date, the latest release is eGRID2023rev2 (released 2025-06-12), containing 2023 data.
- **Contribution to factor model:** Source for grid CO₂e intensity (in lb/MWh or kg/MWh) for the eGRID subregions covering the AWS regions where Claude inference runs (RFC East / SERC Virginia for us-east-1; RFC East for us-east-2; WECC California-Pacific for us-west-2).
- **Note:** eGRID lags real time by roughly 18–24 months. The 2023 vintage data is the most current at the time of this writing.

### E.2 EPA Greenhouse Gas Equivalencies Calculator — Calculations and References

- **URL:** https://www.epa.gov/energy/greenhouse-gas-equivalencies-calculator-calculations-and-references
- **Org:** US Environmental Protection Agency
- **Access date:** 2026-04-28
- **Confidence:** `primary`
- **Summary:** Methodology document accompanying EPA's GHG Equivalencies Calculator, showing how regional eGRID factors are applied.
- **Contribution to factor model:** Reference methodology for converting kWh of grid electricity to gCO₂e emissions in the relevant subregions.

### E.2.1 eGRID2023 summary tables — exact subregion CO2e values used

- **URL:** https://www.epa.gov/system/files/documents/2025-06/summary_tables_rev2.pdf
- **Org:** US Environmental Protection Agency
- **Released:** eGRID2023 on 2025-01-15; Revision 1 on 2025-01-17; Revision 2 (this file) on 2025-06-12, per https://www.epa.gov/egrid/detailed-data. Corrected in Sweep #4 (2026-12-05): earlier revisions of this entry gave 2025-09-29, which matches no EPA release.
- **Access date:** 2026-04-28
- **Confidence:** `primary`
- **Summary:** Subregion-level annual CO₂e output emission rates (lb/MWh) directly extracted from the eGRID2023 summary tables for the AWS regions where Claude inference runs:

| Subregion | Description | CO₂e lb/MWh | kg/kWh | AWS region |
| --- | --- | --- | --- | --- |
| **SRVC** | SERC Virginia/Carolina | 596.3 | **0.270** | us-east-1 (N. Virginia) |
| **RFCW** | RFC West | 916.1 | **0.416** | us-east-2 (Ohio) |
| **NWPP** | WECC Northwest | 635.3 | **0.288** | us-west-2 (Oregon) |
| **CAMX** | WECC California | 430.0 | 0.195 | (reference; no AWS Claude-Anthropic region here) |
| **RFCE** | RFC East (Mid-Atlantic) | 599.2 | 0.272 | (reference) |

- **Contribution to factor model:** **These are the canonical per-region CO₂e values used in `environmental-factors.toml` v0.1**, expressed as `co2e_kg_per_kwh` in `[grid_factors.<region>]` blocks. State-level emission rates (also in the eGRID summary tables) are documented in the file as a sanity-check comparison.

### E.4 eGRID status as of December 2026, and additional eGRID2023 values

- **URLs:** https://www.epa.gov/egrid/detailed-data (page "Last updated on November 24, 2026"); https://www.epa.gov/system/files/documents/2025-06/summary_tables_rev2.pdf
- **Access date:** 2026-12-05 (Sweep #4; PDF SHA-256 113fe8e8741c3ff6e8c533b4a5d442fecfa1bf919eb41a55bb4e86d9fb656cea)
- **Confidence:** `primary`
- **Summary:** eGRID2024 has not been published. The data page is headed "eGRID with 2023 Data" and states: "No further information is available regarding EPA's publication of further eGRID iterations." All values in E.2.1 were re-read from the PDF and match. Additional eGRID2023 values recorded this sweep, total output emission rate, CO2e: SRTV (SERC Tennessee Valley) 903.3 lb/MWh = 0.410 kg/kWh; SRMV (SERC Mississippi Valley) 741.7 lb/MWh = 0.336 kg/kWh. State rates: Tennessee 661.2, Indiana 1,465.5 lb/MWh. SRTV resource mix: 28.2 percent coal, 0.1 oil, 29.8 gas, 32.8 nuclear, 7.6 hydro, 0.7 biomass, 0.8 solar.
- **SRTV history, for the reference row's uncertainty band (Sweep #1 method):** total output CO2e rate 955.6 lb/MWh (eGRID2019), 839.2 (eGRID2020), 938.6 (eGRID2022), 903.3 (eGRID2023); range 12.8 percent of the mean, standard deviation 4.9 percent; band set to 15. Earlier summary tables read 2026-12-05: https://www.epa.gov/sites/default/files/2021-02/documents/egrid2019_summary_tables.pdf, https://www.epa.gov/system/files/documents/2022-01/egrid2020_summary_tables.pdf, https://www.epa.gov/system/files/documents/2024-01/egrid2022_summary_tables.pdf. The same tables reproduce the SRVC range recorded in Sweep #1 (596 to 679).
- **Contribution to factor model:** No change to any existing CO2e row. SRTV is the grid serving Memphis, where Colossus (D.6) is sited; it is the value behind the `reference-srtv` row added under D-R5.
- **Not verified:** third-party reports that EPA has paused eGRID production (Union of Concerned Scientists, 2026-08-03; Climate Action Reserve, 2026-05-14) and an unofficial eGRID2024 rebuilt from EPA's public code (Cornerstone Sustainability Data Initiative, 2026-03-17) were reported by a research runner and not independently opened. Do not cite them for values.

### E.3 EPA GHG Emission Factors Hub

- **URL:** https://www.epa.gov/climateleadership/ghg-emission-factors-hub
- **Org:** US Environmental Protection Agency
- **Access date:** 2026-04-28
- **Confidence:** `primary`
- **Summary:** Centralized list of EPA emission factors for purchased electricity, mobile combustion, transportation, and other GHG inventory categories, refreshed annually (January 2025 update is current).
- **Contribution to factor model:** Cross-check against eGRID values; canonical reference for any non-power-sector emission factors we adopt.

---

## F. Methodology critiques and meta-analyses

### F.1 Fernandez et al., ACL 2025 (see C.2)

Cross-listed here because its principal value to our project is methodological critique of FLOP-based estimates.

### F.2 Towards Data Science: Greenwashing critique of Google Gemini disclosure (see B.3)

Cross-listed for the same reason: methodological critique of Google's August 2025 disclosure.

### F.3 Nature Scientific Reports — "Reconciling the contrasting narratives on the environmental impact of large language models"

- **URL:** https://www.nature.com/articles/s41598-024-76682-6
- **Access date:** 2026-04-28
- **Confidence:** `primary` (peer-reviewed, Nature Scientific Reports)
- **Summary:** Reviews the spread of published estimates for LLM environmental impact and argues for narrowing methodological assumptions to reconcile divergent reports.
- **Contribution to factor model:** Useful framing for why our estimates need ranges, not point values.

### F.4 "Toward Sustainable Generative AI: A Scoping Review of Carbon" (preprint)

- **URL:** https://arxiv.org/pdf/2511.17179
- **Submitted:** 2025-11
- **Access date:** 2026-04-28
- **Confidence:** `secondary` (preprint, not peer-reviewed at access date)
- **Summary:** Scoping review of generative-AI carbon accounting work, intended to consolidate methodologies.
- **Contribution to factor model:** Bibliography aid for the next research cycle. Watch for peer-review status.

---

## F.5 Water — dedicated deep-dive sources

### F.5.1 Li, Yang, Islam, Ren — "Making AI Less 'Thirsty': Uncovering and Addressing the Secret Water Footprint of AI Models"

- **URL (preprint):** https://arxiv.org/abs/2304.03271
- **URL (published):** https://dl.acm.org/doi/10.1145/3724499 (Communications of the ACM)
- **GitHub:** https://github.com/Ren-Research/Making-AI-Less-Thirsty
- **Authors:** Pengfei Li, Jianyi Yang, Mohammad A. Islam, Shaolei Ren (UC Riverside / UT Arlington)
- **Access date:** 2026-04-28
- **Confidence:** `primary` (peer-reviewed in Communications of the ACM)
- **Summary:** Foundational paper on AI water footprint. Distinguishes **direct water** (cooling tower evaporation at the data center) from **indirect water** (cooling tower evaporation at upstream power plants). Reports that training GPT-3 in Microsoft's US data centers can directly evaporate ~700,000 liters of clean freshwater. Projects global AI water demand at 4.2–6.6 billion m³ by 2027.
- **Contribution to factor model:** **The methodological backbone for tokenscale's water accounting.** Specifically:
  - Establishes that water computation must include both direct (data-center cooling) and indirect (power-plant cooling) components.
  - Quantifies AI water consumption mechanisms in a way that supports our `water_l_per_kwh` factor decomposition.
  - The github repository includes worked examples we can verify against.
- **What we don't yet do:** v0.1 only models direct WUE per region. Indirect water (varies by grid mix and power plant cooling type) is a v0.2 enhancement.

### F.5.2 UCR News — "AI programs consume large volumes of scarce water"

- **URL:** https://news.ucr.edu/articles/2023/04/28/ai-programs-consume-large-volumes-scarce-water
- **Access date:** 2026-04-28
- **Confidence:** `secondary` (institutional press release; useful framing of the Ren paper for general audiences)
- **Summary:** UC Riverside press release summarizing the Ren water footprint paper, with quotable claims for the methodology page.
- **Contribution to factor model:** Supplementary; not a numerical input.

### F.5.3 Jegham et al. v6 — DeepSeek water disclosure (cross-cited from C.1)

A specific finding worth surfacing in the water section: Jegham et al. v6 reports that DeepSeek-R1 deployed on DeepSeek's own infrastructure consumes **>200 mL water per long query** vs only **34 mL** for the same model deployed on Azure — an 85% reduction attributable to infrastructure differences (cooling type, PUE, regional WUE). This is the strongest single data point in the literature showing that the choice of inference provider can dominate the choice of model for water impact.

---

### F.5.4 Masanet (2026), "Estimating data center water use: Best practices and critical questions"

- **URL:** https://arxiv.org/abs/2610.04735 (v1, 2026-10-03)
- **Access date:** 2026-12-05 (Sweep #4; PDF full text)
- **Confidence:** `secondary` (single-author preprint review; established author in the field)
- **Summary:** Reviews data center water studies and proposes best practices. On hydropower: a factor "based on gross reservoir evaporation that is completely allocated to hydroelectric generation would lead to a value (84 liters/kWh) that is around twenty times higher than one that is based on net evaporation with equal allocation to all reservoir uses (4.32 liters/kWh)." "The vast majority of studies (85%) that included indirect water use estimates neither acknowledged the presence of, nor explained the evaporation accounting bases associated with, hydroelectric power." A US case study shows "a roughly 24-fold difference in possible outcomes based on observed U.S. study design variations."
- **Contribution to factor model:** Quantifies the hydro-attribution dispute that the indirect-water bands (60 percent for NWPP, 50 for CAMX) exist to cover. The file already discloses its basis (Macknick 2012, gross evaporation fully allocated to power); this paper is the reference for saying so in the paper's own terms in docs/methodology.md.

---

## G. Claude Code-specific analyses

### G.1 Simon P. Couch — "Electricity use of AI coding agents"

- **URL:** https://simonpcouch.com/blog/2026-01-20-cc-impact/
- **Author:** Simon P. Couch
- **Published:** 2026-01-20
- **Access date:** 2026-04-28
- **Confidence:** `secondary` (independent blog analysis, methodology shown but values are extrapolations from third-party benchmarks)
- **Summary:** Couch builds a per-token energy model for Claude Code sessions by scaling published median-query figures (notably the Google Gemini 0.24 Wh anchor) through real Claude Code session token counts pulled from the local JSONL session logs in `~/.claude/`. Reports approximate Wh/MTok by token type (input, cached input, output) for several Claude 4.5-class models, and arrives at a median Claude Code session of ~41 Wh and a typical coding day of ~1,300 Wh.
- **Contribution to factor model:** Closest existing public analog to what `tokenscale` is doing. Provides:
  - A worked methodology for going from per-prompt anchors to per-token rates.
  - Specific Wh/MTok estimates for 4.5-generation models (Opus 4.5, Sonnet 4.5, Haiku 4.5) that we can use as anchor values, with the explicit caveat that Couch's per-token rates are themselves estimates derived from Google's Gemini disclosure plus model-class adjustments.
  - The exact local-disk schema for Claude Code session logs, which the Claude Code engineering side should consume.
- **Caveats:** Couch's methodology is transparent but inherits all the uncertainty of the Gemini anchor. He explicitly excludes water from his analysis. His Opus 4.5 / Sonnet 4.5 values are *not* extrapolatable to Opus 4.6, Opus 4.7, or Sonnet 4.6 without additional reasoning — for those, his work is a starting point, not a destination.

### G.2 Anthropic Climate Score — DitchCarbon

- **URL:** https://ditchcarbon.com/organizations/anthropic
- **Org:** DitchCarbon (third-party climate-disclosure tracker)
- **Access date:** 2026-04-28
- **Confidence:** `secondary` (aggregator, not a primary disclosure)
- **Summary:** Tracks Anthropic's public climate disclosures and assigns a transparency score; surfaces what is and is not reported (no specific carbon emissions, no committed 2030/2050 climate targets at access date).
- **Contribution to factor model:** Independent corroboration of Anthropic's non-disclosure status, useful as a cross-reference to A.1 and A.2.

### G.3 Hannah Ritchie — "What's the carbon footprint of using ChatGPT or Gemini?" (August 2025)

- **URL:** https://hannahritchie.substack.com/p/ai-footprint-august-2025
- **Author:** Hannah Ritchie (Our World in Data)
- **Published:** 2025-08
- **Access date:** 2026-04-28
- **Confidence:** `secondary` (independent analysis by a credentialed climate-data communicator)
- **Summary:** Translates Google's Gemini disclosure into per-user contextual scale (kWh/year for typical chat use, daily-driving equivalents, etc.).
- **Contribution to factor model:** Useful for the dashboard's user-facing framing of "what does this mean in scale terms." Not a numerical input to the factor model itself.

---

### G.4 Zeke Hausfather, "The real energy use of agentic AI" (2026-08-05)

- **URL:** https://www.theclimatebrink.com/p/the-real-energy-use-of-agentic-ai
- **Access date:** 2026-08-25 (Sweep #3)
- **Confidence:** `secondary` (credentialed climate scientist; own measured token counts, third-party conversion factors)
- **Summary:** Eight weeks of the author's own Claude Code transcripts (exact token counts) converted through three factor sets (Watershed tiers, Couch per-token, claude-carbon pricing-inferred). Roughly 150 Wh per prompt (60-290), median session ~600 Wh at ~10M tokens, daily use ~3.0 kWh (1.2-5.9), ~1.1 MWh/year (0.4-2.2).
- **Contribution to factor model:** Session-scale corroboration that agentic use multiplies per-interaction energy by orders of magnitude over chat. Model versions unattributed in the post; context only, not a factor input.

### G.5 mdodkins, "Claude Code Energy Use Estimate" gist (2026-03-09)

- **URL:** https://gist.github.com/mdodkins/9b49624855cc41570c9d1012e0d5d157
- **Access date:** 2026-08-25 (Sweep #3)
- **Confidence:** `secondary` (synthesis gist over Couch, Google, Jegham)
- **Summary:** Per-token factors in the Couch lineage: ~390 Wh/MTok input, ~1,950 Wh/MTok output, ~39 Wh/MTok cache read; median Claude Code session ~41 Wh. Matches this file's 4.5-class Opus values because it draws the same anchors.
- **Contribution to factor model:** Independent replication of the Couch-scale numbers; no new measurement.

### G.6 gwittebolle/claude-carbon (emission-factor tool; Fable extrapolation)

- **URL:** https://github.com/gwittebolle/claude-carbon
- **Access date:** 2026-08-25 (Sweep #3)
- **Confidence:** `secondary`, and explicitly self-described as order-of-magnitude
- **Summary:** gCO2e/MTok factors from a Jegham v6 3-point fit for Sonnet-class, with Opus = 2x Sonnet, Haiku = 0.5x Sonnet, and Fable = 2x Opus, all pricing-ratio extrapolations. The only source found anywhere that names Fable, and it guesses exactly the way this file does.
- **Contribution to factor model:** Corroborates the Fable 2x-Opus heuristic choice (not the value). Also independent confirmation that no Fable/Opus 5 measurement exists.

### G.7 Claude Code Camp, "I measured Claude 4.7's new tokenizer. Here's what it costs you" (2026-04-16)

- **URL:** https://www.claudecodecamp.com/p/i-measured-claude-4-7-s-new-tokenizer-here-s-what-it-costs-you
- **Access date:** 2026-12-05 (Sweep #4)
- **Confidence:** `secondary` (independent measurement, small sample, method shown)
- **Summary:** Same content sent to the token-counting endpoint for claude-opus-4-6 and claude-opus-4-7. Seven real Claude Code samples: "Weighted ratio across all seven: 1.325x (8,254 → 10,937 tokens)," ranging from 1.212 (code diff) to 1.445 (a CLAUDE.md file). Twelve synthetic samples: English prose 1.20, Python 1.29, dense JSON 1.13, tool definitions 1.12, numeric CSV 1.07, Japanese 1.01, Chinese 1.01.
- **Contribution to factor model:** Independent check on Anthropic's "approximately 30%" (A.8) for the content mix this tool sees. Evidence that one factor per model hides a wide per-content and per-language spread.

## What I didn't find / known gaps

- **No Anthropic-published per-query, per-token, per-model, or per-AWS-region environmental data** at access date. This is the load-bearing gap that drives why so many tokenscale factors have to be estimates. Still true at 2026-12-05, including in Anthropic's IPO prospectus (A.5).
- **No peer-reviewed Claude-4.x-family inference benchmark, and no measurement of any Claude 4.x or 5.x model at all** (re-checked Sweep #4, 2026-12-05). Jegham et al. covers older Claude generations directly; its dashboard extends to five 4-generation models by latency-based estimation (C.1.2); CLEER offers proxy estimates through Fable 5 and Opus 5 under a restrictive data licence (C.10). Current generations in the factor file remain extrapolated.
- **No measured energy for cached-prefix reads or cache writes at production scale.** The cache ratios in the factor file follow price multipliers; the only measurement is small-scale (C.9). Tracked in request-for-research.md.
- **No eGRID release after data year 2023, and no EPA commitment to one** (E.4).
- **AWS per-region PUE/WUE: closed as of Sweep #3 (2026-08-25).** AWS now publishes per-region annual values for data years 2024 and 2025 (see D.5); `environmental-factors.toml` carries time-anchored per-region rows. The residual gap is which regions (and now which providers: AWS vs Google TPU vs xAI Colossus) actually serve a given Claude request.
- **No vendor disclosure of model-specific kWh-per-token at any precision** for any model from any vendor. Even Google's disclosure is per "median text prompt," not per token.

These gaps directly inform the `# UNKNOWN` and `# ESTIMATE:` flags in `environmental-factors.toml`.
