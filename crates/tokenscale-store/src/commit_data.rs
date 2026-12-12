//! Phase 2 / v0.1.18: session_commits insert + query primitives.
//!
//! `process_session_commits` is the bulk-insert path. Called from the
//! scan loop after `insert_tool_data` succeeds. Walks every Bash
//! tool_use for the source, applies `commit_extract::extract_session_commit`
//! to each, resolves the cd target or project_id to a git toplevel,
//! and INSERT OR IGNOREs into `session_commits`. Idempotent per the
//! `(source, tool_use_id)` UNIQUE index.
//!
//! `list_session_commits` is the query primitive consumed by the
//! `GET /api/v1/sessions/:id/commits` handler. /tmp testing commits
//! are filtered by default (D4a); the handler opts back in via the
//! `include_testing` flag.
//!
//! `delete_session_commits_for_source` is the destructive helper
//! called by `--rebuild` per Issue #6's wipe-set extension.

use chrono::{DateTime, Utc};
use serde::Serialize;
use std::collections::HashMap;
use tokenscale_core::{resolve_to_git_toplevel, RecoverySource, ToolResult, ToolUse};
use tracing::debug;

use crate::commit_extract::{extract_session_commit, is_testing_project};
use crate::error::Result;
use crate::Database;

/// Summary of a `process_session_commits` run. Mirrors the per-table
/// inserted-count shape of `ToolDataInsertSummary`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SessionCommitInsertSummary {
    /// Rows that landed (`INSERT` non-conflict).
    pub session_commits_inserted: usize,
    /// Rows skipped because the `(source, tool_use_id)` UNIQUE
    /// constraint already had a row (idempotent rescan).
    pub session_commits_duplicates: usize,
    /// Existing rows that had no SHA because the command's result had
    /// not been ingested yet, and gained one now that it has.
    pub session_commits_completed: usize,
    /// Bash tool_uses that were inspected. Since v0.1.29 this counts
    /// only the tool_uses new since the previous pass, unless
    /// `full_pass` is set.
    pub bash_tool_uses_scanned: usize,
    /// Bash tool_uses that the shlex token-walk filter rejected as
    /// meta-mentions (probe scripts, sqlite queries, etc.).
    pub bash_tool_uses_filtered_out: usize,
    /// True when this pass looked at every Bash tool_use for the
    /// source: the first pass on a database, the first after a
    /// `--rescan` or `--rebuild`, or the first by a binary whose
    /// extraction rules differ from the last one's.
    pub full_pass: bool,
}

/// Bump when the rules in `commit_extract` change which commands count
/// as commits or how a SHA is read. A pass that finds a different
/// version recorded looks at every Bash tool_use again, so rows the old
/// rules missed are picked up without a manual `--rescan`.
pub const COMMIT_EXTRACTOR_VERSION: u32 = 1;

/// `_tokenscale_meta` key prefix for [`CommitExtractionProgress`]; the
/// source kind is appended.
const PROGRESS_KEY_PREFIX: &str = "commit_extraction_progress:";

/// How far commit extraction has read, per source. Stored as JSON in
/// `_tokenscale_meta`, written in the same transaction as the rows it
/// accounts for, so a crash between the two cannot lose commits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, serde::Deserialize)]
struct CommitExtractionProgress {
    extractor_version: u32,
    /// Every `tool_uses` row with `id` at or below this has been read.
    tool_uses_through_id: i64,
    /// Every `tool_results` row with `id` at or below this has been read.
    tool_results_through_id: i64,
}

fn progress_key(source: &str) -> String {
    format!("{PROGRESS_KEY_PREFIX}{source}")
}

async fn read_progress(database: &Database, source: &str) -> Result<Option<CommitExtractionProgress>> {
    let stored: Option<String> =
        sqlx::query_scalar("SELECT value FROM _tokenscale_meta WHERE key = ?")
            .bind(progress_key(source))
            .fetch_optional(database.pool())
            .await?;
    // An unreadable value is treated as absent: the pass reads
    // everything again and rewrites it.
    Ok(stored.and_then(|value| serde_json::from_str(&value).ok()))
}

/// Forget how far commit extraction has read for `source`, so the next
/// pass looks at every Bash tool_use. `--rescan` and `--rebuild` call
/// this; so does [`delete_session_commits_for_source`].
pub async fn reset_commit_extraction_progress(database: &Database, source: &str) -> Result<()> {
    sqlx::query("DELETE FROM _tokenscale_meta WHERE key = ?")
        .bind(progress_key(source))
        .execute(database.pool())
        .await?;
    Ok(())
}

