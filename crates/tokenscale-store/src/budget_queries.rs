//! Queries behind the budget connector (v0.1.28, phase 2 of
//! `docs/roadmap-budget-connector.md`).
//!
//! Two shapes: list-price usage grouped at a caller-chosen grain, and
//! the history of one utilization window. Cost uses the same
//! time-anchored pricing join as the dashboard queries
//! (`sessions_query`, `impact_query`), so a number the connector reports
//! matches the number the dashboard shows for the same events.

use chrono::{DateTime, Utc};
use sqlx::{QueryBuilder, Row, Sqlite};

use crate::error::Result;
use crate::Database;

/// What the usage rows are grouped by, beside model, subagent flag, and
/// speed, which are always part of the grain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsageGroupBy {
    /// No extra key: one row per (model, subagent, speed).
    None,
    /// `events.project_id`.
    Project,
}

/// Which events to include. Every bound is optional; an empty filter is
/// the whole table.
#[derive(Debug, Clone, Default)]
pub struct UsageFilter {
    /// Inclusive lower bound on `occurred_at`.
    pub from: Option<DateTime<Utc>>,
    /// Exclusive upper bound on `occurred_at`.
    pub to: Option<DateTime<Utc>>,
    pub session_id: Option<String>,
    pub project_id: Option<String>,
}

/// One cell of grouped usage. Token counts are raw; `cost_usd` is list
/// price with unpriced events contributing zero, and
/// `events_missing_pricing` saying how many those were.
#[derive(Debug, Clone, PartialEq)]
pub struct UsageCostRow {
    /// The `UsageGroupBy` key. `None` when grouping by nothing, or when
    /// the event carried no value for the key.
    pub group_key: Option<String>,
    pub model: String,
    /// Subagent (sidechain) traffic. Events ingested before v0.1.27 and
    /// not backfilled count as false.
    pub is_sidechain: bool,
    /// `speed = 'fast'`: metered traffic outside a subscription.
    pub is_fast: bool,
    pub events: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_read_tokens: i64,
    pub cache_write_5m_tokens: i64,
    pub cache_write_1h_tokens: i64,
    pub cost_usd: f64,
    pub events_missing_pricing: i64,
    /// Events with no subagent flag recorded: ingested before v0.1.27
    /// and not backfilled. They count as main-thread traffic above, so
    /// a non-zero value means the subagent split understates.
    pub events_missing_captures: i64,
    pub first_event_at: Option<DateTime<Utc>>,
    pub last_event_at: Option<DateTime<Utc>>,
}

/// Grouped list-price usage for the events matching `filter`.
pub async fn usage_cost_rows(
    database: &Database,
    filter: &UsageFilter,
    group_by: UsageGroupBy,
) -> Result<Vec<UsageCostRow>> {
    let group_expression = match group_by {
        UsageGroupBy::None => "NULL",
        UsageGroupBy::Project => "events.project_id",
    };

    let mut builder: QueryBuilder<Sqlite> = QueryBuilder::new("SELECT ");
    builder.push(group_expression);
    builder.push(
        " AS group_key,
            events.model                                   AS model,
            COALESCE(events.is_sidechain, 0)               AS is_sidechain,
            CASE WHEN events.speed = 'fast' THEN 1 ELSE 0 END AS is_fast,
            COUNT(*)                                       AS events,
            SUM(events.input_tokens)                       AS input_tokens,
            SUM(events.output_tokens)                      AS output_tokens,
            SUM(events.cache_read_tokens)                  AS cache_read_tokens,
            SUM(events.cache_write_5m_tokens)              AS cache_write_5m_tokens,
            SUM(events.cache_write_1h_tokens)              AS cache_write_1h_tokens,
            SUM(
                (events.input_tokens * COALESCE(pr.input_usd_per_mtok, 0)
                 + events.output_tokens * COALESCE(pr.output_usd_per_mtok, 0)
                 + events.cache_read_tokens * COALESCE(pr.cache_read_usd_per_mtok, 0)
                 + events.cache_write_5m_tokens * COALESCE(pr.cache_write_5m_multiplier, 0)
                                                * COALESCE(pr.input_usd_per_mtok, 0)
                 + events.cache_write_1h_tokens * COALESCE(pr.cache_write_1h_multiplier, 0)
                                                * COALESCE(pr.input_usd_per_mtok, 0)
                ) / 1000000.0
            )                                              AS cost_usd,
            SUM(CASE WHEN pr.id IS NULL THEN 1 ELSE 0 END) AS events_missing_pricing,
            SUM(CASE WHEN events.is_sidechain IS NULL THEN 1 ELSE 0 END)
                                                           AS events_missing_captures,
            MIN(events.occurred_at)                        AS first_event_at,
            MAX(events.occurred_at)                        AS last_event_at
           FROM events
           JOIN sources ON sources.kind = events.source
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
                 )
          WHERE 1 = 1",
    );
    if let Some(from) = filter.from {
        builder.push(" AND events.occurred_at >= ");
        builder.push_bind(from);
    }
    if let Some(to) = filter.to {
        builder.push(" AND events.occurred_at < ");
        builder.push_bind(to);
    }
    if let Some(session_id) = &filter.session_id {
        builder.push(" AND events.session_id = ");
        builder.push_bind(session_id.clone());
    }
    if let Some(project_id) = &filter.project_id {
        builder.push(" AND events.project_id = ");
        builder.push_bind(project_id.clone());
    }
    builder.push(" GROUP BY 1, 2, 3, 4 ORDER BY cost_usd DESC, model ASC");

    let rows = builder.build().fetch_all(database.pool()).await?;
    rows.iter()
        .map(|row| {
            Ok(UsageCostRow {
                group_key: row.try_get("group_key")?,
                model: row.try_get("model")?,
                is_sidechain: row.try_get::<i64, _>("is_sidechain")? != 0,
                is_fast: row.try_get::<i64, _>("is_fast")? != 0,
                events: row.try_get("events")?,
                input_tokens: row.try_get("input_tokens")?,
                output_tokens: row.try_get("output_tokens")?,
                cache_read_tokens: row.try_get("cache_read_tokens")?,
                cache_write_5m_tokens: row.try_get("cache_write_5m_tokens")?,
                cache_write_1h_tokens: row.try_get("cache_write_1h_tokens")?,
                cost_usd: row.try_get("cost_usd")?,
                events_missing_pricing: row.try_get("events_missing_pricing")?,
                events_missing_captures: row.try_get("events_missing_captures")?,
                first_event_at: row.try_get("first_event_at")?,
                last_event_at: row.try_get("last_event_at")?,
            })
        })
        .collect()
}

