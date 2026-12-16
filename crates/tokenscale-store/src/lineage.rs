//! `session_lineage` accessors (v0.1.33, D27 of
//! `docs/roadmap-openai-codex-source.md`).
//!
//! A forked thread records the thread it was forked from. The link is
//! for callers that cost a piece of work spanning a fork; no query rolls
//! a parent's events into a child's.

use crate::error::Result;
use crate::Database;

/// Record that `session_id` was forked from `parent_session_id`. A
/// thread has one parent, so a second call for the same thread changes
/// nothing. Returns true when a row was added.
pub async fn insert_session_lineage(
    database: &Database,
    source: &str,
    session_id: &str,
    parent_session_id: &str,
) -> Result<bool> {
    let result = sqlx::query(
        "INSERT OR IGNORE INTO session_lineage (source, session_id, parent_session_id)
         VALUES (?, ?, ?)",
    )
    .bind(source)
    .bind(session_id)
    .bind(parent_session_id)
    .execute(database.pool())
    .await?;
    Ok(result.rows_affected() > 0)
}

/// The parent of `session_id`, if it was forked.
pub async fn session_parent(
    database: &Database,
    source: &str,
    session_id: &str,
) -> Result<Option<String>> {
    let row: Option<(String,)> = sqlx::query_as(
        "SELECT parent_session_id FROM session_lineage WHERE source = ? AND session_id = ?",
    )
    .bind(source)
    .bind(session_id)
    .fetch_optional(database.pool())
    .await?;
    Ok(row.map(|(parent,)| parent))
}
