//! Usage report collector (v0.1.30, D14 of
//! `docs/roadmap-budget-connector.md`).
//!
//! The status line is not run by the VS Code extension, so on a machine
//! where the work happens there it reports nothing. Claude Code's own
//! `/usage` command does not depend on a session: run headless, it
//! prints a structured `usage_report` without making a model request.
//! This module runs that call, reads the report, and records it through
//! the same spool the status line writes, under its own session id.
//!
//! What was measured on 2026-12-07 with Claude Code 2.1.337 (section 10
//! of the scoping doc):
//!
//! - The call makes no model request: zero turns, zero tokens, about
//!   two seconds of work in a five second process.
//! - With hooks disabled and session persistence off it fires no hook
//!   and writes no transcript, so it cannot recurse into tokenscale's
//!   own hook and adds nothing to session or cost counts.
//! - It behaves the same from a launchd job as from a shell, given an
//!   absolute path to `claude`: launchd's `PATH` does not include it.
//!
//! The report is documented only for the Agent SDK and is marked
//! experimental there. Everything here is written for the format to
//! change: fields are read by path, a row that is not understood is
//! skipped and named, the report is kept verbatim, the Claude Code
//! version is stored with every reading, and a failed read is a status
//! with a reason, never a silent return to older values.
//!
//! Like the status line command, the collector never opens the
//! database. The hook may start it, and hooks do not touch the database
//! even at one remove.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use chrono::{DateTime, Timelike, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokenscale_core::rate_limit::{
    SOURCE_USAGE_REPORT, WINDOW_FIVE_HOUR, WINDOW_SEVEN_DAY, WINDOW_SEVEN_DAY_MODEL,
};

use crate::statusline::{
    read_session_state, record_snapshot, StatuslineSnapshot, WindowReading, SPOOL_FORMAT_VERSION,
};

/// Session id the collector's snapshots are filed under. Not a Claude
/// Code session: the probe keeps no session.
pub const COLLECTOR_SESSION_ID: &str = "usage-report";

/// Set in the environment of the `claude` process the collector starts.
/// `tokenscale hook` and `tokenscale statusline` do nothing when they
/// see it, so even a Claude Code that ignored the request to disable
/// hooks could not make the collector start itself again.
pub const PROBE_ENV: &str = "TOKENSCALE_USAGE_PROBE";

const STATUS_FORMAT_VERSION: u32 = 1;
const POLL_INTERVAL: Duration = Duration::from_millis(50);
/// The longest a run of failures stretches the interval between reads.
const FAILURE_BACKOFF_CEILING: Duration = Duration::from_secs(30 * 60);

/// Arguments of the probe. `/usage` is answered locally by Claude Code;
/// `--max-turns 1` bounds the cost if a future version ever sent it to
/// a model instead.
const PROBE_ARGUMENTS: [&str; 12] = [
    "-p",
    "/usage",
    "--max-turns",
    "1",
    "--output-format",
    "stream-json",
    "--verbose",
    "--strict-mcp-config",
    "--mcp-config",
    r#"{"mcpServers":{}}"#,
    "--no-session-persistence",
    "--settings",
];
const PROBE_SETTINGS: &str = r#"{"disableAllHooks":true}"#;

/// What the collector needs to know about this installation.
#[derive(Debug, Clone)]
pub struct CollectorSettings {
    /// This machine's spool directory (`<data dir>/statusline`). The
    /// collector keeps its own files in `collector/` beneath it.
    pub spool_dir: PathBuf,
    /// Path to the `claude` executable. `None` searches for it.
    pub claude_path: Option<PathBuf>,
    /// How long one probe may run before it is stopped.
    pub timeout: Duration,
    pub host: String,
}

/// How the last attempt ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CollectorOutcome {
    /// The report was read and recorded.
    Ok,
    /// The attempt failed; `reason` says how. Older readings stay in
    /// place and are reported with their real age.
    Failed,
    /// The last run used tokens, so the collector has stopped itself
    /// until someone runs it by hand (`tokenscale collect --force`).
    Suspended,
}

/// One window, named the way the rest of tokenscale names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowKey {
    pub window: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
}

/// Tokens a probe run reported using. The expected value is all zeros.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct ProbeTokenUse {
    pub num_turns: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub cost_usd: f64,
}

impl ProbeTokenUse {
    #[must_use]
    pub fn is_zero(&self) -> bool {
        self.num_turns == 0
            && self.input_tokens == 0
            && self.output_tokens == 0
            && self.cache_read_tokens == 0
            && self.cache_write_tokens == 0
            && self.cost_usd == 0.0
    }
}

/// The collector's own record of its last attempt, in
/// `collector/status.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CollectorStatus {
    pub v: u32,
    pub last_attempt_at: DateTime<Utc>,
    #[serde(default)]
    pub last_success_at: Option<DateTime<Utc>>,
    pub outcome: CollectorOutcome,
    /// Why the attempt failed or the collector is suspended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cc_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claude_path: Option<String>,
    /// The windows the last successful report listed. A window missing
    /// from this list was not reported, which is different from never
    /// having been read.
    #[serde(default)]
    pub windows_listed: Vec<WindowKey>,
    /// Rows of the last report that were not understood and were left
    /// out, in words.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rows_skipped: Vec<String>,
    /// What the last run that produced a result line said it used.
    /// `None` when the output had no result line, so the zero-token
    /// check could not be made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens_used: Option<ProbeTokenUse>,
    #[serde(default)]
    pub consecutive_failures: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
}