/// One point in a window's utilization history.
#[derive(Debug, Clone, PartialEq)]
pub struct WindowHistoryPoint {
    pub observed_at: DateTime<Utc>,
    pub used_pct: f64,
    pub resets_at: Option<DateTime<Utc>>,
}

/// Every reading of `limit_window` observed at or after `since`, across
/// sessions and hosts, oldest first. Utilization is account-wide, so the
/// readings of different sessions describe the same quantity.
pub async fn rate_limit_history(
    database: &Database,
    limit_window: &str,
    since: DateTime<Utc>,
) -> Result<Vec<WindowHistoryPoint>> {
    let rows = sqlx::query(
        "SELECT observed_at, used_pct, resets_at
           FROM rate_limit_snapshots
          WHERE limit_window = ? AND observed_at >= ?
          ORDER BY observed_at ASC, id ASC",
    )
    .bind(limit_window)
    .bind(since)
    .fetch_all(database.pool())
    .await?;

    rows.iter()
        .map(|row| {
            Ok(WindowHistoryPoint {
                observed_at: row.try_get("observed_at")?,
                used_pct: row.try_get("used_pct")?,
                resets_at: row.try_get("resets_at")?,
            })
        })
        .collect()
}

/// The most recent event time for a session, or `None` when the session
/// has no events here.
pub async fn session_last_event_at(
    database: &Database,
    session_id: &str,
) -> Result<Option<DateTime<Utc>>> {
    let row: (Option<DateTime<Utc>>,) =
        sqlx::query_as("SELECT MAX(occurred_at) FROM events WHERE session_id = ?")
            .bind(session_id)
            .fetch_one(database.pool())
            .await?;
    Ok(row.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{insert_events, insert_rate_limit_readings, sync_pricing};
    use chrono::TimeZone;
    use tokenscale_core::rate_limit::WINDOW_FIVE_HOUR;
    use tokenscale_core::{Event, EventCaptures, PricingFile, RateLimitReading};

    const PRICING: &str = r#"
schema_version = 1
file_status = "production"
[providers.anthropic]
display_name = "Anthropic"
[providers.anthropic.models."claude-test-large"]
display_name = "Test Large"
valid_from = "2026-01-01"
input_usd_per_mtok        = 10.00
output_usd_per_mtok       = 50.00
cache_read_usd_per_mtok   = 1.00
cache_write_5m_multiplier = 1.25
cache_write_1h_multiplier = 2.0
source_url = "https://example.test"
source_accessed_at = "2026-12-05"
[providers.anthropic.models."claude-test-small"]
display_name = "Test Small"
valid_from = "2026-01-01"
input_usd_per_mtok        = 1.00
output_usd_per_mtok       = 5.00
cache_read_usd_per_mtok   = 0.10
cache_write_5m_multiplier = 1.25
cache_write_1h_multiplier = 2.0
source_url = "https://example.test"
source_accessed_at = "2026-12-05"
"#;

    fn event(
        request: &str,
        minute: u32,
        model: &str,
        session: &str,
        project: &str,
        sidechain: bool,
        speed: Option<&str>,
    ) -> Event {
        Event {
            source: "claude_code".to_owned(),
            occurred_at: Utc.with_ymd_and_hms(2026, 12, 5, 12, minute, 0).unwrap(),
            model: model.to_owned(),
            input_tokens: 1_000_000,
            output_tokens: 100_000,
            cache_read_tokens: 0,
            cache_write_5m_tokens: 0,
            cache_write_1h_tokens: 0,
            request_id: Some(request.to_owned()),
            content_hash: None,
            session_id: Some(session.to_owned()),
            project_id: Some(project.to_owned()),
            workspace_id: None,
            api_key_id: None,
            uuid: None,
            parent_uuid: None,
            git_branch: None,
            raw: None,
            captures: EventCaptures {
                is_sidechain: Some(sidechain),
                speed: speed.map(str::to_owned),
                ..EventCaptures::default()
            },
        }
    }

    async fn seeded() -> Database {
        let database = Database::open_in_memory_for_tests().await.unwrap();
        sync_pricing(&database, &PricingFile::parse(PRICING).unwrap())
            .await
            .unwrap();
        insert_events(
            &database,
            &[
                event("r1", 0, "claude-test-large", "s1", "/p/a", false, Some("standard")),
                event("r2", 1, "claude-test-small", "s1", "/p/a", true, Some("standard")),
                event("r3", 2, "claude-test-large", "s1", "/p/a", false, Some("fast")),
                event("r4", 3, "claude-test-large", "s2", "/p/b", false, None),
                event("r5", 4, "claude-unpriced", "s2", "/p/b", false, None),
            ],
        )
        .await
        .unwrap();
        database
    }

    #[tokio::test]
    async fn session_filter_splits_by_model_subagent_and_speed() {
        let database = seeded().await;
        let rows = usage_cost_rows(
            &database,
            &UsageFilter {
                session_id: Some("s1".to_owned()),
                ..UsageFilter::default()
            },
            UsageGroupBy::None,
        )
        .await
        .unwrap();

        assert_eq!(rows.len(), 3);
        let total: f64 = rows.iter().map(|row| row.cost_usd).sum();
        // Large: 10 + 5 = 15 per event, twice. Small: 1 + 0.5.
        assert!((total - 31.5).abs() < 1e-9, "total={total}");
        let sidechain: f64 = rows
            .iter()
            .filter(|row| row.is_sidechain)
            .map(|row| row.cost_usd)
            .sum();
        assert!((sidechain - 1.5).abs() < 1e-9);
        let fast: f64 = rows
            .iter()
            .filter(|row| row.is_fast)
            .map(|row| row.cost_usd)
            .sum();
        assert!((fast - 15.0).abs() < 1e-9);
    }

    #[tokio::test]
    async fn project_grouping_and_time_bounds_and_missing_pricing() {
        let database = seeded().await;
        let rows = usage_cost_rows(
            &database,
            &UsageFilter {
                from: Some(Utc.with_ymd_and_hms(2026, 12, 5, 12, 3, 0).unwrap()),
                to: Some(Utc.with_ymd_and_hms(2026, 12, 5, 12, 5, 0).unwrap()),
                ..UsageFilter::default()
            },
            UsageGroupBy::Project,
        )
        .await
        .unwrap();

        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|row| row.group_key.as_deref() == Some("/p/b")));
        let unpriced = rows
            .iter()
            .find(|row| row.model == "claude-unpriced")
            .unwrap();
        assert_eq!(unpriced.events_missing_pricing, 1);
        assert_eq!(unpriced.events_missing_captures, 0);
        assert!(unpriced.cost_usd.abs() < 1e-12);
        assert_eq!(
            session_last_event_at(&database, "s2").await.unwrap(),
            Some(Utc.with_ymd_and_hms(2026, 12, 5, 12, 4, 0).unwrap())
        );
        assert_eq!(session_last_event_at(&database, "nope").await.unwrap(), None);
    }

    #[tokio::test]
    async fn window_history_is_ordered_and_bounded() {
        let database = Database::open_in_memory_for_tests().await.unwrap();
        let reading = |minute: u32, used_pct: f64| RateLimitReading {
            observed_at: Utc.with_ymd_and_hms(2026, 12, 5, 12, minute, 0).unwrap(),
            host: "studio".to_owned(),
            session_id: "s1".to_owned(),
            limit_window: WINDOW_FIVE_HOUR.to_owned(),
            used_pct,
            resets_at: Some(Utc.with_ymd_and_hms(2026, 12, 5, 15, 0, 0).unwrap()),
            model: None,
            cc_version: None,
            project_dir: None,
            fast_mode: None,
            effort: None,
            reported_session_cost_usd: None,
            session_duration_ms: None,
            session_api_duration_ms: None,
            spend_used_usd: None,
            spend_limit_usd: None,
            spend_period: None,
        };
        insert_rate_limit_readings(&database, &[reading(30, 20.0), reading(10, 10.0), reading(50, 30.0)])
            .await
            .unwrap();

        let history = rate_limit_history(
            &database,
            WINDOW_FIVE_HOUR,
            Utc.with_ymd_and_hms(2026, 12, 5, 12, 20, 0).unwrap(),
        )
        .await
        .unwrap();
        let used: Vec<f64> = history.iter().map(|point| point.used_pct).collect();
        assert_eq!(used, vec![20.0, 30.0]);
    }
}
