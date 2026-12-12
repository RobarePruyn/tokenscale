//! One-time backfill of the v0.1.27 captures from stored raw payloads.
//!
//! See `tokenscale_store::captures_backfill` for why the raw payload is
//! the source. This side supplies the parsing, by running each stored
//! line through the same parser the live ingest uses, so a backfilled
//! row is indistinguishable from one ingested by v0.1.27.

use tokenscale_core::EventCaptures;
use tokenscale_store::{
    apply_captures_backfill, apply_usage_backfill, captures_backfill_cursor,
    fetch_captures_backfill_batch, fetch_usage_backfill_batch, max_event_id,
    usage_backfill_cursor, Database, UsageBackfillUpdate,
};

use crate::error::Result;
use crate::parser::{parse_captures, parse_usage_backfill};

const SOURCE_KIND: &str = "claude_code";

/// Rows read and written per transaction. Small enough that the write
/// lock is held briefly and the WAL can checkpoint between batches;
/// large enough that commit overhead does not dominate.
pub const DEFAULT_BACKFILL_BATCH_SIZE: i64 = 500;

/// Outcome of a backfill run.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CapturesBackfillSummary {
    /// Rows whose stored payload was examined in this run.
    pub rows_examined: u64,
    /// Rows that received at least one capture.
    pub rows_updated: u64,
    /// Rows whose payload carried none of the fields (older Claude Code
    /// versions) or did not parse; left NULL.
    pub rows_without_captures: u64,
    /// Highest event id covered once this run finished.
    pub through_id: i64,
}

/// Fill the capture columns for every `claude_code` event that has a
/// stored raw payload and no captures yet. Resumable: progress is
/// committed with each batch, and a second run after completion does
/// nothing. `on_progress` is called after each batch with the running
/// summary.
pub async fn backfill_captures(
    database: &Database,
    batch_size: i64,
    mut on_progress: impl FnMut(&CapturesBackfillSummary),
) -> Result<CapturesBackfillSummary> {
    let through_id = max_event_id(database).await?;
    let mut cursor = captures_backfill_cursor(database).await?;
    let mut summary = CapturesBackfillSummary {
        through_id: cursor.max(0),
        ..CapturesBackfillSummary::default()
    };

    while cursor < through_id {
        let batch =
            fetch_captures_backfill_batch(database, SOURCE_KIND, cursor, through_id, batch_size)
                .await?;

        // An empty batch means no candidates remain up to `through_id`;
        // record that so the next run starts past them.
        let next_cursor = batch.last().map_or(through_id, |(event_id, _)| *event_id);

        let mut updates: Vec<(i64, EventCaptures)> = Vec::with_capacity(batch.len());
        for (event_id, raw) in &batch {
            summary.rows_examined += 1;
            match parse_captures(raw) {
                Some(captures) if !captures.is_empty() => updates.push((*event_id, captures)),
                _ => summary.rows_without_captures += 1,
            }
        }

        summary.rows_updated += apply_captures_backfill(database, &updates, next_cursor).await?;
        cursor = next_cursor;
        summary.through_id = cursor;
        on_progress(&summary);
    }

    Ok(summary)
}

/// Outcome of the v0.1.31 usage backfill (D15, D17).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct UsageBackfillSummary {
    /// Rows whose stored payload was examined in this run.
    pub rows_examined: u64,
    /// Rows that received at least one usage capture.
    pub rows_captured: u64,
    /// Rows whose 5-minute / 1-hour cache-write split changed under the
    /// D17 rule (breakdown disagreeing with the total).
    pub rows_cache_writes_corrected: u64,
    /// Highest event id covered once this run finished.
    pub through_id: i64,
}

