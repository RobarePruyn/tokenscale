//! The data-source interface the connector's tools are written against
//! (D12 of `docs/roadmap-budget-connector.md`).
//!
//! The tools never see SQLite. They ask a [`BudgetDataSource`] for
//! readings, usage, and rates, and shape the answers. [`crate::local`]
//! implements the trait over the local database and status line spool;
//! the engineering cost service's `/api/v2` is the planned second
//! implementation, with no change to tool names, arguments, or response
//! shapes.

use chrono::{DateTime, NaiveDate, Utc};
use serde::Serialize;
use tokenscale_core::RateLimitReading;

use crate::budget::WindowPoint;

/// Failure inside a data source. The tools turn it into a tool error
/// the calling thread can read; nothing here is recoverable by retrying
/// with different arguments.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct SourceError(pub String);

impl SourceError {
    pub fn from_display(error: impl std::fmt::Display) -> Self {
        Self(error.to_string())
    }
}

pub type SourceResult<T> = std::result::Result<T, SourceError>;

/// One usage bucket from a provider's organization API with its list
/// price, when the model has one on the bucket's day.
#[derive(Debug, Clone, PartialEq)]
pub struct PricedBucket {
    pub bucket: tokenscale_core::ApiUsageBucket,
    pub list_price_usd: Option<f64>,
    /// Fast mode with no fast price on record: priced at Standard.
    pub fast_unsourced: bool,
}

/// API use as the provider's organization endpoints report it: bucket
/// totals, and the cost the provider billed. Never part of the usage
/// cells, which are list-price estimates of subscription use.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ApiUsage {
    /// When the endpoints were last read successfully. `None`: never.
    pub last_collected_at: Option<DateTime<Utc>>,
    pub buckets: Vec<PricedBucket>,
    pub cost_lines: Vec<tokenscale_core::ApiCostLine>,
    /// The operator's own names for projects, by project id.
    pub project_labels: std::collections::BTreeMap<String, String>,
}

/// How current the source's data is after a refresh attempt.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Freshness {
    /// When the source last brought its data current.
    pub as_of: DateTime<Utc>,
    /// True when the last attempt to bring it current failed, so the
    /// answer rests on older data.
    pub stale: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// What a tool is about to read, so a source refreshes no more than
/// that needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshScope {
    /// Utilization windows and their history only.
    Windows,
    /// Usage events (and therefore cost).
    Usage,
}

/// Extra grouping key for usage cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsageGrouping {
    None,
    Project,
    /// One group per session. Several sessions can share a project
    /// directory, so this is the grain that says which thread spent.
    Session,
    /// One group per provider (`anthropic`, `openai`).
    Provider,
}

/// `UsageQuery::provider` value that lifts the provider filter.
pub const ALL_PROVIDERS: &str = "all";

/// Which usage to return.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UsageQuery {
    pub from: Option<DateTime<Utc>>,
    pub to: Option<DateTime<Utc>>,
    pub session_id: Option<String>,
    pub project_id: Option<String>,
    /// Whose usage to count. `None` is the default, Claude only, so
    /// figures that existed before Codex was ingested do not shift
    /// (D30). A provider name selects that provider; [`ALL_PROVIDERS`]
    /// selects every one.
    pub provider: Option<String>,
}

/// One cell of list-price usage: a (group, model, subagent, speed)
/// combination.
#[derive(Debug, Clone, PartialEq)]
pub struct UsageCell {
    pub group_key: Option<String>,
    pub model: String,
    pub is_sidechain: bool,
    pub is_fast: bool,
    pub events: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_5m_tokens: u64,
    pub cache_write_1h_tokens: u64,
    pub cost_usd: f64,
    pub events_missing_pricing: u64,
    /// Fast-mode events priced at the standard rate because no sourced
    /// fast-mode rate covers their model and date (D18).
    pub events_fast_premium_unsourced: u64,
    /// Local entries with a placeholder model (`<synthetic>`): no
    /// request was made and nothing was billed.
    pub events_non_billable: u64,
    /// Events with no subagent flag recorded; they are counted as
    /// main-thread traffic.
    pub events_missing_captures: u64,
    pub first_event_at: Option<DateTime<Utc>>,
    pub last_event_at: Option<DateTime<Utc>>,
}

/// How the connector decided which session is asking (D6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionResolution {
    /// The caller passed `session_id`. Authoritative.
    Argument,
    /// Inferred: the session most recently seen in the caller's project
    /// directory.
    ProjectDir,
}

/// A session picked by inference.
#[derive(Debug, Clone, PartialEq)]
pub struct InferredSession {
    pub session_id: String,
    /// More than one session was recently active in the same project
    /// directory, so the pick may be the wrong one.
    pub ambiguous: bool,
}

/// What Claude Code itself last reported about a session, through the
/// status line.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SessionReport {
    pub observed_at: DateTime<Utc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fast_mode: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_dir: Option<String>,
    /// Claude Code's own client-side cost estimate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reported_cost_usd: Option<f64>,
    /// Active time: accumulates across resumes, excludes idle time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_duration_ms: Option<i64>,
}

/// How many events a session has in one project directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionProject {
    pub session_id: String,
    pub project_id: Option<String>,
    pub events: u64,
}

