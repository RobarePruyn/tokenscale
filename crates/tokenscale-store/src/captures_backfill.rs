//! One-time backfill of the v0.1.27 `events` captures from `events.raw`.
//!
//! The migration adds the columns as NULL. Re-scanning cannot fill them
//! on existing rows (`INSERT OR IGNORE` skips a row that is already
//! there), and transcripts older than Claude Code's retention window no
//! longer exist on disk. The stored raw payload is therefore the only
//! complete source. Parsing it is the ingest crate's job; this module
//! is the SQL: read a batch of candidates, write a batch of results,
//! and keep a resume cursor in `_tokenscale_meta`.
//!
//! The cursor and its batch commit in one transaction, so an
//! interrupted run resumes without redoing or skipping a row.

use tokenscale_core::{EventCaptures, UsageExtras};

use crate::error::Result;
use crate::Database;

/// `_tokenscale_meta` key: highest `events.id` the backfill has passed.
const META_CURSOR: &str = "captures_backfill_through_id";

/// Highest event id the backfill has already processed; 0 before the
/// first run.
pub async fn captures_backfill_cursor(database: &Database) -> Result<i64> {
    let stored: Option<String> =
        sqlx::query_scalar("SELECT value FROM _tokenscale_meta WHERE key = ?")
            .bind(META_CURSOR)
            .fetch_optional(database.pool())
            .await?;
    Ok(stored.and_then(|value| value.parse().ok()).unwrap_or(0))
}

/// Highest `events.id`, or 0 for an empty table.
pub async fn max_event_id(database: &Database) -> Result<i64> {
    let row: (Option<i64>,) = sqlx::query_as("SELECT MAX(id) FROM events")
        .fetch_one(database.pool())
        .await?;
    Ok(row.0.unwrap_or(0))
}

/// Next batch of `(id, raw)` for rows after `after_id`, up to and
/// including `through_id`, that have a stored payload and none of the
/// captures yet. Rows the v0.1.27 parser inserted already carry their
/// captures and are skipped by the NULL test.
pub async fn fetch_captures_backfill_batch(
    database: &Database,
    source: &str,
    after_id: i64,
    through_id: i64,
    limit: i64,
) -> Result<Vec<(i64, String)>> {
    let rows: Vec<(i64, String)> = sqlx::query_as(
        "SELECT id, raw
           FROM events
          WHERE source = ?
            AND id > ?
            AND id <= ?
            AND raw IS NOT NULL
            AND effort IS NULL
            AND speed IS NULL
            AND service_tier IS NULL
            AND requested_model IS NULL
            AND thinking_tokens IS NULL
            AND is_sidechain IS NULL
            AND entrypoint IS NULL
          ORDER BY id
          LIMIT ?",
    )
    .bind(source)
    .bind(after_id)
    .bind(through_id)
    .bind(limit)
    .fetch_all(database.pool())
    .await?;
    Ok(rows)
}

/// Write one batch of captures and advance the cursor to `cursor`, in
/// one transaction. Returns the number of rows updated.
pub async fn apply_captures_backfill(
    database: &Database,
    updates: &[(i64, EventCaptures)],
    cursor: i64,
) -> Result<u64> {
    let mut transaction = database.begin_write().await?;
    let mut rows_changed = 0u64;
    for (event_id, captures) in updates {
        let result = sqlx::query(
            "UPDATE events
                SET effort = ?, speed = ?, service_tier = ?, requested_model = ?,
                    thinking_tokens = ?, is_sidechain = ?, entrypoint = ?
              WHERE id = ?",
        )
        .bind(captures.effort.as_deref())
        .bind(captures.speed.as_deref())
        .bind(captures.service_tier.as_deref())
        .bind(captures.requested_model.as_deref())
        .bind(
            captures
                .thinking_tokens
                .map(|tokens| i64::try_from(tokens).unwrap_or(i64::MAX)),
        )
        .bind(captures.is_sidechain)
        .bind(captures.entrypoint.as_deref())
        .bind(event_id)
        .execute(&mut *transaction)
        .await?;
        rows_changed += result.rows_affected();
    }
    sqlx::query(
        "INSERT INTO _tokenscale_meta (key, value, updated_at) VALUES (?, ?, ?)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
    )
    .bind(META_CURSOR)
    .bind(cursor.to_string())
    .bind(chrono::Utc::now().to_rfc3339())
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await?;
    Ok(rows_changed)
}