/// What [`run_collector`] did.
#[derive(Debug, Clone, PartialEq)]
pub enum CollectorRun {
    /// A probe ran; this is its status.
    Ran(CollectorStatus),
    /// No probe ran, and why. The stored status, if any, is unchanged.
    Skipped(&'static str),
}

/// Whether to run regardless of throttle and suspension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollectorMode {
    /// Respect `min_interval` since the last attempt, and a suspension.
    Throttled { min_interval: Duration },
    /// Run now. Clears a suspension if the run uses no tokens.
    Forced,
}

fn collector_dir(spool_dir: &Path) -> PathBuf {
    spool_dir.join("collector")
}

/// Path of the collector's status file inside a spool directory.
#[must_use]
pub fn collector_status_path(spool_dir: &Path) -> PathBuf {
    collector_dir(spool_dir).join("status.json")
}

/// The collector's record of its last attempt, when one exists.
#[must_use]
pub fn read_collector_status(spool_dir: &Path) -> Option<CollectorStatus> {
    let bytes = std::fs::read(collector_status_path(spool_dir)).ok()?;
    let status: CollectorStatus = serde_json::from_slice(&bytes).ok()?;
    (status.v == STATUS_FORMAT_VERSION).then_some(status)
}

/// The collector's latest snapshot, when one exists.
#[must_use]
pub fn read_collector_snapshot(spool_dir: &Path) -> Option<StatuslineSnapshot> {
    read_session_state(spool_dir, COLLECTOR_SESSION_ID)
}

fn write_status(spool_dir: &Path, status: &CollectorStatus) -> std::io::Result<()> {
    let path = collector_status_path(spool_dir);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension(format!("json.tmp-{}", std::process::id()));
    std::fs::write(&temporary, serde_json::to_vec(status).map_err(std::io::Error::other)?)?;
    std::fs::rename(&temporary, &path)
}

/// Whether a throttled run would start a probe now: no attempt inside
/// `min_interval`, and not suspended. Cheap (one small file read), so
/// the hook can ask before it spends a process on the answer.
///
/// After failures the interval doubles with each one, up to
/// [`FAILURE_BACKOFF_CEILING`], so a `claude` that cannot run is not
/// started every couple of minutes and a tool call is not held up by it
/// each time. An attempt dated in the future (the clock was set back)
/// counts as due.
#[must_use]
pub fn is_collection_due(spool_dir: &Path, min_interval: Duration, now: DateTime<Utc>) -> bool {
    match read_collector_status(spool_dir) {
        None => true,
        Some(status) if status.outcome == CollectorOutcome::Suspended => false,
        Some(status) => {
            let Ok(since) = (now - status.last_attempt_at).to_std() else {
                return true;
            };
            let doublings = status.consecutive_failures.min(8);
            let backed_off = min_interval
                .saturating_mul(1u32 << doublings)
                .min(FAILURE_BACKOFF_CEILING.max(min_interval));
            since >= backed_off
        }
    }
}

/// Find the `claude` executable: the configured path, then `PATH`, then
/// the places Claude Code installs itself. A launchd job has a `PATH`
/// of `/usr/bin:/bin:/usr/sbin:/sbin`, which holds none of them, so the
/// fixed places matter.
#[must_use]
pub fn resolve_claude_path(configured: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = configured {
        return path.is_file().then(|| path.to_path_buf());
    }
    let from_path = std::env::var_os("PATH").into_iter().flat_map(|paths| {
        std::env::split_paths(&paths)
            .map(|dir| dir.join("claude"))
            .collect::<Vec<_>>()
    });
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let fixed = home
        .iter()
        .flat_map(|home| {
            [
                home.join(".local/bin/claude"),
                home.join(".claude/local/claude"),
            ]
        })
        .chain([
            PathBuf::from("/opt/homebrew/bin/claude"),
            PathBuf::from("/usr/local/bin/claude"),
        ]);
    from_path.chain(fixed).find(|candidate| candidate.is_file())
}

// ---------------------------------------------------------------------
// Reading the output
// ---------------------------------------------------------------------

/// What one probe's output said, before anything is recorded.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedProbe {
    /// The `usage_report` object, verbatim.
    pub report: Value,
    pub windows: Vec<WindowReading>,
    pub rows_skipped: Vec<String>,
    pub extra_usage_enabled: Option<bool>,
    pub cc_version: Option<String>,
    pub tokens_used: Option<ProbeTokenUse>,
}

fn count_at(value: &Value, pointer: &str) -> u64 {
    value.pointer(pointer).and_then(Value::as_u64).unwrap_or(0)
}

/// A reset time as epoch seconds, rounded to the minute. The report
/// gives ISO times with sub-second noise that differs from row to row
/// and run to run (`06:00:00.031590`, `06:00:00.031803`); unrounded,
/// every run would look like a change.
fn reset_seconds(value: &Value) -> Option<i64> {
    let time = match value {
        Value::String(text) => DateTime::parse_from_rfc3339(text).ok()?.with_timezone(&Utc),
        Value::Number(number) => DateTime::from_timestamp(number.as_i64()?, 0)?,
        _ => return None,
    };
    let rounded = time + chrono::Duration::seconds(30);
    Some(rounded.timestamp() - i64::from(rounded.second()))
}

/// What a limit row is scoped to, in a word: the model's display name,
/// else the surface, else the scope object itself.
fn scope_label(scope: &Value) -> Option<String> {
    if scope.is_null() {
        return None;
    }
    let named = scope
        .pointer("/model/display_name")
        .and_then(Value::as_str)
        .or_else(|| scope.pointer("/model/id").and_then(Value::as_str))
        .or_else(|| scope.get("surface").and_then(Value::as_str))
        .or_else(|| scope.as_str());
    Some(named.map_or_else(|| scope.to_string(), str::to_owned))
}

