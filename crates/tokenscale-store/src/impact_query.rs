//! Per-event time-anchored impact aggregation.
//!
//! The dashboard's daily endpoint needs energy / facility energy / CO₂e /
//! water for every (bucket, model) cell. The Phase 2 kickoff committed
//! to **per-event** factor resolution from day one (rather than the
//! simpler "resolve once per bucket"), so each event locks to whichever
//! `env_factors` and `grid_factors` rows are authoritative at its own
//! `occurred_at`. Within a bucket, that means events on either side of a
//! `valid_from` boundary use different factor rows — and the bucket
//! total is the honest sum, not an averaged-out approximation.
//!
//! Implementation: one SQL query joins each event to its authoritative
//! factor rows via a correlated subquery on `valid_from`, computes the
//! per-event impact inline (Wh / facility-Wh / CO₂e / water), and sums
//! at `(bucket, provider, model)` granularity. Rust is left to do
//! formatting and provenance plumbing — no second pass.
//!
//! This mirrors the math in [`tokenscale_core::compute_impact`] but
//! lifted into SQL for aggregate efficiency. The two paths are
//! intentionally redundant: `compute_impact` is the canonical pure-Rust
//! implementation (used for unit tests and one-off computations);
//! `aggregate_impact_by_bucket` is the bulk path. They must agree on
//! identical inputs — covered by an integration test in the server
//! crate.

use serde::Serialize;
use sqlx::QueryBuilder;

use crate::error::Result;
use crate::queries::{Granularity, ALL_PROVIDERS};
use crate::Database;

/// One row per `(bucket, provider, model)` with token sums, factor-anchored
/// impact totals, and provenance/uncertainty aggregates. All fields are
/// the dashboard's payload, post-aggregation. Null impact fields mean
/// "factor unavailable for one or more events in this bucket" — the
/// caller decides how to render.
#[derive(Debug, Clone, Serialize)]
pub struct ImpactByBucketRow {
    /// `YYYY-MM-DD`, the start date of the bucket.
    pub bucket: String,
    pub provider: String,
    pub model: String,

    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_read_tokens: i64,
    pub cache_write_5m_tokens: i64,
    pub cache_write_1h_tokens: i64,

    /// Pre-PUE per-token energy summed over events using their own
    /// per-event-resolved `wh_per_mtok_*`. Events with a null factor
    /// for a token type contribute zero — same convention as
    /// `compute_impact`.
    pub energy_wh: Option<f64>,

    /// Energy after PUE multiplier. Per event, `COALESCE(gf.pue,
    /// ?fallback_pue)` — so events whose region has no published PUE
    /// fall back to the configured default.
    pub facility_wh: Option<f64>,

    /// `None` when *no* event in the bucket had a non-null
    /// `co2e_kg_per_kwh`. Otherwise the sum, in grams.
    pub co2e_g: Option<f64>,

    /// **Direct** (on-site DC cooling) water in liters. `None` when no
    /// event had a non-null water factor and the fallback WUE was also
    /// unset. Otherwise the sum.
    pub water_l: Option<f64>,

    /// **Indirect** (off-site, power-plant cooling) water in liters per
    /// Ren et al. 2024. `None` when no event in the bucket had a grid
    /// row with `indirect_water_l_per_kwh` published. No fallback —
    /// indirect water is fundamentally region-specific.
    pub indirect_water_l: Option<f64>,

    /// Maximum per-event model-factor uncertainty within the bucket, %.
    /// Used as the energy-side `± X%` band (energy / facility_wh have no
    /// separate grid component to combine with). Also the input to the
    /// quadrature combinations below.
    pub max_uncertainty_pct: i32,

    /// Combined `± %` for `co2e_g`. Quadrature of `max_uncertainty_pct`
    /// (model side) and the configured region's grid CO₂e uncertainty.
    /// See [`tokenscale_core::combine_uncertainty_pct`].
    pub co2e_uncertainty_pct: i32,

    /// Combined `± %` for direct `water_l`. Same combination rule as
    /// `co2e_uncertainty_pct` but with the grid's direct water
    /// uncertainty.
    pub water_uncertainty_pct: i32,

    /// Combined `± %` for `indirect_water_l`. Quadrature of model + grid
    /// indirect-water uncertainty.
    pub indirect_water_uncertainty_pct: i32,

    /// **Per-token-type costs (USD)** for this bucket, each pre-computed
    /// in SQL with per-event time-anchored pricing (v0.1.13). Unpriced
    /// events contribute 0 to each sum (COALESCE in the JOIN); the
    /// `events_missing_pricing` counter and `cost_usd_total` Option
    /// together encode "is this cell's dollar value meaningful?".
    pub cost_usd_input: f64,
    pub cost_usd_output: f64,
    pub cost_usd_cache_read: f64,
    pub cost_usd_cache_write_5m: f64,
    pub cost_usd_cache_write_1h: f64,

    /// Total cost = sum of the five per-token-type costs above.
    /// `None` when **no** event in the bucket had a matching pricing row
    /// (e.g. unknown model, or every event predates the model's launch).
    /// The dashboard renders this as "—" rather than `$0` — same
    /// missingness convention as `co2e_g` and `water_l`.
    pub cost_usd_total: Option<f64>,

    /// Number of events in the bucket with NO matching pricing row.
    /// Per D4, pre-launch events return None from `lookup_pricing`; this
    /// counter is how the dashboard surfaces "X events lacked pricing
    /// at their occurred_at."
    pub events_missing_pricing: i64,

    /// Number of events whose env_factor row was missing entirely
    /// (model isn't in `env_factors` at the event's `occurred_at`).
    /// The dashboard's "models without factors" footer counts these.
    pub events_missing_env_factor: i64,

    /// Number of events that fell back to `defaults.fallback_pue`
    /// because their grid row had `pue IS NULL`. Used to surface the
    /// "X% of events used fallback PUE" provenance flag.
    pub events_using_fallback_pue: i64,

    /// Number of events that fell back to
    /// `defaults.fallback_wue_l_per_kwh` because their grid row had
    /// `water_l_per_kwh IS NULL`.
    pub events_using_fallback_wue: i64,

    pub events_count: i64,
}