// ----------------------------------------------------------------------------
// v0.1.31: usage-object captures (D15) and the cache-write rule (D17),
// from the same stored payloads. A separate cursor, because the v0.1.27
// cursor is already at the end of the table on every database that ran
// that backfill. No NULL predicate: NULL is the correct outcome for a
// line that predates the fields, so the cursor alone marks progress.
// ----------------------------------------------------------------------------

/// `_tokenscale_meta` key: highest `events.id` the usage backfill has
/// passed.
const META_USAGE_CURSOR: &str = "usage_backfill_through_id";

/// One row's v0.1.31 backfill values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageBackfillUpdate {
    pub event_id: i64,
    pub usage: UsageExtras,
    pub cache_write_5m_tokens: u64,
    pub cache_write_1h_tokens: u64,
}

/// Rows changed by one batch of the usage backfill.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UsageBackfillApplied {
    /// Rows that received at least one usage capture.
    pub rows_captured: u64,
    /// Rows whose cache-write split changed under D17.
    pub rows_cache_writes_corrected: u64,
}

/// Highest event id the usage backfill has processed; 0 before the
/// first run.
pub async fn usage_backfill_cursor(database: &Database) -> Result<i64> {
    let stored: Option<String> =
        sqlx::query_scalar("SELECT value FROM _tokenscale_meta WHERE key = ?")
            .bind(META_USAGE_CURSOR)
            .fetch_optional(database.pool())
            .await?;
    Ok(stored.and_then(|value| value.parse().ok()).unwrap_or(0))
}

/// Next batch of `(id, raw)` after `after_id`, up to and including
/// `through_id`, for rows with a stored payload.
pub async fn fetch_usage_backfill_batch(
    database: &Database,
    source: &str,
    after_id: i64,
    through_id: i64,
    limit: i64,
) -> Result<Vec<(i64, String)>> {
    let rows: Vec<(i64, String)> = sqlx::query_as(
        "SELECT id, raw
           FROM events
          WHERE source = ? AND id > ? AND id <= ? AND raw IS NOT NULL
          ORDER BY id
          LIMIT ?",
    )
    .bind(source)
    .bind(after_id)
    .bind(through_id)
    .bind(limit)
    .fetch_all(database.pool())
    .await?;
    Ok(rows)
}

