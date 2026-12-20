//! D19 (v0.1.32): the one cost expression.
//!
//! Every SQL path that prices events uses these fragments: the impact
//! aggregate (dashboard, commit and tool views), the session list, and
//! the budget connector's usage cells and latest request. Before v0.1.32
//! the formula was written out in each of them; adding the D18 modifiers
//! to four copies would have invited drift. The agreement test in
//! `tests` prices one fixture through every path and requires the same
//! total.
//!
//! The fragments assume the query's `FROM` names `events` and joins
//! `sources` on `sources.kind = events.source`. [`PRICED_JOINS`] adds the
//! alias map (`ma`), the time-anchored base row (`pr`) and one join per
//! modifier dimension (`pm_speed`, `pm_geo`, `pm_tier`, `pm_batch`).
//! The cost fragments are per-event values in USD, so callers wrap them
//! in `SUM(...)` for aggregates or use them bare for one row.
//!
//! Effective rate = base rate x the product of every matching modifier
//! (D18). Modifiers are multipliers, so the order does not matter;
//! an unmatched dimension contributes 1.0. An unpriced event (no `pr`
//! row) contributes 0 to every fragment, and callers count it as
//! missing pricing.

/// One `LEFT JOIN pricing_modifiers` with the same correlated
/// `valid_from` subquery as the base `pricing` join (decisions.md,
/// 2026-05-06). `$value` is the SQL expression that yields the event's
/// value on this dimension, or NULL when the dimension does not apply.
macro_rules! modifier_join {
    ($alias:literal, $dimension:literal, $value:literal) => {
        concat!(
            "
           LEFT JOIN pricing_modifiers ", $alias, "
                  ON ", $alias, ".provider = sources.provider
                 AND ", $alias, ".model = COALESCE(ma.canonical, events.model)
                 AND ", $alias, ".dimension = '", $dimension, "'
                 AND ", $alias, ".value = ", $value, "
                 AND ", $alias, ".valid_from = (
                     SELECT MAX(valid_from) FROM pricing_modifiers
                      WHERE provider = sources.provider
                        AND model = COALESCE(ma.canonical, events.model)
                        AND dimension = '", $dimension, "'
                        AND value = ", $value, "
                        AND valid_from <= date(events.occurred_at)
                 )"
        )
    };
}

/// The product of the four modifier multipliers for one column.
macro_rules! multiplier {
    ($column:literal) => {
        concat!(
            "COALESCE(pm_speed.", $column, ", 1.0)",
            " * COALESCE(pm_geo.", $column, ", 1.0)",
            " * COALESCE(pm_tier.", $column, ", 1.0)",
            " * COALESCE(pm_batch.", $column, ", 1.0)"
        )
    };
}

/// The alias map, the time-anchored base pricing row and the four
/// modifier joins. Every pricing path uses exactly this text.
pub(crate) const PRICED_JOINS: &str = concat!(
    "
           LEFT JOIN model_aliases ma
                  ON ma.provider = sources.provider
                 AND ma.raw = events.model
           LEFT JOIN pricing pr
                  ON pr.provider = sources.provider
                 AND pr.model = COALESCE(ma.canonical, events.model)
                 AND pr.valid_from = (
                     SELECT MAX(valid_from) FROM pricing
                      WHERE provider = sources.provider
                        AND model = COALESCE(ma.canonical, events.model)
                        AND valid_from <= date(events.occurred_at)
                 )",
    modifier_join!("pm_speed", "speed", "events.speed"),
    modifier_join!("pm_geo", "inference_geo", "events.inference_geo"),
    // Prompt length as the Haiku 5.5 tier counts it: "all of its input
    // tokens, including cache reads and cache writes" (pricing page,
    // accessed 2026-12-12). Strictly over 100,000.
    modifier_join!(
        "pm_tier",
        "prompt_tier",
        "(CASE WHEN (events.input_tokens + events.cache_read_tokens + events.cache_write_5m_tokens + events.cache_write_1h_tokens) > 100000 THEN 'over_100k' END)"
    ),
    modifier_join!(
        "pm_batch",
        "batch",
        "(CASE WHEN events.service_tier = 'batch' THEN 'batch' END)"
    ),
    "\n"
);

