//! Scan Codex roots into the database.
//!
//! Same idempotency model as the Claude Code scan: a file whose
//! `(mtime, len)` matches `_ingest_file_state` is skipped after one
//! `stat`; a changed file is parsed in full and the
//! `(source, request_id)` unique index drops responses already stored.
//!
//! Since v0.1.34 the scan also keeps the limit windows Codex reports
//! after each response, as `rate_limit_snapshots` rows with provider
//! `openai` (D29). They are deduplicated by their own unique index.

use std::path::PathBuf;
use tokenscale_core::rate_limit::{
    window_for_minutes, PROVIDER_OPENAI, SOURCE_CODEX_SESSION, WINDOW_UNKNOWN,
};
use tokenscale_core::RateLimitReading;
use tokenscale_store::{
    get_file_state, insert_events, insert_provider_rate_limit_readings, insert_session_lineage,
    upsert_file_state, Database,
};
use tracing::{debug, info, warn};

use crate::error::Result;
use crate::parser::{parse_rollout, LimitObservation, SOURCE_KIND};
use crate::walker::{walk_codex_roots, RolloutFile};

/// Outcome of one [`run_codex_scan`].
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CodexScanSummary {
    pub files_seen: usize,
    pub files_parsed: usize,
    pub files_unchanged: usize,
    pub events_inserted: usize,
    pub events_duplicates: usize,
    pub forks_linked: usize,
    pub records_rejected: usize,
    pub lines_malformed: usize,
    pub cache_write_responses: usize,
    /// Limit readings that were new, one per window per report.
    pub limit_readings_inserted: usize,
    pub limit_readings_rejected: usize,
}

/// Version of this reader for `_ingest_file_state` (D33). 1 read usage
/// only (v0.1.33); 2 also reads the limit windows (v0.1.34). Raise it
/// when the scan starts storing something more from a session file.
const READER_VERSION: u32 = 2;

/// Codex's own limit, as opposed to any other it may come to report.
const ACCOUNT_LIMIT_ID: &str = "codex";

/// One reported window as a snapshot row. A length with a name becomes
/// that window; any other is stored as `unknown` with its length as the
/// scope, so it is kept and never projected (D29). A limit other than
/// the account's own is a separate window, told apart by its scope.
fn reading_from_observation(observation: &LimitObservation, host: &str) -> RateLimitReading {
    let other_limit = observation
        .limit_id
        .as_deref()
        .filter(|limit_id| *limit_id != ACCOUNT_LIMIT_ID);
    let (limit_window, scope) = if let Some(window) = window_for_minutes(observation.window_minutes) {
        (window, other_limit.map(str::to_owned))
    } else {
        let length = format!("{}-minute window", observation.window_minutes);
        (
            WINDOW_UNKNOWN,
            Some(other_limit.map_or(length.clone(), |limit_id| format!("{limit_id}, {length}"))),
        )
    };
    RateLimitReading {
        observed_at: observation.observed_at,
        host: host.to_owned(),
        session_id: observation
            .thread_id
            .clone()
            .unwrap_or_else(|| "codex".to_owned()),
        limit_window: limit_window.to_owned(),
        used_pct: observation.used_pct,
        resets_at: observation.resets_at,
        source: SOURCE_CODEX_SESSION.to_owned(),
        // The report follows a response, so it was current when written.
        fresh_at: Some(observation.observed_at),
        scope,
        is_active: None,
        severity: None,
        model: observation.model.clone(),
        cc_version: None,
        project_dir: observation.project_dir.clone(),
        fast_mode: None,
        effort: None,
        reported_session_cost_usd: None,
        session_duration_ms: None,
        session_api_duration_ms: None,
        spend_used_usd: None,
        spend_limit_usd: None,
        spend_period: None,
    }
}

/// Scan every `rollout-*.jsonl` under `roots`. Missing roots are
/// skipped, so a machine without Codex scans nothing. `host` names this
/// machine on the limit readings.
pub async fn run_codex_scan(
    database: &Database,
    roots: &[PathBuf],
    host: &str,
) -> Result<CodexScanSummary> {
    // D34: a newer tokenscale may have migrated the database since this
    // process opened it. Write nothing shaped for the older schema.
    database.ensure_schema_known().await?;
    let files = walk_codex_roots(roots).await?;
    let mut summary = CodexScanSummary {
        files_seen: files.len(),
        ..CodexScanSummary::default()
    };
    for file in files {
        scan_one(database, &file, host, &mut summary).await?;
    }
    if summary.records_rejected > 0 {
        warn!(
            rejected = summary.records_rejected,
            "codex scan refused usage records with missing ids or impossible counts"
        );
    }
    if summary.cache_write_responses > 0 {
        info!(
            responses = summary.cache_write_responses,
            "codex responses reported cache writes; check the first ones by hand (D26a)"
        );
    }
    if summary.files_parsed > 0 {
        info!(?summary, "codex scan complete");
    } else {
        debug!(?summary, "codex scan: no changed files");
    }
    Ok(summary)
}