/// tokenscale's window name for a report row's `kind`. A kind this
/// build has no name for keeps Claude Code's own.
fn window_name(kind: &str, has_scope: bool) -> String {
    match kind {
        "session" | "five_hour" => WINDOW_FIVE_HOUR.to_owned(),
        "weekly_all" | "seven_day" => WINDOW_SEVEN_DAY.to_owned(),
        "weekly_scoped" if has_scope => WINDOW_SEVEN_DAY_MODEL.to_owned(),
        other => other.to_owned(),
    }
}

/// The limit rows of a usage report as window readings, with a line of
/// words for each row that could not be read.
#[must_use]
pub fn report_windows(report: &Value) -> (Vec<WindowReading>, Vec<String>) {
    let mut windows: Vec<WindowReading> = Vec::new();
    let mut skipped = Vec::new();
    let rows = report
        .pointer("/rate_limits/limits")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    for (index, row) in rows.iter().enumerate() {
        let Some(kind) = row.get("kind").and_then(Value::as_str) else {
            skipped.push(format!("row {index}: no kind"));
            continue;
        };
        let Some(used_pct) = row.get("percent").and_then(Value::as_f64) else {
            skipped.push(format!("row {index} ({kind}): no numeric percent"));
            continue;
        };
        let scope = row.get("scope").and_then(scope_label);
        let window = window_name(kind, scope.is_some());
        if windows
            .iter()
            .any(|existing| existing.window == window && existing.scope == scope)
        {
            skipped.push(format!("row {index} ({kind}): a second row for the same window"));
            continue;
        }
        windows.push(WindowReading {
            window,
            used_pct,
            resets_at: row.get("resets_at").and_then(reset_seconds),
            used_usd: None,
            limit_usd: None,
            period: None,
            scope,
            is_active: row.get("is_active").and_then(Value::as_bool),
            severity: row
                .get("severity")
                .and_then(Value::as_str)
                .map(str::to_owned),
        });
    }
    (windows, skipped)
}

/// Read a probe's stream-json output. `Err` carries the reason in
/// words when no usage report is in it.
pub fn parse_probe_output(output: &str) -> Result<ParsedProbe, String> {
    let mut report: Option<Value> = None;
    let mut cc_version = None;
    let mut tokens_used = None;
    let mut error_text: Option<String> = None;

    for line in output.lines() {
        let Ok(document) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if let Some(found) = document.get("usage_report").filter(|found| found.is_object()) {
            report = Some(found.clone());
        }
        if let Some(version) = document.get("claude_code_version").and_then(Value::as_str) {
            cc_version = Some(version.to_owned());
        }
        if document.get("type").and_then(Value::as_str) == Some("result") {
            tokens_used = Some(token_use_of(&document));
            if document.get("is_error").and_then(Value::as_bool) == Some(true) {
                error_text = document
                    .get("result")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
            }
        }
    }

    let Some(report) = report else {
        return Err(match error_text {
            Some(text) => format!("Claude Code reported an error: {}", shorten(&text)),
            None if output.trim().is_empty() => "Claude Code printed nothing".to_owned(),
            None => "the output carried no usage_report; the format may have changed".to_owned(),
        });
    };
    if report.pointer("/rate_limits/limits").and_then(Value::as_array).is_none() {
        return Err(
            "the usage report carried no rate_limits.limits list; the format may have changed"
                .to_owned(),
        );
    }
    let (windows, rows_skipped) = report_windows(&report);
    if windows.is_empty() {
        // Recording this as a good read would say that no limit applies
        // and set every other reading aside. It is far more likely that
        // the rows changed shape.
        return Err(if rows_skipped.is_empty() {
            "the usage report listed no limits".to_owned()
        } else {
            format!(
                "the usage report listed no limit that could be read ({}); the format may have changed",
                shorten(&rows_skipped.join("; "))
            )
        });
    }
    Ok(ParsedProbe {
        extra_usage_enabled: report
            .pointer("/rate_limits/extra_usage/is_enabled")
            .and_then(Value::as_bool),
        windows,
        rows_skipped,
        cc_version,
        tokens_used,
        report,
    })
}

fn shorten(text: &str) -> String {
    let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() > 240 {
        let head: String = flat.chars().take(240).collect();
        format!("{head}...")
    } else {
        flat
    }
}

// ---------------------------------------------------------------------
// Running it
// ---------------------------------------------------------------------

/// A lock file that removes itself.
struct RunLock(PathBuf);

impl Drop for RunLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Take the collector's lock, so two triggers at once start one probe.
/// A lock older than `stale_after` belongs to a run that died and is
/// taken over.
fn take_lock(directory: &Path, stale_after: Duration) -> Option<RunLock> {
    let path = directory.join("lock");
    for _ in 0..2 {
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                let _ = write!(file, "{}", std::process::id());
                return Some(RunLock(path));
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                let age = std::fs::metadata(&path)
                    .and_then(|metadata| metadata.modified())
                    .ok()
                    .and_then(|modified| modified.elapsed().ok());
                if age.is_some_and(|age| age > stale_after) {
                    let _ = std::fs::remove_file(&path);
                } else {
                    return None;
                }
            }
            Err(_) => return None,
        }
    }
    None
}

