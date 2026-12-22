//! `tokenscale-store` — SQLite schema, migrations, and queries.
//!
//! All SQL lives in this crate. Other crates speak in terms of the domain
//! types defined in `tokenscale-core` and call typed query functions exposed
//! here.
//!
//! The migrations directory is `migrations/` at the workspace root (not
//! inside this crate) so that operators can inspect the schema without
//! spelunking into a Cargo target tree. `sqlx::migrate!` references it via a
//! relative path.
//!
//! Phase 1 uses sqlx's runtime-checked query API (`sqlx::query`,
//! `sqlx::query_as`) rather than the compile-time-checked macros. The
//! trade-off — losing compile-time SQL verification in exchange for not
//! requiring a `.sqlx/` cache and `cargo sqlx prepare` workflow — is
//! documented in `docs/decisions.md`. The graduation to query! macros is a
//! follow-up commit once the schema stabilizes.

mod api_usage;
mod audit;
mod billing;
mod budget_queries;
mod captures_backfill;
mod commit_data;
mod commit_extract;
mod cost_sql;
mod database;
mod error;
mod events;
mod factors_lookup;
mod factors_sync;
mod files;
mod impact_query;
mod lineage;
mod pricing_lookup;
mod pricing_sync;
mod queries;
mod rate_limits;
mod sessions_query;
mod subscriptions;
mod tool_data;