/// Insert a commit, or complete an existing row that has no SHA yet.
///
/// The update arm covers a command whose result was ingested in a later
/// scan than the command itself (a scan that ran while `git commit` was
/// still executing). Without it that row would keep `sha = NULL` until a
/// `--rebuild`. A row that already has a recovery source is never
/// rewritten.
const UPSERT_SESSION_COMMIT_SQL: &str = "
    INSERT INTO session_commits (
        source, tool_use_id, session_id, sha, cd_target_raw,
        project_resolved, recovery_source,
        output_head_truncated_by_command, is_amend, occurred_at
    ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
    ON CONFLICT (source, tool_use_id) DO UPDATE SET
        sha = excluded.sha,
        recovery_source = excluded.recovery_source,
        output_head_truncated_by_command = excluded.output_head_truncated_by_command
    WHERE session_commits.recovery_source = 'none'
      AND excluded.recovery_source <> 'none'
";

/// Row shape returned by the candidate SELECT inside
/// `process_session_commits`. Aliased so the sqlx tuple's complexity
/// stays out of the function signature (clippy's `type_complexity`
/// flags the inline form).
type BashToolUseWithResultRow = (
    String,            // tool_use_id
    String,            // parent_event_uuid
    String,            // tool_name (always 'Bash' due to WHERE)
    String,            // input_json
    DateTime<Utc>,     // occurred_at
    Option<String>,    // session_id
    Option<String>,    // project_id
    Option<String>,    // result_content
    Option<DateTime<Utc>>, // result_occurred_at
    Option<String>,    // result_parent_event_uuid
);

/// Bash tool_uses that arrived since the last pass, plus Bash tool_uses
/// whose result arrived since the last pass, each joined with its
/// result. Both arms are primary-key range scans, so a pass with
/// nothing new reads nothing. With both lower bounds at 0 this is every
/// Bash tool_use for the source.
const CANDIDATE_SQL: &str = "
    WITH candidates AS (
        SELECT tu.id
          FROM tool_uses tu
         WHERE tu.id > ? AND tu.id <= ?
           AND tu.source = ?
           AND tu.tool_name = 'Bash'
        UNION
        SELECT tu.id
          FROM tool_results tr
          JOIN tool_uses tu
            ON tu.source = tr.source AND tu.tool_use_id = tr.tool_use_id
         WHERE tr.id > ? AND tr.id <= ?
           AND tr.source = ?
           AND tu.tool_name = 'Bash'
    )
    SELECT
        tu.tool_use_id,
        tu.parent_event_uuid,
        tu.tool_name,
        tu.input_json,
        tu.occurred_at,
        tu.session_id,
        tu.project_id,
        tr.content,
        tr.occurred_at,
        tr.parent_event_uuid
      FROM candidates c
      JOIN tool_uses tu ON tu.id = c.id
 LEFT JOIN tool_results tr
        ON tr.source = tu.source AND tr.tool_use_id = tu.tool_use_id
     ORDER BY tu.id
";

/// Extract commits from the Bash tool_uses that are new since the last
/// pass and write them to `session_commits`.
///
/// Until v0.1.29 this read every Bash tool_use in the database on every
/// scan (93,000 rows and most of an 8 second scan on the maintainer's
/// database, once a minute under `serve`; Issue #15). It now keeps a
/// high-water mark per source and reads only rows above it. A scan that
/// ingested nothing costs two `MAX(id)` lookups.
///
/// The pass reads everything when there is no mark, when the mark was
/// written by different extraction rules ([`COMMIT_EXTRACTOR_VERSION`]),
/// or when the mark is above the table's highest id (the tables were
/// emptied without resetting it).
///
/// Order of work: read candidates, extract, resolve directories with
/// `git` (each probe time-limited, on the blocking pool), and only then
/// open the write transaction. No subprocess runs while the write lock
/// is held (Issue #16: the old shape held it across the probes, and a
/// probe that never returned locked every other writer out).
pub async fn process_session_commits(
    database: &Database,
    source: &str,
) -> Result<SessionCommitInsertSummary> {
    let mut summary = SessionCommitInsertSummary::default();

    // Upper bounds first. Rows inserted after this point get higher
    // ids and belong to the next pass.
    let (tool_uses_max, tool_results_max): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT COALESCE(MAX(id), 0) FROM tool_uses),
                (SELECT COALESCE(MAX(id), 0) FROM tool_results)",
    )
    .fetch_one(database.pool())
    .await?;

    let stored = read_progress(database, source).await?;
    let resume_from = stored.filter(|progress| {
        progress.extractor_version == COMMIT_EXTRACTOR_VERSION
            && progress.tool_uses_through_id <= tool_uses_max
            && progress.tool_results_through_id <= tool_results_max
    });
    summary.full_pass = resume_from.is_none();
    let from = resume_from.unwrap_or_default();
    let through = CommitExtractionProgress {
        extractor_version: COMMIT_EXTRACTOR_VERSION,
        tool_uses_through_id: tool_uses_max,
        tool_results_through_id: tool_results_max,
    };
    if resume_from == Some(through) {
        // Nothing new in either table.
        return Ok(summary);
    }

    let rows: Vec<BashToolUseWithResultRow> = sqlx::query_as(CANDIDATE_SQL)
        .bind(from.tool_uses_through_id)
        .bind(through.tool_uses_through_id)
        .bind(source)
        .bind(from.tool_results_through_id)
        .bind(through.tool_results_through_id)
        .bind(source)
        .fetch_all(database.pool())
        .await?;
    summary.bash_tool_uses_scanned = rows.len();

    // Extraction and directory resolution are CPU work plus `git`
    // subprocesses: off the async runtime, and before any write lock.
    let source_owned = source.to_owned();
    let (commits, filtered_out) =
        tokio::task::spawn_blocking(move || extract_commits(&source_owned, rows))
            .await
            .map_err(|join_error| {
                crate::error::StoreError::Io(std::io::Error::other(format!(
                    "commit extraction task failed: {join_error}"
                )))
            })?;
    summary.bash_tool_uses_filtered_out = filtered_out;

    let mut transaction = database.begin_write().await?;
    for commit in &commits {
        let existing: Option<String> = sqlx::query_scalar(
            "SELECT recovery_source FROM session_commits WHERE source = ? AND tool_use_id = ?",
        )
        .bind(&commit.source)
        .bind(&commit.tool_use_id)
        .fetch_optional(&mut *transaction)
        .await?;
        let result = sqlx::query(UPSERT_SESSION_COMMIT_SQL)
            .bind(&commit.source)
            .bind(&commit.tool_use_id)
            .bind(&commit.session_id)
            .bind(commit.sha.as_deref())
            .bind(commit.cd_target_raw.as_deref())
            .bind(&commit.project_resolved)
            .bind(commit.recovery_source.as_str())
            .bind(i64::from(commit.output_head_truncated_by_command))
            .bind(i64::from(commit.is_amend))
            .bind(commit.occurred_at)
            .execute(&mut *transaction)
            .await?;
        match (existing.is_some(), result.rows_affected() > 0) {
            (false, _) => summary.session_commits_inserted += 1,
            (true, true) => summary.session_commits_completed += 1,
            (true, false) => summary.session_commits_duplicates += 1,
        }
    }
    sqlx::query(
        "INSERT INTO _tokenscale_meta (key, value, updated_at) VALUES (?, ?, ?)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
    )
    .bind(progress_key(source))
    .bind(serde_json::to_string(&through).unwrap_or_default())
    .bind(Utc::now().to_rfc3339())
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await?;

    debug!(?summary, "process_session_commits committed");
    Ok(summary)
}

