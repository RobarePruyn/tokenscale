//! Status line capture: subscription utilization as Claude Code reports it.
//!
//! Claude Code runs its configured status line command after each
//! assistant message and pipes it a JSON document on stdin. For claude.ai
//! subscribers that document carries `rate_limits`: a used percentage and
//! a reset time for the five-hour and seven-day windows. It is the only
//! machine-readable source of that state (see
//! `docs/roadmap-budget-connector.md` section 1.1), so `tokenscale
//! statusline` is the capture point.
//!
//! The command has to be fast and has to survive being killed: Claude
//! Code debounces updates at 300 ms and cancels an in-flight run when a
//! newer update arrives. It therefore never opens the database. It does
//! three small things:
//!
//! 1. Rewrites `sessions/<session_id>.json`, the latest full snapshot for
//!    that session, by write-then-rename.
//! 2. When a rate-limit value changed since that session's last
//!    snapshot, appends one line to this month's spool file with a
//!    single `write`, which is atomic for a line this size.
//! 3. Returns the text to show.
//!
//! `tokenscale scan` (and the `serve` auto-scan) later reads the spool
//! into `rate_limit_snapshots`. Being killed between steps costs at most
//! one duplicate spool line, which differs in `observed_at` and is
//! harmless.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use chrono::{DateTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokenscale_core::rate_limit::{
    SOURCE_STATUSLINE, SOURCE_USAGE_REPORT, WINDOW_FIVE_HOUR, WINDOW_SEVEN_DAY,
    WINDOW_SEVEN_DAY_MODEL, WINDOW_SPEND_LIMIT,
};
use tokenscale_core::RateLimitReading;
use tokenscale_store::{
    get_file_state, insert_rate_limit_readings, insert_usage_report_capture, upsert_file_state,
    Database,
};
use tracing::{debug, warn};

use crate::error::Result;
use crate::walker::system_time_to_unix_nanos;

/// `_ingest_file_state.source` value for spool files. Distinct from
/// `claude_code` so `scan --rescan` (which clears that source's file
/// state) leaves spool bookkeeping alone.
const SPOOL_SOURCE_KIND: &str = "claude_code_statusline";

/// Version of the spool reader for `_ingest_file_state` (D33).
const SPOOL_READER_VERSION: u32 = 1;

/// Spool line format version. Bump when a field changes meaning; the
/// reader skips lines with a version it does not know.
///
/// Version 2 (v0.1.30) adds `source`, `fresh_at`, `values_changed_at`,
/// scoped windows, and the kept usage report. A version 1 line or state
/// file still reads: it has no `fresh_at`, which is exactly what is
/// true of it (D13).
pub const SPOOL_FORMAT_VERSION: u32 = 2;

fn is_known_format(version: u32) -> bool {
    (1..=SPOOL_FORMAT_VERSION).contains(&version)
}

fn default_source() -> String {
    SOURCE_STATUSLINE.to_owned()
}

/// While a source keeps confirming an unchanged value, one spool line is
/// still written this often. Without it the database could not tell a
/// value that stood still from a stretch in which nothing was read, and
/// a rise during the unread stretch would be charged to whatever period
/// came after it.
const CONFIRMATION_INTERVAL_MINUTES: i64 = 30;

/// Per-session state files older than this are removed during ingest.
const SESSION_STATE_RETENTION_DAYS: u64 = 30;

/// One window as the status line reported it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowReading {
    pub window: String,
    pub used_pct: f64,
    /// Unix epoch seconds, as Claude Code sends it.
    #[serde(default)]
    pub resets_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit_usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub period: Option<String>,
    /// What a scoped window is scoped to (a model display name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    /// Claude Code marks the limit that binds. Usage report only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_active: Option<bool>,
    /// Claude Code's severity word. Usage report only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub severity: Option<String>,
}

/// One status line invocation, reduced to what tokenscale keeps. This is
/// both the spool line and the per-session state file. The usage report
/// collector writes the same shape under its own session id, so every
/// reader of the spool sees both sources the same way.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatuslineSnapshot {
    pub v: u32,
    /// When this was written. For the status line that is when it last
    /// redrew, which says nothing about how current the values are.
    pub observed_at: DateTime<Utc>,
    /// Where the readings came from: one of the `SOURCE_*` constants.
    #[serde(default = "default_source")]
    pub source: String,
    /// When the values were last known to be current (D13). Stamped by
    /// [`record_snapshot`], never by the parser. `None` is unknown.
    #[serde(default)]
    pub fresh_at: Option<DateTime<Utc>>,
    /// When a window value last differed from the snapshot before it.
    #[serde(default)]
    pub values_changed_at: Option<DateTime<Utc>>,
    /// When this session (or the collector) last wrote a spool line.
    /// Kept in the state file so the next run knows whether a
    /// confirmation line is due.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spooled_at: Option<DateTime<Utc>>,
    pub host: String,
    pub session_id: String,
    #[serde(default)]
    pub cc_version: Option<String>,
    #[serde(default)]
    pub model_id: Option<String>,
    #[serde(default)]
    pub model_name: Option<String>,
    #[serde(default)]
    pub project_dir: Option<String>,
    #[serde(default)]
    pub fast_mode: Option<bool>,
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default)]
    pub session_cost_usd: Option<f64>,
    #[serde(default)]
    pub session_duration_ms: Option<i64>,
    #[serde(default)]
    pub session_api_duration_ms: Option<i64>,
    #[serde(default)]
    pub windows: Vec<WindowReading>,
    /// Usage report only: whether the account has extra usage switched
    /// on, so that work past a limit may bill as metered spend.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra_usage_enabled: Option<bool>,
    /// Usage report only: the report as Claude Code printed it, kept so
    /// a change of format can be re-read later.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage_report: Option<Value>,
}