/// Write one batch of usage captures and cache-write corrections and
/// advance the cursor, in one transaction.
pub async fn apply_usage_backfill(
    database: &Database,
    updates: &[UsageBackfillUpdate],
    cursor: i64,
) -> Result<UsageBackfillApplied> {
    let to_i64 = |value: u64| i64::try_from(value).unwrap_or(i64::MAX);
    let mut transaction = database.begin_write().await?;
    let mut applied = UsageBackfillApplied::default();
    for update in updates {
        let corrected = sqlx::query(
            "UPDATE events
                SET cache_write_5m_tokens = ?, cache_write_1h_tokens = ?
              WHERE id = ? AND (cache_write_5m_tokens <> ? OR cache_write_1h_tokens <> ?)",
        )
        .bind(to_i64(update.cache_write_5m_tokens))
        .bind(to_i64(update.cache_write_1h_tokens))
        .bind(update.event_id)
        .bind(to_i64(update.cache_write_5m_tokens))
        .bind(to_i64(update.cache_write_1h_tokens))
        .execute(&mut *transaction)
        .await?;
        applied.rows_cache_writes_corrected += corrected.rows_affected();
        if update.usage.is_empty() {
            continue;
        }
        let usage = &update.usage;
        let captured = sqlx::query(
            "UPDATE events
                SET inference_geo = ?, web_search_requests = ?, web_fetch_requests = ?,
                    iteration_count = ?, usage_reconciliation = ?, iterations_json = ?,
                    fallback_credit_json = ?
              WHERE id = ?",
        )
        .bind(usage.inference_geo.as_deref())
        .bind(usage.web_search_requests.map(to_i64))
        .bind(usage.web_fetch_requests.map(to_i64))
        .bind(usage.iteration_count.map(to_i64))
        .bind(usage.usage_reconciliation.as_deref())
        .bind(usage.iterations_json.as_deref())
        .bind(usage.fallback_credit_json.as_deref())
        .bind(update.event_id)
        .execute(&mut *transaction)
        .await?;
        applied.rows_captured += captured.rows_affected();
    }
    sqlx::query(
        "INSERT INTO _tokenscale_meta (key, value, updated_at) VALUES (?, ?, ?)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
    )
    .bind(META_USAGE_CURSOR)
    .bind(cursor.to_string())
    .bind(chrono::Utc::now().to_rfc3339())
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await?;
    Ok(applied)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};
    use tokenscale_core::Event;

    fn event(request_id: &str, raw: Option<&str>, captures: EventCaptures) -> Event {
        Event {
            source: "claude_code".to_owned(),
            occurred_at: Utc.with_ymd_and_hms(2026, 11, 1, 0, 0, 0).unwrap(),
            model: "claude-opus-5-5".to_owned(),
            input_tokens: 1,
            output_tokens: 2,
            cache_read_tokens: 0,
            cache_write_5m_tokens: 0,
            cache_write_1h_tokens: 0,
            request_id: Some(request_id.to_owned()),
            content_hash: None,
            session_id: None,
            project_id: None,
            workspace_id: None,
            api_key_id: None,
            uuid: None,
            parent_uuid: None,
            git_branch: None,
            raw: raw.map(str::to_owned),
            captures,
            usage: tokenscale_core::UsageExtras::default(),
        }
    }

    #[tokio::test]
    async fn batch_selects_only_rows_with_a_payload_and_no_captures() {
        let database = Database::open_in_memory_for_tests().await.unwrap();
        let captured = EventCaptures {
            effort: Some("high".to_owned()),
            is_sidechain: Some(false),
            ..EventCaptures::default()
        };
        crate::insert_events(
            &database,
            &[
                event("old_with_raw", Some("{}"), EventCaptures::default()),
                event("old_without_raw", None, EventCaptures::default()),
                event("new_with_captures", Some("{}"), captured.clone()),
            ],
        )
        .await
        .unwrap();

        assert_eq!(captures_backfill_cursor(&database).await.unwrap(), 0);
        let through = max_event_id(&database).await.unwrap();
        let batch = fetch_captures_backfill_batch(&database, "claude_code", 0, through, 10)
            .await
            .unwrap();
        assert_eq!(batch.len(), 1);
        let (old_id, _) = batch[0];

        // Insert round-trips captures, including is_sidechain = false
        // (a real value, distinct from NULL).
        let stored: (Option<String>, Option<bool>) = sqlx::query_as(
            "SELECT effort, is_sidechain FROM events WHERE request_id = 'new_with_captures'",
        )
        .fetch_one(database.pool())
        .await
        .unwrap();
        assert_eq!(stored, (Some("high".to_owned()), Some(false)));

        let updated = apply_captures_backfill(&database, &[(old_id, captured)], through)
            .await
            .unwrap();
        assert_eq!(updated, 1);
        assert_eq!(captures_backfill_cursor(&database).await.unwrap(), through);
        assert!(
            fetch_captures_backfill_batch(&database, "claude_code", 0, through, 10)
                .await
                .unwrap()
                .is_empty()
        );
    }
}