/// Stop a probe and whatever it started. The probe leads its own
/// process group, so the group is signalled first; the workspace
/// forbids `unsafe`, hence `kill` the program and not the system call.
fn stop(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        let group = format!("-{}", child.id());
        let _ = Command::new("/bin/kill")
            .args(["-KILL", "--", group.as_str()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// The token figures of a probe's `result` line, if it printed one.
/// Read apart from the report so the zero-token check is made even when
/// the report itself cannot be read.
fn probe_token_use(output: &str) -> Option<ProbeTokenUse> {
    output
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|document| document.get("type").and_then(Value::as_str) == Some("result"))
        .last()
        .map(|document| token_use_of(&document))
}

fn token_use_of(result: &Value) -> ProbeTokenUse {
    ProbeTokenUse {
        num_turns: count_at(result, "/num_turns"),
        input_tokens: count_at(result, "/usage/input_tokens"),
        output_tokens: count_at(result, "/usage/output_tokens"),
        cache_read_tokens: count_at(result, "/usage/cache_read_input_tokens"),
        cache_write_tokens: count_at(result, "/usage/cache_creation_input_tokens"),
        cost_usd: result
            .get("total_cost_usd")
            .and_then(Value::as_f64)
            .unwrap_or(0.0),
    }
}

/// Run `claude`, with its output going to files so a large `init` line
/// cannot fill a pipe, and stop it at the deadline.
fn run_probe(claude: &Path, directory: &Path, timeout: Duration) -> Result<String, String> {
    let working_dir = directory.join("cwd");
    std::fs::create_dir_all(&working_dir)
        .map_err(|error| format!("could not create {}: {error}", working_dir.display()))?;
    let output_path = directory.join("last-output.jsonl");
    let error_path = directory.join("last-stderr.txt");
    let create = |path: &Path| {
        std::fs::File::create(path).map_err(|error| format!("could not write {}: {error}", path.display()))
    };

    let mut command = Command::new(claude);
    command
        .args(PROBE_ARGUMENTS)
        .arg(PROBE_SETTINGS)
        .env(PROBE_ENV, "1")
        .current_dir(&working_dir)
        .stdin(Stdio::null())
        .stdout(create(&output_path)?)
        .stderr(create(&error_path)?);
    // Its own process group, so that stopping it at the deadline also
    // stops anything it started.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command
        .spawn()
        .map_err(|error| format!("could not start {}: {error}", claude.display()))?;

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() >= deadline => {
                stop(&mut child);
                return Err(format!(
                    "Claude Code did not finish within {} s and was stopped",
                    timeout.as_secs()
                ));
            }
            Ok(None) => std::thread::sleep(POLL_INTERVAL),
            Err(error) => {
                stop(&mut child);
                return Err(format!("could not wait for Claude Code: {error}"));
            }
        }
    };

    let output = std::fs::read_to_string(&output_path).unwrap_or_default();
    if output.trim().is_empty() && !status.success() {
        let stderr = std::fs::read_to_string(&error_path).unwrap_or_default();
        return Err(format!(
            "Claude Code exited with {status} and printed: {}",
            shorten(if stderr.trim().is_empty() { "nothing" } else { &stderr })
        ));
    }
    Ok(output)
}