/// Turn candidate rows into commits. Blocking: resolves each distinct
/// directory with a `git` subprocess, once per directory per pass.
/// Returns the commits and the number of rows that were not commits.
fn extract_commits(
    source: &str,
    rows: Vec<BashToolUseWithResultRow>,
) -> (Vec<tokenscale_core::SessionCommit>, usize) {
    let mut resolve_cache: HashMap<String, String> = HashMap::new();
    let mut commits = Vec::new();
    let mut filtered_out = 0;

    for (
        tool_use_id, parent_event_uuid, tool_name, input_json, occurred_at,
        session_id, project_id, result_content, result_occurred_at, result_parent_event_uuid,
    ) in rows
    {
        let tu = ToolUse {
            tool_use_id,
            parent_event_uuid,
            request_id: None,
            source: source.to_owned(),
            tool_name,
            input_json,
            occurred_at,
            session_id: session_id.clone(),
            project_id: project_id.clone(),
        };
        let tr = result_content.map(|c| ToolResult {
            tool_use_id: tu.tool_use_id.clone(),
            parent_event_uuid: result_parent_event_uuid.unwrap_or_default(),
            source: source.to_owned(),
            content: c,
            occurred_at: result_occurred_at.unwrap_or(occurred_at),
            session_id: session_id.clone(),
        });

        // Extract first with a placeholder project, so `git` runs only
        // for rows that are commits (a few percent of Bash calls), not
        // for every Bash call.
        let Some(mut commit) = extract_session_commit(&tu, tr.as_ref(), String::new()) else {
            filtered_out += 1;
            continue;
        };

        // Resolve the project. Per D4: prefer cd target when present,
        // fall back to project_id. The schema requires project_resolved
        // NOT NULL; with neither, use a placeholder.
        let raw_cwd_for_resolution = commit
            .cd_target_raw
            .as_deref()
            .or(project_id.as_deref())
            .unwrap_or("");
        commit.project_resolved = if raw_cwd_for_resolution.is_empty() {
            "<unresolved>".to_owned()
        } else if let Some(cached) = resolve_cache.get(raw_cwd_for_resolution) {
            cached.clone()
        } else {
            let resolved = resolve_to_git_toplevel(raw_cwd_for_resolution);
            resolve_cache.insert(raw_cwd_for_resolution.to_owned(), resolved.clone());
            resolved
        };
        commits.push(commit);
    }
    (commits, filtered_out)
}

/// One captured commit returned by `list_session_commits`. Mirrors
/// `SessionCommit` but adds the API-facing JSON shape (snake_case
/// fields; the SHA resolution boolean is filled in by the handler at
/// query time, not by this primitive).
#[derive(Debug, Clone, Serialize)]
pub struct SessionCommitRow {
    pub tool_use_id: String,
    pub session_id: String,
    pub sha: Option<String>,
    pub cd_target_raw: Option<String>,
    pub project_resolved: String,
    pub recovery_source: String,
    pub output_head_truncated_by_command: bool,
    pub is_amend: bool,
    pub occurred_at: DateTime<Utc>,
}