impl StatuslineSnapshot {
    /// Build a snapshot from the JSON Claude Code pipes to the status
    /// line. Every field is read by path with no schema, so a missing,
    /// null, or retyped field degrades to `None` instead of an error.
    /// Returns `None` only when the input is not a JSON object or has no
    /// `session_id` to key on.
    #[must_use]
    pub fn from_claude_code_json(input: &str, host: &str, now: DateTime<Utc>) -> Option<Self> {
        let document: Value = serde_json::from_str(input).ok()?;
        let string_at = |pointer: &str| {
            document
                .pointer(pointer)
                .and_then(Value::as_str)
                .map(str::to_owned)
        };
        let session_id = string_at("/session_id").filter(|id| !id.is_empty())?;

        // The documented windows first, in a fixed order, then any other
        // block that carries a percentage: a window this build has no
        // name for is kept under Claude Code's own key, not dropped.
        let known = [WINDOW_FIVE_HOUR, WINDOW_SEVEN_DAY, WINDOW_SPEND_LIMIT];
        let mut window_names: Vec<String> = known.iter().map(|name| (*name).to_owned()).collect();
        if let Some(blocks) = document.pointer("/rate_limits").and_then(Value::as_object) {
            let mut others: Vec<String> = blocks
                .keys()
                .filter(|key| !known.contains(&key.as_str()))
                .cloned()
                .collect();
            others.sort();
            window_names.extend(others);
        }
        let mut windows = Vec::new();
        for window in window_names {
            let Some(block) = document
                .pointer("/rate_limits")
                .and_then(|blocks| blocks.get(&window))
            else {
                continue;
            };
            let Some(used_pct) = block.get("used_percentage").and_then(Value::as_f64) else {
                continue;
            };
            windows.push(WindowReading {
                scope: None,
                is_active: None,
                severity: None,
                window,
                used_pct,
                resets_at: block.get("resets_at").and_then(Value::as_i64),
                used_usd: block.get("used_usd").and_then(Value::as_f64),
                limit_usd: block.get("limit_usd").and_then(Value::as_f64),
                period: block
                    .get("period")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            });
        }

        Some(Self {
            v: SPOOL_FORMAT_VERSION,
            observed_at: now,
            source: SOURCE_STATUSLINE.to_owned(),
            fresh_at: None,
            values_changed_at: None,
            spooled_at: None,
            extra_usage_enabled: None,
            usage_report: None,
            host: host.to_owned(),
            session_id,
            cc_version: string_at("/version"),
            model_id: string_at("/model/id"),
            model_name: string_at("/model/display_name"),
            project_dir: string_at("/workspace/project_dir").or_else(|| string_at("/cwd")),
            fast_mode: document.pointer("/fast_mode").and_then(Value::as_bool),
            effort: string_at("/effort/level"),
            session_cost_usd: document
                .pointer("/cost/total_cost_usd")
                .and_then(Value::as_f64),
            session_duration_ms: document
                .pointer("/cost/total_duration_ms")
                .and_then(Value::as_i64),
            session_api_duration_ms: document
                .pointer("/cost/total_api_duration_ms")
                .and_then(Value::as_i64),
            windows,
        })
    }

    /// Whether this snapshot is worth a spool line given the session's
    /// previous one. Cost and durations move on every message and are
    /// not triggers; a utilization value, the model, fast mode, or the
    /// effort level changing is, and so is the values becoming known
    /// current for the first time. An unchanged value that has just been
    /// confirmed current is spooled again once per
    /// [`CONFIRMATION_INTERVAL_MINUTES`], so the database records that
    /// it was still being read. A snapshot with no windows (not a
    /// subscriber, or before the first API response) is never spooled.
    #[must_use]
    pub fn is_worth_spooling(&self, previous: Option<&Self>) -> bool {
        if self.windows.is_empty() {
            return false;
        }
        previous.is_none_or(|previous| {
            self.windows != previous.windows
                || self.model_id != previous.model_id
                || self.fast_mode != previous.fast_mode
                || self.effort != previous.effort
                || (self.fresh_at.is_some() && previous.fresh_at.is_none())
                || self.is_confirmation_due(previous)
        })
    }

    /// Whether the values were confirmed current by this very snapshot
    /// and the last spool line is old enough for a confirmation line.
    fn is_confirmation_due(&self, previous: &Self) -> bool {
        self.fresh_at == Some(self.observed_at)
            && previous.spooled_at.is_none_or(|spooled_at| {
                self.observed_at - spooled_at
                    >= chrono::Duration::minutes(CONFIRMATION_INTERVAL_MINUTES)
            })
    }

