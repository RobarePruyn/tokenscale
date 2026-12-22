//! `api_usage_buckets` and `api_cost_lines`: usage and cost as a
//! provider's organization API reports them (D36, D37).
//!
//! Both tables hold totals that the provider may still be adding to, so
//! writes replace: every bucket or day a read returned is deleted and
//! written again in one transaction. A bucket the read did not return is
//! left alone, so reading a short window never removes older history.

use chrono::{DateTime, NaiveDate, SecondsFormat, Utc};
use sqlx::Row;
use tokenscale_core::{ApiCostLine, ApiUsageBucket};

use crate::error::Result;
use crate::Database;

fn stamp(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn count(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

fn meta_key(source: &str) -> String {
    format!("api_collected_at:{source}")
}

/// Replace the usage of every bucket in `returned` (start and length in
/// seconds) with `rows`. A returned bucket with no row ends up empty,
/// which is what the provider said. Returns the rows written.
pub async fn replace_api_usage_buckets(
    database: &Database,
    source: &str,
    provider: &str,
    returned: &[(DateTime<Utc>, i64)],
    rows: &[ApiUsageBucket],
    fetched_at: DateTime<Utc>,
) -> Result<usize> {
    database.ensure_schema_known().await?;
    let mut transaction = database.begin_write().await?;
    for (start, seconds) in returned {
        sqlx::query(
            "DELETE FROM api_usage_buckets
              WHERE source = ? AND bucket_start = ? AND bucket_seconds = ?",
        )
        .bind(source)
        .bind(stamp(*start))
        .bind(seconds)
        .execute(&mut *transaction)
        .await?;
    }
    for row in rows {
        sqlx::query(
            "INSERT INTO api_usage_buckets (
                source, provider, bucket_start, bucket_seconds, project_id, api_key_id,
                model, service_tier, is_batch, requests, input_uncached_tokens,
                input_cached_tokens, cache_write_30m_tokens, cache_write_12h_tokens,
                output_tokens, fetched_at
             ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(source)
        .bind(provider)
        .bind(stamp(row.bucket_start))
        .bind(row.bucket_seconds)
        .bind(&row.project_id)
        .bind(&row.api_key_id)
        .bind(&row.model)
        .bind(&row.service_tier)
        .bind(row.is_batch)
        .bind(count(row.requests))
        .bind(count(row.input_uncached_tokens))
        .bind(count(row.input_cached_tokens))
        .bind(count(row.cache_write_30m_tokens))
        .bind(count(row.cache_write_12h_tokens))
        .bind(count(row.output_tokens))
        .bind(stamp(fetched_at))
        .execute(&mut *transaction)
        .await?;
    }
    transaction.commit().await?;
    Ok(rows.len())
}

/// Replace the cost lines of every day in `returned` with `lines`.
/// Returns the lines written.
pub async fn replace_api_cost_lines(
    database: &Database,
    source: &str,
    provider: &str,
    returned: &[NaiveDate],
    lines: &[ApiCostLine],
    fetched_at: DateTime<Utc>,
) -> Result<usize> {
    database.ensure_schema_known().await?;
    let mut transaction = database.begin_write().await?;
    for day in returned {
        sqlx::query("DELETE FROM api_cost_lines WHERE source = ? AND day = ?")
            .bind(source)
            .bind(day.to_string())
            .execute(&mut *transaction)
            .await?;
    }
    for line in lines {
        sqlx::query(
            "INSERT INTO api_cost_lines (
                source, provider, day, project_id, line_item, amount_usd, list_amount_usd, fetched_at
             ) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(source)
        .bind(provider)
        .bind(line.day.to_string())
        .bind(&line.project_id)
        .bind(&line.line_item)
        .bind(line.amount_usd)
        .bind(line.list_amount_usd)
        .bind(stamp(fetched_at))
        .execute(&mut *transaction)
        .await?;
    }
    transaction.commit().await?;
    Ok(lines.len())
}

/// Record that `source` was read successfully at `at`.
pub async fn record_api_collected(database: &Database, source: &str, at: DateTime<Utc>) -> Result<()> {
    sqlx::query(
        "INSERT INTO _tokenscale_meta (key, value, updated_at) VALUES (?, ?, ?)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
    )
    .bind(meta_key(source))
    .bind(stamp(at))
    .bind(stamp(at))
    .execute(database.pool())
    .await?;
    Ok(())
}

/// When `source` was last read successfully, if ever.
pub async fn api_last_collected_at(database: &Database, source: &str) -> Result<Option<DateTime<Utc>>> {
    let value: Option<String> =
        sqlx::query_scalar("SELECT value FROM _tokenscale_meta WHERE key = ?")
            .bind(meta_key(source))
            .fetch_optional(database.pool())
            .await?;
    Ok(value
        .and_then(|text| DateTime::parse_from_rfc3339(&text).ok())
        .map(|at| at.with_timezone(&Utc)))
}

/// Usage buckets of `source` starting at or after `from`, oldest first.
pub async fn api_usage_buckets_since(
    database: &Database,
    source: &str,
    from: DateTime<Utc>,
) -> Result<Vec<ApiUsageBucket>> {
    let rows = sqlx::query(
        "SELECT bucket_start, bucket_seconds, project_id, api_key_id, model, service_tier,
                is_batch, requests, input_uncached_tokens, input_cached_tokens,
                cache_write_30m_tokens, cache_write_12h_tokens, output_tokens
           FROM api_usage_buckets
          WHERE source = ? AND bucket_start >= ?
          ORDER BY bucket_start, project_id, api_key_id, model, service_tier, is_batch",
    )
    .bind(source)
    .bind(stamp(from))
    .fetch_all(database.pool())
    .await?;
    let tokens = |row: &sqlx::sqlite::SqliteRow, column: &str| -> u64 {
        u64::try_from(row.get::<i64, _>(column)).unwrap_or(0)
    };
    Ok(rows
        .iter()
        .filter_map(|row| {
            let start = DateTime::parse_from_rfc3339(&row.get::<String, _>("bucket_start")).ok()?;
            Some(ApiUsageBucket {
                bucket_start: start.with_timezone(&Utc),
                bucket_seconds: row.get("bucket_seconds"),
                project_id: row.get("project_id"),
                api_key_id: row.get("api_key_id"),
                model: row.get("model"),
                service_tier: row.get("service_tier"),
                is_batch: row.get("is_batch"),
                requests: tokens(row, "requests"),
                input_uncached_tokens: tokens(row, "input_uncached_tokens"),
                input_cached_tokens: tokens(row, "input_cached_tokens"),
                cache_write_30m_tokens: tokens(row, "cache_write_30m_tokens"),
                cache_write_12h_tokens: tokens(row, "cache_write_12h_tokens"),
                output_tokens: tokens(row, "output_tokens"),
            })
        })
        .collect())
}

/// Cost lines of `source` on or after `from_day`, oldest first.
pub async fn api_cost_lines_since(
    database: &Database,
    source: &str,
    from_day: NaiveDate,
) -> Result<Vec<ApiCostLine>> {
    let rows = sqlx::query(
        "SELECT day, project_id, line_item, amount_usd, list_amount_usd
           FROM api_cost_lines
          WHERE source = ? AND day >= ?
          ORDER BY day, project_id, line_item",
    )
    .bind(source)
    .bind(from_day.to_string())
    .fetch_all(database.pool())
    .await?;
    Ok(rows
        .iter()
        .filter_map(|row| {
            Some(ApiCostLine {
                day: row.get::<String, _>("day").parse().ok()?,
                project_id: row.get("project_id"),
                line_item: row.get("line_item"),
                amount_usd: row.get("amount_usd"),
                list_amount_usd: row.get("list_amount_usd"),
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    const SOURCE: &str = "openai_api";

    fn hour(h: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 21, h, 0, 0).unwrap()
    }

    fn bucket(h: u32, model: &str, requests: u64) -> ApiUsageBucket {
        ApiUsageBucket {
            bucket_start: hour(h),
            bucket_seconds: 3600,
            project_id: "proj_a".to_owned(),
            api_key_id: "key_a".to_owned(),
            model: model.to_owned(),
            service_tier: "default".to_owned(),
            is_batch: false,
            requests,
            input_uncached_tokens: 96,
            input_cached_tokens: 8412,
            cache_write_30m_tokens: 2868,
            cache_write_12h_tokens: 0,
            output_tokens: 86,
        }
    }

    /// A bucket read again replaces what was stored; a bucket the read
    /// did not return is left alone; a returned bucket with no rows is
    /// emptied.
    #[tokio::test]
    async fn a_reread_bucket_is_replaced_and_others_are_kept() -> Result<()> {
        let database = Database::open_in_memory_for_tests().await?;
        let at = hour(23);
        replace_api_usage_buckets(
            &database, SOURCE, "openai",
            &[(hour(20), 3600), (hour(21), 3600)],
            &[bucket(20, "gpt-6-luna", 3), bucket(21, "gpt-6-luna", 5), bucket(21, "gpt-6.3-astra", 9)],
            at,
        )
        .await?;

        // The next read covers 21:00 and 22:00 only. 21:00 grew, one of
        // its groups is gone, and 22:00 came back empty.
        replace_api_usage_buckets(
            &database, SOURCE, "openai",
            &[(hour(21), 3600), (hour(22), 3600)],
            &[bucket(21, "gpt-6-luna", 10)],
            at,
        )
        .await?;

        let stored = api_usage_buckets_since(&database, SOURCE, hour(0)).await?;
        let seen: Vec<(DateTime<Utc>, &str, u64)> = stored
            .iter()
            .map(|b| (b.bucket_start, b.model.as_str(), b.requests))
            .collect();
        assert_eq!(seen, vec![(hour(20), "gpt-6-luna", 3), (hour(21), "gpt-6-luna", 10)]);
        assert_eq!(stored[1], bucket(21, "gpt-6-luna", 10), "round trip keeps every field");
        assert_eq!(api_usage_buckets_since(&database, SOURCE, hour(21)).await?.len(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn cost_lines_replace_by_day() -> Result<()> {
        let database = Database::open_in_memory_for_tests().await?;
        let day = |d: u32| NaiveDate::from_ymd_opt(2026, 12, d).unwrap();
        let line = |d: u32, item: &str, amount: f64| ApiCostLine {
            day: day(d),
            project_id: "proj_a".to_owned(),
            line_item: item.to_owned(),
            amount_usd: amount,
            list_amount_usd: Some(amount),
        };
        replace_api_cost_lines(
            &database, SOURCE, "openai", &[day(20), day(21)],
            &[line(20, "gpt-6-luna, input", 0.5), line(21, "gpt-6-luna, input", 0.1)],
            hour(23),
        )
        .await?;
        replace_api_cost_lines(
            &database, SOURCE, "openai", &[day(21)],
            &[line(21, "gpt-6-luna, input", 0.3), line(21, "gpt-6-luna, output", 0.2)],
            hour(23),
        )
        .await?;
        let stored = api_cost_lines_since(&database, SOURCE, day(1)).await?;
        let amounts: Vec<(u32, f64)> = stored
            .iter()
            .map(|l| (chrono::Datelike::day(&l.day), l.amount_usd))
            .collect();
        assert_eq!(amounts, vec![(20, 0.5), (21, 0.3), (21, 0.2)]);
        assert_eq!(api_cost_lines_since(&database, SOURCE, day(21)).await?.len(), 2);
        Ok(())
    }

    #[tokio::test]
    async fn the_last_successful_read_is_recorded() -> Result<()> {
        let database = Database::open_in_memory_for_tests().await?;
        assert_eq!(api_last_collected_at(&database, SOURCE).await?, None);
        record_api_collected(&database, SOURCE, hour(21)).await?;
        record_api_collected(&database, SOURCE, hour(22)).await?;
        assert_eq!(api_last_collected_at(&database, SOURCE).await?, Some(hour(22)));
        Ok(())
    }

    /// D38: the tables have no column that could hold a person or a name.
    #[tokio::test]
    async fn no_column_holds_a_user_or_a_name() -> Result<()> {
        let database = Database::open_in_memory_for_tests().await?;
        for table in ["api_usage_buckets", "api_cost_lines"] {
            let columns: Vec<String> =
                sqlx::query_scalar(&format!("SELECT name FROM pragma_table_info('{table}')"))
                    .fetch_all(database.pool())
                    .await?;
            assert!(!columns.is_empty());
            for column in columns {
                for banned in ["user", "email", "name", "organization"] {
                    assert!(!column.contains(banned), "{table}.{column}");
                }
            }
        }
        Ok(())
    }
}