/// Run the collector once: probe, parse, record, and write the status.
///
/// Blocking, for seconds. Call it from a thread that may block. It
/// never returns an error: every way of failing is a status with a
/// reason.
#[must_use]
pub fn run_collector(settings: &CollectorSettings, mode: CollectorMode) -> CollectorRun {
    let directory = collector_dir(&settings.spool_dir);
    if std::fs::create_dir_all(&directory).is_err() {
        return CollectorRun::Skipped("the collector directory could not be created");
    }
    // The lock is as old as the longest run any trigger may make, plus
    // a margin, before it is taken to belong to a run that died.
    let lock_stale_after = settings.timeout.max(Duration::from_secs(60)) + Duration::from_secs(30);
    let Some(_lock) = take_lock(&directory, lock_stale_after) else {
        return CollectorRun::Skipped("another read is in progress");
    };
    // Read the status only once the lock is held: a run that finished a
    // moment ago must be seen, both for the throttle and so its success
    // is not overwritten by figures from before it.
    let previous = read_collector_status(&settings.spool_dir);
    let was_suspended = previous
        .as_ref()
        .is_some_and(|status| status.outcome == CollectorOutcome::Suspended);

    if let CollectorMode::Throttled { min_interval } = mode {
        if was_suspended {
            return CollectorRun::Skipped("suspended after a run that used tokens");
        }
        if !is_collection_due(&settings.spool_dir, min_interval, Utc::now()) {
            return CollectorRun::Skipped("read recently");
        }
    }

    let started = Instant::now();
    let attempt_at = Utc::now();
    let claude = resolve_claude_path(settings.claude_path.as_deref());
    let output = match &claude {
        None => Err(match &settings.claude_path {
            Some(path) => format!("no claude executable at the configured path {}", path.display()),
            None => "no claude executable found on PATH or in the usual install places; set [collector].claude_path".to_owned(),
        }),
        Some(claude) => run_probe(claude, &directory, settings.timeout),
    };
    // Checked whether or not the report can be read: a format change
    // and a model request could arrive together.
    let tokens_used = output.as_deref().ok().and_then(probe_token_use);
    let parsed = output.and_then(|output| parse_probe_output(&output));

    let mut status = CollectorStatus {
        v: STATUS_FORMAT_VERSION,
        last_attempt_at: attempt_at,
        last_success_at: previous.as_ref().and_then(|status| status.last_success_at),
        outcome: CollectorOutcome::Failed,
        reason: None,
        cc_version: previous.as_ref().and_then(|status| status.cc_version.clone()),
        claude_path: claude.as_ref().map(|path| path.display().to_string()),
        windows_listed: previous
            .as_ref()
            .map(|status| status.windows_listed.clone())
            .unwrap_or_default(),
        rows_skipped: Vec::new(),
        tokens_used: None,
        consecutive_failures: previous
            .as_ref()
            .map_or(0, |status| status.consecutive_failures)
            .saturating_add(1),
        duration_ms: None,
    };

    match parsed {
        Err(reason) => status.reason = Some(reason),
        Ok(parsed) => {
            let observed_at = Utc::now();
            let snapshot = StatuslineSnapshot {
                v: SPOOL_FORMAT_VERSION,
                observed_at,
                source: SOURCE_USAGE_REPORT.to_owned(),
                fresh_at: None,
                values_changed_at: None,
                spooled_at: None,
                host: settings.host.clone(),
                session_id: COLLECTOR_SESSION_ID.to_owned(),
                cc_version: parsed.cc_version.clone(),
                model_id: None,
                model_name: None,
                project_dir: None,
                fast_mode: None,
                effort: None,
                session_cost_usd: None,
                session_duration_ms: None,
                session_api_duration_ms: None,
                windows: parsed.windows.clone(),
                extra_usage_enabled: parsed.extra_usage_enabled,
                usage_report: Some(parsed.report),
            };
            match record_snapshot(&settings.spool_dir, &snapshot) {
                Err(error) => {
                    status.reason = Some(format!("the report was read but could not be recorded: {error}"));
                }
                Ok(_) => {
                    status.last_success_at = Some(observed_at);
                    status.cc_version = parsed.cc_version;
                    status.windows_listed = parsed
                        .windows
                        .iter()
                        .map(|window| WindowKey {
                            window: window.window.clone(),
                            scope: window.scope.clone(),
                        })
                        .collect();
                    status.rows_skipped = parsed.rows_skipped;
                    status.consecutive_failures = 0;
                    status.outcome = CollectorOutcome::Ok;
                    if tokens_used.is_none() {
                        status.reason = Some(
                            "the output had no result line, so the zero-token check could not be made for this run"
                                .to_owned(),
                        );
                    }
                }
            }
        }
    }

    // The zero-token rule, applied to every run that printed a result,
    // readable report or not. A suspension ends only with a run that
    // read the report and is known to have used nothing.
    status.tokens_used = tokens_used;
    let cleared = status.outcome == CollectorOutcome::Ok && tokens_used.is_some_and(|used| used.is_zero());
    if let Some(used) = tokens_used.filter(|used| !used.is_zero()) {
        let kept = if status.outcome == CollectorOutcome::Ok {
            "The reading was kept and the collector has stopped itself."
        } else {
            "The collector has stopped itself."
        };
        let also = status
            .reason
            .take()
            .map(|reason| format!(" Also: {reason}."))
            .unwrap_or_default();
        status.outcome = CollectorOutcome::Suspended;
        status.reason = Some(format!(
            "the usage read is expected to make no model request, but this run reported {} turn(s), {} input and {} output tokens. {kept} Run `tokenscale collect --force` to try again.{also}",
            used.num_turns, used.input_tokens, used.output_tokens
        ));
    } else if was_suspended && !cleared {
        let this_run = status
            .reason
            .take()
            .unwrap_or_else(|| "it could not make the zero-token check".to_owned());
        let earlier = previous
            .as_ref()
            .and_then(|status| status.reason.clone())
            .unwrap_or_else(|| "an earlier run used tokens".to_owned());
        status.outcome = CollectorOutcome::Suspended;
        status.reason = Some(format!(
            "still stopped, because this run did not show a clean read ({this_run}). Why it stopped: {earlier}"
        ));
    }

    status.duration_ms = Some(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX));
    // A status that cannot be written would let every trigger start a
    // probe. The lock still limits that to one at a time.
    let _ = write_status(&settings.spool_dir, &status);
    CollectorRun::Ran(status)
}