/// Inputs the SQL needs from the in-memory factor snapshot — the
/// configured region and the two fallback values from `[defaults]`.
/// Pulled out as a struct so the function signature stays readable.
#[derive(Debug, Clone)]
pub struct ImpactQueryFactors<'a> {
    pub region: &'a str,
    pub fallback_pue: f64,
    /// `None` means "no WUE fallback configured" — events with a null
    /// grid water factor will not contribute to `water_l`.
    pub fallback_wue_l_per_kwh: Option<f64>,
}

/// Aggregate impact by bucket, with per-event time-anchored factor
/// resolution. Mirrors [`crate::queries::daily_usage_breakdown`]'s
/// filtering surface (date window, provider, project list, granularity)
/// so the daily endpoint can present a unified row per (bucket, model)
/// regardless of which view mode the dashboard is rendering.
//
// The body is essentially one big QueryBuilder; splitting it out would
// just shuffle SQL fragments between helpers without making the math
// any clearer.
#[allow(clippy::too_many_lines)]
pub async fn aggregate_impact_by_bucket(
    database: &Database,
    from_date: &str,
    to_date: &str,
    provider_filter: &str,
    project_filter: &[String],
    granularity: Granularity,
    factors: &ImpactQueryFactors<'_>,
) -> Result<Vec<ImpactByBucketRow>> {
    let bucket_expr = granularity.bucket_expression();

    let mut builder: QueryBuilder<sqlx::Sqlite> = QueryBuilder::new("SELECT ");
    builder.push(bucket_expr);
    builder.push(" AS bucket, sources.provider AS provider, events.model AS model,
        COALESCE(SUM(events.input_tokens), 0)            AS input_tokens,
        COALESCE(SUM(events.output_tokens), 0)           AS output_tokens,
        COALESCE(SUM(events.cache_read_tokens), 0)       AS cache_read_tokens,
        COALESCE(SUM(events.cache_write_5m_tokens), 0)   AS cache_write_5m_tokens,
        COALESCE(SUM(events.cache_write_1h_tokens), 0)   AS cache_write_1h_tokens,
        -- Per-event Wh (pre-PUE), summed:
        COALESCE(SUM(
            (events.input_tokens          * COALESCE(ef.wh_per_mtok_input, 0)
           + events.output_tokens         * COALESCE(ef.wh_per_mtok_output, 0)
           + events.cache_read_tokens     * COALESCE(ef.wh_per_mtok_cache_read, 0)
           + events.cache_write_5m_tokens * COALESCE(ef.wh_per_mtok_cache_write_5m, 0)
           + events.cache_write_1h_tokens * COALESCE(ef.wh_per_mtok_cache_write_1h, 0)
            ) / 1000000.0
        ), 0)                                            AS energy_wh,
        -- Facility Wh (energy × PUE; PUE falls back to ?fallback_pue per event):
        COALESCE(SUM(
            (events.input_tokens          * COALESCE(ef.wh_per_mtok_input, 0)
           + events.output_tokens         * COALESCE(ef.wh_per_mtok_output, 0)
           + events.cache_read_tokens     * COALESCE(ef.wh_per_mtok_cache_read, 0)
           + events.cache_write_5m_tokens * COALESCE(ef.wh_per_mtok_cache_write_5m, 0)
           + events.cache_write_1h_tokens * COALESCE(ef.wh_per_mtok_cache_write_1h, 0)
            ) / 1000000.0
            * COALESCE(gf.pue, ");
    builder.push_bind(factors.fallback_pue);
    builder.push(")
        ), 0)                                            AS facility_wh,
        -- CO₂e in grams = facility_wh × kg/kWh. Null when grid co2e is null
        -- — `SUM` over `NULL * x` propagates NULLs to zero contribution; the
        -- outer `SUM` is non-null iff at least one event had a non-null
        -- grid co2e. We then promote the all-zero-with-no-non-null case
        -- back to NULL via a NULLIF on `events_with_co2e`.
        SUM(
            (events.input_tokens          * COALESCE(ef.wh_per_mtok_input, 0)
           + events.output_tokens         * COALESCE(ef.wh_per_mtok_output, 0)
           + events.cache_read_tokens     * COALESCE(ef.wh_per_mtok_cache_read, 0)
           + events.cache_write_5m_tokens * COALESCE(ef.wh_per_mtok_cache_write_5m, 0)
           + events.cache_write_1h_tokens * COALESCE(ef.wh_per_mtok_cache_write_1h, 0)
            ) / 1000000.0
            * COALESCE(gf.pue, ");
    builder.push_bind(factors.fallback_pue);
    builder.push(")
            * gf.co2e_kg_per_kwh
        )                                                AS co2e_g_raw,
        SUM(CASE WHEN gf.co2e_kg_per_kwh IS NULL THEN 0 ELSE 1 END) AS events_with_co2e,
        -- Water in liters = (facility_wh / 1000) × L/kWh. Falls back when
        -- the grid is null, IF the application supplied a fallback WUE.
        SUM(
            (events.input_tokens          * COALESCE(ef.wh_per_mtok_input, 0)
           + events.output_tokens         * COALESCE(ef.wh_per_mtok_output, 0)
           + events.cache_read_tokens     * COALESCE(ef.wh_per_mtok_cache_read, 0)
           + events.cache_write_5m_tokens * COALESCE(ef.wh_per_mtok_cache_write_5m, 0)
           + events.cache_write_1h_tokens * COALESCE(ef.wh_per_mtok_cache_write_1h, 0)
            ) / 1000000.0
            * COALESCE(gf.pue, ");
    builder.push_bind(factors.fallback_pue);
    builder.push(")
            / 1000.0
            * COALESCE(gf.water_l_per_kwh, ");
    // NULL bind preserves the all-or-nothing semantics when no fallback
    // is configured: COALESCE(gf.water, NULL) = gf.water, so events with
    // a null water factor contribute NULL → the SUM treats them as zero
    // contribution. We then promote zero-with-no-non-null to NULL.
    match factors.fallback_wue_l_per_kwh {
        Some(v) => {
            builder.push_bind(v);
        }
        None => {
            builder.push("NULL");
        }
    }
    builder.push(")
        )                                                AS water_l_raw,
        SUM(CASE
                WHEN gf.water_l_per_kwh IS NOT NULL THEN 1
                WHEN ");
    match factors.fallback_wue_l_per_kwh {
        Some(_) => {
            builder.push("1 = 1");
        }
        None => {
            builder.push("1 = 0");
        }
    }
    builder.push(" THEN 1
                ELSE 0
            END)                                         AS events_with_water,
        -- Indirect water (off-site / power-plant cooling) = facility_wh
        -- / 1000 * gf.indirect_water_l_per_kwh. No fallback — when the
        -- grid row doesn't publish indirect water, contribution is
        -- NULL → SUM treats as zero contribution, and we promote
        -- zero-with-no-non-null to NULL on the Rust side.
        SUM(
            (events.input_tokens          * COALESCE(ef.wh_per_mtok_input, 0)
           + events.output_tokens         * COALESCE(ef.wh_per_mtok_output, 0)
           + events.cache_read_tokens     * COALESCE(ef.wh_per_mtok_cache_read, 0)
           + events.cache_write_5m_tokens * COALESCE(ef.wh_per_mtok_cache_write_5m, 0)
           + events.cache_write_1h_tokens * COALESCE(ef.wh_per_mtok_cache_write_1h, 0)
            ) / 1000000.0
            * COALESCE(gf.pue, ");
    builder.push_bind(factors.fallback_pue);
    builder.push(")
            / 1000.0
            * gf.indirect_water_l_per_kwh
        )                                                AS indirect_water_l_raw,
        SUM(CASE WHEN gf.indirect_water_l_per_kwh IS NOT NULL THEN 1 ELSE 0 END) AS events_with_indirect_water,
        COALESCE(MAX(ef.uncertainty_range_pct), 0)             AS max_uncertainty_pct,
        -- Grid uncertainty is region-constant across the bucket (same
        -- configured region for every event), so MAX is just a way to
        -- pull the row value through aggregation.
        COALESCE(MAX(gf.co2e_uncertainty_range_pct), 0)            AS grid_co2e_uncertainty_pct,
        COALESCE(MAX(gf.water_uncertainty_range_pct), 0)           AS grid_water_uncertainty_pct,
        COALESCE(MAX(gf.indirect_water_uncertainty_range_pct), 0)  AS grid_indirect_water_uncertainty_pct,
        -- Phase C cost-computation. Each token-type cost is
        -- `tokens × rate / 1e6`, with cache-write rates derived as
        -- `input × multiplier`. COALESCE(rate, 0) lets the bucket-level
        -- SUM treat unpriced events as zero contribution; the
        -- `events_missing_pricing` counter tracks the count so cook()
        -- can promote the all-missing case back to None. We sum each
        -- token type separately so the stack-by-token-type Cost (USD)
        -- view can render its segments without re-deriving the math —
        -- the total is just the Rust-side sum of the five.
        SUM(events.input_tokens * COALESCE(pr.input_usd_per_mtok, 0) / 1000000.0)
                                                         AS cost_usd_input,
        SUM(events.output_tokens * COALESCE(pr.output_usd_per_mtok, 0) / 1000000.0)
                                                         AS cost_usd_output,
        SUM(events.cache_read_tokens * COALESCE(pr.cache_read_usd_per_mtok, 0) / 1000000.0)
                                                         AS cost_usd_cache_read,
        SUM(events.cache_write_5m_tokens * COALESCE(pr.cache_write_5m_multiplier, 0)
                                         * COALESCE(pr.input_usd_per_mtok, 0) / 1000000.0)
                                                         AS cost_usd_cache_write_5m,
        SUM(events.cache_write_1h_tokens * COALESCE(pr.cache_write_1h_multiplier, 0)
                                         * COALESCE(pr.input_usd_per_mtok, 0) / 1000000.0)
                                                         AS cost_usd_cache_write_1h,
        SUM(CASE WHEN pr.id IS NULL THEN 1 ELSE 0 END)   AS events_missing_pricing,
        SUM(CASE WHEN ef.id IS NULL THEN 1 ELSE 0 END)   AS events_missing_env_factor,
        SUM(CASE WHEN gf.pue IS NULL THEN 1 ELSE 0 END)  AS events_using_fallback_pue,
        SUM(CASE WHEN gf.water_l_per_kwh IS NULL THEN 1 ELSE 0 END) AS events_using_fallback_wue,
        COUNT(*)                                         AS events_count
       FROM events
       JOIN sources ON sources.kind = events.source
       -- D1: map alias model IDs to their canonical row key. events.model
       -- stays raw for grouping/display; only resolution uses the mapping.
       LEFT JOIN model_aliases ma
              ON ma.provider = sources.provider
             AND ma.raw = events.model
       LEFT JOIN env_factors ef
              ON ef.provider = sources.provider
             AND ef.model = COALESCE(ma.canonical, events.model)
             AND ef.valid_from = (
                 SELECT MAX(valid_from) FROM env_factors
                  WHERE provider = sources.provider
                    AND model = COALESCE(ma.canonical, events.model)
                    AND valid_from <= date(events.occurred_at)
             )
       -- Phase C: per-event time-anchored pricing join, same shape as
       -- env_factors above. The correlated subquery picks the row whose
       -- valid_from is the latest date ≤ event.occurred_at. Pre-launch
       -- events (no qualifying row) fall through as NULL, the
       -- COALESCE in the cost SUM treats them as zero contribution,
       -- and the events_missing_pricing counter tracks the count.
       LEFT JOIN pricing pr
              ON pr.provider = sources.provider
             AND pr.model = COALESCE(ma.canonical, events.model)
             AND pr.valid_from = (
                 SELECT MAX(valid_from) FROM pricing
                  WHERE provider = sources.provider
                    AND model = COALESCE(ma.canonical, events.model)
                    AND valid_from <= date(events.occurred_at)
             )
       LEFT JOIN grid_factors gf
              ON gf.region = ");
    builder.push_bind(factors.region.to_owned());
    builder.push("
             AND gf.valid_from = (
                 SELECT MAX(valid_from) FROM grid_factors
                  WHERE region = ");
    builder.push_bind(factors.region.to_owned());
    builder.push("
                    AND valid_from <= date(events.occurred_at)
             )
      WHERE date(events.occurred_at) BETWEEN ");
    builder.push_bind(from_date.to_owned());
    builder.push(" AND ");
    builder.push_bind(to_date.to_owned());
    builder.push(" AND (");
    builder.push_bind(provider_filter.to_owned());
    builder.push(" = ");
    builder.push_bind(ALL_PROVIDERS.to_owned());
    builder.push(" OR sources.provider = ");
    builder.push_bind(provider_filter.to_owned());
    builder.push(")");

    if !project_filter.is_empty() {
        builder.push(" AND events.project_id IN (");
        let mut separated = builder.separated(", ");
        for project in project_filter {
            separated.push_bind(project.clone());
        }
        separated.push_unseparated(")");
    }

    builder.push(
        " GROUP BY bucket, sources.provider, events.model
          ORDER BY bucket ASC, events.model ASC",
    );

    let raw_rows: Vec<RawImpactByBucketRow> =
        builder.build_query_as().fetch_all(database.pool()).await?;

    Ok(raw_rows.into_iter().map(RawImpactByBucketRow::cook).collect())
}

#[derive(sqlx::FromRow)]
struct RawImpactByBucketRow {
    bucket: String,
    provider: String,
    model: String,
    input_tokens: i64,
    output_tokens: i64,
    cache_read_tokens: i64,
    cache_write_5m_tokens: i64,
    cache_write_1h_tokens: i64,
    energy_wh: f64,
    facility_wh: f64,
    co2e_g_raw: Option<f64>,
    events_with_co2e: i64,
    water_l_raw: Option<f64>,
    events_with_water: i64,
    indirect_water_l_raw: Option<f64>,
    events_with_indirect_water: i64,
    cost_usd_input: f64,
    cost_usd_output: f64,
    cost_usd_cache_read: f64,
    cost_usd_cache_write_5m: f64,
    cost_usd_cache_write_1h: f64,
    events_missing_pricing: i64,
    max_uncertainty_pct: i32,
    grid_co2e_uncertainty_pct: i32,
    grid_water_uncertainty_pct: i32,
    grid_indirect_water_uncertainty_pct: i32,
    events_missing_env_factor: i64,
    events_using_fallback_pue: i64,
    events_using_fallback_wue: i64,
    events_count: i64,
}

impl RawImpactByBucketRow {
    fn cook(self) -> ImpactByBucketRow {
        // Promote "all events had null co2e" back to None so the
        // dashboard renders "—" rather than 0 g.
        let co2e_g = if self.events_with_co2e > 0 {
            self.co2e_g_raw
        } else {
            None
        };
        let water_l = if self.events_with_water > 0 {
            self.water_l_raw
        } else {
            None
        };
        let indirect_water_l = if self.events_with_indirect_water > 0 {
            self.indirect_water_l_raw
        } else {
            None
        };

        // Cost is `None` only when EVERY event in the cell missed
        // pricing — e.g. the whole bucket is pre-launch, or the model
        // has no pricing row at all. If even one event hit a row, the
        // sum is meaningful (the other events contributed $0 to that
        // sum via COALESCE in the SQL). Same shape as water_l above.
        // Total is just the sum of the five per-type SUMs; doing the
        // addition in Rust avoids a sixth redundant SUM in SQL.
        let cost_usd_total = if self.events_missing_pricing < self.events_count {
            Some(
                self.cost_usd_input
                    + self.cost_usd_output
                    + self.cost_usd_cache_read
                    + self.cost_usd_cache_write_5m
                    + self.cost_usd_cache_write_1h,
            )
        } else {
            None
        };

        let co2e_uncertainty_pct = tokenscale_core::combine_uncertainty_pct(
            self.max_uncertainty_pct,
            self.grid_co2e_uncertainty_pct,
        );
        let water_uncertainty_pct = tokenscale_core::combine_uncertainty_pct(
            self.max_uncertainty_pct,
            self.grid_water_uncertainty_pct,
        );
        let indirect_water_uncertainty_pct = tokenscale_core::combine_uncertainty_pct(
            self.max_uncertainty_pct,
            self.grid_indirect_water_uncertainty_pct,
        );

        ImpactByBucketRow {
            bucket: self.bucket,
            provider: self.provider,
            model: self.model,
            input_tokens: self.input_tokens,
            output_tokens: self.output_tokens,
            cache_read_tokens: self.cache_read_tokens,
            cache_write_5m_tokens: self.cache_write_5m_tokens,
            cache_write_1h_tokens: self.cache_write_1h_tokens,
            // D7 (v0.1.20): energy follows the same missingness convention
            // as co2e / water. None when NO event in the cell had a factor
            // row, so an unfactored model renders as missing rather than a
            // silent 0 Wh next to real dollar figures.
            energy_wh: if self.events_missing_env_factor < self.events_count { Some(self.energy_wh) } else { None },
            facility_wh: if self.events_missing_env_factor < self.events_count { Some(self.facility_wh) } else { None },
            co2e_g,
            water_l,
            indirect_water_l,
            max_uncertainty_pct: self.max_uncertainty_pct,
            co2e_uncertainty_pct,
            water_uncertainty_pct,
            indirect_water_uncertainty_pct,
            cost_usd_input: self.cost_usd_input,
            cost_usd_output: self.cost_usd_output,
            cost_usd_cache_read: self.cost_usd_cache_read,
            cost_usd_cache_write_5m: self.cost_usd_cache_write_5m,
            cost_usd_cache_write_1h: self.cost_usd_cache_write_1h,
            cost_usd_total,
            events_missing_pricing: self.events_missing_pricing,
            events_missing_env_factor: self.events_missing_env_factor,
            events_using_fallback_pue: self.events_using_fallback_pue,
            events_using_fallback_wue: self.events_using_fallback_wue,
            events_count: self.events_count,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};
    use tokenscale_core::{Event, EnvironmentalFactorsFile};

    use crate::insert_events;
    use crate::sync_environmental_factors;

    const PROD_TOML: &str = r#"
schema_version = 1
file_status = "production"

[providers.anthropic]
display_name = "Anthropic"

[providers.anthropic.models."claude-sonnet-4-6"]
display_name = "Claude Sonnet 4.6"
valid_from = "2026-01-01"
source_doc = "docs/sources.md#G.1"
wh_per_mtok_input = 0.5
wh_per_mtok_output = 2.0
wh_per_mtok_cache_read = 0.05
wh_per_mtok_cache_write_5m = 0.5
wh_per_mtok_cache_write_1h = 0.5
uncertainty_range_pct = 35
confidence = "secondary"

[[grid_factors."us-east-1"]]
display_name = "AWS US East"
valid_from = "2026-01-01"
source_accessed_at = "2026-01-01"
co2e_kg_per_kwh = 0.30
water_l_per_kwh = 0.20
pue = 1.15
egrid_subregion = "SRVC"
egrid_subregion_full_name = "SERC Virginia/Carolina"
"#;

    fn event(model: &str, day: u32, input: u64, output: u64) -> Event {
        Event {
            source: "claude_code".to_owned(),
            occurred_at: Utc.with_ymd_and_hms(2026, 4, day, 12, 0, 0).unwrap(),
            model: model.to_owned(),
            input_tokens: input,
            output_tokens: output,
            cache_read_tokens: 0,
            cache_write_5m_tokens: 0,
            cache_write_1h_tokens: 0,
            request_id: Some(format!("req-{model}-{day}-{input}-{output}")),
            content_hash: None,
            session_id: None,
            project_id: None,
            workspace_id: None,
            api_key_id: None,
            uuid: None,
            parent_uuid: None,
            git_branch: None,
            raw: None,
            captures: tokenscale_core::EventCaptures::default(),
            usage: tokenscale_core::UsageExtras::default(),
        }
    }

    fn factors() -> ImpactQueryFactors<'static> {
        ImpactQueryFactors {
            region: "us-east-1",
            fallback_pue: 1.15,
            fallback_wue_l_per_kwh: Some(0.15),
        }
    }

    #[tokio::test]
    async fn aggregates_one_bucket_with_known_inputs() {
        let database = Database::open_in_memory_for_tests().await.unwrap();
        let factors_file = EnvironmentalFactorsFile::parse(PROD_TOML).unwrap();
        sync_environmental_factors(&database, &factors_file)
            .await
            .unwrap();

        // 1M input + 100K output on Apr 21.
        // energy_wh = 1_000_000 * 0.5/1e6 + 100_000 * 2.0/1e6 = 0.5 + 0.2 = 0.7
        // facility_wh = 0.7 * 1.15 = 0.805
        // co2e_g = 0.805 * 0.30 = 0.2415
        // water_l = (0.805/1000) * 0.20 = 0.000161
        insert_events(&database, &[event("claude-sonnet-4-6", 21, 1_000_000, 100_000)])
            .await
            .unwrap();

        let rows = aggregate_impact_by_bucket(
            &database,
            "2026-04-01",
            "2026-04-30",
            ALL_PROVIDERS,
            &[],
            Granularity::Day,
            &factors(),
        )
        .await
        .unwrap();

        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(row.bucket, "2026-04-21");
        assert_eq!(row.model, "claude-sonnet-4-6");
        assert_eq!(row.input_tokens, 1_000_000);
        assert_eq!(row.output_tokens, 100_000);
        let energy_wh = row.energy_wh.expect("energy populated");
        assert!((energy_wh - 0.7).abs() < 1e-9, "energy_wh={energy_wh}");
        assert!(
            (row.facility_wh.expect("facility populated") - 0.805).abs() < 1e-9,
            "facility_wh={:?}",
            row.facility_wh
        );
        let co2e = row.co2e_g.expect("co2e populated");
        assert!((co2e - 0.2415).abs() < 1e-9, "co2e={co2e}");
        let water = row.water_l.expect("water populated");
        assert!((water - 0.000_161).abs() < 1e-12, "water={water}");
        assert_eq!(row.max_uncertainty_pct, 35);
        assert_eq!(row.events_missing_env_factor, 0);
        assert_eq!(row.events_using_fallback_pue, 0);
        assert_eq!(row.events_using_fallback_wue, 0);
        assert_eq!(row.events_count, 1);
    }

    #[tokio::test]
    async fn cost_usd_is_pre_computed_per_event_via_pricing_join() {
        // Phase C regression: per-event time-anchored pricing flows
        // through the SQL aggregate. 1M input + 100K output on Sonnet
        // 4.6 at $3/$15 per MTok should yield:
        //   input cost  = 1_000_000 × 3 / 1e6  = 3.00
        //   output cost = 100_000   × 15 / 1e6 = 1.50
        //   total       = 4.50
        use crate::sync_pricing;
        use tokenscale_core::PricingFile;

        const PRICING_TOML: &str = r#"
schema_version = 1
file_status = "production"

[providers.anthropic]
display_name = "Anthropic"

[providers.anthropic.models."claude-sonnet-4-6"]
display_name              = "Claude Sonnet 4.6"
valid_from                = "2025-09-01"
input_usd_per_mtok        = 3.00
output_usd_per_mtok       = 15.00
cache_read_usd_per_mtok   = 0.30
cache_write_5m_multiplier = 1.25
cache_write_1h_multiplier = 2.00
source_url                = "https://platform.claude.com/docs/en/about-claude/pricing"
source_accessed_at        = "2026-05-18"
"#;
        let database = Database::open_in_memory_for_tests().await.unwrap();
        let factors_file = EnvironmentalFactorsFile::parse(PROD_TOML).unwrap();
        sync_environmental_factors(&database, &factors_file).await.unwrap();
        let pricing = PricingFile::parse(PRICING_TOML).unwrap();
        sync_pricing(&database, &pricing).await.unwrap();

        insert_events(&database, &[event("claude-sonnet-4-6", 21, 1_000_000, 100_000)])
            .await
            .unwrap();

        let rows = aggregate_impact_by_bucket(
            &database,
            "2026-04-01",
            "2026-04-30",
            ALL_PROVIDERS,
            &[],
            Granularity::Day,
            &factors(),
        )
        .await
        .unwrap();
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        let cost = row.cost_usd_total.expect("cost populated");
        assert!((cost - 4.50).abs() < 1e-9, "cost_usd_total={cost}");
        assert_eq!(row.events_missing_pricing, 0);
    }

    #[tokio::test]
    async fn cost_usd_is_none_when_event_predates_pricing_valid_from() {
        // D4 regression: a pre-launch event (event date < every
        // pricing.valid_from for its model) → no matching row → cost
        // contribution NULL → events_missing_pricing == events_count
        // → cook() promotes cost_usd_total to None.
        use crate::sync_pricing;
        use tokenscale_core::PricingFile;

        const PRICING_TOML: &str = r#"
schema_version = 1
file_status = "production"

[providers.anthropic]
display_name = "Anthropic"

[providers.anthropic.models."claude-sonnet-4-6"]
display_name              = "Claude Sonnet 4.6"
valid_from                = "2099-01-01"
input_usd_per_mtok        = 3.00
output_usd_per_mtok       = 15.00
cache_read_usd_per_mtok   = 0.30
cache_write_5m_multiplier = 1.25
cache_write_1h_multiplier = 2.00
source_url                = "https://example"
source_accessed_at        = "2026-05-18"
"#;
        let database = Database::open_in_memory_for_tests().await.unwrap();
        let factors_file = EnvironmentalFactorsFile::parse(PROD_TOML).unwrap();
        sync_environmental_factors(&database, &factors_file).await.unwrap();
        let pricing = PricingFile::parse(PRICING_TOML).unwrap();
        sync_pricing(&database, &pricing).await.unwrap();

        insert_events(&database, &[event("claude-sonnet-4-6", 21, 1_000_000, 100_000)])
            .await
            .unwrap();

        let rows = aggregate_impact_by_bucket(
            &database,
            "2026-04-01",
            "2026-04-30",
            ALL_PROVIDERS,
            &[],
            Granularity::Day,
            &factors(),
        )
        .await
        .unwrap();
        let row = &rows[0];
        assert!(row.cost_usd_total.is_none(), "pre-launch cost must be None");
        assert_eq!(row.events_missing_pricing, 1);
    }

    // Helper for the sum-invariant tests below — same as `event()` but
    // accepts cache-token fields so a single test can exercise all five
    // token types in one row.
    fn event_with_caches(
        model: &str,
        day: u32,
        request_id: &str,
        input: u64,
        output: u64,
        cache_read: u64,
        cache_write_5m: u64,
        cache_write_1h: u64,
    ) -> Event {
        Event {
            source: "claude_code".to_owned(),
            occurred_at: Utc.with_ymd_and_hms(2026, 4, day, 12, 0, 0).unwrap(),
            model: model.to_owned(),
            input_tokens: input,
            output_tokens: output,
            cache_read_tokens: cache_read,
            cache_write_5m_tokens: cache_write_5m,
            cache_write_1h_tokens: cache_write_1h,
            request_id: Some(request_id.to_owned()),
            content_hash: None,
            session_id: None,
            project_id: None,
            workspace_id: None,
            api_key_id: None,
            uuid: None,
            parent_uuid: None,
            git_branch: None,
            raw: None,
            captures: tokenscale_core::EventCaptures::default(),
            usage: tokenscale_core::UsageExtras::default(),
        }
    }

    // ----------------------------------------------------------------
    // Issue #2 — cost_usd_total per-token-type sum invariant.
    //
    // The release notes claim "the five per-token-type fields sum
    // exactly to costUsdTotal." That arithmetic happens in
    // RawImpactByBucketRow::cook() (`Some(input + output + read +
    // 5m + 1h)`). True today, but the day someone refactors the SQL
    // SUM expressions or the cook() arithmetic, the invariant breaks
    // silently — the per-type stack chart would still render, but
    // segments wouldn't sum to the headline number. These tests
    // pin the invariant against any such future regression.
    // ----------------------------------------------------------------

    #[tokio::test]
    async fn per_token_type_costs_sum_to_total() {
        use crate::sync_pricing;
        use tokenscale_core::PricingFile;

        const PRICING_TOML: &str = r#"
schema_version = 1
file_status = "production"

[providers.anthropic]
display_name = "Anthropic"

[providers.anthropic.models."claude-sonnet-4-6"]
display_name              = "Claude Sonnet 4.6"
valid_from                = "2025-09-01"
input_usd_per_mtok        = 3.00
output_usd_per_mtok       = 15.00
cache_read_usd_per_mtok   = 0.30
cache_write_5m_multiplier = 1.25
cache_write_1h_multiplier = 2.00
source_url                = "x"
source_accessed_at        = "2026-05-18"
"#;
        let database = Database::open_in_memory_for_tests().await.unwrap();
        let factors_file = EnvironmentalFactorsFile::parse(PROD_TOML).unwrap();
        sync_environmental_factors(&database, &factors_file).await.unwrap();
        sync_pricing(&database, &PricingFile::parse(PRICING_TOML).unwrap())
            .await
            .unwrap();

        // All five token types non-zero. A 1M-of-each load gives
        // tidy round numbers per type so a manual check is easy:
        //   input     = 1_000_000 × 3   / 1e6 = 3.00
        //   output    = 1_000_000 × 15  / 1e6 = 15.00
        //   cache_read = 1_000_000 × 0.3 / 1e6 = 0.30
        //   cache_5m  = 1_000_000 × 1.25 × 3 / 1e6 = 3.75
        //   cache_1h  = 1_000_000 × 2.00 × 3 / 1e6 = 6.00
        //   total     = 28.05
        insert_events(
            &database,
            &[event_with_caches(
                "claude-sonnet-4-6", 21, "r1",
                1_000_000, 1_000_000, 1_000_000, 1_000_000, 1_000_000,
            )],
        )
        .await
        .unwrap();

        let rows = aggregate_impact_by_bucket(
            &database, "2026-04-01", "2026-04-30",
            ALL_PROVIDERS, &[], Granularity::Day, &factors(),
        )
        .await
        .unwrap();
        assert_eq!(rows.len(), 1);
        let row = &rows[0];

        let total = row.cost_usd_total.expect("priced cell must have total");
        let sum = row.cost_usd_input
            + row.cost_usd_output
            + row.cost_usd_cache_read
            + row.cost_usd_cache_write_5m
            + row.cost_usd_cache_write_1h;
        // f64 addition over five terms — a few ULPs of rounding is
        // acceptable but anything larger is a real divergence between
        // the per-type SUMs and the cook()-computed total.
        assert!(
            (sum - total).abs() < 1e-9,
            "per-type sum {sum} must equal cost_usd_total {total} (Δ={})",
            sum - total,
        );

        // And the documented per-type values themselves are correct.
        assert!((row.cost_usd_input - 3.00).abs() < 1e-9);
        assert!((row.cost_usd_output - 15.00).abs() < 1e-9);
        assert!((row.cost_usd_cache_read - 0.30).abs() < 1e-9);
        assert!((row.cost_usd_cache_write_5m - 3.75).abs() < 1e-9);
        assert!((row.cost_usd_cache_write_1h - 6.00).abs() < 1e-9);
        assert!((total - 28.05).abs() < 1e-9);
    }

    #[tokio::test]
    async fn multi_row_per_type_sum_invariant_holds() {
        use crate::sync_pricing;
        use tokenscale_core::PricingFile;

        const PRICING_TOML: &str = r#"
schema_version = 1
file_status = "production"

[providers.anthropic]
display_name = "Anthropic"

[providers.anthropic.models."claude-sonnet-4-6"]
display_name              = "Claude Sonnet 4.6"
valid_from                = "2025-09-01"
input_usd_per_mtok        = 3.00
output_usd_per_mtok       = 15.00
cache_read_usd_per_mtok   = 0.30
cache_write_5m_multiplier = 1.25
cache_write_1h_multiplier = 2.00
source_url                = "x"
source_accessed_at        = "2026-05-18"
"#;
        let database = Database::open_in_memory_for_tests().await.unwrap();
        let factors_file = EnvironmentalFactorsFile::parse(PROD_TOML).unwrap();
        sync_environmental_factors(&database, &factors_file).await.unwrap();
        sync_pricing(&database, &PricingFile::parse(PRICING_TOML).unwrap())
            .await
            .unwrap();

        // Spans a week (Apr 20–26), one event per day with varied
        // mixes of the five token types — produces 7 bucket rows that
        // must each independently satisfy the sum invariant.
        let events: Vec<Event> = (20..=26)
            .map(|day| {
                event_with_caches(
                    "claude-sonnet-4-6", day,
                    &format!("r-{day}"),
                    100_000 * u64::from(day),
                    50_000 * u64::from(day),
                    200_000 * u64::from(day),
                    30_000 * u64::from(day),
                    10_000 * u64::from(day),
                )
            })
            .collect();
        insert_events(&database, &events).await.unwrap();

        let rows = aggregate_impact_by_bucket(
            &database, "2026-04-20", "2026-04-26",
            ALL_PROVIDERS, &[], Granularity::Day, &factors(),
        )
        .await
        .unwrap();
        assert_eq!(rows.len(), 7, "one row per day in the week");

        for row in &rows {
            let total = row.cost_usd_total
                .unwrap_or_else(|| panic!("row {} must have total", row.bucket));
            let sum = row.cost_usd_input
                + row.cost_usd_output
                + row.cost_usd_cache_read
                + row.cost_usd_cache_write_5m
                + row.cost_usd_cache_write_1h;
            assert!(
                (sum - total).abs() < 1e-9,
                "row {}: per-type sum {sum} must equal total {total} (Δ={})",
                row.bucket, sum - total,
            );
        }
    }

    #[tokio::test]
    async fn partial_cell_sums_priced_events_keeping_total_non_null() {
        // Issue #2 bonus + the partial-cell behavior asserted in the
        // v0.1.13 release notes: "A partially-priced cell (some
        // priced events, some pre-launch) sums only the priced events
        // and is not null; the eventsMissingPricing count reports how
        // many were unpriced."
        //
        // Two events on Apr 21 — one priced (after launch_date), one
        // pre-launch — same model and bucket. Expect:
        //   * cost_usd_total = Some(priced_event_cost)
        //   * events_missing_pricing = 1
        //   * sum invariant still holds (unpriced event contributes
        //     0 to each per-type SUM via the SQL COALESCE)
        use crate::sync_pricing;
        use tokenscale_core::PricingFile;

        const PRICING_TOML: &str = r#"
schema_version = 1
file_status = "production"

[providers.anthropic]
display_name = "Anthropic"

[providers.anthropic.models."claude-sonnet-4-6"]
display_name              = "Claude Sonnet 4.6"
valid_from                = "2026-04-15"
input_usd_per_mtok        = 3.00
output_usd_per_mtok       = 15.00
cache_read_usd_per_mtok   = 0.30
cache_write_5m_multiplier = 1.25
cache_write_1h_multiplier = 2.00
source_url                = "x"
source_accessed_at        = "2026-05-18"
"#;
        let database = Database::open_in_memory_for_tests().await.unwrap();
        let factors_file = EnvironmentalFactorsFile::parse(PROD_TOML).unwrap();
        sync_environmental_factors(&database, &factors_file).await.unwrap();
        sync_pricing(&database, &PricingFile::parse(PRICING_TOML).unwrap())
            .await
            .unwrap();

        // valid_from is 2026-04-15. Pre-launch event date Apr 10
        // (would resolve to no pricing row); priced event on Apr 21.
        // Both at the same bucket date for the Day granularity so
        // they share a row IFF we put them on the same date — but a
        // pre-launch event must be on a different day or the bucket
        // is the same date. To get them in ONE bucket-row, both
        // events need to fall in the same day. Solution: weekly
        // granularity. Apr 7 (pre-launch) and Apr 8 (post-launch)
        // would be in different ISO weeks, so we use Apr 13 (Mon,
        // pre-launch, < 2026-04-15) and Apr 18 (Sat) — same ISO
        // week starting Apr 13.
        let pre_launch = event_with_caches(
            "claude-sonnet-4-6", 13, "r-pre",
            1_000_000, 1_000_000, 0, 0, 0,
        );
        let priced = event_with_caches(
            "claude-sonnet-4-6", 18, "r-post",
            500_000, 200_000, 0, 0, 0,
        );
        insert_events(&database, &[pre_launch, priced]).await.unwrap();

        let rows = aggregate_impact_by_bucket(
            &database, "2026-04-01", "2026-04-30",
            ALL_PROVIDERS, &[], Granularity::Week, &factors(),
        )
        .await
        .unwrap();
        // Both events in the same ISO week → one bucket-row.
        assert_eq!(rows.len(), 1, "two events in same week → one bucket-row");
        let row = &rows[0];

        // Two events total, one pre-launch (no matching pricing row).
        assert_eq!(row.events_count, 2);
        assert_eq!(
            row.events_missing_pricing, 1,
            "one event pre-dates valid_from and must be counted as missing",
        );

        // Cost is non-null — partial cell does NOT promote to None.
        let total = row.cost_usd_total
            .expect("partial cell must keep total non-null");

        // Total reflects ONLY the priced event:
        //   priced input cost  = 500_000 × 3   / 1e6 = 1.50
        //   priced output cost = 200_000 × 15  / 1e6 = 3.00
        //   total              = 4.50
        assert!(
            (total - 4.50).abs() < 1e-9,
            "partial-cell total must include only priced events; got {total}",
        );

        // Sum invariant still holds — unpriced event contributed 0
        // to each per-type SUM via SQL COALESCE.
        let sum = row.cost_usd_input
            + row.cost_usd_output
            + row.cost_usd_cache_read
            + row.cost_usd_cache_write_5m
            + row.cost_usd_cache_write_1h;
        assert!(
            (sum - total).abs() < 1e-9,
            "partial-cell per-type sum {sum} must equal total {total}",
        );
    }

    #[tokio::test]
    async fn combined_uncertainty_pulls_grid_bands_through_quadrature() {
        let database = Database::open_in_memory_for_tests().await.unwrap();
        // PROD_TOML's SRVC profile augmented with Sweep #1's CO₂e and
        // water uncertainty bands. Model uncertainty stays at 35
        // (Sonnet 4.6 "secondary"), so:
        //   energy   ± = 35
        //   CO₂e     ± = √(35² + 15²) = 38
        //   water    ± = √(35² + 50²) = 61
        let toml = PROD_TOML.replace(
            "egrid_subregion = \"SRVC\"",
            "co2e_uncertainty_range_pct = 15\nwater_uncertainty_range_pct = 50\negrid_subregion = \"SRVC\"",
        );
        let factors_file = EnvironmentalFactorsFile::parse(&toml).unwrap();
        sync_environmental_factors(&database, &factors_file).await.unwrap();

        insert_events(&database, &[event("claude-sonnet-4-6", 21, 1_000_000, 100_000)])
            .await
            .unwrap();

        let rows = aggregate_impact_by_bucket(
            &database,
            "2026-04-01",
            "2026-04-30",
            ALL_PROVIDERS,
            &[],
            Granularity::Day,
            &factors(),
        )
        .await
        .unwrap();
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(row.max_uncertainty_pct, 35);
        assert_eq!(row.co2e_uncertainty_pct, 38);
        assert_eq!(row.water_uncertainty_pct, 61);
    }

    #[tokio::test]
    async fn flags_events_missing_env_factor() {
        let database = Database::open_in_memory_for_tests().await.unwrap();
        let factors_file = EnvironmentalFactorsFile::parse(PROD_TOML).unwrap();
        sync_environmental_factors(&database, &factors_file)
            .await
            .unwrap();

        // Use a model NOT in the factor file.
        insert_events(&database, &[event("claude-haiku-99", 22, 1_000_000, 100_000)])
            .await
            .unwrap();

        let rows = aggregate_impact_by_bucket(
            &database,
            "2026-04-01",
            "2026-04-30",
            ALL_PROVIDERS,
            &[],
            Granularity::Day,
            &factors(),
        )
        .await
        .unwrap();
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(row.events_missing_env_factor, 1);
        // No env_factor → all wh_per_mtok_* COALESCE to 0 → energy 0.
        // D7: the only event has no factor row, so energy is MISSING, not 0.
        assert!(row.energy_wh.is_none(), "unfactored cell must report None energy, got {:?}", row.energy_wh);
        assert_eq!(row.max_uncertainty_pct, 0);
    }

    #[tokio::test]
    async fn returns_empty_for_window_with_no_events() {
        let database = Database::open_in_memory_for_tests().await.unwrap();
        let factors_file = EnvironmentalFactorsFile::parse(PROD_TOML).unwrap();
        sync_environmental_factors(&database, &factors_file)
            .await
            .unwrap();

        let rows = aggregate_impact_by_bucket(
            &database,
            "2026-04-01",
            "2026-04-30",
            ALL_PROVIDERS,
            &[],
            Granularity::Day,
            &factors(),
        )
        .await
        .unwrap();
        assert!(rows.is_empty());
    }

    #[tokio::test]
    async fn buckets_by_week_when_requested() {
        let database = Database::open_in_memory_for_tests().await.unwrap();
        let factors_file = EnvironmentalFactorsFile::parse(PROD_TOML).unwrap();
        sync_environmental_factors(&database, &factors_file)
            .await
            .unwrap();

        // Apr 20 (Mon) and Apr 21 (Tue) → same ISO week starting Apr 20.
        insert_events(
            &database,
            &[
                event("claude-sonnet-4-6", 20, 1_000_000, 0),
                event("claude-sonnet-4-6", 21, 1_000_000, 0),
            ],
        )
        .await
        .unwrap();

        let rows = aggregate_impact_by_bucket(
            &database,
            "2026-04-01",
            "2026-04-30",
            ALL_PROVIDERS,
            &[],
            Granularity::Week,
            &factors(),
        )
        .await
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].bucket, "2026-04-20");
        assert_eq!(rows[0].input_tokens, 2_000_000);
        // 2_000_000 * 0.5 / 1e6 = 1.0 Wh (pre-PUE).
        assert!((rows[0].energy_wh.unwrap() - 1.0).abs() < 1e-9);
    }

    #[tokio::test]
    async fn null_grid_pue_uses_fallback_per_event() {
        let database = Database::open_in_memory_for_tests().await.unwrap();

        // Custom factor file with grid pue NULL.
        let toml = PROD_TOML.replace("pue = 1.15\n", "");
        let factors_file = EnvironmentalFactorsFile::parse(&toml).unwrap();
        sync_environmental_factors(&database, &factors_file)
            .await
            .unwrap();

        insert_events(&database, &[event("claude-sonnet-4-6", 21, 1_000_000, 0)])
            .await
            .unwrap();

        let rows = aggregate_impact_by_bucket(
            &database,
            "2026-04-01",
            "2026-04-30",
            ALL_PROVIDERS,
            &[],
            Granularity::Day,
            &factors(), // fallback_pue = 1.15
        )
        .await
        .unwrap();
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        // facility_wh = 0.5 * 1.15 = 0.575
        assert!((row.facility_wh.unwrap() - 0.575).abs() < 1e-9);
        assert_eq!(row.events_using_fallback_pue, 1);
    }

    #[tokio::test]
    async fn null_grid_water_with_no_fallback_yields_none() {
        let database = Database::open_in_memory_for_tests().await.unwrap();

        // Custom factor file with grid water NULL.
        let toml = PROD_TOML.replace("water_l_per_kwh = 0.20\n", "");
        let factors_file = EnvironmentalFactorsFile::parse(&toml).unwrap();
        sync_environmental_factors(&database, &factors_file)
            .await
            .unwrap();

        insert_events(&database, &[event("claude-sonnet-4-6", 21, 1_000_000, 0)])
            .await
            .unwrap();

        let no_fallback = ImpactQueryFactors {
            region: "us-east-1",
            fallback_pue: 1.15,
            fallback_wue_l_per_kwh: None,
        };
        let rows = aggregate_impact_by_bucket(
            &database,
            "2026-04-01",
            "2026-04-30",
            ALL_PROVIDERS,
            &[],
            Granularity::Day,
            &no_fallback,
        )
        .await
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert!(rows[0].water_l.is_none(), "water_l should be None");
        assert_eq!(rows[0].events_using_fallback_wue, 1);
    }
}