/// Input-token cost of one event, USD.
pub(crate) const COST_INPUT: &str = concat!(
    "(events.input_tokens * COALESCE(pr.input_usd_per_mtok, 0) * (",
    multiplier!("input_mult"),
    ") / 1000000.0)"
);

/// Output-token cost of one event, USD.
pub(crate) const COST_OUTPUT: &str = concat!(
    "(events.output_tokens * COALESCE(pr.output_usd_per_mtok, 0) * (",
    multiplier!("output_mult"),
    ") / 1000000.0)"
);

/// Cache-read cost of one event, USD.
pub(crate) const COST_CACHE_READ: &str = concat!(
    "(events.cache_read_tokens * COALESCE(pr.cache_read_usd_per_mtok, 0) * (",
    multiplier!("cache_read_mult"),
    ") / 1000000.0)"
);

/// Five-minute cache-write cost of one event, USD.
pub(crate) const COST_CACHE_WRITE_5M: &str = concat!(
    "(events.cache_write_5m_tokens * COALESCE(pr.cache_write_5m_multiplier, 0)",
    " * COALESCE(pr.input_usd_per_mtok, 0) * (",
    multiplier!("cache_write_mult"),
    ") / 1000000.0)"
);

/// One-hour cache-write cost of one event, USD.
pub(crate) const COST_CACHE_WRITE_1H: &str = concat!(
    "(events.cache_write_1h_tokens * COALESCE(pr.cache_write_1h_multiplier, 0)",
    " * COALESCE(pr.input_usd_per_mtok, 0) * (",
    multiplier!("cache_write_mult"),
    ") / 1000000.0)"
);

/// Total cost of one event, USD: the sum of the five fragments above,
/// so a per-type breakdown always sums to it.
pub(crate) const COST_TOTAL: &str = concat!(
    "(",
    "(events.input_tokens * COALESCE(pr.input_usd_per_mtok, 0) * (",
    multiplier!("input_mult"),
    ") / 1000000.0)",
    " + (events.output_tokens * COALESCE(pr.output_usd_per_mtok, 0) * (",
    multiplier!("output_mult"),
    ") / 1000000.0)",
    " + (events.cache_read_tokens * COALESCE(pr.cache_read_usd_per_mtok, 0) * (",
    multiplier!("cache_read_mult"),
    ") / 1000000.0)",
    " + (events.cache_write_5m_tokens * COALESCE(pr.cache_write_5m_multiplier, 0)",
    " * COALESCE(pr.input_usd_per_mtok, 0) * (",
    multiplier!("cache_write_mult"),
    ") / 1000000.0)",
    " + (events.cache_write_1h_tokens * COALESCE(pr.cache_write_1h_multiplier, 0)",
    " * COALESCE(pr.input_usd_per_mtok, 0) * (",
    multiplier!("cache_write_mult"),
    ") / 1000000.0)",
    ")"
);

/// D18: 1 when a priced event ran in fast mode but no sourced fast-mode
/// modifier covers its model and date, so it is priced at the standard
/// rate. Surfaced so an understated fast cost is never silent.
pub(crate) const FAST_PREMIUM_UNSOURCED: &str = "(CASE WHEN events.speed = 'fast' \
     AND pr.id IS NOT NULL AND pm_speed.id IS NULL THEN 1 ELSE 0 END)";

#[cfg(test)]
mod tests {
    //! The D19 agreement test: one fixture with a fast event, a US-only
    //! event, an over-100k Haiku 5.5 event, a plain event and an
    //! unsourced fast event, priced through every path.