    /// This snapshot with `fresh_at` and `values_changed_at` filled in
    /// from the snapshot the same session (or the collector) wrote
    /// before it (D13).
    ///
    /// A usage report is read from Anthropic each time, so it is current
    /// when it is read. A status line is not: it redraws on timers and
    /// repeats what the session last heard, so it is current only when
    /// the session shows API activity since the previous snapshot (its
    /// API time, its cost, or a window value moved). With nothing to
    /// compare against, a status line's age is unknown. That is the
    /// case for a session that was already running when the status line
    /// was installed, which is how three idle sessions once supplied a
    /// days-old percentage under a current timestamp.
    #[must_use]
    pub fn stamped(&self, previous: Option<&Self>) -> Self {
        let mut stamped = self.clone();
        stamped.spooled_at = previous.and_then(|previous| previous.spooled_at);
        // A window missing from this snapshot is not news: Claude Code
        // drops a window from the status line when its reset time
        // passes, with no word from Anthropic. Only a window that is
        // new or reads differently is.
        let windows_changed = previous.is_none_or(|previous| {
            self.windows.iter().any(|window| !previous.windows.contains(window))
        });
        stamped.values_changed_at = if windows_changed {
            Some(self.observed_at)
        } else {
            previous.and_then(|previous| previous.values_changed_at)
        };
        stamped.fresh_at = if self.source == SOURCE_USAGE_REPORT {
            Some(self.observed_at)
        } else {
            match previous {
                None => None,
                Some(previous) => {
                    // A counter that went down is a session starting
                    // over (a resume), not a response from Anthropic.
                    let rose = |before: Option<f64>, after: Option<f64>| {
                        matches!((before, after), (Some(before), Some(after)) if after > before)
                    };
                    #[allow(clippy::cast_precision_loss)]
                    let api_time = |snapshot: &Self| {
                        snapshot.session_api_duration_ms.map(|milliseconds| milliseconds as f64)
                    };
                    let active = windows_changed
                        || rose(api_time(previous), api_time(self))
                        || rose(previous.session_cost_usd, self.session_cost_usd);
                    if active {
                        Some(self.observed_at)
                    } else {
                        previous.fresh_at
                    }
                }
            }
        };
        stamped
    }

    /// Expand into one database row per window.
    #[must_use]
    pub fn to_readings(&self) -> Vec<RateLimitReading> {
        self.windows
            .iter()
            .map(|window| RateLimitReading {
                observed_at: self.observed_at,
                host: self.host.clone(),
                session_id: self.session_id.clone(),
                limit_window: window.window.clone(),
                used_pct: window.used_pct,
                resets_at: window
                    .resets_at
                    .and_then(|seconds| Utc.timestamp_opt(seconds, 0).single()),
                source: self.source.clone(),
                fresh_at: self.fresh_at,
                scope: window.scope.clone(),
                is_active: window.is_active,
                severity: window.severity.clone(),
                model: self.model_id.clone(),
                cc_version: self.cc_version.clone(),
                project_dir: self.project_dir.clone(),
                fast_mode: self.fast_mode,
                effort: self.effort.clone(),
                reported_session_cost_usd: self.session_cost_usd,
                session_duration_ms: self.session_duration_ms,
                session_api_duration_ms: self.session_api_duration_ms,
                spend_used_usd: window.used_usd,
                spend_limit_usd: window.limit_usd,
                spend_period: window.period.clone(),
            })
            .collect()
    }
}

/// Reduce an arbitrary string to something safe as a single path
/// component. Session ids are UUIDs and host names are DNS labels, so
/// the common case passes through; anything else is replaced by a hash
/// so it can neither escape the directory nor collide by truncation.
fn path_component(raw: &str) -> String {
    let is_plain = !raw.is_empty()
        && raw.len() <= 128
        && raw
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.'))
        && !raw.starts_with('.');
    if is_plain {
        raw.to_owned()
    } else {
        let digest = Sha256::digest(raw.as_bytes());
        format!("h-{}", &hex::encode(digest)[..32])
    }
}

/// Path of the per-session state file inside a spool directory.
#[must_use]
pub fn session_state_path(spool_dir: &Path, session_id: &str) -> PathBuf {
    spool_dir
        .join("sessions")
        .join(format!("{}.json", path_component(session_id)))
}

/// Every readable per-session state file in a spool directory: the most
/// recent snapshot each session reported, whether or not it was spooled.
/// The budget connector and the nudge hook read these for the freshest
/// view without opening the database. A missing directory is empty, and
/// unreadable or foreign files are skipped.
#[must_use]
pub fn read_session_states(spool_dir: &Path) -> Vec<StatuslineSnapshot> {
    let Ok(entries) = std::fs::read_dir(spool_dir.join("sessions")) else {
        return Vec::new();
    };
    entries
        .filter_map(std::result::Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|extension| extension.to_str()) == Some("json"))
        .filter_map(|path| std::fs::read(path).ok())
        .filter_map(|bytes| serde_json::from_slice::<StatuslineSnapshot>(&bytes).ok())
        .filter(|snapshot| is_known_format(snapshot.v))
        .collect()
}

