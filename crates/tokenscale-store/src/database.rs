//! SQLite connection pool — open, migrate, expose.
//!
//! `Database` owns the `SqlitePool`. Every other module in this crate borrows
//! the pool through `Database::pool()` to run queries. Putting the pool
//! behind a struct lets us evolve the open/migrate sequence (turning on
//! integrity checks, swapping journal modes, attaching read replicas later)
//! without rewriting call sites.

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::SqlitePool;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use tracing::{info, warn};

use crate::error::{Result, StoreError};

/// Workspace-relative path to the migrations directory. `sqlx::migrate!`
/// resolves it relative to `CARGO_MANIFEST_DIR`, so this is two levels up
/// from `crates/tokenscale-store/`.
const MIGRATIONS_PATH: &str = "../../migrations";

/// The migrations this binary ships, embedded at compile time.
static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("../../migrations");

/// Folder beside the database file that holds its backups.
const BACKUP_DIRECTORY: &str = "backups";

/// File name prefix of the backups tokenscale writes itself before a
/// migration. Pruning touches only files with this prefix, so a backup
/// a person made by hand is never removed.
const AUTO_BACKUP_PREFIX: &str = "auto-pre-";

/// How many automatic backups are kept.
const AUTO_BACKUPS_KEPT: usize = 2;

/// What a command may do when the database it opens is behind this
/// binary's schema (D35).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MigrationPolicy {
    /// Apply pending migrations. With `backup`, an existing database is
    /// first copied to `backups/auto-pre-<version>-<time>.db` beside it,
    /// and nothing is migrated if the copy fails. For the commands an
    /// operator runs or supervises: `serve`, `scan`, `init`, `migrate`.
    Apply { backup: bool },
    /// Refuse with [`StoreError::MigrationPending`] when an existing
    /// database needs a migration. For everything a session starts on
    /// its own (`mcp`, `budget`). A database that does not exist yet is
    /// still created: there is nothing to back up and nothing to break.
    RequireCurrent,
}

/// What opening the database did to it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OpenReport {
    /// Migrations applied by this open. All of them on a new database.
    pub migrations_applied: usize,
    /// The backup written before migrating, when one was.
    pub backup: Option<PathBuf>,
}

/// The handle every other crate uses to talk to the database.
#[derive(Clone, Debug)]
pub struct Database {
    pool: SqlitePool,
    open_report: OpenReport,
}

impl Database {
    /// Open (creating if necessary) the SQLite file at `database_file_path`,
    /// bring its schema current as `policy` allows, and return a connected
    /// handle.
    ///
    /// Configures the connection for the workload tokenscale actually has:
    ///
    /// - **WAL journal mode** — concurrent reads while ingest writes, with
    ///   a single writer at a time. Suits a local desktop tool with one
    ///   ingest process and several read queries from the dashboard.
    /// - **NORMAL synchronous** — fsync on transaction commit but not on
    ///   every page write. Loss window is one transaction on power-loss,
    ///   which is acceptable for usage telemetry.
    /// - **Foreign keys ON** — required for the events.source → sources.kind
    ///   reference to be enforced.
    pub async fn open(database_file_path: &Path, policy: MigrationPolicy) -> Result<Self> {
        if let Some(parent_directory) = database_file_path.parent() {
            tokio::fs::create_dir_all(parent_directory).await?;
        }

        let connect_options =
            SqliteConnectOptions::from_str(&format!("sqlite://{}", database_file_path.display()))?
                .create_if_missing(true)
                .journal_mode(SqliteJournalMode::Wal)
                .synchronous(SqliteSynchronous::Normal)
                .foreign_keys(true);

        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect_with(connect_options)
            .await?;

        info!(path = %database_file_path.display(), "opened SQLite database");

        let applied = applied_migrations(&pool).await?;
        let pending = pending_migrations(&applied);
        let mut open_report = OpenReport {
            migrations_applied: pending.len(),
            backup: None,
        };
        // A schema ahead of this binary is refused by `run_migrations`
        // below, whatever the policy; nothing is pending in that sense.
        let is_ahead = newest_unknown(&applied).is_some();
        if !is_ahead && !applied.is_empty() && !pending.is_empty() {
            match policy {
                MigrationPolicy::RequireCurrent => {
                    return Err(StoreError::MigrationPending {
                        pending: pending.len(),
                        first: pending[0],
                        binary_version: BINARY_VERSION,
                    });
                }
                MigrationPolicy::Apply { backup: true } => {
                    open_report.backup =
                        Some(backup_before_migrate(&pool, database_file_path).await?);
                }
                MigrationPolicy::Apply { backup: false } => {
                    warn!("migrating without a backup ([storage] backup_before_migrate = false)");
                }
            }
        }

        run_migrations(&pool).await?;
        if open_report.migrations_applied > 0 {
            info!(applied = open_report.migrations_applied, "migrations applied");
        }

        Ok(Self { pool, open_report })
    }

