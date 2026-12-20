//! `rate_limit_snapshots` accessors (v0.1.27; sources and freshness
//! since v0.1.30).
//!
//! Rows arrive from the status line spool and from the usage report
//! collector (see `tokenscale-ingest-cc::statusline` and `::collector`).
//! The unique index on `(session_id, limit_window, scope, observed_at)`
//! makes `INSERT OR IGNORE` the dedupe, so re-reading a spool file is
//! harmless.

use chrono::{DateTime, Utc};
use sqlx::sqlite::SqliteRow;
use sqlx::Row;
use tokenscale_core::rate_limit::PROVIDER_ANTHROPIC;
use tokenscale_core::RateLimitReading;

use crate::error::Result;
use crate::Database;

const INSERT_SQL: &str = "
    INSERT OR IGNORE INTO rate_limit_snapshots (
        observed_at, host, session_id, limit_window, used_pct, resets_at,
        source, fresh_at, scope, is_active, severity,
        model, cc_version, project_dir, fast_mode, effort,
        reported_session_cost_usd, session_duration_ms, session_api_duration_ms,
        spend_used_usd, spend_limit_usd, spend_period, provider
    ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
";

const READING_COLUMNS: &str = "
    s.observed_at, s.host, s.session_id, s.limit_window, s.used_pct, s.resets_at,
    s.source, s.fresh_at, s.scope, s.is_active, s.severity,
    s.model, s.cc_version, s.project_dir, s.fast_mode, s.effort,
    s.reported_session_cost_usd, s.session_duration_ms, s.session_api_duration_ms,
    s.spend_used_usd, s.spend_limit_usd, s.spend_period";

/// Insert Claude Code readings idempotently in one transaction. Returns
/// how many rows landed; the rest were already present.
pub async fn insert_rate_limit_readings(
    database: &Database,
    readings: &[RateLimitReading],
) -> Result<usize> {
    insert_provider_rate_limit_readings(database, PROVIDER_ANTHROPIC, readings).await
}

/// Insert one provider's readings idempotently in one transaction
/// (D29). A reading belongs to the provider whose limit it measures,
/// and no reader ever mixes two providers.
pub async fn insert_provider_rate_limit_readings(
    database: &Database,
    provider: &str,
    readings: &[RateLimitReading],
) -> Result<usize> {
    if readings.is_empty() {
        return Ok(0);
    }
    let mut transaction = database.begin_write().await?;
    let mut inserted = 0usize;
    for reading in readings {
        let result = sqlx::query(INSERT_SQL)
            .bind(reading.observed_at)
            .bind(&reading.host)
            .bind(&reading.session_id)
            .bind(&reading.limit_window)
            .bind(reading.used_pct)
            .bind(reading.resets_at)
            .bind(&reading.source)
            .bind(reading.fresh_at)
            .bind(reading.scope.as_deref())
            .bind(reading.is_active)
            .bind(reading.severity.as_deref())
            .bind(reading.model.as_deref())
            .bind(reading.cc_version.as_deref())
            .bind(reading.project_dir.as_deref())
            .bind(reading.fast_mode)
            .bind(reading.effort.as_deref())
            .bind(reading.reported_session_cost_usd)
            .bind(reading.session_duration_ms)
            .bind(reading.session_api_duration_ms)
            .bind(reading.spend_used_usd)
            .bind(reading.spend_limit_usd)
            .bind(reading.spend_period.as_deref())
            .bind(provider)
            .execute(&mut *transaction)
            .await?;
        if result.rows_affected() > 0 {
            inserted += 1;
        }
    }
    transaction.commit().await?;
    Ok(inserted)
}

/// Keep one usage report as Claude Code printed it. Returns whether the
/// row was new.
pub async fn insert_usage_report_capture(
    database: &Database,
    observed_at: DateTime<Utc>,
    host: &str,
    cc_version: Option<&str>,
    report_json: &str,
) -> Result<bool> {
    let result = sqlx::query(
        "INSERT OR IGNORE INTO usage_report_captures (observed_at, host, cc_version, report_json)
         VALUES (?, ?, ?, ?)",
    )
    .bind(observed_at)
    .bind(host)
    .bind(cc_version)
    .bind(report_json)
    .execute(database.pool())
    .await?;
    Ok(result.rows_affected() > 0)
}

/// Total snapshot rows. For smoke tests and scan summaries.
pub async fn count_rate_limit_snapshots(database: &Database) -> Result<i64> {
    let row: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM rate_limit_snapshots")
        .fetch_one(database.pool())
        .await?;
    Ok(row.0)
}

fn reading_from_row(row: &SqliteRow) -> Result<RateLimitReading> {
    Ok(RateLimitReading {
        observed_at: row.try_get::<DateTime<Utc>, _>("observed_at")?,
        host: row.try_get("host")?,
        session_id: row.try_get("session_id")?,
        limit_window: row.try_get("limit_window")?,
        used_pct: row.try_get("used_pct")?,
        resets_at: row.try_get::<Option<DateTime<Utc>>, _>("resets_at")?,
        source: row.try_get("source")?,
        fresh_at: row.try_get::<Option<DateTime<Utc>>, _>("fresh_at")?,
        scope: row.try_get("scope")?,
        is_active: row.try_get("is_active")?,
        severity: row.try_get("severity")?,
        model: row.try_get("model")?,
        cc_version: row.try_get("cc_version")?,
        project_dir: row.try_get("project_dir")?,
        fast_mode: row.try_get("fast_mode")?,
        effort: row.try_get("effort")?,
        reported_session_cost_usd: row.try_get("reported_session_cost_usd")?,
        session_duration_ms: row.try_get("session_duration_ms")?,
        session_api_duration_ms: row.try_get("session_api_duration_ms")?,
        spend_used_usd: row.try_get("spend_used_usd")?,
        spend_limit_usd: row.try_get("spend_limit_usd")?,
        spend_period: row.try_get("spend_period")?,
    })
}

/// The most current Claude Code reading of each window (a window is a
/// name plus a scope), across every session, host, and source.
/// Utilization is account-wide, so the reading last known to be current
/// is the best estimate whoever made it. A reading whose age is known
/// beats one whose age is not (D13).
pub async fn latest_rate_limit_readings(database: &Database) -> Result<Vec<RateLimitReading>> {
    latest_provider_rate_limit_readings(database, PROVIDER_ANTHROPIC).await
}

/// The most current reading of each of one provider's windows (D29).
pub async fn latest_provider_rate_limit_readings(
    database: &Database,
    provider: &str,
) -> Result<Vec<RateLimitReading>> {
    let rows = sqlx::query(&format!(
        "SELECT {READING_COLUMNS}
           FROM rate_limit_snapshots s
          WHERE s.provider = ?
            AND s.id = (
                SELECT newest.id
                  FROM rate_limit_snapshots newest
                 WHERE newest.provider = s.provider
                   AND newest.limit_window = s.limit_window
                   AND COALESCE(newest.scope, '') = COALESCE(s.scope, '')
                 ORDER BY (newest.fresh_at IS NULL) ASC,
                          COALESCE(newest.fresh_at, newest.observed_at) DESC,
                          newest.id DESC
                 LIMIT 1)
          ORDER BY s.limit_window, s.scope"
    ))
    .bind(provider)
    .fetch_all(database.pool())
    .await?;

    rows.iter().map(reading_from_row).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use tokenscale_core::rate_limit::{WINDOW_FIVE_HOUR, WINDOW_SEVEN_DAY};

    fn reading(window: &str, minute: u32, used_pct: f64, session: &str) -> RateLimitReading {
        RateLimitReading {
            observed_at: Utc.with_ymd_and_hms(2026, 12, 5, 12, minute, 0).unwrap(),
            host: "studio".to_owned(),
            session_id: session.to_owned(),
            limit_window: window.to_owned(),
            used_pct,
            resets_at: Some(Utc.with_ymd_and_hms(2026, 12, 5, 17, 0, 0).unwrap()),
            source: tokenscale_core::rate_limit::SOURCE_STATUSLINE.to_owned(),
            fresh_at: Some(Utc.with_ymd_and_hms(2026, 12, 5, 12, minute, 0).unwrap()),
            scope: None,
            is_active: None,
            severity: None,
            model: Some("claude-fable-5-2".to_owned()),
            cc_version: Some("2.1.300".to_owned()),
            project_dir: Some("/Users/r/Dev/tokenscale".to_owned()),
            fast_mode: Some(false),
            effort: Some("high".to_owned()),
            reported_session_cost_usd: Some(1.25),
            session_duration_ms: Some(60_000),
            session_api_duration_ms: Some(20_000),
            spend_used_usd: None,
            spend_limit_usd: None,
            spend_period: None,
        }
    }

    #[tokio::test]
    async fn insert_is_idempotent_on_session_window_time() {
        let database = Database::open_in_memory_for_tests().await.unwrap();
        let batch = vec![
            reading(WINDOW_FIVE_HOUR, 0, 10.0, "s1"),
            reading(WINDOW_SEVEN_DAY, 0, 40.0, "s1"),
        ];
        assert_eq!(insert_rate_limit_readings(&database, &batch).await.unwrap(), 2);
        assert_eq!(insert_rate_limit_readings(&database, &batch).await.unwrap(), 0);
        assert_eq!(count_rate_limit_snapshots(&database).await.unwrap(), 2);
    }

    #[tokio::test]
    async fn latest_takes_the_newest_reading_per_window_across_sessions() {
        let database = Database::open_in_memory_for_tests().await.unwrap();
        let batch = vec![
            reading(WINDOW_FIVE_HOUR, 0, 10.0, "s1"),
            reading(WINDOW_FIVE_HOUR, 5, 14.5, "s2"),
            reading(WINDOW_SEVEN_DAY, 1, 40.0, "s1"),
        ];
        insert_rate_limit_readings(&database, &batch).await.unwrap();

        let latest = latest_rate_limit_readings(&database).await.unwrap();
        assert_eq!(latest.len(), 2);
        assert_eq!(latest[0].limit_window, WINDOW_FIVE_HOUR);
        assert_eq!(latest[0].session_id, "s2");
        assert!((latest[0].used_pct - 14.5).abs() < f64::EPSILON);
        assert_eq!(latest[0], batch[1]);
        assert_eq!(latest[1].limit_window, WINDOW_SEVEN_DAY);
    }

    #[tokio::test]
    async fn a_known_age_beats_a_newer_reading_of_unknown_age() {
        let database = Database::open_in_memory_for_tests().await.unwrap();
        let verified = reading(WINDOW_SEVEN_DAY, 1, 43.0, "s1");
        let mut redrawn = reading(WINDOW_SEVEN_DAY, 30, 18.0, "idle");
        redrawn.fresh_at = None;
        insert_rate_limit_readings(&database, &[verified.clone(), redrawn])
            .await
            .unwrap();

        let latest = latest_rate_limit_readings(&database).await.unwrap();
        assert_eq!(latest, vec![verified]);
    }

    #[tokio::test]
    async fn scoped_windows_are_separate_windows() {
        use tokenscale_core::rate_limit::{SOURCE_USAGE_REPORT, WINDOW_SEVEN_DAY_MODEL};

        let database = Database::open_in_memory_for_tests().await.unwrap();
        let scoped = |scope: &str, used_pct: f64| {
            let mut row = reading(WINDOW_SEVEN_DAY_MODEL, 0, used_pct, "usage-report");
            row.source = SOURCE_USAGE_REPORT.to_owned();
            row.scope = Some(scope.to_owned());
            row.is_active = Some(scope == "Fable");
            row.severity = Some("normal".to_owned());
            row
        };
        let batch = vec![scoped("Fable", 60.0), scoped("Opus", 12.0)];
        // Same session, window name and instant: only the scope differs.
        assert_eq!(insert_rate_limit_readings(&database, &batch).await.unwrap(), 2);
        assert_eq!(insert_rate_limit_readings(&database, &batch).await.unwrap(), 0);

        let latest = latest_rate_limit_readings(&database).await.unwrap();
        assert_eq!(latest, batch);
    }

    #[tokio::test]
    async fn providers_never_share_a_window() {
        use tokenscale_core::rate_limit::{PROVIDER_OPENAI, SOURCE_CODEX_SESSION};

        let database = Database::open_in_memory_for_tests().await.unwrap();
        let claude = reading(WINDOW_FIVE_HOUR, 0, 80.0, "s1");
        // Same session id, window and instant: only the provider differs.
        let mut codex = reading(WINDOW_FIVE_HOUR, 0, 12.0, "s1");
        codex.source = SOURCE_CODEX_SESSION.to_owned();
        let mut codex_later = codex.clone();
        codex_later.observed_at = Utc.with_ymd_and_hms(2026, 12, 5, 12, 30, 0).unwrap();
        codex_later.fresh_at = Some(codex_later.observed_at);
        codex_later.used_pct = 15.0;

        assert_eq!(
            insert_rate_limit_readings(&database, std::slice::from_ref(&claude)).await.unwrap(),
            1
        );
        let codex_rows = [codex.clone(), codex_later.clone()];
        assert_eq!(
            insert_provider_rate_limit_readings(&database, PROVIDER_OPENAI, &codex_rows)
                .await
                .unwrap(),
            2
        );
        assert_eq!(
            insert_provider_rate_limit_readings(&database, PROVIDER_OPENAI, &codex_rows)
                .await
                .unwrap(),
            0
        );

        // The newer Codex reading does not displace Claude's.
        assert_eq!(latest_rate_limit_readings(&database).await.unwrap(), vec![claude]);
        assert_eq!(
            latest_provider_rate_limit_readings(&database, PROVIDER_OPENAI)
                .await
                .unwrap(),
            vec![codex_later]
        );
    }

    #[tokio::test]
    async fn usage_report_capture_is_idempotent() {
        let database = Database::open_in_memory_for_tests().await.unwrap();
        let at = Utc.with_ymd_and_hms(2026, 12, 7, 12, 0, 0).unwrap();
        let first = insert_usage_report_capture(&database, at, "studio", Some("2.1.337"), "{}")
            .await
            .unwrap();
        let again = insert_usage_report_capture(&database, at, "studio", Some("2.1.337"), "{}")
            .await
            .unwrap();
        assert!(first);
        assert!(!again);
    }
}