/// The state file for one session, when it exists and parses.
#[must_use]
pub fn read_session_state(spool_dir: &Path, session_id: &str) -> Option<StatuslineSnapshot> {
    let bytes = std::fs::read(session_state_path(spool_dir, session_id)).ok()?;
    let snapshot: StatuslineSnapshot = serde_json::from_slice(&bytes).ok()?;
    is_known_format(snapshot.v).then_some(snapshot)
}

/// Path of the nudge hook's per-session memory (what it has already
/// said), beside the session state file. The `.hook` suffix keeps it
/// out of [`read_session_states`], which reads `*.json` as snapshots
/// and would reject it anyway.
#[must_use]
pub fn hook_state_path(spool_dir: &Path, session_id: &str) -> PathBuf {
    spool_dir
        .join("sessions")
        .join(format!("{}.hook", path_component(session_id)))
}

/// Path of the spool file a snapshot belongs to: one file per host per
/// UTC month, so files stay small and two machines syncing into one
/// directory never write the same file.
#[must_use]
pub fn spool_file_path(spool_dir: &Path, snapshot: &StatuslineSnapshot) -> PathBuf {
    spool_dir.join(format!(
        "snapshots-{}-{}.jsonl",
        path_component(&snapshot.host),
        snapshot.observed_at.format("%Y-%m")
    ))
}

/// Persist one snapshot: stamp it against the session's previous one
/// ([`StatuslineSnapshot::stamped`]), always refresh the session state
/// file, and append to the spool when
/// [`StatuslineSnapshot::is_worth_spooling`]. Returns whether a spool
/// line was written.
///
/// Synchronous on purpose. The status line process does this and exits;
/// there is nothing to interleave with.
pub fn record_snapshot(spool_dir: &Path, snapshot: &StatuslineSnapshot) -> std::io::Result<bool> {
    let state_path = session_state_path(spool_dir, &snapshot.session_id);
    if let Some(parent) = state_path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let previous: Option<StatuslineSnapshot> = std::fs::read(&state_path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    let mut snapshot = snapshot.stamped(previous.as_ref());

    let spooled = snapshot.is_worth_spooling(previous.as_ref());
    if spooled {
        snapshot.spooled_at = Some(snapshot.observed_at);
    }
    let snapshot = &snapshot;
    if spooled {
        let mut line = serde_json::to_vec(snapshot).map_err(std::io::Error::other)?;
        line.push(b'\n');
        let mut spool_file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(spool_file_path(spool_dir, snapshot))?;
        spool_file.write_all(&line)?;
    }

    // State last: if the process is killed before this lands, the next
    // run still sees the old state and spools again, which is the safe
    // direction (a duplicate line, never a lost one).
    let temporary_path = state_path.with_extension(format!("json.tmp-{}", std::process::id()));
    std::fs::write(
        &temporary_path,
        serde_json::to_vec(snapshot).map_err(std::io::Error::other)?,
    )?;
    std::fs::rename(&temporary_path, &state_path)?;

    Ok(spooled)
}

/// Text for the status line: model, Claude Code's session cost estimate,
/// each window's utilization with its reset time in `time_zone`, and a
/// `FAST` marker when fast mode is on (fast mode bills as metered usage
/// outside a subscription, so it is worth seeing).
#[must_use]
pub fn render_status_line<Tz>(snapshot: &StatuslineSnapshot, time_zone: &Tz) -> String
where
    Tz: TimeZone,
    Tz::Offset: std::fmt::Display,
{
    let mut segments: Vec<String> = Vec::new();
    if let Some(model) = snapshot.model_name.as_ref().or(snapshot.model_id.as_ref()) {
        segments.push(model.clone());
    }
    if let Some(cost) = snapshot.session_cost_usd {
        segments.push(format!("${cost:.2}"));
    }
    for window in &snapshot.windows {
        let label = match window.window.as_str() {
            WINDOW_FIVE_HOUR => "5h",
            WINDOW_SEVEN_DAY | WINDOW_SEVEN_DAY_MODEL => "7d",
            WINDOW_SPEND_LIMIT => "spend",
            other => other,
        };
        let label = match &window.scope {
            Some(scope) => format!("{label} {scope}"),
            None => label.to_owned(),
        };
        let mut segment = format!("{label} {:.0}%", window.used_pct);
        if let Some(reset) = window
            .resets_at
            .and_then(|seconds| Utc.timestamp_opt(seconds, 0).single())
        {
            let local = reset.with_timezone(time_zone);
            let same_day = local.date_naive()
                == snapshot.observed_at.with_timezone(time_zone).date_naive();
            let pattern = if same_day { "%H:%M" } else { "%a %H:%M" };
            // Writing to a String cannot fail.
            let _ = write!(segment, " to {}", local.format(pattern));
        }
        segments.push(segment);
    }
    if snapshot.fast_mode == Some(true) {
        segments.push("FAST".to_owned());
    }
    if segments.is_empty() {
        "tokenscale".to_owned()
    } else {
        segments.join(" · ")
    }
}

/// Result of one spool ingest pass.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SpoolIngestSummary {
    pub files_seen: usize,
    pub files_parsed: usize,
    pub readings_inserted: usize,
    pub lines_malformed: usize,
    pub session_states_pruned: usize,
}

