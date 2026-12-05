//! `rate_limit_snapshots` accessors (v0.1.27).
//!
//! Rows arrive from the status line spool (see
//! `tokenscale-ingest-cc::statusline`). The unique index on
//! `(session_id, limit_window, observed_at)` makes `INSERT OR IGNORE`
//! the dedupe, so re-reading a spool file is harmless.

use chrono::{DateTime, Utc};
use sqlx::Row;
use tokenscale_core::RateLimitReading;

use crate::error::Result;
use crate::Database;

const INSERT_SQL: &str = "
    INSERT OR IGNORE INTO rate_limit_snapshots (
        observed_at, host, session_id, limit_window, used_pct, resets_at,
        model, cc_version, project_dir, fast_mode, effort,
        reported_session_cost_usd, session_duration_ms, session_api_duration_ms,
        spend_used_usd, spend_limit_usd, spend_period
    ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
";

/// Insert readings idempotently in one transaction. Returns how many
/// rows landed; the rest were already present.
pub async fn insert_rate_limit_readings(
    database: &Database,
    readings: &[RateLimitReading],
) -> Result<usize> {
    if readings.is_empty() {
        return Ok(0);
    }
    let mut transaction = database.pool().begin().await?;
    let mut inserted = 0usize;
    for reading in readings {
        let result = sqlx::query(INSERT_SQL)
            .bind(reading.observed_at)
            .bind(&reading.host)
            .bind(&reading.session_id)
            .bind(&reading.limit_window)
            .bind(reading.used_pct)
            .bind(reading.resets_at)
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
            .execute(&mut *transaction)
            .await?;
        if result.rows_affected() > 0 {
            inserted += 1;
        }
    }
    transaction.commit().await?;
    Ok(inserted)
}

/// Total snapshot rows. For smoke tests and scan summaries.
pub async fn count_rate_limit_snapshots(database: &Database) -> Result<i64> {
    let row: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM rate_limit_snapshots")
        .fetch_one(database.pool())
        .await?;
    Ok(row.0)
}

/// The most recent reading for each window, across every session and
/// host. Utilization is account-wide, so the newest observation of a
/// window is the best current estimate whichever session made it.
pub async fn latest_rate_limit_readings(database: &Database) -> Result<Vec<RateLimitReading>> {
    let rows = sqlx::query(
        "SELECT s.observed_at, s.host, s.session_id, s.limit_window, s.used_pct, s.resets_at,
                s.model, s.cc_version, s.project_dir, s.fast_mode, s.effort,
                s.reported_session_cost_usd, s.session_duration_ms, s.session_api_duration_ms,
                s.spend_used_usd, s.spend_limit_usd, s.spend_period
           FROM rate_limit_snapshots s
          WHERE s.id = (
                SELECT newest.id
                  FROM rate_limit_snapshots newest
                 WHERE newest.limit_window = s.limit_window
                 ORDER BY newest.observed_at DESC, newest.id DESC
                 LIMIT 1)
          ORDER BY s.limit_window",
    )
    .fetch_all(database.pool())
    .await?;

    rows.iter()
        .map(|row| {
            Ok(RateLimitReading {
                observed_at: row.try_get::<DateTime<Utc>, _>("observed_at")?,
                host: row.try_get("host")?,
                session_id: row.try_get("session_id")?,
                limit_window: row.try_get("limit_window")?,
                used_pct: row.try_get("used_pct")?,
                resets_at: row.try_get::<Option<DateTime<Utc>>, _>("resets_at")?,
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
        })
        .collect()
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
}