    use super::*;
    use crate::{
        aggregate_impact_by_bucket, insert_events, list_sessions_with_totals,
        session_latest_request, sync_pricing, usage_cost_rows, Database, Granularity,
        ImpactQueryFactors, UsageFilter, UsageGroupBy,
    };
    use chrono::{TimeZone, Utc};
    use tokenscale_core::{Event, EventCaptures, PricingFile, UsageExtras};

    const PRICING_TOML: &str = r#"
schema_version = 1
file_status = "production"

[providers.anthropic]
display_name = "Anthropic"

[providers.anthropic.models."claude-opus-4-8"]
display_name              = "Claude Opus 4.8"
valid_from                = "2026-05-28"
input_usd_per_mtok        = 5.00
output_usd_per_mtok       = 25.00
cache_read_usd_per_mtok   = 0.50
cache_write_5m_multiplier = 1.25
cache_write_1h_multiplier = 2.00
source_url                = "https://example.test/pricing"
source_accessed_at        = "2026-12-12"

[providers.anthropic.models."claude-opus-4-7"]
display_name              = "Claude Opus 4.7"
valid_from                = "2026-04-16"
input_usd_per_mtok        = 5.00
output_usd_per_mtok       = 25.00
cache_read_usd_per_mtok   = 0.50
cache_write_5m_multiplier = 1.25
cache_write_1h_multiplier = 2.00
source_url                = "https://example.test/pricing"
source_accessed_at        = "2026-12-12"

[providers.anthropic.models."claude-haiku-5-5"]
display_name              = "Claude Haiku 5.5"
valid_from                = "2026-10-07"
input_usd_per_mtok        = 0.10
output_usd_per_mtok       = 0.50
cache_read_usd_per_mtok   = 0.01
cache_write_5m_multiplier = 1.25
cache_write_1h_multiplier = 2.00
source_url                = "https://example.test/pricing"
source_accessed_at        = "2026-12-12"

[[providers.anthropic.modifiers]]
dimension          = "speed"
value              = "fast"
models             = ["claude-opus-4-8"]
valid_from         = "2026-05-28"
input_mult         = 2.0
output_mult        = 2.0
cache_read_mult    = 2.0
cache_write_mult   = 2.0
source_url         = "https://example.test/fast"
source_accessed_at = "2026-12-12"
valid_from_source  = "fixture"

[[providers.anthropic.modifiers]]
dimension          = "inference_geo"
value              = "us"
models             = ["claude-opus-4-8", "claude-haiku-5-5"]
valid_from         = "2026-05-18"
input_mult         = 1.1
output_mult        = 1.1
cache_read_mult    = 1.1
cache_write_mult   = 1.1
source_url         = "https://example.test/geo"
source_accessed_at = "2026-12-12"
valid_from_source  = "fixture"

[[providers.anthropic.modifiers]]
dimension          = "prompt_tier"
value              = "over_100k"
models             = ["claude-haiku-5-5"]
valid_from         = "2026-10-07"
input_mult         = 5.0
output_mult        = 5.0
cache_read_mult    = 5.0
cache_write_mult   = 5.0
source_url         = "https://example.test/haiku"
source_accessed_at = "2026-12-12"
valid_from_source  = "fixture"
"#;

    struct Case {
        model: &'static str,
        day: (u32, u32),
        speed: Option<&'static str>,
        geo: Option<&'static str>,
        tokens: [u64; 5],
    }

    fn event(index: usize, case: &Case) -> Event {
        Event {
            source: "claude_code".to_owned(),
            occurred_at: Utc
                .with_ymd_and_hms(2026, case.day.0, case.day.1, 12, 0, 0)
                .unwrap(),
            model: case.model.to_owned(),
            input_tokens: case.tokens[0],
            output_tokens: case.tokens[1],
            cache_read_tokens: case.tokens[2],
            cache_write_5m_tokens: case.tokens[3],
            cache_write_1h_tokens: case.tokens[4],
            request_id: Some(format!("req_{index}")),
            content_hash: None,
            session_id: Some("session-d19".to_owned()),
            project_id: Some("project-d19".to_owned()),
            workspace_id: None,
            api_key_id: None,
            raw: None,
            git_branch: None,
            uuid: None,
            parent_uuid: None,
            captures: EventCaptures {
                speed: case.speed.map(str::to_owned),
                ..EventCaptures::default()
            },
            usage: UsageExtras {
                inference_geo: case.geo.map(str::to_owned),
                ..UsageExtras::default()
            },
        }
    }