    /// What opening this database did: migrations applied, backup made.
    #[must_use]
    pub fn open_report(&self) -> &OpenReport {
        &self.open_report
    }

    /// The newest migration in the database that this binary does not
    /// know, if any: a newer tokenscale has migrated the file since this
    /// process opened it (D34). One small read; cheap enough to ask
    /// before every batch of writes.
    pub async fn newer_schema(&self) -> Result<Option<i64>> {
        Ok(newest_unknown(&applied_migrations(&self.pool).await?))
    }

    /// Fail with [`StoreError::SchemaNewerThanBinary`] when a newer
    /// tokenscale has migrated the database under this process. Every
    /// ingest path calls this before it writes, so a process left
    /// running across an upgrade stops writing rows shaped for an older
    /// schema (D34).
    pub async fn ensure_schema_known(&self) -> Result<()> {
        match self.newer_schema().await? {
            None => Ok(()),
            Some(migration) => Err(StoreError::SchemaNewerThanBinary {
                migration,
                migrated_by: read_migrated_by(&self.pool).await,
                binary_version: BINARY_VERSION,
            }),
        }
    }

    /// Open a fresh in-memory database with all migrations applied. For tests.
    #[doc(hidden)]
    pub async fn open_in_memory_for_tests() -> Result<Self> {
        let connect_options = SqliteConnectOptions::from_str("sqlite::memory:")?.foreign_keys(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(connect_options)
            .await?;
        run_migrations(&pool).await?;
        Ok(Self {
            pool,
            open_report: OpenReport::default(),
        })
    }

    #[must_use]
    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    /// Begin a transaction that will write.
    ///
    /// Issues `BEGIN IMMEDIATE`, which takes SQLite's write lock at
    /// once. A second writer then waits on the busy timeout (sqlx's
    /// default, 5 seconds) for its turn. With a plain deferred `BEGIN`,
    /// a transaction that reads and then writes fails outright with
    /// `SQLITE_BUSY` (code 5, "database is locked") when another
    /// connection commits between the read and the first write, and the
    /// busy timeout does not apply to that case (Issue #14). Every write
    /// transaction in this crate goes through here.
    ///
    /// Keep the transaction short and do no slow work inside it (no
    /// subprocesses, no file IO): other writers are waiting.
    pub async fn begin_write(&self) -> Result<sqlx::Transaction<'static, sqlx::Sqlite>> {
        Ok(self.pool.begin_with("BEGIN IMMEDIATE").await?)
    }

    /// Where the migrations live, relative to this crate's manifest. Exposed
    /// for tooling that wants to point `sqlx-cli` at the same directory.
    #[must_use]
    pub fn migrations_path() -> &'static str {
        MIGRATIONS_PATH
    }
}