/// Row shape returned by the `list_session_commits` SELECT. Same
/// type-alias treatment as `BashToolUseWithResultRow`.
type SessionCommitDbRow = (
    String,                // tool_use_id
    String,                // session_id
    Option<String>,        // sha
    Option<String>,        // cd_target_raw
    String,                // project_resolved
    String,                // recovery_source
    i64,                   // output_head_truncated_by_command
    i64,                   // is_amend
    DateTime<Utc>,         // occurred_at
);

/// Phase 2 query primitive: list every session_commit for a session,
/// ordered by occurred_at ascending. /tmp testing commits are filtered
/// by default per D4a; pass `include_testing = true` to surface them.
pub async fn list_session_commits(
    database: &Database,
    session_id: &str,
    include_testing: bool,
) -> Result<Vec<SessionCommitRow>> {
    let raw: Vec<SessionCommitDbRow> = sqlx::query_as(
        "SELECT
             tool_use_id,
             session_id,
             sha,
             cd_target_raw,
             project_resolved,
             recovery_source,
             output_head_truncated_by_command,
             is_amend,
             occurred_at
           FROM session_commits
          WHERE session_id = ?
          ORDER BY occurred_at ASC",
    )
    .bind(session_id)
    .fetch_all(database.pool())
    .await?;

    let rows: Vec<SessionCommitRow> = raw
        .into_iter()
        .filter(|(_, _, _, _, project_resolved, _, _, _, _)| {
            include_testing || !is_testing_project(project_resolved)
        })
        .map(|(tool_use_id, session_id, sha, cd_target_raw, project_resolved,
               recovery_source, output_head_truncated, is_amend, occurred_at)| {
            SessionCommitRow {
                tool_use_id,
                session_id,
                sha,
                cd_target_raw,
                project_resolved,
                recovery_source,
                output_head_truncated_by_command: output_head_truncated != 0,
                is_amend: is_amend != 0,
                occurred_at,
            }
        })
        .collect();

    Ok(rows)
}

/// Delete every session_commit for a source. Used by `--rebuild` per
/// Issue #6's wipe-set extension. The companion deletes for
/// `tool_uses`, `tool_results`, and `file_snapshots` live in
/// `tool_data.rs`. The CLI groups all four deletes under a single
/// destructive WARN log.
pub async fn delete_session_commits_for_source(database: &Database, source: &str) -> Result<u64> {
    let result = sqlx::query("DELETE FROM session_commits WHERE source = ?")
        .bind(source)
        .execute(database.pool())
        .await?;
    // The rows are gone, so the next pass must read everything again.
    reset_commit_extraction_progress(database, source).await?;
    Ok(result.rows_affected())
}

