//! Scan Codex roots into the database.
//!
//! Same idempotency model as the Claude Code scan: a file whose
//! `(mtime, len)` matches `_ingest_file_state` is skipped after one
//! `stat`; a changed file is parsed in full and the
//! `(source, request_id)` unique index drops responses already stored.

use std::path::PathBuf;
use tokenscale_store::{
    get_file_state, insert_events, insert_session_lineage, upsert_file_state, Database,
};
use tracing::{debug, info, warn};

use crate::error::Result;
use crate::parser::{parse_rollout, SOURCE_KIND};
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
}

/// Scan every `rollout-*.jsonl` under `roots`. Missing roots are
/// skipped, so a machine without Codex scans nothing.
pub async fn run_codex_scan(database: &Database, roots: &[PathBuf]) -> Result<CodexScanSummary> {
    let files = walk_codex_roots(roots).await?;
    let mut summary = CodexScanSummary {
        files_seen: files.len(),
        ..CodexScanSummary::default()
    };
    for file in files {
        scan_one(database, &file, &mut summary).await?;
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
    summary: &mut CodexScanSummary,
) -> Result<()> {
    let path = file.path.display().to_string();
    if let Some(state) = get_file_state(database, SOURCE_KIND, &path).await? {
        if state.mtime_ns == file.mtime_ns && state.len == file.len {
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
    upsert_file_state(database, SOURCE_KIND, &path, file.mtime_ns, file.len).await?;
    summary.files_parsed += 1;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::tests::fixture;
    use std::fs;
    use tempfile::TempDir;
    use tokenscale_store::session_parent;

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

        let first = run_codex_scan(&database, &roots).await.unwrap();
        assert_eq!(first.files_parsed, 2);
        assert_eq!(first.events_inserted, 3);
        assert_eq!(first.events_duplicates, 1);
        assert_eq!(first.forks_linked, 1);
        assert_eq!(
            session_parent(&database, "codex", "thread-b").await.unwrap().as_deref(),
            Some("thread-a")
        );

        let second = run_codex_scan(&database, &roots).await.unwrap();
        assert_eq!(second.files_unchanged, 2);
        assert_eq!(second.events_inserted, 0);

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