/// Read every `snapshots-*.jsonl` under each spool directory into
/// `rate_limit_snapshots`. Unchanged files cost one `stat`. A missing
/// directory is normal (the status line has not run yet, or a synced
/// directory has not arrived) and is skipped silently.
pub async fn ingest_statusline_spool(
    database: &Database,
    spool_dirs: &[PathBuf],
) -> Result<SpoolIngestSummary> {
    // D34: a newer tokenscale may have migrated the database since this
    // process opened it. Write nothing shaped for the older schema.
    database.ensure_schema_known().await?;
    let mut summary = SpoolIngestSummary::default();

    for spool_dir in spool_dirs {
        let mut entries = match tokio::fs::read_dir(spool_dir).await {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                warn!(dir = %spool_dir.display(), %error, "skipping unreadable status line spool directory");
                continue;
            }
        };

        while let Some(entry) = entries.next_entry().await? {
            let path = entry.path();
            let is_spool_file = path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("snapshots-"))
                && path.extension().and_then(|extension| extension.to_str()) == Some("jsonl");
            if !is_spool_file {
                continue;
            }
            summary.files_seen += 1;

            let Ok(metadata) = entry.metadata().await else {
                continue;
            };
            let Ok(modified) = metadata.modified() else {
                continue;
            };
            let mtime_ns = system_time_to_unix_nanos(modified);
            let len = i64::try_from(metadata.len()).unwrap_or(i64::MAX);
            let path_string = path.display().to_string();

            if let Some(stored) = get_file_state(database, SPOOL_SOURCE_KIND, &path_string).await? {
                if stored.is_current(SPOOL_READER_VERSION, mtime_ns, len) {
                    continue;
                }
            }

            let contents = match tokio::fs::read_to_string(&path).await {
                Ok(contents) => contents,
                Err(error) => {
                    warn!(path = %path_string, %error, "skipping unreadable status line spool file");
                    continue;
                }
            };

            let mut readings = Vec::new();
            let mut reports = Vec::new();
            for line in contents.lines() {
                if line.trim().is_empty() {
                    continue;
                }
                match serde_json::from_str::<StatuslineSnapshot>(line) {
                    Ok(snapshot) if is_known_format(snapshot.v) => {
                        readings.extend(snapshot.to_readings());
                        if let Some(report) = &snapshot.usage_report {
                            reports.push((
                                snapshot.observed_at,
                                snapshot.host.clone(),
                                snapshot.cc_version.clone(),
                                report.to_string(),
                            ));
                        }
                    }
                    // A newer format, or a torn final line from an
                    // append in progress. The file's length changes when
                    // that append completes, so it is re-read then.
                    Ok(_) | Err(_) => summary.lines_malformed += 1,
                }
            }

            summary.readings_inserted += insert_rate_limit_readings(database, &readings).await?;
            for (observed_at, host, cc_version, report) in &reports {
                insert_usage_report_capture(database, *observed_at, host, cc_version.as_deref(), report)
                    .await?;
            }
            summary.files_parsed += 1;
            upsert_file_state(database, SPOOL_SOURCE_KIND, &path_string, mtime_ns, len, SPOOL_READER_VERSION)
                .await?;
            debug!(path = %path_string, readings = readings.len(), "ingested status line spool file");
        }

        summary.session_states_pruned += prune_session_states(&spool_dir.join("sessions")).await;
    }

    Ok(summary)
}

