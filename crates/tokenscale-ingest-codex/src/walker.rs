//! Find Codex session files under one or more roots.
//!
//! Codex lays them out as `<root>/YYYY/MM/DD/rollout-*.jsonl`. The walk
//! is recursive and keeps only files named `rollout-*.jsonl`; nothing
//! else under the root is opened. Symlinked directories are not
//! followed. A missing root is skipped quietly: Codex may not be
//! installed, or a mirror from another machine may not have arrived.

use std::path::{Path, PathBuf};
use std::time::SystemTime;
use tracing::{debug, warn};

use crate::error::Result;

/// One session file ready for ingest.
#[derive(Debug, Clone)]
pub struct RolloutFile {
    pub path: PathBuf,
    /// Modification time, nanoseconds since the unix epoch.
    pub mtime_ns: i64,
    /// Size in bytes. Compared with `mtime_ns` to skip unchanged files.
    pub len: i64,
}

/// Every `rollout-*.jsonl` file under the given roots, sorted by path.
pub async fn walk_codex_roots(roots: &[PathBuf]) -> Result<Vec<RolloutFile>> {
    let mut found = Vec::new();
    for root in roots {
        if !root.is_dir() {
            debug!(path = %root.display(), "codex root does not exist; skipping");
            continue;
        }
        walk_one(root, &mut found).await?;
    }
    found.sort_by(|a, b| a.path.cmp(&b.path));
    found.dedup_by(|a, b| a.path == b.path);
    Ok(found)
}

fn is_rollout(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext == "jsonl")
        && path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("rollout-"))
}

async fn walk_one(root: &Path, found: &mut Vec<RolloutFile>) -> Result<()> {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let mut entries = match tokio::fs::read_dir(&dir).await {
            Ok(entries) => entries,
            Err(error) => {
                warn!(path = %dir.display(), %error, "skipping unreadable codex directory");
                continue;
            }
        };
        while let Some(entry) = entries.next_entry().await? {
            let path = entry.path();
            let Ok(file_type) = entry.file_type().await else {
                continue;
            };
            if file_type.is_dir() {
                stack.push(path);
                continue;
            }
            if !file_type.is_file() || !is_rollout(&path) {
                continue;
            }
            let Ok(metadata) = entry.metadata().await else {
                continue;
            };
            let mtime_ns = metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
                .map_or(0, |duration| i64::try_from(duration.as_nanos()).unwrap_or(i64::MAX));
            found.push(RolloutFile {
                path,
                mtime_ns,
                len: i64::try_from(metadata.len()).unwrap_or(i64::MAX),
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    #[tokio::test]
    async fn finds_only_rollout_files_at_any_depth_and_skips_missing_roots() {
        let root = TempDir::new().unwrap();
        let day = root.path().join("2026").join("12").join("14");
        fs::create_dir_all(&day).unwrap();
        fs::write(day.join("rollout-a.jsonl"), b"{}\n").unwrap();
        fs::write(day.join("history.jsonl"), b"{}\n").unwrap();
        fs::write(day.join("rollout-b.txt"), b"{}\n").unwrap();
        fs::write(root.path().join("rollout-top.jsonl"), b"{}\n").unwrap();

        let files = walk_codex_roots(&[
            root.path().to_path_buf(),
            root.path().join("does-not-exist"),
        ])
        .await
        .unwrap();
        let names: Vec<_> = files
            .iter()
            .map(|file| file.path.file_name().unwrap().to_str().unwrap().to_owned())
            .collect();
        assert_eq!(names, vec!["rollout-a.jsonl", "rollout-top.jsonl"]);
    }
}