/// This crate's version, which is the workspace version every tokenscale
/// crate shares. Recorded in `_tokenscale_meta` after each migration run.
pub const BINARY_VERSION: &str = env!("CARGO_PKG_VERSION");

/// `_tokenscale_meta` key holding the version that last ran migrations.
const META_LAST_MIGRATED_BY: &str = "last_migrated_by_version";

/// Run embedded migrations, then record this binary's version in
/// `_tokenscale_meta`. If the database already contains a migration this
/// binary does not know (it was migrated by a newer tokenscale), map
/// sqlx's `VersionMissing` to [`StoreError::SchemaNewerThanBinary`],
/// naming the recording version when one exists. sqlx validates applied
/// migrations before applying any new ones, so this path writes nothing.
async fn run_migrations(pool: &SqlitePool) -> Result<()> {
    match MIGRATOR.run(pool).await {
        Ok(()) => {
            record_migrated_by(pool).await?;
            Ok(())
        }
        Err(sqlx::migrate::MigrateError::VersionMissing(migration)) => {
            let migrated_by = read_migrated_by(pool).await;
            Err(StoreError::SchemaNewerThanBinary {
                migration,
                migrated_by,
                binary_version: BINARY_VERSION,
            })
        }
        Err(other) => Err(other.into()),
    }
}

/// Versions recorded in `_sqlx_migrations`, oldest first. Empty for a
/// database no tokenscale has migrated yet.
async fn applied_migrations(pool: &SqlitePool) -> Result<Vec<i64>> {
    let has_table: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = '_sqlx_migrations'",
    )
    .fetch_optional(pool)
    .await?;
    if has_table.is_none() {
        return Ok(Vec::new());
    }
    Ok(
        sqlx::query_scalar("SELECT version FROM _sqlx_migrations ORDER BY version")
            .fetch_all(pool)
            .await?,
    )
}

/// Versions this binary ships, oldest first.
fn known_migrations() -> Vec<i64> {
    let mut versions: Vec<i64> = MIGRATOR
        .iter()
        .filter(|migration| !migration.migration_type.is_down_migration())
        .map(|migration| migration.version)
        .collect();
    versions.sort_unstable();
    versions
}

/// Shipped migrations the database has not had yet, oldest first.
fn pending_migrations(applied: &[i64]) -> Vec<i64> {
    known_migrations()
        .into_iter()
        .filter(|version| !applied.contains(version))
        .collect()
}

/// The newest applied migration this binary does not ship.
fn newest_unknown(applied: &[i64]) -> Option<i64> {
    let known = known_migrations();
    applied
        .iter()
        .copied()
        .filter(|version| !known.contains(version))
        .max()
}

/// Copy the database to `backups/auto-pre-<version>-<time>.db` beside
/// it, then drop all but the newest [`AUTO_BACKUPS_KEPT`] automatic
/// backups. The copy is `VACUUM INTO`: one consistent, compacted file
/// with no `-wal` beside it, taken while other processes keep reading.
/// It is written under a `.partial` name and renamed when complete, so
/// a copy that ran out of disk is never mistaken for a backup.
async fn backup_before_migrate(pool: &SqlitePool, database_file_path: &Path) -> Result<PathBuf> {
    let directory = database_file_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(BACKUP_DIRECTORY);
    let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%SZ");
    let mut destination = directory.join(format!("{AUTO_BACKUP_PREFIX}{BINARY_VERSION}-{stamp}.db"));
    let mut attempt = 1;
    while destination.exists() {
        attempt += 1;
        destination =
            directory.join(format!("{AUTO_BACKUP_PREFIX}{BINARY_VERSION}-{stamp}-{attempt}.db"));
    }
    let partial = destination.with_extension("db.partial");
    let failed = |reason: String| StoreError::BackupFailed {
        path: destination.clone(),
        reason,
    };

    tokio::fs::create_dir_all(&directory)
        .await
        .map_err(|error| failed(error.to_string()))?;
    let _ = tokio::fs::remove_file(&partial).await;
    info!(path = %destination.display(), "writing a backup before migrating");
    let started = std::time::Instant::now();
    let copied = sqlx::query("VACUUM INTO ?")
        .bind(partial.to_string_lossy().into_owned())
        .execute(pool)
        .await;
    if let Err(error) = copied {
        let _ = tokio::fs::remove_file(&partial).await;
        return Err(failed(error.to_string()));
    }
    if let Err(error) = tokio::fs::rename(&partial, &destination).await {
        let _ = tokio::fs::remove_file(&partial).await;
        return Err(failed(error.to_string()));
    }
    info!(
        path = %destination.display(),
        seconds = started.elapsed().as_secs(),
        "backup written"
    );
    prune_auto_backups(&directory).await;
    Ok(destination)
}

