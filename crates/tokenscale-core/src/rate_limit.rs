//! Subscription-utilization readings (v0.1.27).
//!
//! Claude Code hands its status line command the account's rate-limit
//! state on stdin: for each window, a used percentage and a reset time.
//! `tokenscale statusline` spools those, and scan ingests the spool into
//! `rate_limit_snapshots`. One [`RateLimitReading`] is one row there:
//! one window, as one session saw it at one moment.
//!
//! Since v0.1.30 a second source exists: the collector reads Claude
//! Code's own usage report (`claude -p "/usage"`), which also carries
//! per-model weekly limits the status line never shows. Every reading
//! names its source and says when it was last known to be current.
//!
//! See `docs/roadmap-budget-connector.md` (D1, D2, D13, D14).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// The five-hour session window.
pub const WINDOW_FIVE_HOUR: &str = "five_hour";
/// The seven-day window.
pub const WINDOW_SEVEN_DAY: &str = "seven_day";
/// A gateway spend limit, reported in place of the subscription windows.
pub const WINDOW_SPEND_LIMIT: &str = "spend_limit";
/// A weekly limit that counts one model's usage only. The model is the
/// reading's `scope`.
pub const WINDOW_SEVEN_DAY_MODEL: &str = "seven_day_model";

/// A window whose length this build has no name for. Its length, in
/// words, is the reading's `scope`, and it is never projected.
pub const WINDOW_UNKNOWN: &str = "unknown";

/// The window name for a length in minutes, when there is one. Codex
/// labels its windows `primary` and `secondary`; the length is what
/// says which is which (D29).
#[must_use]
pub fn window_for_minutes(minutes: i64) -> Option<&'static str> {
    match minutes {
        300 => Some(WINDOW_FIVE_HOUR),
        10_080 => Some(WINDOW_SEVEN_DAY),
        _ => None,
    }
}

/// Provider whose limits Claude Code reports.
pub const PROVIDER_ANTHROPIC: &str = "anthropic";
/// Provider whose limits Codex reports.
pub const PROVIDER_OPENAI: &str = "openai";

/// Whether Claude Code's usage report is the authority on this window,
/// so that a report which does not list it means it does not apply.
/// True of the subscription windows only. A gateway spend limit, or a
/// status line block this build has no name for, is outside the report
/// and is never set aside by one.
#[must_use]
pub fn usage_report_covers(window: &str) -> bool {
    matches!(window, WINDOW_FIVE_HOUR | WINDOW_SEVEN_DAY | WINDOW_SEVEN_DAY_MODEL)
}

/// Reading taken from the status line JSON.
pub const SOURCE_STATUSLINE: &str = "statusline";
/// Reading taken from Claude Code's usage report by the collector.
pub const SOURCE_USAGE_REPORT: &str = "usage_report";
/// Reading taken from a Codex session file, where each response is
/// followed by the account's limit state (v0.1.34).
pub const SOURCE_CODEX_SESSION: &str = "codex_session";

fn default_source() -> String {
    SOURCE_STATUSLINE.to_owned()
}

/// One window's utilization as one session observed it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RateLimitReading {
    pub observed_at: DateTime<Utc>,
    /// Machine that observed it. Utilization is account-wide; readings
    /// are per machine.
    pub host: String,
    pub session_id: String,
    /// One of the `WINDOW_*` constants. Unknown values from a newer
    /// spool are stored as-is.
    pub limit_window: String,
    /// 0 to 100. A spend limit can exceed 100.
    pub used_pct: f64,
    pub resets_at: Option<DateTime<Utc>>,

    /// One of the `SOURCE_*` constants.
    #[serde(default = "default_source")]
    pub source: String,
    /// When the value was last known to be current (D13). For a usage
    /// report that is when it was read. For the status line it is the
    /// last time the reporting session showed API activity: a status
    /// line redraws on a timer and repeats what the session last heard,
    /// so `observed_at` alone says nothing about currency. `None` means
    /// unknown, and an unknown age is never treated as fresh.
    #[serde(default)]
    pub fresh_at: Option<DateTime<Utc>>,
    /// What a scoped window is scoped to, e.g. the model display name
    /// `Fable` for [`WINDOW_SEVEN_DAY_MODEL`]. A window is identified
    /// by `(limit_window, scope)`.
    #[serde(default)]
    pub scope: Option<String>,
    /// Claude Code marks the limit that currently binds. Usage report
    /// only.
    #[serde(default)]
    pub is_active: Option<bool>,
    /// Claude Code's own severity word for the limit. Usage report only.
    #[serde(default)]
    pub severity: Option<String>,

    pub model: Option<String>,
    pub cc_version: Option<String>,
    pub project_dir: Option<String>,
    pub fast_mode: Option<bool>,
    pub effort: Option<String>,

    /// Claude Code's client-side list-price estimate for the session.
    pub reported_session_cost_usd: Option<f64>,
    /// Accumulates across resumes and excludes time the session was not
    /// running, so it is an active-time measure, unlike the span between
    /// a session's first and last event.
    pub session_duration_ms: Option<i64>,
    pub session_api_duration_ms: Option<i64>,

    pub spend_used_usd: Option<f64>,
    pub spend_limit_usd: Option<f64>,
    pub spend_period: Option<String>,
}

impl RateLimitReading {
    /// Whether two readings describe the same window: same name, same
    /// scope.
    #[must_use]
    pub fn same_window(&self, other: &Self) -> bool {
        self.limit_window == other.limit_window && self.scope == other.scope
    }

    /// Order two readings of one window by how current they are: a
    /// known age beats an unknown one, then the newer wins.
    #[must_use]
    pub fn is_more_current_than(&self, other: &Self) -> bool {
        match (self.fresh_at, other.fresh_at) {
            (Some(mine), Some(theirs)) => mine > theirs,
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (None, None) => self.observed_at > other.observed_at,
        }
    }
}