/// Start a program and leave it running after this process exits, with
/// no pipe back to the caller. For the hook's background kick: Claude
/// Code waits for a hook's output to close, so the child must not hold
/// the hook's stdout, and it gets its own process group so that
/// stopping the hook does not stop it.
pub fn spawn_detached(program: &Path, arguments: &[&str]) -> std::io::Result<()> {
    let mut command = Command::new(program);
    command
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        command.process_group(0);
    }
    command.spawn().map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    /// The assistant and result lines of a real run (Claude Code
    /// 2.1.337, 2026-12-07), trimmed to what is read plus a little that
    /// must be ignored. The credit figure is replaced.
    const REAL_OUTPUT: &str = concat!(
        r#"{"type":"system","subtype":"init","cwd":"/tmp/x","claude_code_version":"2.1.337","mcp_servers":[]}"#,
        "\n",
        r#"{"type":"assistant","message":{"model":"<synthetic>","content":[{"type":"text","text":"Current week (all models): 43% used"}]},"usage_report":{"session":{"total_cost_usd":0,"model_usage":{}},"rate_limits":{"limits":[{"kind":"weekly_all","group":"weekly","percent":43,"resets_at":"2026-12-10T06:00:00.031590+00:00","scope":null,"severity":"normal","is_active":false},{"kind":"weekly_scoped","group":"weekly","percent":60,"resets_at":"2026-12-10T06:00:00.031803+00:00","scope":{"model":{"display_name":"Fable"},"surface":null},"severity":"normal","is_active":true}],"extra_usage":{"is_enabled":true,"monthly_limit":null,"used_credits":1,"utilization":null,"currency":"USD"}}}}"#,
        "\n",
        r#"{"type":"result","subtype":"success","is_error":false,"num_turns":0,"total_cost_usd":0,"usage":{"input_tokens":0,"cache_creation_input_tokens":0,"cache_read_input_tokens":0,"output_tokens":0},"modelUsage":{}}"#,
        "\n",
    );

    #[test]
    fn reads_the_real_report() {
        let parsed = parse_probe_output(REAL_OUTPUT).unwrap();
        assert_eq!(parsed.cc_version.as_deref(), Some("2.1.337"));
        assert_eq!(parsed.extra_usage_enabled, Some(true));
        assert!(parsed.tokens_used.unwrap().is_zero());
        assert!(parsed.rows_skipped.is_empty());

        assert_eq!(parsed.windows.len(), 2);
        let all = &parsed.windows[0];
        assert_eq!(all.window, WINDOW_SEVEN_DAY);
        assert_eq!(all.scope, None);
        assert!((all.used_pct - 43.0).abs() < f64::EPSILON);
        assert_eq!(all.is_active, Some(false));
        let fable = &parsed.windows[1];
        assert_eq!(fable.window, WINDOW_SEVEN_DAY_MODEL);
        assert_eq!(fable.scope.as_deref(), Some("Fable"));
        assert_eq!(fable.is_active, Some(true));
        assert_eq!(fable.severity.as_deref(), Some("normal"));
        // Sub-second noise is gone: both rows name 06:00:00.
        assert_eq!(all.resets_at, fable.resets_at);
        assert_eq!(
            all.resets_at,
            Some(DateTime::parse_from_rfc3339("2026-12-10T06:00:00Z").unwrap().timestamp())
        );
    }

    #[test]
    fn reset_times_round_to_the_minute_from_either_side() {
        let early = reset_seconds(&Value::from("2026-12-10T05:59:59.980+00:00")).unwrap();
        let late = reset_seconds(&Value::from("2026-12-10T06:00:00.031+00:00")).unwrap();
        assert_eq!(early, late);
        assert_eq!(reset_seconds(&Value::from(1_796_882_400_i64)), Some(1_796_882_400));
        assert_eq!(reset_seconds(&Value::Null), None);
    }

    #[test]
    fn names_the_five_hour_row_and_keeps_kinds_it_does_not_know() {
        let report: Value = serde_json::from_str(
            r#"{"rate_limits":{"limits":[
                {"kind":"session","percent":12,"resets_at":"2026-12-07T20:00:00Z","scope":null,"is_active":true},
                {"kind":"monthly_all","percent":7,"scope":null},
                {"kind":"weekly_scoped","percent":3,"scope":{"model":null,"surface":"claude_code"}},
                {"kind":"weekly_scoped","percent":"n/a","scope":{"model":{"display_name":"Opus"}}},
                {"percent":5},
                {"kind":"session","percent":13}
            ]}}"#,
        )
        .unwrap();
        let (windows, skipped) = report_windows(&report);
        let named: Vec<(&str, Option<&str>)> = windows
            .iter()
            .map(|window| (window.window.as_str(), window.scope.as_deref()))
            .collect();
        assert_eq!(
            named,
            vec![
                (WINDOW_FIVE_HOUR, None),
                ("monthly_all", None),
                (WINDOW_SEVEN_DAY_MODEL, Some("claude_code")),
            ]
        );
        assert_eq!(skipped.len(), 3, "{skipped:?}");
    }

    #[test]
    fn says_why_when_there_is_no_report() {
        assert_eq!(parse_probe_output("").unwrap_err(), "Claude Code printed nothing");
        let logged_out = r#"{"type":"result","subtype":"error","is_error":true,"result":"Not logged in. Please run /login","num_turns":0}"#;
        assert!(parse_probe_output(logged_out).unwrap_err().contains("Not logged in"));
        let changed = r#"{"type":"assistant","message":{"content":[]}}"#;
        assert!(parse_probe_output(changed).unwrap_err().contains("format may have changed"));
    }

    #[test]
    fn notices_token_use() {
        let costly = REAL_OUTPUT.replace(r#""output_tokens":0"#, r#""output_tokens":212"#);
        let parsed = parse_probe_output(&costly).unwrap();
        assert!(!parsed.tokens_used.unwrap().is_zero());
        let no_result: String = REAL_OUTPUT.lines().take(2).collect::<Vec<_>>().join("\n");
        assert_eq!(parse_probe_output(&no_result).unwrap().tokens_used, None);
    }

    #[cfg(unix)]
    fn fake_claude(directory: &Path, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt as _;
        let path = directory.join("claude");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[cfg(unix)]
    fn settings(spool: &TempDir, claude: PathBuf) -> CollectorSettings {
        CollectorSettings {
            spool_dir: spool.path().join("statusline"),
            claude_path: Some(claude),
            timeout: Duration::from_secs(10),
            host: "studio".to_owned(),
        }
    }

    #[cfg(unix)]
    fn ran(run: CollectorRun) -> CollectorStatus {
        match run {
            CollectorRun::Ran(status) => status,
            CollectorRun::Skipped(why) => panic!("expected a run, skipped: {why}"),
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_run_records_a_current_reading_and_a_status() {
        let spool = TempDir::new().unwrap();
        let output = spool.path().join("output.jsonl");
        std::fs::write(&output, REAL_OUTPUT).unwrap();
        // The fake proves what the probe is given: the guard variable,
        // hooks disabled, and no session kept.
        let claude = fake_claude(
            spool.path(),
            &format!(
                "[ \"${PROBE_ENV}\" = 1 ] || exit 9\ncase \"$*\" in *disableAllHooks*no-session-persistence*|*no-session-persistence*disableAllHooks*) cat {};; *) exit 8;; esac",
                output.display()
            ),
        );
        let settings = settings(&spool, claude);

        let status = ran(run_collector(&settings, CollectorMode::Forced));
        assert_eq!(status.outcome, CollectorOutcome::Ok, "{:?}", status.reason);
        assert_eq!(status.reason, None);
        assert_eq!(status.windows_listed.len(), 2);
        assert_eq!(status.consecutive_failures, 0);
        assert_eq!(read_collector_status(&settings.spool_dir), Some(status.clone()));

        let snapshot = read_collector_snapshot(&settings.spool_dir).unwrap();
        assert_eq!(snapshot.source, SOURCE_USAGE_REPORT);
        assert_eq!(snapshot.fresh_at, Some(snapshot.observed_at));
        assert_eq!(snapshot.fresh_at, status.last_success_at);
        assert_eq!(snapshot.extra_usage_enabled, Some(true));
        assert!(snapshot.usage_report.is_some());
        let readings = snapshot.to_readings();
        assert_eq!(readings.len(), 2);
        assert!(readings.iter().all(|reading| reading.fresh_at.is_some()));

        // Throttled: nothing runs inside the interval.
        let again = run_collector(
            &settings,
            CollectorMode::Throttled { min_interval: Duration::from_secs(300) },
        );
        assert_eq!(again, CollectorRun::Skipped("read recently"));
        assert!(!is_collection_due(&settings.spool_dir, Duration::from_secs(300), Utc::now()));
        assert!(is_collection_due(&settings.spool_dir, Duration::ZERO, Utc::now()));

        // Same values again: current as of the new read, unchanged since
        // the first, and no second spool line.
        let second = ran(run_collector(&settings, CollectorMode::Forced));
        let snapshot_again = read_collector_snapshot(&settings.spool_dir).unwrap();
        assert_eq!(snapshot_again.fresh_at, second.last_success_at);
        assert_eq!(snapshot_again.values_changed_at, snapshot.values_changed_at);
        let spool_lines: usize = std::fs::read_dir(&settings.spool_dir)
            .unwrap()
            .filter_map(std::result::Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("snapshots-"))
            .map(|entry| std::fs::read_to_string(entry.path()).unwrap().lines().count())
            .sum();
        assert_eq!(spool_lines, 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_run_keeps_the_last_success_and_says_why() {
        let spool = TempDir::new().unwrap();
        let output = spool.path().join("output.jsonl");
        std::fs::write(&output, REAL_OUTPUT).unwrap();
        let good = fake_claude(spool.path(), &format!("cat {}", output.display()));
        let mut settings = settings(&spool, good);
        let first = ran(run_collector(&settings, CollectorMode::Forced));

        let bad_dir = TempDir::new().unwrap();
        settings.claude_path = Some(fake_claude(bad_dir.path(), "echo 'Not logged in' >&2; exit 1"));
        let failed = ran(run_collector(&settings, CollectorMode::Forced));
        assert_eq!(failed.outcome, CollectorOutcome::Failed);
        assert!(failed.reason.as_deref().unwrap().contains("Not logged in"), "{:?}", failed.reason);
        assert_eq!(failed.last_success_at, first.last_success_at);
        assert_eq!(failed.windows_listed, first.windows_listed);
        assert_eq!(failed.consecutive_failures, 1);
        // The reading on disk is still the first one, with its real age.
        let snapshot = read_collector_snapshot(&settings.spool_dir).unwrap();
        assert_eq!(snapshot.fresh_at, first.last_success_at);

        settings.claude_path = Some(bad_dir.path().join("missing"));
        let missing = ran(run_collector(&settings, CollectorMode::Forced));
        assert!(missing.reason.as_deref().unwrap().contains("configured path"));
        assert_eq!(missing.consecutive_failures, 2);
    }

    #[cfg(unix)]
    #[test]
    fn token_use_suspends_until_forced() {
        let spool = TempDir::new().unwrap();
        let output = spool.path().join("output.jsonl");
        std::fs::write(&output, REAL_OUTPUT.replace(r#""num_turns":0"#, r#""num_turns":1"#)).unwrap();
        let claude = fake_claude(spool.path(), &format!("cat {}", output.display()));
        let settings = settings(&spool, claude);

        let status = ran(run_collector(&settings, CollectorMode::Forced));
        assert_eq!(status.outcome, CollectorOutcome::Suspended);
        assert!(status.reason.as_deref().unwrap().contains("1 turn(s)"));
        // The reading itself was good and was kept.
        assert!(read_collector_snapshot(&settings.spool_dir).is_some());

        let throttled = run_collector(
            &settings,
            CollectorMode::Throttled { min_interval: Duration::ZERO },
        );
        assert_eq!(throttled, CollectorRun::Skipped("suspended after a run that used tokens"));
        assert!(!is_collection_due(&settings.spool_dir, Duration::ZERO, Utc::now()));

        std::fs::write(&output, REAL_OUTPUT).unwrap();
        let cleared = ran(run_collector(&settings, CollectorMode::Forced));
        assert_eq!(cleared.outcome, CollectorOutcome::Ok);
    }

    #[cfg(unix)]
    #[test]
    fn a_report_with_no_readable_limits_is_a_failure_and_keeps_what_was_known() {
        let spool = TempDir::new().unwrap();
        let output = spool.path().join("output.jsonl");
        std::fs::write(&output, REAL_OUTPUT).unwrap();
        let claude = fake_claude(spool.path(), &format!("cat {}", output.display()));
        let settings = settings(&spool, claude);
        let good = ran(run_collector(&settings, CollectorMode::Forced));
        assert_eq!(good.windows_listed.len(), 2);
        let kept = read_collector_snapshot(&settings.spool_dir).unwrap();

        let emptied = REAL_OUTPUT.replacen(r#""limits":[{"#, r#""was_limits":[{"#, 1);
        let unreadable = REAL_OUTPUT.replace(r#""percent":"#, r#""pct":"#);
        assert_ne!(emptied, REAL_OUTPUT);
        assert_ne!(unreadable, REAL_OUTPUT);
        for (changed, expected) in [(emptied, "no rate_limits.limits"), (unreadable, "no numeric percent")] {
            std::fs::write(&output, changed).unwrap();
            let status = ran(run_collector(&settings, CollectorMode::Forced));
            assert_eq!(status.outcome, CollectorOutcome::Failed);
            assert!(status.reason.as_deref().unwrap().contains(expected), "{:?}", status.reason);
            // Nothing that was known is replaced: not the time of the
            // last good read, not the windows it listed, not the reading.
            assert_eq!(status.last_success_at, good.last_success_at);
            assert_eq!(status.windows_listed, good.windows_listed);
            assert_eq!(read_collector_snapshot(&settings.spool_dir).unwrap(), kept);
            // The zero-token check was still made.
            assert!(status.tokens_used.is_some_and(|used| used.is_zero()));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_suspension_ends_only_with_a_clean_read() {
        let spool = TempDir::new().unwrap();
        let output = spool.path().join("output.jsonl");
        // A run that used a turn and whose report cannot be read either.
        std::fs::write(
            &output,
            REAL_OUTPUT
                .replace(r#""num_turns":0"#, r#""num_turns":2"#)
                .replace(r#""percent":"#, r#""pct":"#),
        )
        .unwrap();
        let claude = fake_claude(spool.path(), &format!("cat {} 2>/dev/null", output.display()));
        let settings = settings(&spool, claude);
        let status = ran(run_collector(&settings, CollectorMode::Forced));
        assert_eq!(status.outcome, CollectorOutcome::Suspended);
        assert!(status.reason.as_deref().unwrap().contains("2 turn(s)"));

        // Forced again, and the read fails outright: still stopped.
        std::fs::remove_file(&output).unwrap();
        let status = ran(run_collector(&settings, CollectorMode::Forced));
        assert_eq!(status.outcome, CollectorOutcome::Suspended);
        assert!(status.reason.as_deref().unwrap().contains("still stopped"), "{:?}", status.reason);
        assert!(!is_collection_due(&settings.spool_dir, Duration::ZERO, Utc::now()));

        std::fs::write(&output, REAL_OUTPUT).unwrap();
        let status = ran(run_collector(&settings, CollectorMode::Forced));
        assert_eq!(status.outcome, CollectorOutcome::Ok);
        assert_eq!(status.reason, None);
    }

    #[cfg(unix)]
    #[test]
    fn failures_stretch_the_interval_and_a_future_attempt_is_due() {
        let spool = TempDir::new().unwrap();
        let claude = fake_claude(spool.path(), "exit 1");
        let settings = settings(&spool, claude);
        for _ in 0..3 {
            let status = ran(run_collector(&settings, CollectorMode::Forced));
            assert_eq!(status.outcome, CollectorOutcome::Failed);
        }
        let status = read_collector_status(&settings.spool_dir).unwrap();
        assert_eq!(status.consecutive_failures, 3);
        let two_minutes = Duration::from_secs(120);
        // Three failures: eight times the interval, sixteen minutes.
        let later = |minutes: i64| status.last_attempt_at + chrono::Duration::minutes(minutes);
        assert!(!is_collection_due(&settings.spool_dir, two_minutes, later(5)));
        assert!(is_collection_due(&settings.spool_dir, two_minutes, later(17)));
        // The clock was set back: do not wait for it to catch up.
        assert!(is_collection_due(&settings.spool_dir, two_minutes, later(-60)));
    }

    #[cfg(unix)]
    #[test]
    fn stopping_a_probe_stops_what_it_started() {
        let spool = TempDir::new().unwrap();
        let pid_file = spool.path().join("helper.pid");
        let claude = fake_claude(
            spool.path(),
            &format!("sleep 30 &\necho $! > {}\nwait", pid_file.display()),
        );
        let mut settings = settings(&spool, claude);
        settings.timeout = Duration::from_millis(400);
        let status = ran(run_collector(&settings, CollectorMode::Forced));
        assert!(status.reason.as_deref().unwrap().contains("did not finish"));

        let helper = std::fs::read_to_string(&pid_file).unwrap();
        let alive = Command::new("/bin/kill")
            .args(["-0", helper.trim()])
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success();
        assert!(!alive, "the helper process {helper} outlived the probe");
    }

    #[cfg(unix)]
    #[test]
    fn a_probe_that_hangs_is_stopped_and_a_held_lock_skips() {
        let spool = TempDir::new().unwrap();
        let claude = fake_claude(spool.path(), "sleep 30");
        let mut settings = settings(&spool, claude);
        settings.timeout = Duration::from_millis(200);
        let started = Instant::now();
        let status = ran(run_collector(&settings, CollectorMode::Forced));
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(status.outcome, CollectorOutcome::Failed);
        assert!(status.reason.as_deref().unwrap().contains("did not finish"));

        let directory = collector_dir(&settings.spool_dir);
        let _held = take_lock(&directory, Duration::from_secs(60)).unwrap();
        assert_eq!(
            run_collector(&settings, CollectorMode::Forced),
            CollectorRun::Skipped("another read is in progress")
        );
    }
}