/// Keep the newest automatic backups and remove the rest. Best effort:
/// a backup that cannot be listed or removed is left where it is.
async fn prune_auto_backups(directory: &Path) {
    let Ok(mut entries) = tokio::fs::read_dir(directory).await else {
        return;
    };
    let mut backups: Vec<(std::time::SystemTime, String, PathBuf)> = Vec::new();
    while let Ok(Some(entry)) = entries.next_entry().await {
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_database = Path::new(&name)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("db"));
        if !(name.starts_with(AUTO_BACKUP_PREFIX) && is_database) {
            continue;
        }
        let Ok(modified) = entry.metadata().await.and_then(|metadata| metadata.modified()) else {
            continue;
        };
        backups.push((modified, name, entry.path()));
    }
    backups.sort();
    let excess = backups.len().saturating_sub(AUTO_BACKUPS_KEPT);
    for (_, _, path) in backups.into_iter().take(excess) {
        match tokio::fs::remove_file(&path).await {
            Ok(()) => info!(path = %path.display(), "removed an older automatic backup"),
            Err(error) => warn!(path = %path.display(), %error, "could not remove an older automatic backup"),
        }
    }
}

/// Best-effort read of the last-migrating version. `None` when the meta
/// table does not exist yet (databases last migrated before v0.1.22) or
/// has no row.
async fn read_migrated_by(pool: &SqlitePool) -> Option<String> {
    sqlx::query_scalar::<_, String>("SELECT value FROM _tokenscale_meta WHERE key = ?")
        .bind(META_LAST_MIGRATED_BY)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
}

async fn record_migrated_by(pool: &SqlitePool) -> Result<()> {
    // Opening is the common case and usually changes nothing. Skipping
    // the write then means a read-mostly process (`tokenscale mcp`) can
    // open the database while another process holds the write lock.
    if read_migrated_by(pool).await.as_deref() == Some(BINARY_VERSION) {
        return Ok(());
    }
    sqlx::query(
        "INSERT INTO _tokenscale_meta (key, value, updated_at) VALUES (?, ?, ?)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
    )
    .bind(META_LAST_MIGRATED_BY)
    .bind(BINARY_VERSION)
    .bind(chrono::Utc::now().to_rfc3339())
    .execute(pool)
    .await?;
    Ok(())
}

#[cfg(test)]
mod schema_guard_tests {
    use super::*;

    /// A migration no build ships, as a newer tokenscale would leave.
    const FUTURE_MIGRATION: i64 = 99_991_231_000_001;
    /// The newest migration: the OpenAI API usage tables.
    const NEWEST_MIGRATION: i64 = 20_261_221_000_002;

    #[tokio::test]
    async fn fresh_database_records_the_migrating_version() {
        let database = Database::open_in_memory_for_tests().await.unwrap();
        let recorded = read_migrated_by(database.pool()).await;
        assert_eq!(recorded.as_deref(), Some(BINARY_VERSION));
    }

