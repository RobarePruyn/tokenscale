//! `_ingest_file_state` accessors — track last-seen `(mtime, len)` per
//! ingested file.
//!
//! The point of this table is making `tokenscale scan` cheap on re-run.
//! The ingest layer stat()s each candidate file, compares against the
//! stored tuple, and only opens the file if either field changed.
//!
//! Why `(mtime_ns, len)` instead of mtime alone: cloud-synced filesystems
//! (iCloud, Dropbox, OneDrive) sometimes preserve mtime across syncs but
//! mutate bytes — or vice versa. Comparing the size alongside mtime
//! catches both flavors of drift at the cost of one extra integer per
//! row.
//!
//! Since v0.1.35 a row also says which reader wrote it (D33). Each
//! ingester has a reader version, raised whenever it starts storing
//! something more from the same files, and a file is skipped only when
//! its row carries the stamp the current reader would write. An older
//! tokenscale still running after an upgrade cannot write that stamp,
//! so whatever it marks as read is read again.

use chrono::{DateTime, Utc};

use crate::error::Result;
use crate::Database;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileState {
    pub source: String,
    pub file_path: String,
    pub mtime_ns: i64,
    /// File size in bytes at last scan. Compared alongside `mtime_ns`
    /// for cloud-FS robustness — see module docs.
    pub len: i64,
    pub last_scanned_at: DateTime<Utc>,
    /// [`reader_stamp`] of the reader that marked the file. `None` on
    /// rows written before v0.1.35 or by an older binary since.
    pub reader_stamp: Option<String>,
}

/// What a reader of `reader_version` records for a file it read at
/// `(mtime_ns, len)`. The file's own state is part of the stamp so that
/// an older binary, which updates `mtime_ns` and `len` and leaves the
/// stamp alone, invalidates it.
#[must_use]
pub fn reader_stamp(reader_version: u32, mtime_ns: i64, len: i64) -> String {
    format!("{reader_version}:{mtime_ns}:{len}")
}

impl FileState {
    /// Whether the reader of `reader_version` has read the file as it
    /// now is, at `(mtime_ns, len)`. The only test a scan may use to
    /// skip a file.
    #[must_use]
    pub fn is_current(&self, reader_version: u32, mtime_ns: i64, len: i64) -> bool {
        self.mtime_ns == mtime_ns
            && self.len == len
            && self.reader_stamp.as_deref() == Some(reader_stamp(reader_version, mtime_ns, len).as_str())
    }
}

/// One `_ingest_file_state` row as selected.
type FileStateRow = (String, String, i64, i64, DateTime<Utc>, Option<String>);

/// Look up the stored state for a file, if any.
pub async fn get_file_state(
    database: &Database,
    source: &str,
    file_path: &str,
) -> Result<Option<FileState>> {
    let row: Option<FileStateRow> = sqlx::query_as(
        "SELECT source, file_path, mtime_ns, len, last_scanned_at, reader_stamp
           FROM _ingest_file_state
          WHERE source = ? AND file_path = ?",
    )
    .bind(source)
    .bind(file_path)
    .fetch_optional(database.pool())
    .await?;

    Ok(
        row.map(
            |(source, file_path, mtime_ns, len, last_scanned_at, reader_stamp)| FileState {
                source,
                file_path,
                mtime_ns,
                len,
                last_scanned_at,
                reader_stamp,
            },
        ),
    )
}

/// Record that the reader of `reader_version` scanned `file_path` at
/// `(mtime_ns, len)` just now. Insert or replace: re-scanning the same
/// file is the common case.
pub async fn upsert_file_state(
    database: &Database,
    source: &str,
    file_path: &str,
    mtime_ns: i64,
    len: i64,
    reader_version: u32,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO _ingest_file_state (source, file_path, mtime_ns, len, last_scanned_at, reader_stamp)
         VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT (source, file_path) DO UPDATE SET
            mtime_ns        = excluded.mtime_ns,
            len             = excluded.len,
            last_scanned_at = excluded.last_scanned_at,
            reader_stamp    = excluded.reader_stamp",
    )
    .bind(source)
    .bind(file_path)
    .bind(mtime_ns)
    .bind(len)
    .bind(Utc::now())
    .bind(reader_stamp(reader_version, mtime_ns, len))
    .execute(database.pool())
    .await?;
    Ok(())
}

/// Delete every `_ingest_file_state` row for a given source. Next scan
/// will treat every file as new (Layer 1 mtime+len skip is bypassed),
/// but Layer 2 dedup at the events table prevents double-inserts —
/// `--rescan` is therefore safe to run any time.
pub async fn clear_file_state_for_source(database: &Database, source: &str) -> Result<u64> {
    let result = sqlx::query("DELETE FROM _ingest_file_state WHERE source = ?")
        .bind(source)
        .execute(database.pool())
        .await?;
    Ok(result.rows_affected())
}

/// Most recent `last_scanned_at` across all files for a given source.
/// Drives the dashboard's "data freshness" indicator: if this is N
/// seconds ago, the user is looking at data at least that old.
/// Returns `None` when no files have been scanned yet.
pub async fn most_recent_scan_at(
    database: &Database,
    source: &str,
) -> Result<Option<DateTime<Utc>>> {
    let row: Option<(Option<DateTime<Utc>>,)> =
        sqlx::query_as("SELECT MAX(last_scanned_at) FROM _ingest_file_state WHERE source = ?")
            .bind(source)
            .fetch_optional(database.pool())
            .await?;
    Ok(row.and_then(|tuple| tuple.0))
}

/// Delete every event for a given source. Used by `--rebuild` to wipe
/// the slate before a full re-parse — only appropriate when the user
/// has actively decided that prior ingest output is wrong (parser bug,
/// schema migration). Pair with `clear_file_state_for_source` so the
/// subsequent scan re-parses every file.
pub async fn delete_events_for_source(database: &Database, source: &str) -> Result<u64> {
    let result = sqlx::query("DELETE FROM events WHERE source = ?")
        .bind(source)
        .execute(database.pool())
        .await?;
    Ok(result.rows_affected())
}