/// Fill the v0.1.31 usage columns, and apply the D17 cache-write rule,
/// for every `claude_code` event with a stored raw payload. Resumable
/// on its own cursor; a second run after completion does nothing.
pub async fn backfill_usage(
    database: &Database,
    batch_size: i64,
    mut on_progress: impl FnMut(&UsageBackfillSummary),
) -> Result<UsageBackfillSummary> {
    let through_id = max_event_id(database).await?;
    let mut cursor = usage_backfill_cursor(database).await?;
    let mut summary = UsageBackfillSummary {
        through_id: cursor.max(0),
        ..UsageBackfillSummary::default()
    };

    while cursor < through_id {
        let batch =
            fetch_usage_backfill_batch(database, SOURCE_KIND, cursor, through_id, batch_size)
                .await?;
        let next_cursor = batch.last().map_or(through_id, |(event_id, _)| *event_id);

        let mut updates: Vec<UsageBackfillUpdate> = Vec::with_capacity(batch.len());
        for (event_id, raw) in &batch {
            summary.rows_examined += 1;
            if let Some(parsed) = parse_usage_backfill(raw) {
                updates.push(UsageBackfillUpdate {
                    event_id: *event_id,
                    usage: parsed.usage,
                    cache_write_5m_tokens: parsed.cache_write_5m_tokens,
                    cache_write_1h_tokens: parsed.cache_write_1h_tokens,
                });
            }
        }

        let applied = apply_usage_backfill(database, &updates, next_cursor).await?;
        summary.rows_captured += applied.rows_captured;
        summary.rows_cache_writes_corrected += applied.rows_cache_writes_corrected;
        cursor = next_cursor;
        summary.through_id = cursor;
        on_progress(&summary);
    }

    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::{parse_line, ParseOutcome};
    use tokenscale_store::insert_events;

    fn line(request_id: &str, uuid: &str, extra: &str, usage_extra: &str) -> String {
        format!(
            r#"{{"type":"assistant","timestamp":"2026-11-01T10:00:00.000Z","requestId":"{request_id}","uuid":"{uuid}","sessionId":"s1","cwd":"/p"{extra},"message":{{"model":"claude-opus-5-5","usage":{{"input_tokens":1,"output_tokens":50{usage_extra}}}}}}}"#
        )
    }

    /// Insert a line the way a pre-v0.1.27 binary would have: raw
    /// payload kept, captures absent.
    async fn insert_as_old_binary(database: &Database, raw_line: &str) {
        let ParseOutcome::Records(records) = parse_line(raw_line, true) else {
            panic!("fixture line must parse");
        };
        let mut event = *records.event.unwrap();
        event.captures = EventCaptures::default();
        insert_events(database, &[event]).await.unwrap();
    }

    type CapturesRow = (
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<i64>,
        Option<bool>,
        Option<String>,
    );

    async fn stored_captures(database: &Database, request_id: &str) -> EventCaptures {
        let row: CapturesRow = sqlx::query_as(
            "SELECT effort, speed, service_tier, requested_model, thinking_tokens, is_sidechain, entrypoint
               FROM events WHERE request_id = ?",
        )
        .bind(request_id)
        .fetch_one(database.pool())
        .await
        .unwrap();
        EventCaptures {
            effort: row.0,
            speed: row.1,
            service_tier: row.2,
            requested_model: row.3,
            thinking_tokens: row.4.map(|tokens| u64::try_from(tokens).unwrap()),
            is_sidechain: row.5,
            entrypoint: row.6,
        }
    }

    #[tokio::test]
    async fn backfill_fills_old_rows_matches_the_live_parser_and_is_resumable() {
        let database = Database::open_in_memory_for_tests().await.unwrap();

        let modern = line(
            "req_modern",
            "u1",
            r#","effort":"xhigh","isSidechain":true,"entrypoint":"cli","requestedModel":"claude-opus-5-5[1m]""#,
            r#","speed":"fast","service_tier":"standard","output_tokens_details":{"thinking_tokens":40}"#,
        );
        let ancient = line("req_ancient", "u2", "", "");
        let second_modern = line("req_modern_2", "u3", r#","effort":"medium""#, "");
        insert_as_old_binary(&database, &modern).await;
        insert_as_old_binary(&database, &ancient).await;
        insert_as_old_binary(&database, &second_modern).await;

        // Batch size 1 exercises the cursor across batches.
        let mut progress_calls = 0;
        let summary = backfill_captures(&database, 1, |_| progress_calls += 1)
            .await
            .unwrap();
        assert_eq!(summary.rows_examined, 3);
        assert_eq!(summary.rows_updated, 2);
        assert_eq!(summary.rows_without_captures, 1);
        assert_eq!(progress_calls, 3);

        // Identical to what the live parser produces for the same line.
        let ParseOutcome::Records(records) = parse_line(&modern, false) else {
            panic!("fixture line must parse");
        };
        let expected = records.event.unwrap().captures;
        assert_eq!(expected.speed.as_deref(), Some("fast"));
        assert_eq!(expected.thinking_tokens, Some(40));
        assert_eq!(expected.is_sidechain, Some(true));
        assert_eq!(stored_captures(&database, "req_modern").await, expected);
        assert!(stored_captures(&database, "req_ancient").await.is_empty());

        // A second run has nothing to do.
        let again = backfill_captures(&database, 500, |_| {}).await.unwrap();
        assert_eq!(again.rows_examined, 0);
        assert_eq!(again.through_id, summary.through_id);
    }

    /// v0.1.31: the usage backfill fills the D15 columns and applies the
    /// D17 split to a row stored by v0.1.30, which let the breakdown
    /// override the total. Resumable and idempotent on its own cursor.
    #[tokio::test]
    async fn usage_backfill_fills_fields_and_corrects_the_split() {
        let database = Database::open_in_memory_for_tests().await.unwrap();
        let raw = r#"{"type":"assistant","timestamp":"2026-08-25T18:50:37.975Z","requestId":"req_fb","uuid":"u-fb","sessionId":"s","cwd":"/p","message":{"model":"claude-opus-4-8","content":[],"usage":{"input_tokens":3707,"cache_creation_input_tokens":823635,"cache_read_input_tokens":27476,"output_tokens":5374,"cache_creation":{"ephemeral_1h_input_tokens":13189,"ephemeral_5m_input_tokens":0},"inference_geo":"not_available","iterations":[{"input_tokens":3707,"output_tokens":654,"cache_read_input_tokens":922043,"cache_creation_input_tokens":13189},{"input_tokens":3707,"output_tokens":5374,"cache_read_input_tokens":27476,"cache_creation_input_tokens":823635}]}}}"#;
        let ParseOutcome::Records(records) = parse_line(raw, true) else {
            panic!("fixture line must parse");
        };
        let mut event = *records.event.unwrap();
        // As v0.1.30 stored it: breakdown wins, no usage columns.
        event.cache_write_1h_tokens = 13_189;
        event.usage = tokenscale_core::UsageExtras::default();
        insert_events(&database, &[event]).await.unwrap();
        // A second, consistent row with nothing to correct.
        insert_as_old_binary(&database, &line("req_ok", "u-ok", "", "")).await;

        let summary = backfill_usage(&database, 1, |_| {}).await.unwrap();
        assert_eq!(summary.rows_examined, 2);
        assert_eq!(summary.rows_captured, 1, "the old-shape line has no usage fields");
        assert_eq!(summary.rows_cache_writes_corrected, 1);

        let row: (i64, Option<String>, Option<String>, Option<i64>) = sqlx::query_as(
            "SELECT cache_write_1h_tokens, inference_geo, usage_reconciliation, iteration_count
               FROM events WHERE request_id = 'req_fb'",
        )
        .fetch_one(database.pool())
        .await
        .unwrap();
        assert_eq!(
            row,
            (
                823_635,
                Some("not_available".to_owned()),
                Some("breakdown_total_mismatch,top_not_iteration_sum".to_owned()),
                Some(2)
            )
        );

        let again = backfill_usage(&database, 1, |_| {}).await.unwrap();
        assert_eq!(again.rows_examined, 0);
    }
}