    #[tokio::test]
    async fn unknown_applied_migration_maps_to_schema_newer_than_binary() {
        let database = Database::open_in_memory_for_tests().await.unwrap();
        // Simulate a newer build having applied a migration this binary
        // does not ship, and having recorded itself as the migrator.
        sqlx::query(
            "INSERT INTO _sqlx_migrations (version, description, installed_on, success, checksum, execution_time)
             VALUES (99991231000001, 'from the future', CURRENT_TIMESTAMP, 1, X'00', 0)",
        )
        .execute(database.pool())
        .await
        .unwrap();
        sqlx::query("UPDATE _tokenscale_meta SET value = '9.9.9' WHERE key = ?")
            .bind(META_LAST_MIGRATED_BY)
            .execute(database.pool())
            .await
            .unwrap();

        let error = run_migrations(database.pool()).await.unwrap_err();
        match error {
            StoreError::SchemaNewerThanBinary {
                migration,
                migrated_by,
                binary_version,
            } => {
                assert_eq!(migration, 99991231000001);
                assert_eq!(migrated_by.as_deref(), Some("9.9.9"));
                assert_eq!(binary_version, BINARY_VERSION);
            }
            other => panic!("expected SchemaNewerThanBinary, got {other:?}"),
        }
        // The guard must not have touched the recorded version.
        assert_eq!(
            read_migrated_by(database.pool()).await.as_deref(),
            Some("9.9.9")
        );
    }

    /// D34. A process that opened the database before a newer tokenscale
    /// migrated it finds out on its next check.
    #[tokio::test]
    async fn a_running_process_sees_the_schema_pass_it() {
        let database = Database::open_in_memory_for_tests().await.unwrap();
        assert_eq!(database.newer_schema().await.unwrap(), None);
        database.ensure_schema_known().await.unwrap();

        sqlx::query(
            "INSERT INTO _sqlx_migrations (version, description, installed_on, success, checksum, execution_time)
             VALUES (99991231000001, 'from the future', CURRENT_TIMESTAMP, 1, X'00', 0)",
        )
        .execute(database.pool())
        .await
        .unwrap();

        assert_eq!(database.newer_schema().await.unwrap(), Some(FUTURE_MIGRATION));
        assert!(matches!(
            database.ensure_schema_known().await,
            Err(StoreError::SchemaNewerThanBinary { migration: FUTURE_MIGRATION, .. })
        ));
    }

    /// Put a migrated database file back to how the build before the
    /// newest migration left it: that migration (the OpenAI API usage
    /// tables and their `sources` row) undone and unrecorded.
    async fn make_one_migration_pending(path: &Path) {
        let database = Database::open(path, MigrationPolicy::Apply { backup: false })
            .await
            .unwrap();
        let newest = *known_migrations().last().unwrap();
        assert_eq!(newest, NEWEST_MIGRATION, "update this helper for the newest migration");
        for undo in [
            "DROP TABLE api_usage_buckets",
            "DROP TABLE api_cost_lines",
            "DELETE FROM sources WHERE kind = 'openai_api'",
        ] {
            sqlx::query(undo).execute(database.pool()).await.unwrap();
        }
        sqlx::query("DELETE FROM _sqlx_migrations WHERE version = ?")
            .bind(newest)
            .execute(database.pool())
            .await
            .unwrap();
        database.pool().close().await;
    }