/// Remove per-session state files not touched for
/// [`SESSION_STATE_RETENTION_DAYS`]. Best effort: any failure leaves the
/// file for the next pass.
async fn prune_session_states(sessions_dir: &Path) -> usize {
    let Ok(mut entries) = tokio::fs::read_dir(sessions_dir).await else {
        return 0;
    };
    let retention = std::time::Duration::from_secs(SESSION_STATE_RETENTION_DAYS * 24 * 60 * 60);
    let now = std::time::SystemTime::now();
    let mut pruned = 0;
    while let Ok(Some(entry)) = entries.next_entry().await {
        let path = entry.path();
        if path.extension().and_then(|extension| extension.to_str()) != Some("json") {
            continue;
        }
        let is_stale = entry
            .metadata()
            .await
            .ok()
            .and_then(|metadata| metadata.modified().ok())
            .and_then(|modified| now.duration_since(modified).ok())
            .is_some_and(|age| age > retention);
        if is_stale && tokio::fs::remove_file(&path).await.is_ok() {
            pruned += 1;
        }
    }
    pruned
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;
    use tokenscale_store::{count_rate_limit_snapshots, latest_rate_limit_readings};

    /// The documented example from code.claude.com/docs/en/statusline
    /// (fetched 2026-12-05), trimmed to the fields this module reads
    /// plus a few it must ignore.
    const DOCUMENTED_INPUT: &str = r#"{
      "cwd": "/current/working/directory",
      "session_id": "0b5c1d6e-1111-4222-8333-444455556666",
      "transcript_path": "/path/to/transcript.jsonl",
      "model": {"id": "claude-opus-5-5", "display_name": "Opus"},
      "workspace": {"current_dir": "/current/working/directory", "project_dir": "/original/project/directory"},
      "version": "2.1.90",
      "cost": {"total_cost_usd": 0.01234, "total_duration_ms": 45000, "total_api_duration_ms": 2300},
      "context_window": {"used_percentage": 8, "current_usage": null},
      "fast_mode": false,
      "effort": {"level": "high"},
      "rate_limits": {
        "five_hour": {"used_percentage": 23.5, "resets_at": 1738425600},
        "seven_day": {"used_percentage": 41.2, "resets_at": 1738857600}
      },
      "vim": {"mode": "NORMAL"}
    }"#;

    fn now() -> DateTime<Utc> {
        // 2025-02-01 12:00:00 UTC, the same day as the five-hour reset
        // in the documented example (1738425600 = 16:00 UTC).
        Utc.with_ymd_and_hms(2025, 2, 1, 12, 0, 0).unwrap()
    }

    fn documented_snapshot() -> StatuslineSnapshot {
        StatuslineSnapshot::from_claude_code_json(DOCUMENTED_INPUT, "studio", now()).unwrap()
    }

    #[test]
    fn parses_the_documented_input() {
        let snapshot = documented_snapshot();
        assert_eq!(snapshot.session_id, "0b5c1d6e-1111-4222-8333-444455556666");
        assert_eq!(snapshot.model_id.as_deref(), Some("claude-opus-5-5"));
        assert_eq!(snapshot.project_dir.as_deref(), Some("/original/project/directory"));
        assert_eq!(snapshot.fast_mode, Some(false));
        assert_eq!(snapshot.effort.as_deref(), Some("high"));
        assert_eq!(snapshot.session_duration_ms, Some(45_000));
        assert_eq!(snapshot.windows.len(), 2);
        assert_eq!(snapshot.windows[0].window, WINDOW_FIVE_HOUR);
        assert!((snapshot.windows[0].used_pct - 23.5).abs() < f64::EPSILON);
        assert_eq!(snapshot.windows[0].resets_at, Some(1_738_425_600));
    }

    #[test]
    fn tolerates_absent_null_and_retyped_fields() {
        // No rate_limits (not a subscriber, or before the first API
        // response), effort absent, cost null, model as a bare string.
        let input = r#"{"session_id":"s1","model":"opus","cost":null,"rate_limits":{"five_hour":{"used_percentage":"n/a"}}}"#;
        let snapshot = StatuslineSnapshot::from_claude_code_json(input, "studio", now()).unwrap();
        assert!(snapshot.windows.is_empty());
        assert_eq!(snapshot.model_id, None);
        assert_eq!(snapshot.session_cost_usd, None);
        assert!(!snapshot.is_worth_spooling(None));

        assert!(StatuslineSnapshot::from_claude_code_json("not json", "studio", now()).is_none());
        assert!(StatuslineSnapshot::from_claude_code_json("{}", "studio", now()).is_none());
        assert!(StatuslineSnapshot::from_claude_code_json("[1,2]", "studio", now()).is_none());
    }

    #[test]
    fn reads_gateway_spend_limit() {
        let input = r#"{"session_id":"s1","rate_limits":{"spend_limit":{"used_percentage":62.8,"resets_at":1740787200,"used_usd":314.12,"limit_usd":500,"period":"monthly"}}}"#;
        let snapshot = StatuslineSnapshot::from_claude_code_json(input, "studio", now()).unwrap();
        assert_eq!(snapshot.windows.len(), 1);
        let readings = snapshot.to_readings();
        assert_eq!(readings[0].limit_window, WINDOW_SPEND_LIMIT);
        assert_eq!(readings[0].spend_limit_usd, Some(500.0));
        assert_eq!(readings[0].spend_period.as_deref(), Some("monthly"));
    }

    #[test]
    fn spools_only_when_a_tracked_value_changes() {
        let first = documented_snapshot();
        assert!(first.is_worth_spooling(None));

        // Cost and durations moving is not a trigger.
        let mut costlier = first.clone();
        costlier.session_cost_usd = Some(9.99);
        costlier.session_duration_ms = Some(90_000);
        costlier.observed_at = now() + chrono::Duration::seconds(30);
        assert!(!costlier.is_worth_spooling(Some(&first)));

        let mut busier = first.clone();
        busier.windows[0].used_pct = 24.0;
        assert!(busier.is_worth_spooling(Some(&first)));

        let mut fast = first.clone();
        fast.fast_mode = Some(true);
        assert!(fast.is_worth_spooling(Some(&first)));
    }

    #[test]
    fn record_snapshot_appends_on_change_and_always_refreshes_state() {
        let spool = TempDir::new().unwrap();
        let first = documented_snapshot();
        assert!(record_snapshot(spool.path(), &first).unwrap());

        let mut same_limits = first.clone();
        same_limits.session_cost_usd = Some(2.5);
        same_limits.observed_at = now() + chrono::Duration::seconds(10);
        // The first sighting had no known age. This one shows activity
        // (the cost moved), so the values are now known current, which
        // is worth one line.
        assert!(record_snapshot(spool.path(), &same_limits).unwrap());

        let mut redraw = same_limits.clone();
        redraw.observed_at = now() + chrono::Duration::seconds(15);
        assert!(!record_snapshot(spool.path(), &redraw).unwrap());

        let mut moved = same_limits.clone();
        moved.windows[1].used_pct = 41.9;
        moved.observed_at = now() + chrono::Duration::seconds(20);
        assert!(record_snapshot(spool.path(), &moved).unwrap());

        let spool_file = spool_file_path(spool.path(), &first);
        assert_eq!(
            spool_file.file_name().unwrap().to_str().unwrap(),
            "snapshots-studio-2025-02.jsonl"
        );
        let lines = std::fs::read_to_string(&spool_file).unwrap();
        assert_eq!(lines.lines().count(), 3);

        // State holds the latest snapshot, including the cost-only update,
        // stamped: the session showed activity, so the values are current.
        let state: StatuslineSnapshot = serde_json::from_slice(
            &std::fs::read(session_state_path(spool.path(), &first.session_id)).unwrap(),
        )
        .unwrap();
        let mut expected = moved.clone();
        expected.fresh_at = Some(moved.observed_at);
        expected.values_changed_at = Some(moved.observed_at);
        expected.spooled_at = Some(moved.observed_at);
        assert_eq!(state, expected);
        // No temporary file left behind.
        let leftovers: Vec<_> = std::fs::read_dir(spool.path().join("sessions"))
            .unwrap()
            .filter_map(std::result::Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().contains("tmp"))
            .collect();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn hostile_identifiers_cannot_escape_the_spool_directory() {
        let spool = Path::new("/spool");
        let path = session_state_path(spool, "../../etc/passwd");
        assert_eq!(path.parent().unwrap(), spool.join("sessions"));
        assert!(path.file_name().unwrap().to_str().unwrap().starts_with("h-"));
        assert!(session_state_path(spool, ".hidden")
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("h-"));
    }

    #[test]
    fn renders_windows_with_reset_times_and_a_fast_marker() {
        let mut snapshot = documented_snapshot();
        assert_eq!(
            render_status_line(&snapshot, &Utc),
            "Opus · $0.01 · 5h 24% to 16:00 · 7d 41% to Thu 16:00"
        );
        snapshot.fast_mode = Some(true);
        assert!(render_status_line(&snapshot, &Utc).ends_with(" · FAST"));

        let bare =
            StatuslineSnapshot::from_claude_code_json(r#"{"session_id":"s"}"#, "h", now()).unwrap();
        assert_eq!(render_status_line(&bare, &Utc), "tokenscale");
    }

    #[tokio::test]
    async fn ingest_reads_the_spool_once_and_again_only_when_it_grows() {
        let spool = TempDir::new().unwrap();
        let database = Database::open_in_memory_for_tests().await.unwrap();
        let dirs = vec![spool.path().to_path_buf(), spool.path().join("not-synced-yet")];

        let first = documented_snapshot();
        record_snapshot(spool.path(), &first).unwrap();

        let summary = ingest_statusline_spool(&database, &dirs).await.unwrap();
        assert_eq!(summary.files_parsed, 1);
        assert_eq!(summary.readings_inserted, 2);

        // Unchanged file: one stat, nothing parsed.
        let summary = ingest_statusline_spool(&database, &dirs).await.unwrap();
        assert_eq!(summary.files_seen, 1);
        assert_eq!(summary.files_parsed, 0);

        // Growth plus a torn final line: the whole file is re-read, the
        // old rows dedupe, the torn line is counted and skipped.
        let mut moved = first.clone();
        moved.windows[0].used_pct = 30.0;
        moved.observed_at = now() + chrono::Duration::minutes(5);
        record_snapshot(spool.path(), &moved).unwrap();
        let spool_file = spool_file_path(spool.path(), &first);
        std::fs::OpenOptions::new()
            .append(true)
            .open(&spool_file)
            .unwrap()
            .write_all(br#"{"v":1,"observed_at":"2025-02-01T12:10"#)
            .unwrap();

        let summary = ingest_statusline_spool(&database, &dirs).await.unwrap();
        assert_eq!(summary.files_parsed, 1);
        assert_eq!(summary.readings_inserted, 2);
        assert_eq!(summary.lines_malformed, 1);
        assert_eq!(count_rate_limit_snapshots(&database).await.unwrap(), 4);

        let latest = latest_rate_limit_readings(&database).await.unwrap();
        let five_hour = latest
            .iter()
            .find(|reading| reading.limit_window == WINDOW_FIVE_HOUR)
            .unwrap();
        assert!((five_hour.used_pct - 30.0).abs() < f64::EPSILON);
        assert_eq!(five_hour.host, "studio");
        assert_eq!(
            five_hour.resets_at,
            Some(Utc.timestamp_opt(1_738_425_600, 0).unwrap())
        );
    }

    #[test]
    fn a_redraw_never_makes_old_values_look_current() {
        let spool = TempDir::new().unwrap();
        // A session that was already running when the status line was
        // installed: first sighting, age unknown.
        let idle = documented_snapshot();
        record_snapshot(spool.path(), &idle).unwrap();
        let state = read_session_state(spool.path(), &idle.session_id).unwrap();
        assert_eq!(state.fresh_at, None);

        // Twelve hours of redraws with nothing moving.
        let mut redraw = idle.clone();
        redraw.observed_at = now() + chrono::Duration::hours(12);
        record_snapshot(spool.path(), &redraw).unwrap();
        let state = read_session_state(spool.path(), &idle.session_id).unwrap();
        assert_eq!(state.observed_at, redraw.observed_at);
        assert_eq!(state.fresh_at, None);
        assert_eq!(state.values_changed_at, Some(idle.observed_at));
        assert!(state.to_readings().iter().all(|reading| reading.fresh_at.is_none()));

        // The session answers a prompt: API time moves, values are current.
        let mut active = redraw.clone();
        active.observed_at = now() + chrono::Duration::hours(13);
        active.session_api_duration_ms = Some(9_999);
        record_snapshot(spool.path(), &active).unwrap();
        let state = read_session_state(spool.path(), &idle.session_id).unwrap();
        assert_eq!(state.fresh_at, Some(active.observed_at));

        // And a later redraw keeps that time instead of advancing it.
        let mut later = active.clone();
        later.observed_at = now() + chrono::Duration::hours(20);
        record_snapshot(spool.path(), &later).unwrap();
        let state = read_session_state(spool.path(), &idle.session_id).unwrap();
        assert_eq!(state.fresh_at, Some(active.observed_at));
    }

    #[test]
    fn a_window_dropping_out_or_a_counter_resetting_is_not_activity() {
        let spool = TempDir::new().unwrap();
        let idle = documented_snapshot();
        record_snapshot(spool.path(), &idle).unwrap();

        // The five-hour window's reset passes and Claude Code stops
        // sending it. The seven-day figure is as old as it ever was.
        let mut dropped = idle.clone();
        dropped.observed_at = now() + chrono::Duration::hours(6);
        dropped.windows.remove(0);
        record_snapshot(spool.path(), &dropped).unwrap();
        let state = read_session_state(spool.path(), &idle.session_id).unwrap();
        assert_eq!(state.windows.len(), 1);
        assert_eq!(state.fresh_at, None);
        assert_eq!(state.values_changed_at, Some(idle.observed_at));

        // The session is resumed and its counters start over.
        let mut resumed = dropped.clone();
        resumed.observed_at = now() + chrono::Duration::hours(7);
        resumed.session_cost_usd = Some(0.0);
        resumed.session_api_duration_ms = Some(0);
        record_snapshot(spool.path(), &resumed).unwrap();
        let state = read_session_state(spool.path(), &idle.session_id).unwrap();
        assert_eq!(state.fresh_at, None);

        // Its first response moves them up: now the values are current.
        let mut answered = resumed.clone();
        answered.observed_at = now() + chrono::Duration::hours(8);
        answered.session_api_duration_ms = Some(1_200);
        record_snapshot(spool.path(), &answered).unwrap();
        let state = read_session_state(spool.path(), &idle.session_id).unwrap();
        assert_eq!(state.fresh_at, Some(answered.observed_at));
    }

    #[test]
    fn an_unchanged_value_still_being_read_is_confirmed_every_half_hour() {
        let spool = TempDir::new().unwrap();
        let mut report = documented_snapshot();
        report.source = SOURCE_USAGE_REPORT.to_owned();
        report.session_id = "usage-report".to_owned();
        let at = |minutes: i64| now() + chrono::Duration::minutes(minutes);

        let record = |minutes: i64| {
            let mut read = report.clone();
            read.observed_at = at(minutes);
            record_snapshot(spool.path(), &read).unwrap()
        };
        assert!(record(0), "the first read is spooled");
        assert!(!record(10), "the same values ten minutes on are not");
        assert!(!record(20));
        assert!(record(30), "half an hour on, one confirmation line");
        assert!(!record(40));
        assert!(record(60));

        // A status line that only redraws confirms nothing, however long
        // it goes on.
        let idle = documented_snapshot();
        assert!(record_snapshot(spool.path(), &idle).unwrap());
        for hours in [1, 5, 12] {
            let mut redraw = idle.clone();
            redraw.observed_at = now() + chrono::Duration::hours(hours);
            assert!(!record_snapshot(spool.path(), &redraw).unwrap());
        }
    }

    #[test]
    fn a_version_one_state_file_reads_with_unknown_age() {
        let spool = TempDir::new().unwrap();
        let path = session_state_path(spool.path(), "old");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            br#"{"v":1,"observed_at":"2026-12-06T15:15:18Z","host":"studio","session_id":"old","windows":[{"window":"seven_day","used_pct":18.0,"resets_at":1796882400}]}"#,
        )
        .unwrap();
        let state = read_session_state(spool.path(), "old").unwrap();
        assert_eq!(state.source, SOURCE_STATUSLINE);
        assert_eq!(state.fresh_at, None);
        assert_eq!(read_session_states(spool.path()).len(), 1);
    }

    #[test]
    fn keeps_a_rate_limit_block_it_has_no_name_for() {
        let input = r#"{"session_id":"s1","rate_limits":{"seven_day":{"used_percentage":40,"resets_at":1738857600},"seven_day_opus":{"used_percentage":71,"resets_at":1738857600},"note":"text"}}"#;
        let snapshot = StatuslineSnapshot::from_claude_code_json(input, "studio", now()).unwrap();
        let names: Vec<&str> = snapshot.windows.iter().map(|window| window.window.as_str()).collect();
        assert_eq!(names, vec![WINDOW_SEVEN_DAY, "seven_day_opus"]);
    }
}
