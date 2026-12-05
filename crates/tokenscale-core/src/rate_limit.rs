//! Subscription-utilization readings (v0.1.27).
//!
//! Claude Code hands its status line command the account's rate-limit
//! state on stdin: for each window, a used percentage and a reset time.
//! `tokenscale statusline` spools those, and scan ingests the spool into
//! `rate_limit_snapshots`. One [`RateLimitReading`] is one row there:
//! one window, as one session saw it at one moment.
//!
//! See `docs/roadmap-budget-connector.md` (D1, D2).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// The five-hour session window.
pub const WINDOW_FIVE_HOUR: &str = "five_hour";
/// The seven-day window.
pub const WINDOW_SEVEN_DAY: &str = "seven_day";
/// A gateway spend limit, reported in place of the subscription windows.
pub const WINDOW_SPEND_LIMIT: &str = "spend_limit";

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