/// A session's most recent main-thread request.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LatestRequest {
    pub at: DateTime<Utc>,
    pub model: String,
    /// Tokens the request sent (input, cache reads, cache writes): the
    /// size of the thread's context at that request.
    pub context_tokens: u64,
    pub output_tokens: u64,
    /// List price of that one request.
    pub cost_usd: f64,
    #[serde(skip)]
    pub is_priced: bool,
}

/// The state of a source's usage report reader (the collector), for
/// sources that have one (D14).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ReportReader {
    /// Whether reading is switched on for this installation.
    pub enabled: bool,
    pub last_attempt_at: Option<DateTime<Utc>>,
    pub last_success_at: Option<DateTime<Utc>>,
    /// The last attempt failed.
    pub failed: bool,
    /// The reader stopped itself (a read used tokens).
    pub suspended: bool,
    /// Why it failed or is suspended, or a caveat on a good read.
    pub reason: Option<String>,
    /// `(window, scope)` of every window the last good report listed.
    pub windows_listed: Vec<(String, Option<String>)>,
    /// Rows of the last good report that were not understood.
    pub rows_skipped: Vec<String>,
    /// Whether the account has extra usage switched on.
    pub extra_usage_enabled: Option<bool>,
    pub cc_version: Option<String>,
}

/// One priced model, as of a date.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelRate {
    pub model: String,
    pub display_name: String,
    pub valid_from: String,
    pub input_usd_per_mtok: f64,
    pub output_usd_per_mtok: f64,
    pub cache_read_usd_per_mtok: f64,
    pub cache_write_5m_multiplier: f64,
    pub cache_write_1h_multiplier: f64,
}

/// The price list in force, with its provenance.
#[derive(Debug, Clone, PartialEq)]
pub struct RateCard {
    pub file_version: Option<String>,
    pub file_published: Option<String>,
    /// Latest row per model whose `valid_from` is on or before the
    /// requested date.
    pub rates: Vec<ModelRate>,
}

/// Where the connector's numbers come from.
///
/// Implementations are used from one task at a time (the stdio server
/// handles requests in order), so the futures need not be `Send`.
#[allow(async_fn_in_trait)]
pub trait BudgetDataSource {
    /// Bring the data in `scope` current where that is worth its cost,
    /// and say how current it now is. Called at the start of every
    /// tool.
    async fn refresh(&self, scope: RefreshScope) -> Freshness;

    /// The most current reading of each utilization window (a window is
    /// a name plus a scope), whichever session, machine, or source
    /// supplied it. A reading of known age beats one of unknown age.
    async fn latest_windows(&self) -> SourceResult<Vec<RateLimitReading>>;

    /// The readings of one window (`window` plus `scope`) known current
    /// at or after `since`, oldest first. Readings of unknown age are
    /// left out (D13).
    async fn window_history(
        &self,
        window: &str,
        scope: Option<&str>,
        since: DateTime<Utc>,
    ) -> SourceResult<Vec<WindowPoint>>;

    /// The most current reading of each of another provider's windows
    /// (D29, D30). Claude's own come from [`Self::latest_windows`], and
    /// the two are never merged. A source with no such provider returns
    /// nothing.
    async fn provider_windows(&self, _provider: &str) -> SourceResult<Vec<RateLimitReading>> {
        Ok(Vec::new())
    }

    /// [`Self::window_history`] for another provider's window.
    async fn provider_window_history(
        &self,
        _provider: &str,
        _window: &str,
        _scope: Option<&str>,
        _since: DateTime<Utc>,
    ) -> SourceResult<Vec<WindowPoint>> {
        Ok(Vec::new())
    }

    /// Stored API usage and billed cost of `source` (for example
    /// `openai_api`) from `from` on. This reads what a separate collect
    /// command stored; a budget source never holds the provider's key.
    async fn api_usage(&self, _source: &str, _from: DateTime<Utc>) -> SourceResult<ApiUsage> {
        Ok(ApiUsage::default())
    }

    /// The state of the usage report reader, or `None` when this source
    /// has no such reader.
    fn report_reader(&self) -> Option<ReportReader>;

    /// Which project directories the matching sessions worked in.
    async fn session_projects(&self, query: &UsageQuery) -> SourceResult<Vec<SessionProject>>;

    /// A session's most recent main-thread request, priced.
    async fn latest_request(&self, session_id: &str) -> SourceResult<Option<LatestRequest>>;

    /// List-price usage for the matching events.
    async fn usage(
        &self,
        query: &UsageQuery,
        grouping: UsageGrouping,
    ) -> SourceResult<Vec<UsageCell>>;

    /// The session most recently active in `project_dir`, if any.
    async fn infer_session(&self, project_dir: &str) -> SourceResult<Option<InferredSession>>;

    /// What Claude Code last reported about a session.
    async fn session_report(&self, session_id: &str) -> SourceResult<Option<SessionReport>>;

    /// Prices in force on `on`.
    fn rate_card(&self, on: NaiveDate) -> RateCard;

    /// The routing tier Steward assigns a model, when tier assignments
    /// are available to this source. The local source has none.
    fn tier_of(&self, model: &str) -> Option<String>;
}