async fn scan_one(
    database: &Database,
    file: &RolloutFile,
    host: &str,
    summary: &mut CodexScanSummary,
) -> Result<()> {
    let path = file.path.display().to_string();
    if let Some(state) = get_file_state(database, SOURCE_KIND, &path).await? {
        if state.is_current(READER_VERSION, file.mtime_ns, file.len) {
            summary.files_unchanged += 1;
            return Ok(());
        }
    }
    let contents = match tokio::fs::read_to_string(&file.path).await {
        Ok(contents) => contents,
        Err(error) => {
            warn!(path = %path, %error, "skipping unreadable codex session file");
            return Ok(());
        }
    };
    let parsed = parse_rollout(&contents);
    let inserted = insert_events(database, &parsed.events).await?;
    summary.events_inserted += inserted.inserted;
    summary.events_duplicates += inserted.skipped_duplicate;
    summary.records_rejected += parsed.records_rejected;
    summary.lines_malformed += parsed.lines_malformed;
    summary.cache_write_responses += parsed.cache_write_responses;
    if let Some((child, parent)) = &parsed.lineage {
        if insert_session_lineage(database, SOURCE_KIND, child, parent).await? {
            summary.forks_linked += 1;
        }
    }
    let readings: Vec<RateLimitReading> = parsed
        .limits
        .iter()
        .map(|observation| reading_from_observation(observation, host))
        .collect();
    summary.limit_readings_inserted +=
        insert_provider_rate_limit_readings(database, PROVIDER_OPENAI, &readings).await?;
    summary.limit_readings_rejected += parsed.limits_rejected;
    upsert_file_state(database, SOURCE_KIND, &path, file.mtime_ns, file.len, READER_VERSION).await?;
    summary.files_parsed += 1;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::tests::fixture;
    use chrono::{TimeZone, Utc};

    #[test]
    fn a_window_of_unknown_length_is_kept_as_unknown() {
        let observation = LimitObservation {
            observed_at: Utc.with_ymd_and_hms(2026, 12, 14, 14, 9, 19).unwrap(),
            thread_id: Some("thread-a".to_owned()),
            window_minutes: 1_440,
            used_pct: 40.0,
            resets_at: None,
            limit_id: Some("codex".to_owned()),
            model: None,
            project_dir: None,
        };
        let reading = reading_from_observation(&observation, "studio");
        assert_eq!(reading.limit_window, "unknown");
        assert_eq!(reading.scope.as_deref(), Some("1440-minute window"));

        let other = LimitObservation {
            window_minutes: 300,
            limit_id: Some("codex_other".to_owned()),
            ..observation
        };
        let reading = reading_from_observation(&other, "studio");
        assert_eq!(reading.limit_window, "five_hour");
        assert_eq!(reading.scope.as_deref(), Some("codex_other"));
    }

    use std::fs;
    use tempfile::TempDir;
    use tokenscale_store::session_parent;

    /// D33 and D34 together, as on the Studio on 2026-12-21: an older
    /// tokenscale marks a Codex file read without its limit readings.
    /// The current reader does not accept the mark. And once a newer
    /// tokenscale has migrated the database, this reader writes nothing.
    #[tokio::test]
    async fn an_older_mark_is_reread_and_a_newer_schema_stops_the_scan() {
        let database = Database::open_in_memory_for_tests().await.unwrap();
        let root = TempDir::new().unwrap();
        let day = root.path().join("2026/12/14");
        fs::create_dir_all(&day).unwrap();
        let file = day.join("rollout-a.jsonl");
        fs::write(
            &file,
            fixture("thread-a", None, &[("2026-12-14T14:09:19.494Z", "resp-1", [13_658, 11_008, 0, 128, 0])]),
        )
        .unwrap();
        let roots = [root.path().to_path_buf()];

        // What v0.1.34 and earlier write: the file's state, no stamp.
        let walked = walk_codex_roots(&roots).await.unwrap();
        sqlx::query(
            "INSERT INTO _ingest_file_state (source, file_path, mtime_ns, len, last_scanned_at)
             VALUES ('codex', ?, ?, ?, '2026-12-21T17:14:11Z')",
        )
        .bind(walked[0].path.to_string_lossy().into_owned())
        .bind(walked[0].mtime_ns)
        .bind(walked[0].len)
        .execute(database.pool())
        .await
        .unwrap();

        let first = run_codex_scan(&database, &roots, "studio").await.unwrap();
        assert_eq!((first.files_parsed, first.events_inserted), (1, 1), "the older mark is not trusted");
        let second = run_codex_scan(&database, &roots, "studio").await.unwrap();
        assert_eq!((second.files_parsed, second.files_unchanged), (0, 1), "its own mark is");

        // A newer tokenscale migrates the database; the file then grows.
        sqlx::query(
            "INSERT INTO _sqlx_migrations (version, description, installed_on, success, checksum, execution_time)
             VALUES (99991231000001, 'from the future', CURRENT_TIMESTAMP, 1, X'00', 0)",
        )
        .execute(database.pool())
        .await
        .unwrap();
        fs::write(
            &file,
            fixture(
                "thread-a",
                None,
                &[
                    ("2026-12-14T14:09:19.494Z", "resp-1", [13_658, 11_008, 0, 128, 0]),
                    ("2026-12-14T14:09:26.770Z", "resp-2", [15_506, 11_008, 0, 96, 0]),
                ],
            ),
        )
        .unwrap();
        let refused = run_codex_scan(&database, &roots, "studio").await;
        assert!(
            matches!(
                refused,
                Err(crate::IngestError::Store(tokenscale_store::StoreError::SchemaNewerThanBinary { .. }))
            ),
            "{refused:?}"
        );
        let events: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM events WHERE source = 'codex'")
            .fetch_one(database.pool())
            .await
            .unwrap();
        assert_eq!(events, 1, "nothing written under a schema this build does not know");
    }

    #[tokio::test]
    async fn scans_forks_once_and_rescans_add_nothing() {
        let database = Database::open_in_memory_for_tests().await.unwrap();
        let root = TempDir::new().unwrap();
        let day = root.path().join("2026/12/14");
        fs::create_dir_all(&day).unwrap();
        fs::write(
            day.join("rollout-a.jsonl"),
            fixture(
                "thread-a",
                None,
                &[
                    ("2026-12-14T14:09:19.494Z", "resp-1", [13_658, 11_008, 0, 128, 0]),
                    ("2026-12-14T14:09:26.770Z", "resp-2", [15_506, 11_008, 0, 96, 0]),
                ],
            ),
        )
        .unwrap();
        // The fork repeats one parent response; it must not count twice.
        fs::write(
            day.join("rollout-b.jsonl"),
            fixture(
                "thread-b",
                Some("thread-a"),
                &[
                    ("2026-12-14T14:09:26.770Z", "resp-2", [15_506, 11_008, 0, 96, 0]),
                    ("2026-12-14T14:16:11.221Z", "resp-3", [33_438, 11_008, 0, 193, 0]),
                ],
            ),
        )
        .unwrap();
        let roots = vec![root.path().to_path_buf()];

        let first = run_codex_scan(&database, &roots, "studio").await.unwrap();
        assert_eq!(first.files_parsed, 2);
        assert_eq!(first.events_inserted, 3);
        assert_eq!(first.events_duplicates, 1);
        assert_eq!(first.forks_linked, 1);
        assert_eq!(
            session_parent(&database, "codex", "thread-b").await.unwrap().as_deref(),
            Some("thread-a")
        );

        let second = run_codex_scan(&database, &roots, "studio").await.unwrap();
        assert_eq!(second.files_unchanged, 2);
        assert_eq!(second.events_inserted, 0);
        assert_eq!(second.limit_readings_inserted, 0);

        // Four reports, two windows each. They are Codex's, so Claude's
        // readers see none of them.
        assert_eq!(first.limit_readings_inserted, 8);
        assert!(tokenscale_store::latest_rate_limit_readings(&database)
            .await
            .unwrap()
            .is_empty());
        let latest = tokenscale_store::latest_provider_rate_limit_readings(&database, "openai")
            .await
            .unwrap();
        let windows: Vec<(&str, f64, &str)> = latest
            .iter()
            .map(|reading| (reading.limit_window.as_str(), reading.used_pct, reading.source.as_str()))
            .collect();
        assert_eq!(
            windows,
            vec![("five_hour", 11.0, "codex_session"), ("seven_day", 2.0, "codex_session")]
        );
        assert_eq!(latest[0].host, "studio");
        assert_eq!(latest[0].session_id, "thread-b");
        assert_eq!(latest[0].fresh_at, Some(latest[0].observed_at));

        let (events, input, cached, output, raw): (i64, i64, i64, i64, i64) = sqlx::query_as(
            "SELECT COUNT(*), SUM(input_tokens), SUM(cache_read_tokens), SUM(output_tokens),
                    SUM(raw IS NOT NULL)
               FROM events WHERE source = 'codex'",
        )
        .fetch_one(database.pool())
        .await
        .unwrap();
        assert_eq!(
            (events, input, cached, output, raw),
            (3, 2_650 + 4_498 + 22_430, 33_024, 417, 0)
        );
    }
}