    /// Expected cost per case, worked by hand from the fixture rates.
    fn cases() -> Vec<(Case, f64)> {
        vec![
            // Plain Opus 4.8: 1M in at 5 + 100k out at 25 = 5 + 2.5.
            (
                Case { model: "claude-opus-4-8", day: (6, 2), speed: Some("standard"), geo: Some("global"), tokens: [1_000_000, 100_000, 0, 0, 0] },
                7.5,
            ),
            // Fast Opus 4.8: everything doubles. 1M cache read at 0.50
            // plus 100k 1h writes at 5 x 2.0: (0.5 + 1.0) x 2.
            (
                Case { model: "claude-opus-4-8", day: (6, 2), speed: Some("fast"), geo: Some("not_available"), tokens: [0, 0, 1_000_000, 0, 100_000] },
                3.0,
            ),
            // US-only Opus 4.8: 1M in at 5 x 1.1.
            (
                Case { model: "claude-opus-4-8", day: (6, 3), speed: Some("standard"), geo: Some("us"), tokens: [1_000_000, 0, 0, 0, 0] },
                5.5,
            ),
            // Fast and US-only stack: 1M out at 25 x 2.0 x 1.1.
            (
                Case { model: "claude-opus-4-8", day: (6, 3), speed: Some("fast"), geo: Some("us"), tokens: [0, 1_000_000, 0, 0, 0] },
                55.0,
            ),
            // Haiku 5.5 over 100k (cache reads count toward the prompt):
            // 10k in + 200k cache read + 1k out, all at 5x.
            // (10k x 0.10 + 200k x 0.01 + 1k x 0.50) / 1M x 5.
            (
                Case { model: "claude-haiku-5-5", day: (10, 8), speed: None, geo: None, tokens: [10_000, 1_000, 200_000, 0, 0] },
                0.0175,
            ),
            // Haiku 5.5 at exactly 100k: not over, standard rate.
            (
                Case { model: "claude-haiku-5-5", day: (10, 8), speed: None, geo: None, tokens: [100_000, 0, 0, 0, 0] },
                0.01,
            ),
            // Fast Opus 4.7, no modifier row: standard rate, counted.
            (
                Case { model: "claude-opus-4-7", day: (6, 2), speed: Some("fast"), geo: None, tokens: [1_000_000, 0, 0, 0, 0] },
                5.0,
            ),
            // Fast Opus 4.8 before the modifier's valid_from: still
            // priced (base row from 2026-05-28 does not exist yet either,
            // so this one is unpriced and not counted as unsourced).
            (
                Case { model: "claude-opus-4-8", day: (5, 27), speed: Some("fast"), geo: None, tokens: [1_000_000, 0, 0, 0, 0] },
                0.0,
            ),
        ]
    }

    async fn seeded() -> Database {
        let database = Database::open_in_memory_for_tests().await.unwrap();
        sync_pricing(&database, &PricingFile::parse(PRICING_TOML).unwrap())
            .await
            .unwrap();
        let events: Vec<Event> = cases()
            .iter()
            .enumerate()
            .map(|(index, (case, _))| event(index, case))
            .collect();
        insert_events(&database, &events).await.unwrap();
        database
    }

    fn expected_total() -> f64 {
        cases().iter().map(|(_, cost)| cost).sum()
    }

    fn close(left: f64, right: f64) -> bool {
        (left - right).abs() < 1e-9
    }