    fn auto_backups(directory: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(directory.join(BACKUP_DIRECTORY))
            .map(|entries| {
                entries
                    .filter_map(std::result::Result::ok)
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }

    /// D35. A command that may not migrate leaves a pending migration
    /// alone and says what to run.
    #[tokio::test]
    async fn a_pending_migration_is_refused_under_require_current() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("tokenscale.db");
        make_one_migration_pending(&path).await;

        let error = Database::open(&path, MigrationPolicy::RequireCurrent)
            .await
            .unwrap_err();
        match &error {
            StoreError::MigrationPending { pending, first, .. } => {
                assert_eq!((*pending, *first), (1, NEWEST_MIGRATION));
            }
            other => panic!("expected MigrationPending, got {other:?}"),
        }
        assert!(error.to_string().contains("tokenscale migrate"));
        assert!(auto_backups(directory.path()).is_empty(), "no backup, nothing migrated");

        // Still pending afterwards: the refusal changed nothing.
        let migrated = Database::open(&path, MigrationPolicy::Apply { backup: false })
            .await
            .unwrap();
        assert_eq!(migrated.open_report().migrations_applied, 1);
        assert_eq!(migrated.open_report().backup, None);
    }

    /// D35. A database that does not exist yet is created by any command.
    #[tokio::test]
    async fn a_new_database_is_created_under_require_current() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("tokenscale.db");
        let database = Database::open(&path, MigrationPolicy::RequireCurrent)
            .await
            .unwrap();
        assert_eq!(
            database.open_report().migrations_applied,
            known_migrations().len()
        );
        assert!(auto_backups(directory.path()).is_empty(), "nothing to back up");
        database.pool().close().await;

        // And an up-to-date one opens with nothing to do.
        let again = Database::open(&path, MigrationPolicy::RequireCurrent)
            .await
            .unwrap();
        assert_eq!(again.open_report(), &OpenReport::default());
    }

    /// D35. A migrating command copies the database first, the copy is
    /// the schema from before, and only the two newest copies are kept.
    /// A backup made by hand is never pruned.
    #[tokio::test]
    async fn migrating_writes_a_backup_first_and_keeps_two() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("tokenscale.db");
        let backups = directory.path().join(BACKUP_DIRECTORY);
        std::fs::create_dir_all(&backups).unwrap();
        let by_hand = backups.join("tokenscale-pre-0.1.34-20261221.db");
        std::fs::write(&by_hand, b"made by hand").unwrap();

        let mut written = Vec::new();
        for _ in 0..3 {
            make_one_migration_pending(&path).await;
            let database = Database::open(&path, MigrationPolicy::Apply { backup: true })
                .await
                .unwrap();
            let report = database.open_report().clone();
            assert_eq!(report.migrations_applied, 1);
            let backup = report.backup.expect("a backup before migrating");
            assert!(backup.exists());
            written.push(backup);
            database.pool().close().await;
            // Distinct modification times for the pruning order.
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }

        // The copy holds the schema from before the migration.
        let newest = written.last().unwrap();
        let options = SqliteConnectOptions::from_str(&format!("sqlite://{}", newest.display()))
            .unwrap()
            .read_only(true);
        let pool = SqlitePoolOptions::new().connect_with(options).await.unwrap();
        assert_eq!(
            pending_migrations(&applied_migrations(&pool).await.unwrap()),
            vec![NEWEST_MIGRATION]
        );
        pool.close().await;

        assert!(!written[0].exists(), "the oldest automatic backup is pruned");
        assert!(written[1].exists() && written[2].exists());
        assert!(by_hand.exists(), "a backup made by hand is never pruned");
        let names = auto_backups(directory.path());
        assert_eq!(names.len(), 3, "two automatic and one by hand: {names:?}");
        assert!(!names.iter().any(|name| name.ends_with(".partial")));
    }

    /// D35. No backup, no migration.
    #[tokio::test]
    async fn a_failed_backup_stops_the_migration() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("tokenscale.db");
        make_one_migration_pending(&path).await;
        // A file where the backups folder should be.
        std::fs::write(directory.path().join(BACKUP_DIRECTORY), b"in the way").unwrap();

        let error = Database::open(&path, MigrationPolicy::Apply { backup: true })
            .await
            .unwrap_err();
        assert!(matches!(error, StoreError::BackupFailed { .. }), "{error:?}");

        let still_pending = Database::open(&path, MigrationPolicy::RequireCurrent).await;
        assert!(matches!(
            still_pending,
            Err(StoreError::MigrationPending { pending: 1, .. })
        ));
    }
}