pub use api_usage::{
    api_cost_lines_since, api_last_collected_at, api_usage_buckets_since, record_api_collected,
    replace_api_cost_lines, replace_api_usage_buckets,
};
pub use audit::{audit_pricing_launch_dates, PricingLaunchDateAuditRow};
pub use billing::{
    delete_billing_charges_by_source, insert_billing_charges, list_billing_charges_in_window,
    sum_billing_charges_in_window, BillingChargeInsertSummary, BillingChargeRow,
};
pub use budget_queries::{
    provider_rate_limit_history, rate_limit_history, session_last_event_at, session_latest_request, session_project_rows,
    usage_cost_rows, LatestRequestRow, SessionProjectRow, UsageCostRow, UsageFilter,
    UsageGroupBy, WindowHistoryPoint,
};
pub use captures_backfill::{
    apply_captures_backfill, apply_usage_backfill, captures_backfill_cursor,
    fetch_captures_backfill_batch, fetch_usage_backfill_batch, max_event_id,
    usage_backfill_cursor, UsageBackfillApplied, UsageBackfillUpdate,
};
pub use database::{Database, MigrationPolicy, OpenReport};
pub use error::{Result, StoreError};
pub use events::{count_events, insert_events, list_source_kinds, InsertSummary};
pub use factors_lookup::{lookup_environmental_factors, lookup_grid_factors};
pub use factors_sync::{sync_environmental_factors, FactorsSyncSummary};
pub use pricing_lookup::lookup_pricing;
pub use pricing_sync::{sync_pricing, PricingSyncSummary};
pub use lineage::{insert_session_lineage, session_parent};
pub use impact_query::{aggregate_impact_by_bucket, ImpactByBucketRow, ImpactQueryFactors};
pub use files::{
    clear_file_state_for_source, delete_events_for_source, get_file_state, most_recent_scan_at,
    reader_stamp, upsert_file_state, FileState,
};
pub use queries::{
    daily_usage, daily_usage_breakdown, health_summary, list_models_in_window,
    list_projects_with_totals, recent_sessions, usage_by_model, DailyUsageBreakdownRow,
    DailyUsageFlatRow, Granularity, HealthSummary, ModelSummaryRow, ProjectSummaryRow,
    RecentSessionRow, UsageByModelRow, ALL_PROVIDERS,
};
pub use rate_limits::{
    count_rate_limit_snapshots, insert_provider_rate_limit_readings, insert_rate_limit_readings,
    insert_usage_report_capture, latest_provider_rate_limit_readings, latest_rate_limit_readings,
};
pub use sessions_query::{list_sessions_with_totals, SessionSummaryRow, DEFAULT_SESSION_LIMIT};
pub use tool_data::{
    count_tool_use_orphans, delete_file_snapshots_for_source, delete_tool_results_for_source,
    delete_tool_uses_for_source, insert_tool_data, list_session_bash_calls,
    list_session_file_edits, SessionBashCallRow, SessionFileEditRow, ToolDataInsertSummary,
};
pub use commit_data::{
    count_session_commits, delete_session_commits_for_source, list_session_commits,
    parse_recovery_source, process_session_commits, reset_commit_extraction_progress,
    SessionCommitInsertSummary, SessionCommitRow, COMMIT_EXTRACTOR_VERSION,
};
pub use commit_extract::{
    extract_cd_target, extract_session_commit, extract_sha, is_amend_command,
    is_output_head_truncated_by_command, is_real_commit_command, is_testing_project, ExtractedSha,
};
pub use subscriptions::{
    delete_subscription, insert_subscription, list_subscriptions, update_subscription, Subscription,
};

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};
    use tokenscale_core::Event;

    fn sample_event() -> Event {
        Event {
            source: "claude_code".to_owned(),
            occurred_at: Utc.with_ymd_and_hms(2026, 4, 21, 0, 29, 54).unwrap(),
            model: "claude-opus-4-7".to_owned(),
            input_tokens: 6,
            output_tokens: 136,
            cache_read_tokens: 16_410,
            cache_write_5m_tokens: 0,
            cache_write_1h_tokens: 8_837,
            request_id: Some("req_011CaFyK1b4pQUFLfXGAuJbw".to_owned()),
            content_hash: None,
            session_id: Some("455218e7-8747-410f-a4f3-11bf11c53cc6".to_owned()),
            project_id: Some(
                "/Users/Robare/Library/Mobile Documents/com~apple~CloudDocs/Dev/QTrial".to_owned(),
            ),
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

    /// D16 (v0.1.31). Claude Code's first line of a request can carry a
    /// mid-stream output count; a later line with a larger count
    /// replaces it, and nothing else does.
    #[tokio::test]
    async fn a_later_line_with_more_output_corrects_a_partial_row() -> Result<()> {
        let database = Database::open_in_memory_for_tests().await?;
        let line = |uuid: &str, model: &str, output: u64, raw: &str| Event {
            uuid: Some(uuid.to_owned()),
            model: model.to_owned(),
            output_tokens: output,
            raw: Some(raw.to_owned()),
            captures: tokenscale_core::EventCaptures {
                thinking_tokens: Some(output / 2),
                ..tokenscale_core::EventCaptures::default()
            },
            ..sample_event()
        };
        let stored = |database: &Database| {
            let pool = database.pool().clone();
            async move {
                sqlx::query_as::<_, (i64, Option<i64>, String, String)>(
                    "SELECT output_tokens, thinking_tokens, raw, uuid FROM events",
                )
                .fetch_one(&pool)
                .await
            }
        };

        insert_events(&database, &[line("u1", "claude-opus-4-7", 8, "first")]).await?;
        let summary =
            insert_events(&database, &[line("u2", "claude-opus-4-7", 2661, "last")]).await?;
        assert_eq!(summary.corrected_partial, 1);
        assert_eq!(summary.skipped_duplicate, 1);
        assert_eq!(
            stored(&database).await?,
            (2661, Some(1330), "last".to_owned(), "u1".to_owned()),
            "counts and payload follow the larger line; the row keeps its first uuid"
        );

        // A rescan of the first line, an error line sharing the request
        // id, and a different model all leave the row alone.
        let again = insert_events(
            &database,
            &[
                line("u1", "claude-opus-4-7", 8, "first"),
                line("u3", "<synthetic>", 0, "error"),
                line("u4", "claude-fable-5", 9000, "other model"),
            ],
        )
        .await?;
        assert_eq!(again.corrected_partial, 0);
        assert_eq!(stored(&database).await?.0, 2661);
        assert_eq!(count_events(&database).await?, 1);
        Ok(())
    }

    /// Issue #14. Two processes scanning one database: each batch reads
    /// (the uuid pre-check) and then writes inside one transaction. With
    /// a deferred `BEGIN` the loser of a race failed at once with
    /// "database is locked"; with `BEGIN IMMEDIATE` it waits its turn.
    /// Two `Database` handles on one file stand in for two processes.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn two_writers_on_one_file_both_finish() -> Result<()> {
        const BATCHES: usize = 60;
        const PER_BATCH: usize = 20;

        let path = std::env::temp_dir().join(format!(
            "tokenscale-two-writers-{}-{}.db",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        let first = Database::open(&path, MigrationPolicy::RequireCurrent).await?;
        let second = Database::open(&path, MigrationPolicy::RequireCurrent).await?;

        let writer = |database: Database, name: &'static str| async move {
            for batch in 0..BATCHES {
                let events: Vec<Event> = (0..PER_BATCH)
                    .map(|index| Event {
                        request_id: Some(format!("req-{name}-{batch}-{index}")),
                        uuid: Some(format!("uuid-{name}-{batch}-{index}")),
                        ..sample_event()
                    })
                    .collect();
                insert_events(&database, &events).await?;
                tokio::task::yield_now().await;
            }
            Ok::<(), StoreError>(())
        };

        let left = tokio::spawn(writer(first.clone(), "left"));
        let right = tokio::spawn(writer(second.clone(), "right"));
        left.await.expect("left writer task")?;
        right.await.expect("right writer task")?;

        assert_eq!(
            count_events(&first).await?,
            i64::try_from(2 * BATCHES * PER_BATCH).unwrap()
        );
        drop((first, second));
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
        Ok(())
    }

    #[tokio::test]
    async fn migrations_apply_and_seed_sources() -> Result<()> {
        let database = Database::open_in_memory_for_tests().await?;
        let kinds = list_source_kinds(&database).await?;
        assert_eq!(
            kinds,
            vec![
                "admin_api".to_owned(),
                "claude_code".to_owned(),
                "codex".to_owned(),
                "openai_api".to_owned()
            ]
        );
        Ok(())
    }

    #[tokio::test]
    async fn insert_events_is_idempotent_on_request_id() -> Result<()> {
        let database = Database::open_in_memory_for_tests().await?;
        let event = sample_event();

        let first = insert_events(&database, std::slice::from_ref(&event)).await?;
        assert_eq!(
            first,
            InsertSummary {
                inserted: 1,
                skipped_duplicate: 0,
                corrected_partial: 0,
                uuid_duplicate_indices: vec![],
            }
        );

        let second = insert_events(&database, std::slice::from_ref(&event)).await?;
        assert_eq!(
            second,
            InsertSummary {
                inserted: 0,
                skipped_duplicate: 1,
                corrected_partial: 0,
                uuid_duplicate_indices: vec![],
            }
        );

        assert_eq!(count_events(&database).await?, 1);
        Ok(())
    }

    #[tokio::test]
    async fn insert_events_dedupes_on_content_hash_when_request_id_absent() -> Result<()> {
        let database = Database::open_in_memory_for_tests().await?;
        let mut event = sample_event();
        event.request_id = None;
        event.content_hash = Some("hash-aaa".to_owned());

        insert_events(&database, std::slice::from_ref(&event)).await?;
        let second = insert_events(&database, std::slice::from_ref(&event)).await?;
        assert_eq!(second.skipped_duplicate, 1);
        assert_eq!(count_events(&database).await?, 1);
        Ok(())
    }

    /// D33. What an older tokenscale writes to `_ingest_file_state`,
    /// statement for statement: it knows nothing of `reader_stamp`.
    async fn mark_read_as_v0_1_34(database: &Database, path: &str, mtime_ns: i64, len: i64) {
        sqlx::query(
            "INSERT INTO _ingest_file_state (source, file_path, mtime_ns, len, last_scanned_at)
             VALUES ('codex', ?, ?, ?, '2026-12-21T17:14:11Z')
             ON CONFLICT (source, file_path) DO UPDATE SET
                mtime_ns        = excluded.mtime_ns,
                len             = excluded.len,
                last_scanned_at = excluded.last_scanned_at",
        )
        .bind(path)
        .bind(mtime_ns)
        .bind(len)
        .execute(database.pool())
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_file_marked_by_an_older_binary_is_not_current() -> Result<()> {
        let database = Database::open_in_memory_for_tests().await?;
        let path = "/codex/rollout-a.jsonl";
        let state = |database: Database| async move {
            get_file_state(&database, "codex", path).await.unwrap().unwrap()
        };

        // The 2026-12-21 race: the row is gone and an old binary marks
        // the file read. Same mtime and length, no stamp.
        mark_read_as_v0_1_34(&database, path, 100, 10).await;
        assert!(!state(database.clone()).await.is_current(2, 100, 10));

        // The current reader reads it and stamps it.
        upsert_file_state(&database, "codex", path, 100, 10, 2).await?;
        let current = state(database.clone()).await;
        assert!(current.is_current(2, 100, 10));
        assert_eq!(current.reader_stamp.as_deref(), Some(reader_stamp(2, 100, 10).as_str()));
        // A later reader version, or a changed file, is not satisfied.
        assert!(!current.is_current(3, 100, 10));
        assert!(!current.is_current(2, 200, 25));

        // The file grows and the old binary gets to it first. The row
        // now matches the file, but the stamp is the one left behind.
        mark_read_as_v0_1_34(&database, path, 200, 25).await;
        let after_old = state(database.clone()).await;
        assert_eq!((after_old.mtime_ns, after_old.len), (200, 25));
        assert!(!after_old.is_current(2, 200, 25));
        Ok(())
    }

    #[tokio::test]
    async fn file_state_roundtrip() -> Result<()> {
        let database = Database::open_in_memory_for_tests().await?;
        let path = "/tmp/example.jsonl";
        assert!(get_file_state(&database, "claude_code", path)
            .await?
            .is_none());

        upsert_file_state(&database, "claude_code", path, 12_345, 1_024, 1).await?;
        let state = get_file_state(&database, "claude_code", path)
            .await?
            .unwrap();
        assert_eq!(state.mtime_ns, 12_345);
        assert_eq!(state.len, 1_024);
        assert_eq!(state.source, "claude_code");

        upsert_file_state(&database, "claude_code", path, 99_999, 2_048, 1).await?;
        let state = get_file_state(&database, "claude_code", path)
            .await?
            .unwrap();
        assert_eq!(state.mtime_ns, 99_999);
        assert_eq!(state.len, 2_048);
        Ok(())
    }

    #[tokio::test]
    async fn clear_file_state_resets_only_target_source() -> Result<()> {
        let database = Database::open_in_memory_for_tests().await?;
        upsert_file_state(&database, "claude_code", "/a", 1, 10, 1).await?;
        upsert_file_state(&database, "admin_api", "/b", 2, 20, 1).await?;

        let removed = clear_file_state_for_source(&database, "claude_code").await?;
        assert_eq!(removed, 1);
        assert!(get_file_state(&database, "claude_code", "/a")
            .await?
            .is_none());
        assert!(get_file_state(&database, "admin_api", "/b")
            .await?
            .is_some());
        Ok(())
    }

    #[tokio::test]
    async fn delete_events_for_source_only_touches_target_source() -> Result<()> {
        let database = Database::open_in_memory_for_tests().await?;
        let event = sample_event();
        insert_events(&database, std::slice::from_ref(&event)).await?;
        assert_eq!(count_events(&database).await?, 1);

        let deleted = delete_events_for_source(&database, "claude_code").await?;
        assert_eq!(deleted, 1);
        assert_eq!(count_events(&database).await?, 0);

        // Different source — no-op.
        insert_events(&database, std::slice::from_ref(&event)).await?;
        let deleted = delete_events_for_source(&database, "admin_api").await?;
        assert_eq!(deleted, 0);
        assert_eq!(count_events(&database).await?, 1);
        Ok(())
    }

    // ----------------------------------------------------------------
    // v0.1.16 ingest tests (Phase 1B-ii):
    // - uuid pre-check distinguishes rescan from CC behavior change
    // - NULL uuids do not conflict (partial index excludes NULL)
    // - UNIQUE backstops the pre-check (race coverage)
    // - per-row UNIQUE violation doesn't abort the ingest run
    // - cross-source non-collision (Addition 3): same uuid, different
    //   source → both land
    // - regression: NULL-uuid historical events query cleanly
    // ----------------------------------------------------------------

    fn event_with_uuid_and_request_id(uuid: &str, request_id: &str) -> Event {
        Event {
            request_id: Some(request_id.to_owned()),
            uuid: Some(uuid.to_owned()),
            ..sample_event()
        }
    }

    #[tokio::test]
    async fn duplicate_uuid_different_request_id_is_skipped_with_warning() -> Result<()> {
        let database = Database::open_in_memory_for_tests().await?;

        // Land the first event.
        let first = event_with_uuid_and_request_id("U-shared", "req-1");
        let summary_1 = insert_events(&database, std::slice::from_ref(&first)).await?;
        assert_eq!(summary_1.inserted, 1);
        assert_eq!(summary_1.skipped_duplicate, 0);
        assert!(summary_1.uuid_duplicate_indices.is_empty());

        // Same uuid, DIFFERENT request_id → the exceptional case.
        // Pre-check catches it, adds to uuid_duplicate_indices,
        // skipped_duplicate stays at 0 (the INSERT never ran).
        let second = event_with_uuid_and_request_id("U-shared", "req-2-different");
        let summary_2 = insert_events(&database, std::slice::from_ref(&second)).await?;
        assert_eq!(summary_2.inserted, 0);
        assert_eq!(summary_2.skipped_duplicate, 0);
        assert_eq!(summary_2.uuid_duplicate_indices, vec![0]);

        assert_eq!(count_events(&database).await?, 1);
        Ok(())
    }

    #[tokio::test]
    async fn duplicate_uuid_same_request_id_is_a_silent_rescan_not_a_uuid_collision() -> Result<()>
    {
        // The rescan case: insert the SAME event twice (same uuid AND
        // same request_id). This is "I re-scanned an unchanged file"
        // and must count via `skipped_duplicate` (silent, expected),
        // NOT via `uuid_duplicate_indices` (loud, exceptional).
        // Smoke-found regression — caught when v0.1.16 pre-check first
        // landed and the scan tests started failing because every
        // rescan was being miscounted as a uuid collision.
        let database = Database::open_in_memory_for_tests().await?;
        let event = event_with_uuid_and_request_id("U-rescan", "req-rescan");

        let summary_1 = insert_events(&database, std::slice::from_ref(&event)).await?;
        assert_eq!(summary_1.inserted, 1);
        assert_eq!(summary_1.skipped_duplicate, 0);

        let summary_2 = insert_events(&database, std::slice::from_ref(&event)).await?;
        assert_eq!(summary_2.inserted, 0);
        assert_eq!(summary_2.skipped_duplicate, 1);
        assert!(summary_2.uuid_duplicate_indices.is_empty(),
            "rescan must NOT count as uuid collision");

        Ok(())
    }

    #[tokio::test]
    async fn two_events_with_null_uuid_both_land() -> Result<()> {
        // Partial UNIQUE index excludes NULL → multiple NULL-uuid
        // events coexist (and were the entire historical state
        // pre-v0.1.16). Different request_ids so the request_id
        // UNIQUE doesn't dedup them either.
        let database = Database::open_in_memory_for_tests().await?;
        let a = Event {
            request_id: Some("req-a".to_owned()),
            uuid: None,
            ..sample_event()
        };
        let b = Event {
            request_id: Some("req-b".to_owned()),
            uuid: None,
            ..sample_event()
        };

        let summary = insert_events(&database, &[a, b]).await?;
        assert_eq!(summary.inserted, 2, "NULL uuids must not conflict");
        assert_eq!(summary.skipped_duplicate, 0);
        assert!(summary.uuid_duplicate_indices.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn unique_violation_does_not_abort_ingest_run() -> Result<()> {
        // Batch of three: first lands, second is a uuid-collision
        // (same uuid different request_id), third lands. The middle
        // skip must NOT propagate as Err; the third must still
        // succeed. Per § 4 test #9.
        let database = Database::open_in_memory_for_tests().await?;
        let one = event_with_uuid_and_request_id("U-1", "req-A");
        insert_events(&database, std::slice::from_ref(&one)).await?;

        let batch = vec![
            event_with_uuid_and_request_id("U-2", "req-B"),
            event_with_uuid_and_request_id("U-1", "req-C"), // collision (uuid)
            event_with_uuid_and_request_id("U-3", "req-D"),
        ];
        let summary = insert_events(&database, &batch).await?;
        assert_eq!(summary.inserted, 2, "first and third must land");
        assert_eq!(summary.uuid_duplicate_indices, vec![1]);
        assert_eq!(count_events(&database).await?, 3);
        Ok(())
    }

    #[tokio::test]
    async fn same_uuid_different_source_both_land() -> Result<()> {
        // Addition 3: the (source, uuid) UNIQUE key — NOT (uuid)
        // alone — means two events with the same uuid but different
        // sources both land. Pins the scoping doc § 1 choice
        // against a future refactor that might drop `source` from
        // the index.
        let database = Database::open_in_memory_for_tests().await?;

        let claude = Event {
            source: "claude_code".to_owned(),
            request_id: Some("req-claude".to_owned()),
            uuid: Some("shared-uuid".to_owned()),
            ..sample_event()
        };
        // Use the OTHER seeded source from the initial migration —
        // `admin_api` is in `sources.kind` per the seed-sources test.
        let admin = Event {
            source: "admin_api".to_owned(),
            request_id: Some("req-admin".to_owned()),
            uuid: Some("shared-uuid".to_owned()),
            ..sample_event()
        };

        let summary = insert_events(&database, &[claude, admin]).await?;
        assert_eq!(
            summary.inserted, 2,
            "same uuid, different sources must both land — (source, uuid) UNIQUE key"
        );
        assert!(
            summary.uuid_duplicate_indices.is_empty(),
            "no uuid collision across distinct sources"
        );
        assert_eq!(count_events(&database).await?, 2);
        Ok(())
    }

    #[tokio::test]
    async fn null_uuid_event_round_trips_through_queries() -> Result<()> {
        // § 4 test #10 — regression for pre-v0.1.16 historical
        // events (NULL uuid). Must continue to query/aggregate
        // cleanly. The sample_event() helper has uuid: None by
        // default, so this is the natural historical shape.
        let database = Database::open_in_memory_for_tests().await?;
        let event = sample_event();
        insert_events(&database, std::slice::from_ref(&event)).await?;
        assert_eq!(count_events(&database).await?, 1);

        // Aggregate via daily_usage to confirm NULL-uuid rows feed
        // into query paths without panic / parse error.
        let rows = daily_usage(&database, "2026-04-01", "2026-04-30", ALL_PROVIDERS).await?;
        let total: i64 = rows.iter().map(|r| r.total_tokens).sum();
        assert!(total > 0, "NULL-uuid event must contribute to daily totals");
        Ok(())
    }
}