    #[tokio::test]
    async fn modifiers_price_each_case_as_worked_by_hand() {
        let database = seeded().await;
        let sql = format!(
            "SELECT events.request_id, {COST_TOTAL} AS cost, {FAST_PREMIUM_UNSOURCED} AS unsourced
               FROM events JOIN sources ON sources.kind = events.source
               {PRICED_JOINS}
              ORDER BY events.id"
        );
        let rows: Vec<(String, f64, i64)> = sqlx::query_as(&sql)
            .fetch_all(database.pool())
            .await
            .unwrap();
        for (index, (request_id, cost, unsourced)) in rows.iter().enumerate() {
            let expected = cases()[index].1;
            assert!(close(*cost, expected), "{request_id}: {cost} != {expected}");
            assert_eq!(*unsourced, i64::from(index == 6), "{request_id}");
        }
    }

    #[tokio::test]
    async fn every_path_agrees_on_the_total() {
        let database = seeded().await;
        let expected = expected_total();

        let factors = ImpactQueryFactors {
            region: "us-east-1",
            fallback_pue: 1.2,
            fallback_wue_l_per_kwh: None,
        };
        let impact = aggregate_impact_by_bucket(
            &database,
            "2026-01-01",
            "2026-12-31",
            "all",
            &[],
            Granularity::Day,
            &factors,
        )
        .await
        .unwrap();
        let impact_total: f64 = impact.iter().filter_map(|row| row.cost_usd_total).sum();
        assert!(close(impact_total, expected), "impact {impact_total} != {expected}");
        let impact_unsourced: i64 = impact.iter().map(|row| row.events_fast_premium_unsourced).sum();
        assert_eq!(impact_unsourced, 1);

        let sessions = list_sessions_with_totals(
            &database,
            "2026-01-01",
            "2026-12-31",
            "all",
            &[],
            &factors,
            100,
            0,
        )
        .await
        .unwrap();
        let session_total: f64 = sessions.iter().filter_map(|row| row.cost_usd_total).sum();
        assert!(close(session_total, expected), "sessions {session_total} != {expected}");
        assert_eq!(sessions[0].events_fast_premium_unsourced, 1);

        let cells = usage_cost_rows(&database, &UsageFilter::default(), UsageGroupBy::None)
            .await
            .unwrap();
        let budget_total: f64 = cells.iter().map(|cell| cell.cost_usd).sum();
        assert!(close(budget_total, expected), "budget {budget_total} != {expected}");
        let fast_total: f64 = cells.iter().filter(|cell| cell.is_fast).map(|cell| cell.cost_usd).sum();
        assert!(close(fast_total, 3.0 + 55.0 + 5.0), "fast share {fast_total}");
        let budget_unsourced: i64 = cells.iter().map(|cell| cell.events_fast_premium_unsourced).sum();
        assert_eq!(budget_unsourced, 1);

        // The latest main-thread request: the two Haiku cases tie on
        // occurred_at and the higher id wins, the exactly-100k one.
        let latest = session_latest_request(&database, "session-d19").await.unwrap().unwrap();
        assert!(latest.is_priced);
        assert_eq!(latest.context_tokens, 100_000);
        assert!(close(latest.cost_usd, 0.01), "{}", latest.cost_usd);
    }
    /// v0.1.33: a second provider. Codex events (provider `openai`) are
    /// priced from `openai` rows only, never pick up an Anthropic row or
    /// modifier, and are kept out of a provider-filtered usage query.
    #[tokio::test]
    async fn openai_events_price_from_openai_rows_and_filter_by_provider() {
        let toml = format!(
            "{PRICING_TOML}
[providers.openai]
display_name = \"OpenAI\"

[providers.openai.models.\"gpt-6.3-astra\"]
display_name              = \"GPT-6.3 Astra\"
valid_from                = \"2026-12-11\"
input_usd_per_mtok        = 8.00
output_usd_per_mtok       = 40.00
cache_read_usd_per_mtok   = 0.40
cache_write_5m_multiplier = 1.25
cache_write_1h_multiplier = 2.50
source_url                = \"https://example.test/openai\"
source_accessed_at        = \"2026-12-15\"
"
        );
        let database = Database::open_in_memory_for_tests().await.unwrap();
        sync_pricing(&database, &PricingFile::parse(&toml).unwrap())
            .await
            .unwrap();
        let codex = |index: usize, model: &str, tokens: [u64; 4], speed: Option<&str>| {
            let mut event = event(
                index,
                &Case { model: "unused", day: (12, 14), speed: None, geo: None, tokens: [0; 5] },
            );
            event.source = "codex".to_owned();
            event.model = model.to_owned();
            event.input_tokens = tokens[0];
            event.output_tokens = tokens[1];
            event.cache_read_tokens = tokens[2];
            event.cache_write_5m_tokens = tokens[3];
            event.session_id = Some("thread-a".to_owned());
            event.captures.speed = speed.map(str::to_owned);
            event
        };
        insert_events(
            &database,
            &[
                // 2,650 uncached x 8 + 11,008 cached x 0.40 + 128 out x 40
                // + 1,000 written x 8 x 1.25, per million.
                codex(1, "gpt-6.3-astra", [2_650, 128, 11_008, 1_000], Some("standard")),
                // Over 100k prompt tokens: no Haiku-style tier applies.
                codex(2, "gpt-6.3-astra", [200_000, 0, 0, 0], None),
                // Fast with no OpenAI modifier row: standard, counted.
                codex(3, "gpt-6.3-astra", [1_000_000, 0, 0, 0], Some("fast")),
                // A Claude model id under the openai provider: unpriced.
                codex(4, "claude-opus-4-8", [1_000_000, 0, 0, 0], None),
                // And one Claude Code event for the filter check: 7.5.
                event(5, &cases()[0].0),
            ],
        )
        .await
        .unwrap();

        let first = (2_650.0 * 8.0 + 11_008.0 * 0.40 + 128.0 * 40.0 + 1_000.0 * 8.0 * 1.25) / 1e6;
        let codex_total = first + 1.6 + 8.0;

        let all = usage_cost_rows(&database, &UsageFilter::default(), UsageGroupBy::None)
            .await
            .unwrap();
        let total: f64 = all.iter().map(|row| row.cost_usd).sum();
        assert!(close(total, codex_total + 7.5), "{total}");
        let missing: i64 = all.iter().map(|row| row.events_missing_pricing).sum();
        assert_eq!(missing, 1);
        let unsourced: i64 = all.iter().map(|row| row.events_fast_premium_unsourced).sum();
        assert_eq!(unsourced, 1);

        let only = |provider: &str| UsageFilter {
            provider: Some(provider.to_owned()),
            ..UsageFilter::default()
        };
        let anthropic = usage_cost_rows(&database, &only("anthropic"), UsageGroupBy::None)
            .await
            .unwrap();
        assert_eq!(anthropic.iter().map(|row| row.events).sum::<i64>(), 1);
        assert!(close(anthropic.iter().map(|row| row.cost_usd).sum(), 7.5));
        let openai = usage_cost_rows(&database, &only("openai"), UsageGroupBy::None)
            .await
            .unwrap();
        assert_eq!(openai.iter().map(|row| row.events).sum::<i64>(), 4);
        assert!(close(openai.iter().map(|row| row.cost_usd).sum(), codex_total));
        // Codex files carry no subagent flag, so its absence is not a
        // capture waiting for a backfill.
        assert_eq!(openai.iter().map(|row| row.events_missing_captures).sum::<i64>(), 0);

        let latest = session_latest_request(&database, "thread-a").await.unwrap().unwrap();
        assert_eq!(latest.model, "claude-opus-4-8");
        assert!(!latest.is_priced);
    }
}