/// Helper used by the impact-aggregation regression test (§9 smoke
/// gate item). Confirms session_commits never leak into cost or
/// environmental aggregation by counting only what's in the table.
pub async fn count_session_commits(database: &Database, source: &str) -> Result<usize> {
    let row: (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM session_commits WHERE source = ?")
            .bind(source)
            .fetch_one(database.pool())
            .await?;
    Ok(usize::try_from(row.0).unwrap_or(0))
}

/// Resolve the recovery_source TEXT back to the enum. Convenience
/// for handlers / consumers that want the typed value.
#[must_use]
pub fn parse_recovery_source(value: &str) -> RecoverySource {
    RecoverySource::from_db_str(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tool_data::insert_tool_data;
    use chrono::TimeZone;
    use tokenscale_core::{ToolResult, ToolUse};

    fn sample_tool_use(command: &str, tool_use_id: &str, session_id: &str) -> ToolUse {
        ToolUse {
            tool_use_id: tool_use_id.to_owned(),
            parent_event_uuid: "parent-uuid".to_owned(),
            request_id: None,
            source: "claude_code".to_owned(),
            tool_name: "Bash".to_owned(),
            input_json: serde_json::json!({ "command": command }).to_string(),
            occurred_at: Utc.with_ymd_and_hms(2026, 5, 26, 0, 0, 0).unwrap(),
            session_id: Some(session_id.to_owned()),
            // Use a non-tmp project_id so the /tmp filter doesn't drop
            // these in default tests.
            project_id: Some("/home/dev/sample-repo".to_owned()),
        }
    }

    fn sample_tool_result(tool_use_id: &str, content: &str, session_id: &str) -> ToolResult {
        ToolResult {
            tool_use_id: tool_use_id.to_owned(),
            parent_event_uuid: "user-uuid".to_owned(),
            source: "claude_code".to_owned(),
            content: content.to_owned(),
            occurred_at: Utc.with_ymd_and_hms(2026, 5, 26, 0, 0, 1).unwrap(),
            session_id: Some(session_id.to_owned()),
        }
    }

    #[tokio::test]
    async fn process_session_commits_inserts_extracted_rows() -> Result<()> {
        let db = Database::open_in_memory_for_tests().await?;

        // Three Bash tool_uses: one real commit, one non-commit Bash, one meta-mention.
        let real = sample_tool_use(
            r#"git commit -m "msg""#,
            "toolu_real",
            "sess-A",
        );
        let non_commit = sample_tool_use("git status", "toolu_noncommit", "sess-A");
        let meta = sample_tool_use("grep 'git commit' file.txt", "toolu_meta", "sess-A");

        let real_result = sample_tool_result("toolu_real", "[main abc1234] subject", "sess-A");
        let non_commit_result = sample_tool_result("toolu_noncommit", "on branch main", "sess-A");
        let meta_result = sample_tool_result("toolu_meta", "no matches", "sess-A");

        insert_tool_data(
            &db,
            &[real, non_commit, meta],
            &[real_result, non_commit_result, meta_result],
            &[],
        )
        .await?;

        let summary = process_session_commits(&db, "claude_code").await?;
        assert_eq!(summary.bash_tool_uses_scanned, 3);
        assert_eq!(summary.bash_tool_uses_filtered_out, 2,
            "non-commit + meta-mention must both fail the shlex filter");
        assert_eq!(summary.session_commits_inserted, 1);

        Ok(())
    }

    #[tokio::test]
    async fn process_session_commits_is_idempotent_on_rescan() -> Result<()> {
        let db = Database::open_in_memory_for_tests().await?;
        let tu = sample_tool_use(r#"git commit -m "msg""#, "toolu_a", "sess-A");
        let tr = sample_tool_result("toolu_a", "[main abc1234] subj", "sess-A");
        insert_tool_data(&db, &[tu], &[tr], &[]).await?;

        let first = process_session_commits(&db, "claude_code").await?;
        assert_eq!(first.session_commits_inserted, 1);
        assert_eq!(first.session_commits_duplicates, 0);

        // A rescan resets the high-water mark, so the pass reads every
        // Bash tool_use again, as every pass did before v0.1.29.
        reset_commit_extraction_progress(&db, "claude_code").await?;
        let second = process_session_commits(&db, "claude_code").await?;
        assert!(second.full_pass);
        assert_eq!(second.session_commits_inserted, 0,
            "rescan must not re-insert");
        assert_eq!(second.session_commits_duplicates, 1);

        assert_eq!(count_session_commits(&db, "claude_code").await?, 1);
        Ok(())
    }

    #[tokio::test]
    async fn second_pass_reads_only_what_arrived_since_the_first() -> Result<()> {
        let db = Database::open_in_memory_for_tests().await?;
        insert_tool_data(
            &db,
            &[
                sample_tool_use(r#"git commit -m "one""#, "toolu_1", "sess-A"),
                sample_tool_use("git status", "toolu_2", "sess-A"),
            ],
            &[sample_tool_result("toolu_1", "[main abc1234] one", "sess-A")],
            &[],
        )
        .await?;

        let first = process_session_commits(&db, "claude_code").await?;
        assert!(first.full_pass, "no mark yet, so the first pass reads everything");
        assert_eq!(first.bash_tool_uses_scanned, 2);
        assert_eq!(first.session_commits_inserted, 1);

        // Nothing new: no rows read at all.
        let idle = process_session_commits(&db, "claude_code").await?;
        assert!(!idle.full_pass);
        assert_eq!(idle.bash_tool_uses_scanned, 0);
        assert_eq!(idle.session_commits_inserted, 0);

        insert_tool_data(
            &db,
            &[sample_tool_use(r#"git commit -m "two""#, "toolu_3", "sess-A")],
            &[sample_tool_result("toolu_3", "[main def5678] two", "sess-A")],
            &[],
        )
        .await?;
        let second = process_session_commits(&db, "claude_code").await?;
        assert!(!second.full_pass);
        assert_eq!(second.bash_tool_uses_scanned, 1, "only the new tool_use is read");
        assert_eq!(second.session_commits_inserted, 1);
        assert_eq!(count_session_commits(&db, "claude_code").await?, 2);
        Ok(())
    }

    #[tokio::test]
    async fn a_result_that_arrives_in_a_later_scan_completes_the_commit() -> Result<()> {
        let db = Database::open_in_memory_for_tests().await?;
        // Scan 1 ran while `git commit` was still executing: the
        // command is there, its result is not.
        insert_tool_data(
            &db,
            &[sample_tool_use(r#"git commit -m "late""#, "toolu_late", "sess-A")],
            &[],
            &[],
        )
        .await?;
        let first = process_session_commits(&db, "claude_code").await?;
        assert_eq!(first.session_commits_inserted, 1);
        let rows = list_session_commits(&db, "sess-A", true).await?;
        assert_eq!(rows[0].sha, None);
        assert_eq!(rows[0].recovery_source, "none");

        // Scan 2 ingests the result.
        insert_tool_data(
            &db,
            &[],
            &[sample_tool_result("toolu_late", "[main abc1234] late", "sess-A")],
            &[],
        )
        .await?;
        let second = process_session_commits(&db, "claude_code").await?;
        assert_eq!(second.bash_tool_uses_scanned, 1, "the new result brings its command back in");
        assert_eq!(second.session_commits_inserted, 0);
        assert_eq!(second.session_commits_completed, 1);
        let rows = list_session_commits(&db, "sess-A", true).await?;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].sha.as_deref(), Some("abc1234"));
        assert_eq!(rows[0].recovery_source, "primary");
        Ok(())
    }

    #[tokio::test]
    async fn a_commit_that_already_has_a_sha_is_never_rewritten() -> Result<()> {
        let db = Database::open_in_memory_for_tests().await?;
        insert_tool_data(
            &db,
            &[sample_tool_use(r#"git commit -m "x""#, "toolu_x", "sess-A")],
            &[sample_tool_result("toolu_x", "[main abc1234] x", "sess-A")],
            &[],
        )
        .await?;
        process_session_commits(&db, "claude_code").await?;
        sqlx::query("UPDATE session_commits SET sha = 'pinned00'")
            .execute(db.pool())
            .await?;

        reset_commit_extraction_progress(&db, "claude_code").await?;
        let again = process_session_commits(&db, "claude_code").await?;
        assert!(again.full_pass);
        assert_eq!(again.session_commits_duplicates, 1);
        assert_eq!(again.session_commits_completed, 0);
        let rows = list_session_commits(&db, "sess-A", true).await?;
        assert_eq!(rows[0].sha.as_deref(), Some("pinned00"));
        Ok(())
    }

    #[tokio::test]
    async fn full_pass_when_the_mark_is_missing_stale_or_from_other_rules() -> Result<()> {
        let db = Database::open_in_memory_for_tests().await?;
        insert_tool_data(
            &db,
            &[sample_tool_use(r#"git commit -m "x""#, "toolu_x", "sess-A")],
            &[sample_tool_result("toolu_x", "[main abc1234] x", "sess-A")],
            &[],
        )
        .await?;
        process_session_commits(&db, "claude_code").await?;

        // Written by a binary with different extraction rules.
        let other_rules = CommitExtractionProgress {
            extractor_version: COMMIT_EXTRACTOR_VERSION + 1,
            tool_uses_through_id: 1,
            tool_results_through_id: 1,
        };
        sqlx::query("UPDATE _tokenscale_meta SET value = ? WHERE key = ?")
            .bind(serde_json::to_string(&other_rules).unwrap())
            .bind(progress_key("claude_code"))
            .execute(db.pool())
            .await?;
        assert!(process_session_commits(&db, "claude_code").await?.full_pass);

        // Above the table's highest id: the tables were emptied.
        let too_high = CommitExtractionProgress {
            extractor_version: COMMIT_EXTRACTOR_VERSION,
            tool_uses_through_id: 999,
            tool_results_through_id: 999,
        };
        sqlx::query("UPDATE _tokenscale_meta SET value = ? WHERE key = ?")
            .bind(serde_json::to_string(&too_high).unwrap())
            .bind(progress_key("claude_code"))
            .execute(db.pool())
            .await?;
        assert!(process_session_commits(&db, "claude_code").await?.full_pass);

        // Unreadable.
        sqlx::query("UPDATE _tokenscale_meta SET value = 'not json' WHERE key = ?")
            .bind(progress_key("claude_code"))
            .execute(db.pool())
            .await?;
        assert!(process_session_commits(&db, "claude_code").await?.full_pass);

        // Deleting the commits resets the mark, and the next pass
        // restores them.
        delete_session_commits_for_source(&db, "claude_code").await?;
        let rebuilt = process_session_commits(&db, "claude_code").await?;
        assert!(rebuilt.full_pass);
        assert_eq!(rebuilt.session_commits_inserted, 1);
        Ok(())
    }

    #[tokio::test]
    async fn incremental_passes_end_in_the_same_rows_as_one_full_pass() -> Result<()> {
        let batches: Vec<(Vec<ToolUse>, Vec<ToolResult>)> = vec![
            (
                vec![
                    sample_tool_use(r#"git commit -m "a""#, "toolu_a", "sess-A"),
                    sample_tool_use("ls", "toolu_ls", "sess-A"),
                    sample_tool_use(r#"git commit -m "b""#, "toolu_b", "sess-A"),
                ],
                vec![sample_tool_result("toolu_a", "[main aaa1111] a", "sess-A")],
            ),
            (
                vec![sample_tool_use(r#"git commit -m "c""#, "toolu_c", "sess-A")],
                vec![
                    sample_tool_result("toolu_b", "[main bbb2222] b", "sess-A"),
                    sample_tool_result("toolu_c", "nothing to commit", "sess-A"),
                ],
            ),
        ];

        let incremental = Database::open_in_memory_for_tests().await?;
        let at_once = Database::open_in_memory_for_tests().await?;
        for (uses, results) in &batches {
            insert_tool_data(&incremental, uses, results, &[]).await?;
            process_session_commits(&incremental, "claude_code").await?;
            insert_tool_data(&at_once, uses, results, &[]).await?;
        }
        process_session_commits(&at_once, "claude_code").await?;

        let key = |rows: Vec<SessionCommitRow>| -> Vec<(String, Option<String>, String)> {
            let mut keyed: Vec<_> = rows
                .into_iter()
                .map(|row| (row.tool_use_id, row.sha, row.recovery_source))
                .collect();
            keyed.sort();
            keyed
        };
        let left = key(list_session_commits(&incremental, "sess-A", true).await?);
        let right = key(list_session_commits(&at_once, "sess-A", true).await?);
        assert_eq!(left, right);
        assert_eq!(left.len(), 3);
        Ok(())
    }

    #[tokio::test]
    async fn list_session_commits_filters_tmp_by_default() -> Result<()> {
        let db = Database::open_in_memory_for_tests().await?;

        // A real commit in a real project + a /tmp testing exercise.
        let real = ToolUse {
            project_id: Some("/home/dev/real-repo".to_owned()),
            ..sample_tool_use(r#"git commit -m "msg""#, "toolu_real", "sess-B")
        };
        let tmp = ToolUse {
            project_id: Some("/tmp/wt-test".to_owned()),
            ..sample_tool_use(
                r#"cd /tmp/wt-test && git commit -m "wt""#,
                "toolu_tmp",
                "sess-B",
            )
        };
        let real_r = sample_tool_result("toolu_real", "[main abc1234] s", "sess-B");
        let tmp_r = sample_tool_result("toolu_tmp", "[main def5678] t", "sess-B");
        insert_tool_data(&db, &[real, tmp], &[real_r, tmp_r], &[]).await?;
        process_session_commits(&db, "claude_code").await?;

        // include_testing=false: only the real commit.
        let default_view = list_session_commits(&db, "sess-B", false).await?;
        assert_eq!(default_view.len(), 1,
            "/tmp commits filtered by default per D4a");
        assert_eq!(default_view[0].tool_use_id, "toolu_real");

        // include_testing=true: both surface.
        let full_view = list_session_commits(&db, "sess-B", true).await?;
        assert_eq!(full_view.len(), 2);

        Ok(())
    }

    #[tokio::test]
    async fn delete_session_commits_for_source_only_touches_target_source() -> Result<()> {
        let db = Database::open_in_memory_for_tests().await?;
        let tu = sample_tool_use(r#"git commit -m "msg""#, "toolu_x", "sess-C");
        let tr = sample_tool_result("toolu_x", "[main abc1234] subj", "sess-C");
        insert_tool_data(&db, &[tu], &[tr], &[]).await?;
        process_session_commits(&db, "claude_code").await?;
        assert_eq!(count_session_commits(&db, "claude_code").await?, 1);

        let deleted = delete_session_commits_for_source(&db, "claude_code").await?;
        assert_eq!(deleted, 1);
        assert_eq!(count_session_commits(&db, "claude_code").await?, 0);

        // Different source: no-op.
        let deleted = delete_session_commits_for_source(&db, "admin_api").await?;
        assert_eq!(deleted, 0);
        Ok(())
    }

    #[tokio::test]
    async fn process_session_commits_captures_orphan_with_none_recovery() -> Result<()> {
        let db = Database::open_in_memory_for_tests().await?;
        // Bash tool_use with no matching tool_result — orphan.
        let tu = sample_tool_use(r#"git commit -m "msg""#, "toolu_orph", "sess-O");
        insert_tool_data(&db, &[tu], &[], &[]).await?;
        process_session_commits(&db, "claude_code").await?;

        let rows = list_session_commits(&db, "sess-O", false).await?;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].sha, None);
        assert_eq!(rows[0].recovery_source, "none");
        Ok(())
    }

    // ----------------------------------------------------------------
    // §9 release gate: aggregation regression. session_commits must
    // NOT leak into events cost/impact aggregation. Same window,
    // same SQL, same numbers, before and after session_commits exists.
    // Mirrors the v0.1.17 §7 test pattern for tool_data; defends the
    // separation between tool-attribution tables and the events
    // aggregation path.
    // ----------------------------------------------------------------
    #[tokio::test]
    #[allow(clippy::too_many_lines)] // Cohesive: factor + pricing TOML + setup + assert in one place.
    async fn aggregate_impact_by_bucket_numbers_unchanged_by_session_commits_inserts() {
        use crate::aggregate_impact_by_bucket;
        use crate::impact_query::ImpactQueryFactors;
        use crate::queries::{Granularity, ALL_PROVIDERS};
        use crate::{insert_events, sync_environmental_factors, sync_pricing};
        use tokenscale_core::{EnvironmentalFactorsFile, Event, PricingFile};

        const PROD_TOML: &str = r#"
schema_version = 1
file_status = "production"
[providers.anthropic]
display_name = "Anthropic"
[providers.anthropic.models."claude-sonnet-4-6"]
display_name = "Claude Sonnet 4.6"
valid_from = "2026-01-01"
source_doc = "test"
wh_per_mtok_input = 0.5
wh_per_mtok_output = 2.0
wh_per_mtok_cache_read = 0.05
wh_per_mtok_cache_write_5m = 0.5
wh_per_mtok_cache_write_1h = 0.5
uncertainty_range_pct = 35
confidence = "secondary"
[[grid_factors."us-east-1"]]
display_name = "AWS US East"
valid_from = "2026-01-01"
source_accessed_at = "2026-01-01"
co2e_kg_per_kwh = 0.30
water_l_per_kwh = 0.20
pue = 1.15
egrid_subregion = "SRVC"
egrid_subregion_full_name = "SERC Virginia/Carolina"
"#;
        const PRICING_TOML: &str = r#"
schema_version = 1
file_status = "production"
[providers.anthropic]
display_name = "Anthropic"
[providers.anthropic.models."claude-sonnet-4-6"]
display_name = "Claude Sonnet 4.6"
valid_from = "2025-09-01"
input_usd_per_mtok = 3.00
output_usd_per_mtok = 15.00
cache_read_usd_per_mtok = 0.30
cache_write_5m_multiplier = 1.25
cache_write_1h_multiplier = 2.00
source_url = "x"
source_accessed_at = "2026-05-24"
"#;

        let db = Database::open_in_memory_for_tests().await.unwrap();
        sync_environmental_factors(
            &db,
            &EnvironmentalFactorsFile::parse(PROD_TOML).unwrap(),
        )
        .await
        .unwrap();
        sync_pricing(&db, &PricingFile::parse(PRICING_TOML).unwrap())
            .await
            .unwrap();

        let event = Event {
            source: "claude_code".to_owned(),
            occurred_at: chrono::Utc.with_ymd_and_hms(2026, 4, 21, 12, 0, 0).unwrap(),
            model: "claude-sonnet-4-6".to_owned(),
            input_tokens: 1_000_000,
            output_tokens: 100_000,
            cache_read_tokens: 0,
            cache_write_5m_tokens: 0,
            cache_write_1h_tokens: 0,
            request_id: Some("req-test".to_owned()),
            content_hash: None,
            session_id: Some("sess-test".to_owned()),
            project_id: Some("/repo".to_owned()),
            workspace_id: None,
            api_key_id: None,
            uuid: Some("uuid-test".to_owned()),
            parent_uuid: None,
            git_branch: None,
            raw: None,
            captures: tokenscale_core::EventCaptures::default(),
            usage: tokenscale_core::UsageExtras::default(),
        };
        insert_events(&db, std::slice::from_ref(&event)).await.unwrap();

        let factors = ImpactQueryFactors {
            region: "us-east-1",
            fallback_pue: 1.15,
            fallback_wue_l_per_kwh: Some(0.15),
        };
        let before = aggregate_impact_by_bucket(
            &db,
            "2026-04-01",
            "2026-04-30",
            ALL_PROVIDERS,
            &[],
            Granularity::Day,
            &factors,
        )
        .await
        .unwrap();

        // Insert tool_uses for the same session, then run
        // process_session_commits to populate session_commits.
        let tu = sample_tool_use(
            r#"git commit -m "msg""#,
            "toolu_agg_test",
            "sess-test",
        );
        let tr = sample_tool_result("toolu_agg_test", "[main abc1234] subj", "sess-test");
        insert_tool_data(&db, &[tu], &[tr], &[]).await.unwrap();
        process_session_commits(&db, "claude_code").await.unwrap();
        assert_eq!(
            count_session_commits(&db, "claude_code").await.unwrap(),
            1,
            "precondition: session_commits row should exist"
        );

        let after = aggregate_impact_by_bucket(
            &db,
            "2026-04-01",
            "2026-04-30",
            ALL_PROVIDERS,
            &[],
            Granularity::Day,
            &factors,
        )
        .await
        .unwrap();

        // Same row count, same numbers. If session_commits leak into
        // the events aggregation path, one of these asserts fires.
        assert_eq!(before.len(), after.len(), "row count must not change");
        assert_eq!(before.len(), 1);

        let b = &before[0];
        let a = &after[0];
        assert_eq!(b.input_tokens, a.input_tokens);
        assert_eq!(b.output_tokens, a.output_tokens);
        assert_eq!(b.cache_read_tokens, a.cache_read_tokens);
        assert_eq!(b.cache_write_5m_tokens, a.cache_write_5m_tokens);
        assert_eq!(b.cache_write_1h_tokens, a.cache_write_1h_tokens);
        assert!((b.energy_wh.unwrap() - a.energy_wh.unwrap()).abs() < 1e-9);
        assert!((b.facility_wh.unwrap() - a.facility_wh.unwrap()).abs() < 1e-9);
        assert_eq!(b.cost_usd_total, a.cost_usd_total);
        assert_eq!(b.events_count, a.events_count);
        assert_eq!(b.events_missing_pricing, a.events_missing_pricing);
    }
}
