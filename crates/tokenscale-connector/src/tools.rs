//! The connector's tools (D5): `budget_status`, `session_cost`,
//! `usage_summary`, `model_rates`. Read-only, compact, and written
//! against [`BudgetDataSource`], never against a database.
//!
//! Every response carries `as_of` and `stale`. Costs are list price:
//! what the tokens would cost on the API, which is the common unit for
//! comparing models and sessions, not what a subscriber is billed.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use chrono::{DateTime, Duration, Utc};
use serde_json::{json, Map, Value};

use tokenscale_core::rate_limit::{PROVIDER_OPENAI, WINDOW_FIVE_HOUR, WINDOW_SEVEN_DAY};
use tokenscale_core::RateLimitReading;

use crate::budget::{
    assess_window, pressure_driver, recommend, round_to, BudgetThresholds, DriverReason, Pressure,
    WindowAssessment, WindowStatus, REGIME_METERED, REGIME_SUBSCRIPTION,
};
use crate::source::{
    ApiUsage, BudgetDataSource, ModelRate, RefreshScope, ReportReader, SessionResolution, SourceError,
    UsageCell, UsageGrouping, UsageQuery, ALL_PROVIDERS,
};

pub const TOOL_BUDGET_STATUS: &str = "budget_status";
pub const TOOL_SESSION_COST: &str = "session_cost";
pub const TOOL_USAGE_SUMMARY: &str = "usage_summary";
pub const TOOL_MODEL_RATES: &str = "model_rates";

/// Claude Code's model aliases, cheapest family first. The connector
/// maps each to the newest priced model of that family.
const ALIAS_FAMILIES: [&str; 4] = ["haiku", "sonnet", "opus", "fable"];

const DEFAULT_SUMMARY_DAYS: i64 = 7;
const MAX_SUMMARY_DAYS: i64 = 366;
const MAX_PERIOD_HOURS: i64 = MAX_SUMMARY_DAYS * 24;

/// How far back a window's history is read for its burn rate: longer
/// than the longest window, so the value in force when the lookback
/// began is in it.
const HISTORY_LOOKBACK_DAYS: i64 = 8;
const DEFAULT_SUMMARY_LIMIT: i64 = 10;
/// How many of a session's further project directories a session row
/// names before it counts the rest.
const MAX_OTHER_PROJECTS: usize = 3;
const MAX_SUMMARY_LIMIT: i64 = 50;

/// Days of usage the rate comparison takes its token mix from.
const BLEND_LOOKBACK_DAYS: i64 = 30;

/// What a tool call needs beside its arguments.
#[derive(Debug, Clone)]
pub struct ToolContext {
    /// `CLAUDE_PROJECT_DIR` of the Claude Code session that started the
    /// server; the fallback for session inference (D6).
    pub project_dir: Option<String>,
    pub thresholds: BudgetThresholds,
    pub now: DateTime<Utc>,
}

/// Why a tool call produced no answer.
#[derive(Debug, thiserror::Error)]
pub enum ToolError {
    /// No tool by that name. A protocol error, not a tool result.
    #[error("Unknown tool: {0}")]
    UnknownTool(String),
    /// An argument had an unusable value. Reported as a tool result so
    /// the calling thread can correct itself.
    #[error("{0}")]
    InvalidArgument(String),
    #[error("{0}")]
    Source(#[from] SourceError),
}

/// The `tools/list` payload: name, description, input schema, and
/// annotations for each tool, in a fixed order.
#[must_use]
pub fn tool_definitions() -> Vec<Value> {
    let read_only = json!({ "readOnlyHint": true, "idempotentHint": true, "openWorldHint": false });
    let session_id = json!({
        "type": "string",
        "description": "This Claude Code session's id. The tokenscale hook prints it into context at session start. Omit to let the server infer the session from the project directory, which can pick the wrong one when several sessions share a directory."
    });
    let hours = json!({ "type": "integer", "minimum": 1, "maximum": MAX_PERIOD_HOURS, "description": "How many hours back from now. Give at most one of days, hours, since." });
    let since = json!({ "type": "string", "description": "Start of the period as an RFC 3339 timestamp, e.g. 2026-12-07T09:00:00Z. Give at most one of days, hours, since." });
    vec![
        json!({
            "name": TOOL_BUDGET_STATUS,
            "title": "Subscription budget status",
            "description": "Current subscription utilization. Every limit Claude Code reports: the five-hour and seven-day windows and any per-model weekly limit, each with percent used, time to reset, when the figure was last known current, burn rate, the projection at reset on both the recent-burn and window-average basis, and the burn rate that would keep it under the critical threshold. Names the limit that binds and returns one pressure level (none, watch, high, critical) with advice on subagent model and effort, plus the operator's policy. A window with no usable reading is still listed, with a status and the reason. When Codex is in use, its own limits are reported in a separate openai section that never changes the pressure level. Call before starting heavy work (large refactors, many subagents, long research) and when deciding which model a subagent should use. Percentages only, account-wide.",
            "inputSchema": {
                "type": "object",
                "properties": { "session_id": session_id },
                "additionalProperties": false
            },
            "annotations": read_only
        }),
        json!({
            "name": TOOL_SESSION_COST,
            "title": "Cost of this session",
            "description": "What one session has cost at API list price: total, by model, the share spent by subagents, and any metered fast-mode share. With hours or since, only that recent period. Also the size of the session's context at its latest main-thread request, the number of requests in the period, and the mean and latest cost per request, which prices one more turn of a loop or one more review. Cost follows context size times number of requests far more than output volume.",
            "inputSchema": {
                "type": "object",
                "properties": { "session_id": session_id, "hours": hours, "since": since },
                "additionalProperties": false
            },
            "annotations": read_only
        }),
        json!({
            "name": TOOL_USAGE_SUMMARY,
            "title": "Usage over a period",
            "description": "List-price cost and tokens over a recent period, grouped by model, by project, by session, or by provider. Claude usage only unless provider says otherwise. source=openai_api is a different report: OpenAI API use with the cost OpenAI billed, which is real money and is never part of the other figures. group_by=session with hours answers which sessions drove the last few hours of burn: each row carries the session id, its project directory, its models, and its share of the period's cost. Several sessions can share one project directory, so project grouping cannot answer that.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "days": { "type": "integer", "minimum": 1, "maximum": MAX_SUMMARY_DAYS, "description": "How many days back from now. Default 7 when hours and since are absent." },
                    "hours": hours,
                    "since": since,
                    "group_by": { "type": "string", "enum": ["model", "project", "session", "provider"], "description": "Default model." },
                    "provider": { "type": "string", "enum": ["anthropic", "openai", "all"], "description": "Whose usage to count: anthropic (Claude, the default), openai (Codex), or all. group_by=provider defaults to all." },
                    "source": { "type": "string", "enum": ["openai_api"], "description": "Report OpenAI API use instead: billed cost, a list-price check, tokens and requests, in whole UTC days (default 30). With it group_by is model, project, key or day, and provider, project and hours are not accepted." },
                    "project": { "type": "string", "description": "Only this project (its working directory path, as shown by group_by=project)." },
                    "limit": { "type": "integer", "minimum": 1, "maximum": MAX_SUMMARY_LIMIT, "description": "Rows to return before the rest are rolled into one. Default 10." }
                },
                "additionalProperties": false
            },
            "annotations": read_only
        }),
        json!({
            "name": TOOL_MODEL_RATES,
            "title": "Model prices and relative cost",
            "description": "Current list prices for the model aliases (haiku, sonnet, opus, fable) and how many times more each costs than the cheapest, at this account's recent token mix. The four aliases are always returned. Use when choosing a subagent model.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "models": { "type": "array", "items": { "type": "string" }, "description": "Full model ids to include beside the aliases, e.g. claude-opus-4-1. The aliases need not be listed." }
                },
                "additionalProperties": false
            },
            "annotations": read_only
        }),
    ]
}

/// Run a tool. `arguments` is the `tools/call` arguments object (or
/// null when the caller sent none).
pub async fn call_tool<S: BudgetDataSource>(
    source: &S,
    context: &ToolContext,
    name: &str,
    arguments: &Value,
) -> Result<Value, ToolError> {
    let empty = Map::new();
    let arguments = match arguments {
        Value::Null => &empty,
        Value::Object(map) => map,
        _ => {
            return Err(ToolError::InvalidArgument(
                "arguments must be an object".to_owned(),
            ))
        }
    };
    match name {
        TOOL_BUDGET_STATUS => budget_status(source, context, arguments).await,
        TOOL_SESSION_COST => session_cost(source, context, arguments).await,
        TOOL_USAGE_SUMMARY => usage_summary(source, context, arguments).await,
        TOOL_MODEL_RATES => model_rates(source, context, arguments).await,
        other => Err(ToolError::UnknownTool(other.to_owned())),
    }
}

// ---------------------------------------------------------------------
// Argument helpers
// ---------------------------------------------------------------------

fn optional_string(arguments: &Map<String, Value>, key: &str) -> Result<Option<String>, ToolError> {
    match arguments.get(key) {
        // An empty string is an omitted argument, not a session named "".
        Some(Value::String(value)) if !value.trim().is_empty() => Ok(Some(value.trim().to_owned())),
        None | Some(Value::Null | Value::String(_)) => Ok(None),
        Some(_) => Err(ToolError::InvalidArgument(format!("{key} must be a string"))),
    }
}

fn optional_integer(
    arguments: &Map<String, Value>,
    key: &str,
    minimum: i64,
    maximum: i64,
) -> Result<Option<i64>, ToolError> {
    match arguments.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => match value.as_i64() {
            Some(number) if (minimum..=maximum).contains(&number) => Ok(Some(number)),
            _ => Err(ToolError::InvalidArgument(format!(
                "{key} must be an integer from {minimum} to {maximum}"
            ))),
        },
    }
}

/// The period a tool was asked about.
struct Period {
    from: DateTime<Utc>,
    hours: f64,
    /// `days`, when the period was given in days.
    days: Option<i64>,
    label: Value,
}

/// Read `days`, `hours`, or `since`. At most one may be given; with
/// none, `default_days` applies, or there is no period.
#[allow(clippy::cast_precision_loss)]
fn period_argument(
    arguments: &Map<String, Value>,
    now: DateTime<Utc>,
    default_days: Option<i64>,
) -> Result<Option<Period>, ToolError> {
    let days = optional_integer(arguments, "days", 1, MAX_SUMMARY_DAYS)?;
    let hours = optional_integer(arguments, "hours", 1, MAX_PERIOD_HOURS)?;
    let since = optional_string(arguments, "since")?;
    let given = usize::from(days.is_some()) + usize::from(hours.is_some()) + usize::from(since.is_some());
    if given > 1 {
        return Err(ToolError::InvalidArgument(
            "Give at most one of days, hours, since.".to_owned(),
        ));
    }
    if let Some(since) = since {
        let from = DateTime::parse_from_rfc3339(&since)
            .map_err(|_| {
                ToolError::InvalidArgument(format!(
                    "since must be an RFC 3339 timestamp such as 2026-12-07T09:00:00Z, not {since:?}"
                ))
            })?
            .with_timezone(&Utc);
        if from >= now {
            return Err(ToolError::InvalidArgument("since must be in the past".to_owned()));
        }
        if now - from > Duration::hours(MAX_PERIOD_HOURS) {
            return Err(ToolError::InvalidArgument(format!(
                "since must be within the last {MAX_SUMMARY_DAYS} days"
            )));
        }
        let hours = (now - from).num_seconds() as f64 / 3600.0;
        return Ok(Some(Period {
            from,
            hours,
            days: None,
            label: json!({ "since": from, "hours": round_to(hours, 2), "from": from, "to": now }),
        }));
    }
    if let Some(hours) = hours {
        let from = now - Duration::hours(hours);
        return Ok(Some(Period {
            from,
            hours: hours as f64,
            days: None,
            label: json!({ "hours": hours, "from": from, "to": now }),
        }));
    }
    Ok(days.or(default_days).map(|days| {
        let from = now - Duration::days(days);
        Period {
            from,
            hours: (days * 24) as f64,
            days: Some(days),
            label: json!({ "days": days, "from": from, "to": now }),
        }
    }))
}

/// Split cells into billable usage and Claude Code's local placeholder
/// entries (model `<synthetic>` and the like), which made no request,
/// carry no tokens, and are not a pricing gap. Returns the billable
/// cells and how many placeholder entries were set aside.
fn billable_only(cells: Vec<UsageCell>) -> (Vec<UsageCell>, u64) {
    let (local, billable): (Vec<UsageCell>, Vec<UsageCell>) = cells
        .into_iter()
        .partition(|cell| cell.model.starts_with('<'));
    let set_aside = local.iter().map(|cell| cell.events).sum();
    (billable, set_aside)
}

fn non_billable_note(set_aside: u64) -> Option<String> {
    (set_aside > 0).then(|| {
        format!(
            "Left out of the counts: {set_aside} local entr{} Claude Code wrote with a placeholder model (\"<synthetic>\"), which made no request and cost nothing.",
            if set_aside == 1 { "y" } else { "ies" }
        )
    })
}

struct ResolvedSession {
    session_id: String,
    resolved_by: SessionResolution,
    ambiguous: bool,
}

/// D6: the argument is authoritative; inference from the project
/// directory is the fallback.
async fn resolve_session<S: BudgetDataSource>(
    source: &S,
    context: &ToolContext,
    arguments: &Map<String, Value>,
) -> Result<Option<ResolvedSession>, ToolError> {
    if let Some(session_id) = optional_string(arguments, "session_id")? {
        return Ok(Some(ResolvedSession {
            session_id,
            resolved_by: SessionResolution::Argument,
            ambiguous: false,
        }));
    }
    let Some(project_dir) = context.project_dir.as_deref() else {
        return Ok(None);
    };
    Ok(source
        .infer_session(project_dir)
        .await?
        .map(|inferred| ResolvedSession {
            session_id: inferred.session_id,
            resolved_by: SessionResolution::ProjectDir,
            ambiguous: inferred.ambiguous,
        }))
}

fn session_identity(resolved: &ResolvedSession) -> Value {
    let mut identity = json!({
        "session_id": resolved.session_id,
        "resolved_by": resolved.resolved_by,
    });
    if resolved.ambiguous {
        identity["ambiguous"] = json!(true);
        identity["note"] = json!(
            "Several sessions were recently active in this project directory; this is the most recent. Pass session_id to be sure."
        );
    }
    identity
}

// ---------------------------------------------------------------------
// Aggregation helpers
// ---------------------------------------------------------------------

#[derive(Debug, Default, Clone)]
struct Totals {
    events: u64,
    input_tokens: u64,
    output_tokens: u64,
    cache_read_tokens: u64,
    cache_write_tokens: u64,
    cost_usd: f64,
    events_missing_pricing: u64,
    events_fast_premium_unsourced: u64,
    events_missing_captures: u64,
}

impl Totals {
    fn add(&mut self, cell: &UsageCell) {
        self.events += cell.events;
        self.input_tokens += cell.input_tokens;
        self.output_tokens += cell.output_tokens;
        self.cache_read_tokens += cell.cache_read_tokens;
        self.cache_write_tokens += cell.cache_write_5m_tokens + cell.cache_write_1h_tokens;
        self.cost_usd += cell.cost_usd;
        self.events_missing_pricing += cell.events_missing_pricing;
        self.events_fast_premium_unsourced += cell.events_fast_premium_unsourced;
        self.events_missing_captures += cell.events_missing_captures;
    }

    fn merge(&mut self, other: &Self) {
        self.events += other.events;
        self.input_tokens += other.input_tokens;
        self.output_tokens += other.output_tokens;
        self.cache_read_tokens += other.cache_read_tokens;
        self.cache_write_tokens += other.cache_write_tokens;
        self.cost_usd += other.cost_usd;
        self.events_missing_pricing += other.events_missing_pricing;
        self.events_fast_premium_unsourced += other.events_fast_premium_unsourced;
        self.events_missing_captures += other.events_missing_captures;
    }

    fn to_json(&self) -> Value {
        json!({
            "cost_usd": usd(self.cost_usd),
            "events": self.events,
            "tokens": {
                "input": self.input_tokens,
                "output": self.output_tokens,
                "cache_read": self.cache_read_tokens,
                "cache_write": self.cache_write_tokens,
            },
        })
    }
}

fn total_of<'a>(cells: impl IntoIterator<Item = &'a UsageCell>) -> Totals {
    let mut totals = Totals::default();
    for cell in cells {
        totals.add(cell);
    }
    totals
}

fn usd(value: f64) -> f64 {
    round_to(value, if value.abs() < 1.0 { 4 } else { 2 })
}

#[allow(clippy::cast_precision_loss)]
fn percent(part: f64, whole: f64) -> f64 {
    if whole > 0.0 {
        round_to(part / whole * 100.0, 1)
    } else {
        0.0
    }
}

#[allow(clippy::cast_precision_loss)]
fn percent_of_counts(part: u64, whole: u64) -> f64 {
    percent(part as f64, whole as f64)
}

/// The share of a set of cells that subagents and fast mode account
/// for.
fn shares(cells: &[UsageCell], totals: &Totals) -> (Value, Value) {
    let subagent = total_of(cells.iter().filter(|cell| cell.is_sidechain));
    let fast = total_of(cells.iter().filter(|cell| cell.is_fast));
    (
        json!({
            "cost_usd": usd(subagent.cost_usd),
            "cost_pct": percent(subagent.cost_usd, totals.cost_usd),
            "events_pct": percent_of_counts(subagent.events, totals.events),
            "output_tokens_pct": percent_of_counts(subagent.output_tokens, totals.output_tokens),
        }),
        json!({
            "cost_usd": usd(fast.cost_usd),
            "cost_pct": percent(fast.cost_usd, totals.cost_usd),
            "events": fast.events,
        }),
    )
}

fn unpriced_note(totals: &Totals) -> Option<String> {
    (totals.events_missing_pricing > 0).then(|| {
        format!(
            "{} event(s) used a model with no price row and are counted as zero cost.",
            totals.events_missing_pricing
        )
    })
}

fn fast_unsourced_note(totals: &Totals) -> Option<String> {
    (totals.events_fast_premium_unsourced > 0).then(|| {
        format!(
            "{} fast-mode event(s) have no sourced fast-mode rate for their model and date and are priced at the standard rate, so metered_fast_share understates.",
            totals.events_fast_premium_unsourced
        )
    })
}

fn captures_note(totals: &Totals) -> Option<String> {
    (totals.events_missing_captures > 0).then(|| {
        format!(
            "{} of {} event(s) were ingested before the subagent flag was captured and count as main-thread traffic, so subagent_share understates. `tokenscale backfill captures` fills them in.",
            totals.events_missing_captures, totals.events
        )
    })
}

fn envelope(as_of: DateTime<Utc>, stale: bool) -> Map<String, Value> {
    let mut map = Map::new();
    map.insert("as_of".to_owned(), json!(as_of));
    map.insert("stale".to_owned(), json!(stale));
    map
}

fn push_note(notes: &mut Vec<String>, note: Option<String>) {
    if let Some(note) = note {
        notes.push(note);
    }
}

// ---------------------------------------------------------------------
// budget_status
// ---------------------------------------------------------------------

fn window_label(window: &str, scope: Option<&str>) -> String {
    let name = match window {
        WINDOW_FIVE_HOUR => "five-hour",
        WINDOW_SEVEN_DAY | tokenscale_core::rate_limit::WINDOW_SEVEN_DAY_MODEL => "seven-day",
        other => other,
    };
    match scope {
        Some(scope) => format!("{name} limit for {scope}"),
        None => format!("{name} limit"),
    }
}

/// Whether the newest good usage report replaces `reading`: the report
/// is newer than the reading and does not list its window. Claude Code
/// drops a limit from the report when it no longer applies, and an older
/// reading must not stand in for it.
fn superseded_by_report(reading: &RateLimitReading, reader: Option<&ReportReader>) -> bool {
    let Some(read_at) = reader.and_then(|reader| reader.last_success_at) else {
        return false;
    };
    if !tokenscale_core::rate_limit::usage_report_covers(&reading.limit_window) {
        return false;
    }
    let older = reading.fresh_at.is_none_or(|fresh_at| fresh_at < read_at);
    let listed = reader.is_some_and(|reader| {
        reader
            .windows_listed
            .iter()
            .any(|(window, scope)| *window == reading.limit_window && *scope == reading.scope)
    });
    older && !listed
}

/// An entry for a window nothing usable is known about, so that it is
/// never simply missing from the answer.
fn absent_window(
    window: &str,
    reader: Option<&ReportReader>,
    any_reading: bool,
) -> Value {
    let (status, reason) = match reader.and_then(|reader| reader.last_success_at) {
        Some(read_at) => (
            WindowStatus::NotReported,
            format!(
                "Claude Code's usage report, read at {}, lists no {}. Either none applies to this account at present or the report leaves it out; the two cannot be told apart from the report.",
                read_at.format("%Y-%m-%dT%H:%MZ"),
                window_label(window, None)
            ),
        ),
        None if any_reading => (
            WindowStatus::NotReported,
            format!(
                "No session's status line currently reports a {}. Claude Code drops a window from the status line once its reset time passes and reports it again after the session's next response.",
                window_label(window, None)
            ),
        ),
        None => (
            WindowStatus::NoReading,
            "No utilization source has supplied a reading yet.".to_owned(),
        ),
    };
    json!({ "window": window, "status": status, "status_reason": reason })
}

/// The state of the usage report reader as the answer shows it, and the
/// notes it calls for.
fn reader_section(reader: &ReportReader, notes: &mut Vec<String>) -> Value {
    let status = if reader.suspended {
        "suspended"
    } else if !reader.enabled {
        "off"
    } else if reader.failed {
        "failed"
    } else if reader.last_success_at.is_some() {
        "ok"
    } else {
        "not_run_yet"
    };
    let mut section = json!({ "status": status });
    if let Some(at) = reader.last_success_at {
        section["last_read_at"] = json!(at);
    }
    if let Some(at) = reader.last_attempt_at {
        section["last_attempt_at"] = json!(at);
    }
    if let Some(reason) = &reader.reason {
        section["reason"] = json!(reason);
    }
    if let Some(version) = &reader.cc_version {
        section["claude_code_version"] = json!(version);
    }
    if !reader.rows_skipped.is_empty() {
        section["rows_not_understood"] = json!(reader.rows_skipped);
    }

    let last_good = reader.last_success_at.map_or_else(
        || "there is no earlier good read".to_owned(),
        |at| format!("figures from the usage report are from the last good read at {}", at.format("%Y-%m-%dT%H:%MZ")),
    );
    match status {
        "failed" => notes.push(format!(
            "The last read of Claude Code's usage report failed ({}); {last_good}.",
            reader.reason.as_deref().unwrap_or("no reason recorded")
        )),
        "suspended" => notes.push(format!(
            "The usage report reader has stopped itself: {} Until it is run again, {last_good}.",
            reader.reason.as_deref().unwrap_or("a read used tokens.")
        )),
        "off" => notes.push(
            "Only the windows listed are visible to tokenscale. Claude Code's status line does not report per-model weekly limits or extra usage, and does not run in the VS Code extension; do not assume the figures here are the only caps. Reading Claude Code's usage report covers both: set [collector] enabled = true in the tokenscale config."
                .to_owned(),
        ),
        _ => {
            if !reader.rows_skipped.is_empty() {
                notes.push(format!(
                    "{} row(s) of the usage report were not understood and are left out; the report format may have changed.",
                    reader.rows_skipped.len()
                ));
            }
            if status == "ok" {
                if let Some(reason) = &reader.reason {
                    notes.push(format!("Usage report reader: {reason}."));
                }
            }
        }
    }
    section
}

/// Another provider's limits as a section of their own (D30). Its
/// pressure is judged by the same thresholds and reported beside
/// Claude's, never folded into it: the response's `pressure`,
/// `pressure_driver`, `stale` flag and advice are built before this is
/// called and do not read it. `None` when the provider has no readings,
/// so an account without Codex sees no change.
async fn provider_section<S: BudgetDataSource>(
    source: &S,
    context: &ToolContext,
    provider: &str,
) -> Result<Option<Value>, ToolError> {
    let readings = source.provider_windows(provider).await?;
    if readings.is_empty() {
        return Ok(None);
    }
    let mut assessments: Vec<WindowAssessment> = Vec::with_capacity(readings.len());
    for reading in &readings {
        let history = match reading.fresh_at {
            Some(fresh_at) => {
                source
                    .provider_window_history(
                        provider,
                        &reading.limit_window,
                        reading.scope.as_deref(),
                        fresh_at - Duration::days(HISTORY_LOOKBACK_DAYS),
                    )
                    .await?
            }
            None => Vec::new(),
        };
        assessments.push(assess_window(reading, &history, context.now, &context.thresholds));
    }
    let driver = pressure_driver(&assessments);
    let pressure = driver.map_or(Pressure::None, |(index, _)| assessments[index].pressure);
    let driver_is_current =
        driver.is_some_and(|(index, _)| assessments[index].status == WindowStatus::Ok);

    let mut section = json!({
        "product": "Codex",
        "pressure": pressure,
        "stale": !driver_is_current,
        "windows": assessments,
    });
    if let Some((index, _)) = driver {
        let assessment = &assessments[index];
        let mut driver_section = json!({
            "window": assessment.window,
            "used_pct": assessment.used_pct,
            "status": assessment.status,
        });
        if let Some(scope) = &assessment.scope {
            driver_section["scope"] = json!(scope);
        }
        if let Some(basis) = assessment.pressure_basis {
            driver_section["pressure_basis"] = json!(basis);
        }
        section["pressure_driver"] = driver_section;
    }
    let mut notes = vec![
        "These are Codex's limits under its ChatGPT sign-in, separate from Claude's. They do not change the pressure level, pressure driver or advice of this answer, and Claude's level says nothing about Codex."
            .to_owned(),
        "Read from Codex's own session files, so each figure is as old as the last Codex response. When Codex has been idle the figures are stale, and usage since then is not in them."
            .to_owned(),
    ];
    if !driver_is_current {
        notes.push(
            "No Codex figure here is known to be current, so this section's pressure level describes the last reading, not the present."
                .to_owned(),
        );
    }
    section["notes"] = json!(notes);
    Ok(Some(section))
}

#[allow(clippy::too_many_lines)] // One response, assembled top to bottom.
async fn budget_status<S: BudgetDataSource>(
    source: &S,
    context: &ToolContext,
    arguments: &Map<String, Value>,
) -> Result<Value, ToolError> {
    let resolved = resolve_session(source, context, arguments).await?;
    let freshness = source.refresh(RefreshScope::Windows).await;
    let reader = source.report_reader();
    let all_readings = source.latest_windows().await?;
    let any_reading = !all_readings.is_empty();
    let readings: Vec<RateLimitReading> = all_readings
        .into_iter()
        .filter(|reading| !superseded_by_report(reading, reader.as_ref()))
        .collect();
    let mut notes = Vec::new();
    push_note(&mut notes, freshness.note.clone());

    let mut assessments: Vec<WindowAssessment> = Vec::with_capacity(readings.len());
    for reading in &readings {
        let history = match reading.fresh_at {
            Some(fresh_at) => {
                source
                    .window_history(
                        &reading.limit_window,
                        reading.scope.as_deref(),
                        fresh_at - Duration::days(HISTORY_LOOKBACK_DAYS),
                    )
                    .await?
            }
            None => Vec::new(),
        };
        assessments.push(assess_window(reading, &history, context.now, &context.thresholds));
    }

    let has_subscription_window = assessments
        .iter()
        .any(|assessment| assessment.regime == REGIME_SUBSCRIPTION);
    let regime = if has_subscription_window || assessments.is_empty() {
        REGIME_SUBSCRIPTION
    } else {
        REGIME_METERED
    };
    let driver = pressure_driver(&assessments);
    let pressure = driver.map_or(Pressure::None, |(index, _)| assessments[index].pressure);
    // The answer is stale unless the window it rests on is known current.
    let driver_is_current =
        driver.is_some_and(|(index, _)| assessments[index].status == WindowStatus::Ok);

    let mut response = envelope(
        assessments
            .iter()
            .filter_map(|assessment| assessment.current_as_of)
            .max()
            .unwrap_or(freshness.as_of),
        freshness.stale || !driver_is_current,
    );
    response.insert("regime".to_owned(), json!(regime));
    response.insert("pressure".to_owned(), json!(pressure));
    if let Some((index, reason)) = driver {
        let assessment = &assessments[index];
        let mut section = json!({
            "window": assessment.window,
            "reason": reason,
            "used_pct": assessment.used_pct,
            "status": assessment.status,
        });
        if let Some(scope) = &assessment.scope {
            section["scope"] = json!(scope);
        }
        if let Some(basis) = assessment.pressure_basis {
            section["pressure_basis"] = json!(basis);
        }
        response.insert("pressure_driver".to_owned(), section);
    }

    // Every window, including the ones nothing is known about. A
    // gateway spend limit stands in place of the subscription windows,
    // so their absence there is not worth an entry.
    let mut windows: Vec<Value> = assessments.iter().map(|assessment| json!(assessment)).collect();
    if regime == REGIME_SUBSCRIPTION {
        for window in [WINDOW_FIVE_HOUR, WINDOW_SEVEN_DAY] {
            let present = assessments
                .iter()
                .any(|assessment| assessment.window == window && assessment.scope.is_none());
            if !present {
                windows.push(absent_window(window, reader.as_ref(), any_reading));
            }
        }
    }
    response.insert("windows".to_owned(), json!(windows));
    if let Some(section) = provider_section(source, context, PROVIDER_OPENAI).await? {
        response.insert(PROVIDER_OPENAI.to_owned(), section);
    }

    if assessments.is_empty() {
        notes.push(
            "No utilization readings yet. Two sources exist. The status line: set \"statusLine\": {\"type\": \"command\", \"command\": \"tokenscale statusline\"} in ~/.claude/settings.json; it reports in terminal sessions, for subscription plans, after a session's first response. Claude Code's usage report, which also covers the VS Code extension: set [collector] enabled = true in the tokenscale config."
                .to_owned(),
        );
    } else if let Some((index, _)) = driver.filter(|_| !driver_is_current) {
        notes.push(format!(
            "The {} is the figure this answer rests on and it is not known to be current: {}",
            window_label(&assessments[index].window, assessments[index].scope.as_deref()),
            assessments[index]
                .status_reason
                .as_deref()
                .unwrap_or("its age is unknown.")
        ));
    }

    if let Some(reader) = &reader {
        response.insert("usage_report".to_owned(), reader_section(reader, &mut notes));
        if let Some(enabled) = reader.extra_usage_enabled {
            response.insert("extra_usage".to_owned(), json!({ "enabled": enabled }));
            if enabled {
                notes.push(
                    "Extra usage is switched on for this account, so work that runs past a limit may be billed as metered spend instead of stopping. Whether to let it is the operator's decision."
                        .to_owned(),
                );
            }
        }
    } else {
        notes.push(
            "Only the windows listed are visible to this source; do not assume they are the only caps on the account."
                .to_owned(),
        );
    }

    let recommendation = recommend(pressure, regime);
    let mut advice = match (&recommendation, pressure) {
        (None, _) => "Within budget. No change needed.".to_owned(),
        (Some(recommendation), Pressure::High | Pressure::Critical)
            if regime == REGIME_SUBSCRIPTION =>
        {
            format!(
                "{} Running out of a subscription window means waiting for the reset; moving work to metered API spend is the operator's decision, not a default.",
                recommendation.rationale
            )
        }
        (Some(recommendation), _) => recommendation.rationale.to_owned(),
    };
    if let Some((index, reason)) = driver {
        let assessment = &assessments[index];
        if let Some(scope) = &assessment.scope {
            let _ = write!(
                advice,
                " The limit that {} is the {} at {:.0}%. By Claude Code's label it counts {scope} usage only, so work routed to other models should not draw on it.",
                if reason == DriverReason::MarkedActive { "binds" } else { "is most pressed" },
                window_label(&assessment.window, Some(scope)),
                assessment.used_pct
            );
        }
    }
    response.insert("advice".to_owned(), json!(advice));
    if let Some(recommendation) = recommendation {
        response.insert("recommendation".to_owned(), json!(recommendation));
    }
    if let Some(policy_note) = &context.thresholds.policy_note {
        response.insert("policy".to_owned(), json!(policy_note));
    }

    if let Some(resolved) = &resolved {
        let mut session = session_identity(resolved);
        if let Some(report) = source.session_report(&resolved.session_id).await? {
            session["claude_code_report"] = json!(report);
        }
        response.insert("session".to_owned(), session);
    }

    notes.push(
        "Percentages only. What one percent of a window costs at list price is not known yet: it needs about three weeks of readings of known age beside the ingested usage, and readings of known age begin with tokenscale 0.1.30. Do not convert a percentage to dollars."
            .to_owned(),
    );
    response.insert("notes".to_owned(), json!(notes));
    Ok(Value::Object(response))
}

// ---------------------------------------------------------------------
// session_cost
// ---------------------------------------------------------------------

#[allow(clippy::too_many_lines)] // One response, assembled top to bottom.
async fn session_cost<S: BudgetDataSource>(
    source: &S,
    context: &ToolContext,
    arguments: &Map<String, Value>,
) -> Result<Value, ToolError> {
    let period = period_argument(arguments, context.now, None)?;
    let Some(resolved) = resolve_session(source, context, arguments).await? else {
        return Err(ToolError::InvalidArgument(
            "No session_id was given and no recent session could be inferred for this project directory. Pass session_id; the tokenscale hook prints it into context at session start."
                .to_owned(),
        ));
    };
    let freshness = source.refresh(RefreshScope::Usage).await;
    let cells = source
        .usage(
            &UsageQuery {
                session_id: Some(resolved.session_id.clone()),
                from: period.as_ref().map(|period| period.from),
                ..UsageQuery::default()
            },
            UsageGrouping::None,
        )
        .await?;
    let (cells, set_aside) = billable_only(cells);
    let totals = total_of(&cells);
    let mut notes = Vec::new();
    push_note(&mut notes, freshness.note.clone());

    let mut response = envelope(freshness.as_of, freshness.stale);
    response.insert("session".to_owned(), session_identity(&resolved));
    response.insert(
        "period".to_owned(),
        period
            .as_ref()
            .map_or_else(|| json!("whole session"), |period| period.label.clone()),
    );
    response.insert("list_cost_usd".to_owned(), json!(usd(totals.cost_usd)));
    response.insert("events".to_owned(), json!(totals.events));
    response.insert(
        "first_event_at".to_owned(),
        json!(cells.iter().filter_map(|cell| cell.first_event_at).min()),
    );
    response.insert(
        "last_event_at".to_owned(),
        json!(cells.iter().filter_map(|cell| cell.last_event_at).max()),
    );

    let mut by_model: BTreeMap<&str, Totals> = BTreeMap::new();
    for cell in &cells {
        by_model.entry(cell.model.as_str()).or_default().add(cell);
    }
    let mut models: Vec<(&str, Totals)> = by_model.into_iter().collect();
    models.sort_by(|left, right| right.1.cost_usd.total_cmp(&left.1.cost_usd));
    let by_model: Vec<Value> = models
        .iter()
        .map(|(model, model_totals)| {
            let mut row = model_totals.to_json();
            row["model"] = json!(model);
            row["cost_pct"] = json!(percent(model_totals.cost_usd, totals.cost_usd));
            if let Some(tier) = source.tier_of(model) {
                row["steward_tier"] = json!(tier);
            }
            row
        })
        .collect();
    response.insert("by_model".to_owned(), json!(by_model));
    response.insert("tokens".to_owned(), totals.to_json()["tokens"].clone());

    let (subagent, fast) = shares(&cells, &totals);
    response.insert("subagent_share".to_owned(), subagent);
    response.insert("metered_fast_share".to_owned(), fast);

    // One request is one model response. That is the unit a looping
    // session or a gate repeats, so its price is the price of one more
    // tick or one more review.
    let main_thread = total_of(cells.iter().filter(|cell| !cell.is_sidechain));
    #[allow(clippy::cast_precision_loss)]
    let mean = |totals: &Totals| {
        (totals.events > 0).then(|| usd(totals.cost_usd / totals.events as f64))
    };
    response.insert(
        "requests".to_owned(),
        json!({
            "count": totals.events,
            "main_thread": main_thread.events,
            "subagent": totals.events - main_thread.events,
            "mean_cost_usd": mean(&totals),
            "main_thread_mean_cost_usd": mean(&main_thread),
        }),
    );
    if let Some(latest) = source.latest_request(&resolved.session_id).await? {
        let mut section = json!(latest);
        section["cost_usd"] = json!(usd(latest.cost_usd));
        if !latest.is_priced {
            section["cost_usd"] = Value::Null;
        }
        response.insert("latest_main_thread_request".to_owned(), section);
        response.insert("context_tokens".to_owned(), json!(latest.context_tokens));
        notes.push(
            "context_tokens is what the latest main-thread request sent (input, cache reads and cache writes). The next request costs about the same again, so cost per request follows context size."
                .to_owned(),
        );
    }

    if let Some(report) = source.session_report(&resolved.session_id).await? {
        response.insert("claude_code_report".to_owned(), json!(report));
    }

    if totals.events == 0 {
        notes.push(if period.is_some() {
            "No events are ingested for this session in the period.".to_owned()
        } else {
            "No events are ingested for this session yet. A brand-new session appears after its first response is written to the transcript and the next scan runs."
                .to_owned()
        });
    }
    push_note(&mut notes, unpriced_note(&totals));
    push_note(&mut notes, fast_unsourced_note(&totals));
    push_note(&mut notes, non_billable_note(set_aside));
    push_note(&mut notes, captures_note(&totals));
    notes.push(
        "A request is one model response; a user prompt usually takes several. Prompts themselves are not ingested, so cost per prompt is not available."
            .to_owned(),
    );
    notes.push(
        "list_cost_usd is API list price, the unit for comparing models and sessions; a subscription is not billed per token."
            .to_owned(),
    );
    response.insert("notes".to_owned(), json!(notes));
    Ok(Value::Object(response))
}

// ---------------------------------------------------------------------
// usage_summary
// ---------------------------------------------------------------------

/// What a group of cells adds up to, beyond its totals.
#[derive(Default)]
struct Group {
    totals: Totals,
    subagent_cost_usd: f64,
    cost_by_model: BTreeMap<String, f64>,
    first_event_at: Option<DateTime<Utc>>,
    last_event_at: Option<DateTime<Utc>>,
}

impl Group {
    fn add(&mut self, cell: &UsageCell) {
        self.totals.add(cell);
        if cell.is_sidechain {
            self.subagent_cost_usd += cell.cost_usd;
        }
        *self.cost_by_model.entry(cell.model.clone()).or_default() += cell.cost_usd;
        self.first_event_at = [self.first_event_at, cell.first_event_at].into_iter().flatten().min();
        self.last_event_at = [self.last_event_at, cell.last_event_at].into_iter().flatten().max();
    }

    /// Models by cost, dearest first.
    fn models(&self) -> Vec<&str> {
        let mut models: Vec<(&str, f64)> = self
            .cost_by_model
            .iter()
            .map(|(model, cost)| (model.as_str(), *cost))
            .collect();
        models.sort_by(|left, right| right.1.total_cmp(&left.1).then(left.0.cmp(right.0)));
        models.into_iter().map(|(model, _)| model).collect()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SummaryGrouping {
    Model,
    Project,
    Session,
    Provider,
}

/// Source name of OpenAI's organization usage and costs, as the
/// `source` argument and in the store.
const SOURCE_OPENAI_API: &str = tokenscale_core::SOURCE_OPENAI_API;

/// Days an API usage report covers when none is given. Longer than the
/// subscription default because billed cost is read by the month.
const DEFAULT_API_SUMMARY_DAYS: i64 = 30;

/// A last successful read older than this makes the API report stale.
/// The collect command is meant to run on a timer of an hour or so.
const API_STALE_AFTER_HOURS: i64 = 26;

/// Dollar amounts of API use are small; keep six decimals.
fn micro_usd(value: f64) -> f64 {
    // Adding zero turns a negative zero into a plain one.
    (value * 1_000_000.0).round() / 1_000_000.0 + 0.0
}

#[derive(Default)]
struct ApiGroup {
    requests: u64,
    input_uncached_tokens: u64,
    input_cached_tokens: u64,
    cache_write_tokens: u64,
    output_tokens: u64,
    list_price_usd: f64,
}

/// `usage_summary` with `source: "openai_api"` (D40): API use from the
/// stored buckets and the cost OpenAI billed. A report of its own; no
/// figure in it is added to Claude's or Codex's.
#[allow(clippy::too_many_lines)] // One response, assembled top to bottom.
async fn api_usage_summary<S: BudgetDataSource>(
    source: &S,
    context: &ToolContext,
    arguments: &Map<String, Value>,
) -> Result<Value, ToolError> {
    for refused in ["provider", "project", "hours"] {
        if arguments.get(refused).is_some_and(|value| !value.is_null()) {
            return Err(ToolError::InvalidArgument(format!(
                "{refused} is not accepted with source. API use is reported in whole UTC days: give days or since."
            )));
        }
    }
    let Some(period) = period_argument(arguments, context.now, Some(DEFAULT_API_SUMMARY_DAYS))? else {
        unreachable!("a default period was supplied");
    };
    let limit = optional_integer(arguments, "limit", 1, MAX_SUMMARY_LIMIT)?
        .unwrap_or(DEFAULT_SUMMARY_LIMIT);
    let limit = usize::try_from(limit).unwrap_or(usize::MAX);
    let group_by = optional_string(arguments, "group_by")?.unwrap_or_else(|| "model".to_owned());
    if !["model", "project", "key", "day"].contains(&group_by.as_str()) {
        return Err(ToolError::InvalidArgument(format!(
            "with source, group_by must be \"model\", \"project\", \"key\", or \"day\", not {group_by:?}"
        )));
    }
    // Cost is billed by UTC day, so the period starts on a day boundary.
    let from = period
        .from
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .map_or(period.from, |midnight| midnight.and_utc());

    let ApiUsage {
        last_collected_at,
        buckets,
        cost_lines,
        project_labels,
    } = source.api_usage(SOURCE_OPENAI_API, from).await?;

    let mut total = ApiGroup::default();
    let mut groups: BTreeMap<String, ApiGroup> = BTreeMap::new();
    let mut requests_unpriced = 0u64;
    let mut requests_fast_unsourced = 0u64;
    for priced in &buckets {
        let bucket = &priced.bucket;
        let key = match group_by.as_str() {
            "project" => match project_labels.get(&bucket.project_id) {
                Some(label) => format!("{label} ({})", bucket.project_id),
                None if bucket.project_id.is_empty() => "(no project)".to_owned(),
                None => bucket.project_id.clone(),
            },
            "key" if bucket.api_key_id.is_empty() => "(no key)".to_owned(),
            "key" => bucket.api_key_id.clone(),
            "day" => bucket.bucket_start.format("%Y-%m-%d").to_string(),
            _ if bucket.model.is_empty() => "(no model)".to_owned(),
            _ => bucket.model.clone(),
        };
        if priced.list_price_usd.is_none() {
            requests_unpriced += bucket.requests;
        }
        if priced.fast_unsourced {
            requests_fast_unsourced += bucket.requests;
        }
        for group in [&mut total, groups.entry(key).or_default()] {
            group.requests += bucket.requests;
            group.input_uncached_tokens += bucket.input_uncached_tokens;
            group.input_cached_tokens += bucket.input_cached_tokens;
            group.cache_write_tokens += bucket.cache_write_30m_tokens + bucket.cache_write_12h_tokens;
            group.output_tokens += bucket.output_tokens;
            group.list_price_usd += priced.list_price_usd.unwrap_or(0.0);
        }
    }
    let group_json = |group: &ApiGroup| {
        json!({
            "requests": group.requests,
            "input_uncached_tokens": group.input_uncached_tokens,
            "input_cached_tokens": group.input_cached_tokens,
            "cache_write_tokens": group.cache_write_tokens,
            "output_tokens": group.output_tokens,
            "list_price_usd": micro_usd(group.list_price_usd),
        })
    };
    let mut ranked: Vec<(String, ApiGroup)> = groups.into_iter().collect();
    if group_by == "day" {
        ranked.sort_by(|left, right| right.0.cmp(&left.0));
    } else {
        ranked.sort_by(|left, right| {
            right
                .1
                .list_price_usd
                .total_cmp(&left.1.list_price_usd)
                .then_with(|| left.0.cmp(&right.0))
        });
    }
    let more = ranked.len().saturating_sub(limit);
    let rows: Vec<Value> = ranked
        .iter()
        .take(limit)
        .map(|(key, group)| {
            let mut row = group_json(group);
            row[group_by.as_str()] = json!(key);
            row
        })
        .collect();

    let billed: f64 = cost_lines.iter().map(|line| line.amount_usd).sum();
    let mut by_item: BTreeMap<&str, f64> = BTreeMap::new();
    for line in &cost_lines {
        *by_item.entry(line.line_item.as_str()).or_default() += line.amount_usd;
    }
    let mut items: Vec<(&str, f64)> = by_item.into_iter().filter(|(_, amount)| *amount != 0.0).collect();
    items.sort_by(|left, right| right.1.total_cmp(&left.1).then_with(|| left.0.cmp(right.0)));
    let line_items: Vec<Value> = items
        .iter()
        .take(limit)
        .map(|(item, amount)| json!({ "line_item": item, "billed_usd": micro_usd(*amount) }))
        .collect();

    let age_hours = last_collected_at.map(|at| (context.now - at).num_hours());
    let stale = age_hours.is_none_or(|hours| hours > API_STALE_AFTER_HOURS);
    let difference = total.list_price_usd - billed;
    let mut notes = vec![
        "billed_cost_usd is what OpenAI charged for API use: real money. It is not part of any Claude or Codex figure, which are list-price estimates of subscription use. Do not add them together.".to_owned(),
    ];
    match last_collected_at {
        None => notes.push(
            "OpenAI's usage has never been read on this machine, so there is nothing to report. It is read by `tokenscale collect openai-api`, run with the admin key in its environment; this connector never holds that key.".to_owned(),
        ),
        Some(at) if stale => notes.push(format!(
            "Last read {} ({} hours ago). Usage and cost since then are missing.",
            at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            age_hours.unwrap_or(0)
        )),
        Some(_) => notes.push(
            "The newest hours and the current day can still grow at OpenAI; each read replaces them.".to_owned(),
        ),
    }
    if requests_unpriced > 0 {
        notes.push(format!(
            "{requests_unpriced} request(s) are on a model with no list price on record, so list_price_check_usd leaves them out and will read low."
        ));
    }
    if requests_fast_unsourced > 0 {
        notes.push(format!(
            "{requests_fast_unsourced} Fast-mode request(s) have no Fast price on record for their model and day and are priced at Standard in list_price_check_usd."
        ));
    }
    // Beyond rounding: a cent, or two percent of the bill if that is more.
    if difference.abs() > (billed.abs() * 0.02).max(0.01) {
        notes.push(format!(
            "The list-price check differs from the bill by {difference:+.4} USD. Usual causes: a price changed, a discount or a surcharge the usage data cannot show (long context), a usage type other than completions, or the two reads cover different hours."
        ));
    }

    Ok(json!({
        "source": SOURCE_OPENAI_API,
        "provider": PROVIDER_OPENAI,
        "period": { "from": from.to_rfc3339_opts(chrono::SecondsFormat::Secs, true), "requested": period.label },
        "as_of": last_collected_at.map(|at| at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)),
        "stale": stale,
        "billed_cost_usd": micro_usd(billed),
        "list_price_check_usd": micro_usd(total.list_price_usd),
        "check_minus_billed_usd": micro_usd(difference),
        "totals": group_json(&total),
        "group_by": group_by,
        "groups": rows,
        "groups_more": more,
        "billed_line_items": line_items,
        "notes": notes,
    }))
}

#[allow(clippy::too_many_lines)] // One response, assembled top to bottom.
async fn usage_summary<S: BudgetDataSource>(
    source: &S,
    context: &ToolContext,
    arguments: &Map<String, Value>,
) -> Result<Value, ToolError> {
    match optional_string(arguments, "source")?.as_deref() {
        None => {}
        Some(SOURCE_OPENAI_API) => return api_usage_summary(source, context, arguments).await,
        Some(other) => {
            return Err(ToolError::InvalidArgument(format!(
                "source must be \"openai_api\", not {other:?}. Leave it out for Claude and Codex usage."
            )))
        }
    }
    let Some(period) = period_argument(arguments, context.now, Some(DEFAULT_SUMMARY_DAYS))? else {
        unreachable!("a default period was supplied");
    };
    let limit = optional_integer(arguments, "limit", 1, MAX_SUMMARY_LIMIT)?
        .unwrap_or(DEFAULT_SUMMARY_LIMIT);
    let limit = usize::try_from(limit).unwrap_or(usize::MAX);
    let grouping = match optional_string(arguments, "group_by")?.as_deref() {
        None | Some("model") => SummaryGrouping::Model,
        Some("project") => SummaryGrouping::Project,
        Some("session") => SummaryGrouping::Session,
        Some("provider") => SummaryGrouping::Provider,
        Some(other) => {
            return Err(ToolError::InvalidArgument(format!(
                "group_by must be \"model\", \"project\", \"session\", or \"provider\", not {other:?}"
            )))
        }
    };
    let project = optional_string(arguments, "project")?;
    // Claude only unless asked (D30). Grouping by provider with one
    // provider would say nothing, so it counts every one by default.
    let provider = match optional_string(arguments, "provider")?.as_deref() {
        None if grouping == SummaryGrouping::Provider => Some(ALL_PROVIDERS.to_owned()),
        None | Some("anthropic") => None,
        Some(named @ ("openai" | "all")) => Some(named.to_owned()),
        Some(other) => {
            return Err(ToolError::InvalidArgument(format!(
                "provider must be \"anthropic\", \"openai\", or \"all\", not {other:?}"
            )))
        }
    };

    let freshness = source.refresh(RefreshScope::Usage).await;
    let query = UsageQuery {
        from: Some(period.from),
        project_id: project.clone(),
        provider: provider.clone(),
        ..UsageQuery::default()
    };
    let cells = source
        .usage(
            &query,
            match grouping {
                SummaryGrouping::Model => UsageGrouping::None,
                SummaryGrouping::Project => UsageGrouping::Project,
                SummaryGrouping::Session => UsageGrouping::Session,
                SummaryGrouping::Provider => UsageGrouping::Provider,
            },
        )
        .await?;
    let (cells, set_aside) = billable_only(cells);
    let totals = total_of(&cells);

    let mut groups: BTreeMap<String, Group> = BTreeMap::new();
    for cell in &cells {
        let key = match grouping {
            SummaryGrouping::Model => cell.model.clone(),
            SummaryGrouping::Project => {
                cell.group_key.clone().unwrap_or_else(|| "(no project)".to_owned())
            }
            SummaryGrouping::Session => {
                cell.group_key.clone().unwrap_or_else(|| "(no session)".to_owned())
            }
            SummaryGrouping::Provider => {
                cell.group_key.clone().unwrap_or_else(|| "(no provider)".to_owned())
            }
        };
        groups.entry(key).or_default().add(cell);
    }
    let mut ranked: Vec<(String, Group)> = groups.into_iter().collect();
    ranked.sort_by(|left, right| {
        right
            .1
            .totals
            .cost_usd
            .total_cmp(&left.1.totals.cost_usd)
            .then_with(|| left.0.cmp(&right.0))
    });

    // Which project directories each session worked in, most events
    // first. Only asked for when sessions are the rows.
    let mut projects_of: BTreeMap<String, Vec<String>> = BTreeMap::new();
    if grouping == SummaryGrouping::Session {
        for row in source.session_projects(&query).await? {
            if let Some(project_id) = row.project_id {
                projects_of.entry(row.session_id).or_default().push(project_id);
            }
        }
    }

    let key_name = match grouping {
        SummaryGrouping::Model => "model",
        SummaryGrouping::Project => "project",
        SummaryGrouping::Session => "session_id",
        SummaryGrouping::Provider => "provider",
    };
    let mut rows: Vec<Value> = Vec::new();
    let mut rest = Totals::default();
    let mut rest_count = 0usize;
    for (index, (key, group)) in ranked.iter().enumerate() {
        if index >= limit {
            rest.merge(&group.totals);
            rest_count += 1;
            continue;
        }
        let mut row = group.totals.to_json();
        row[key_name] = json!(key);
        row["cost_pct"] = json!(percent(group.totals.cost_usd, totals.cost_usd));
        match grouping {
            SummaryGrouping::Model => {
                if let Some(tier) = source.tier_of(key) {
                    row["steward_tier"] = json!(tier);
                }
            }
            SummaryGrouping::Project => {}
            SummaryGrouping::Provider => {
                row["models"] = json!(group.models());
            }
            SummaryGrouping::Session => {
                let projects = projects_of.get(key).map(Vec::as_slice).unwrap_or_default();
                row["project"] = json!(projects.first());
                // A coordinating session can touch a dozen directories;
                // name the next few and count the rest.
                if let Some(others) = projects.get(1..).filter(|others| !others.is_empty()) {
                    let shown = others.len().min(MAX_OTHER_PROJECTS);
                    row["other_projects"] = json!(&others[..shown]);
                    if others.len() > shown {
                        row["other_projects_more"] = json!(others.len() - shown);
                    }
                }
                row["models"] = json!(group.models());
                row["subagent_cost_pct"] =
                    json!(percent(group.subagent_cost_usd, group.totals.cost_usd));
                row["first_event_at"] = json!(group.first_event_at);
                row["last_event_at"] = json!(group.last_event_at);
            }
        }
        rows.push(row);
    }
    if rest_count > 0 {
        let mut row = rest.to_json();
        row[key_name] = json!(format!("({rest_count} more)"));
        row["cost_pct"] = json!(percent(rest.cost_usd, totals.cost_usd));
        rows.push(row);
    }

    let mut notes = Vec::new();
    push_note(&mut notes, freshness.note.clone());
    push_note(&mut notes, unpriced_note(&totals));
    push_note(&mut notes, fast_unsourced_note(&totals));
    push_note(&mut notes, non_billable_note(set_aside));
    push_note(&mut notes, captures_note(&totals));

    let mut response = envelope(freshness.as_of, freshness.stale);
    response.insert("period".to_owned(), period.label.clone());
    if let Some(project) = project {
        response.insert("project".to_owned(), json!(project));
    }
    response.insert(
        "group_by".to_owned(),
        json!(match grouping {
            SummaryGrouping::Model => "model",
            SummaryGrouping::Project => "project",
            SummaryGrouping::Session => "session",
            SummaryGrouping::Provider => "provider",
        }),
    );
    response.insert(
        "provider".to_owned(),
        json!(provider.as_deref().unwrap_or("anthropic")),
    );
    response.insert("total".to_owned(), totals.to_json());
    #[allow(clippy::cast_precision_loss)]
    if let Some(days) = period.days {
        response.insert(
            "average_cost_usd_per_day".to_owned(),
            json!(usd(totals.cost_usd / days as f64)),
        );
    }
    if period.hours > 0.0 {
        response.insert(
            "average_cost_usd_per_hour".to_owned(),
            json!(usd(totals.cost_usd / period.hours)),
        );
    }
    response.insert("rows".to_owned(), json!(rows));
    let (subagent, fast) = shares(&cells, &totals);
    response.insert("subagent_share".to_owned(), subagent);
    response.insert("metered_fast_share".to_owned(), fast);
    if provider.is_some() {
        notes.push(
            "Codex usage is priced at OpenAI's API list prices. Under a ChatGPT sign-in it draws on the plan's limits and is not billed per token."
                .to_owned(),
        );
    }
    notes.push("Costs are API list price.".to_owned());
    response.insert("notes".to_owned(), json!(notes));
    Ok(Value::Object(response))
}

// ---------------------------------------------------------------------
// model_rates
// ---------------------------------------------------------------------

/// The share of each token type in a body of usage, used to price a
/// "typical" million tokens on each model.
#[derive(Debug, Clone, Copy)]
struct TokenMix {
    input: f64,
    output: f64,
    cache_read: f64,
    cache_write_5m: f64,
    cache_write_1h: f64,
}

impl TokenMix {
    #[allow(clippy::cast_precision_loss)]
    fn from_cells(cells: &[UsageCell]) -> Option<Self> {
        let sum = |pick: fn(&UsageCell) -> u64| cells.iter().map(pick).sum::<u64>() as f64;
        let input = sum(|cell| cell.input_tokens);
        let output = sum(|cell| cell.output_tokens);
        let cache_read = sum(|cell| cell.cache_read_tokens);
        let short_write = sum(|cell| cell.cache_write_5m_tokens);
        let long_write = sum(|cell| cell.cache_write_1h_tokens);
        let total = input + output + cache_read + short_write + long_write;
        (total > 0.0).then(|| Self {
            input: input / total,
            output: output / total,
            cache_read: cache_read / total,
            cache_write_5m: short_write / total,
            cache_write_1h: long_write / total,
        })
    }

    /// Price of one million tokens at this mix.
    fn blended_usd_per_mtok(&self, rate: &ModelRate) -> f64 {
        self.input * rate.input_usd_per_mtok
            + self.output * rate.output_usd_per_mtok
            + self.cache_read * rate.cache_read_usd_per_mtok
            + self.cache_write_5m * rate.cache_write_5m_multiplier * rate.input_usd_per_mtok
            + self.cache_write_1h * rate.cache_write_1h_multiplier * rate.input_usd_per_mtok
    }
}

/// The newest priced model of a family: latest `valid_from`, ties
/// broken by the greater model id.
fn newest_of_family<'a>(rates: &'a [ModelRate], family: &str) -> Option<&'a ModelRate> {
    rates
        .iter()
        .filter(|rate| rate.model.contains(family))
        .max_by(|left, right| {
            left.valid_from
                .cmp(&right.valid_from)
                .then_with(|| left.model.cmp(&right.model))
        })
}

#[allow(clippy::too_many_lines)] // One response, assembled top to bottom.
async fn model_rates<S: BudgetDataSource>(
    source: &S,
    context: &ToolContext,
    arguments: &Map<String, Value>,
) -> Result<Value, ToolError> {
    let extra_models: Vec<String> = match arguments.get("models") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| {
                item.as_str().map(str::to_owned).ok_or_else(|| {
                    ToolError::InvalidArgument("models must be an array of strings".to_owned())
                })
            })
            .collect::<Result<_, _>>()?,
        Some(_) => {
            return Err(ToolError::InvalidArgument(
                "models must be an array of strings".to_owned(),
            ))
        }
    };

    let freshness = source.refresh(RefreshScope::Usage).await;
    let card = source.rate_card(context.now.date_naive());
    let recent = source
        .usage(
            &UsageQuery {
                from: Some(context.now - Duration::days(BLEND_LOOKBACK_DAYS)),
                ..UsageQuery::default()
            },
            UsageGrouping::None,
        )
        .await?;
    let (recent, _) = billable_only(recent);
    let mix = TokenMix::from_cells(&recent);

    let aliases: Vec<(&str, &ModelRate)> = ALIAS_FAMILIES
        .iter()
        .filter_map(|family| newest_of_family(&card.rates, family).map(|rate| (*family, rate)))
        .collect();
    // Relative cost is against the cheapest alias, on the blended price
    // when a token mix exists and on the output price otherwise.
    let basis = |rate: &ModelRate| mix.map_or(rate.output_usd_per_mtok, |mix| mix.blended_usd_per_mtok(rate));
    let cheapest = aliases
        .iter()
        .map(|(_, rate)| basis(rate))
        .filter(|price| *price > 0.0)
        .fold(f64::INFINITY, f64::min);

    let describe = |rate: &ModelRate| {
        let mut row = json!({
            "model": rate.model,
            "display_name": rate.display_name,
            "usd_per_mtok": {
                "input": rate.input_usd_per_mtok,
                "output": rate.output_usd_per_mtok,
                "cache_read": rate.cache_read_usd_per_mtok,
                "cache_write_5m": round_to(rate.cache_write_5m_multiplier * rate.input_usd_per_mtok, 4),
                "cache_write_1h": round_to(rate.cache_write_1h_multiplier * rate.input_usd_per_mtok, 4),
            },
            "price_valid_from": rate.valid_from,
        });
        if let Some(mix) = mix {
            row["blended_usd_per_mtok"] = json!(round_to(mix.blended_usd_per_mtok(rate), 4));
        }
        if cheapest.is_finite() {
            row["relative_cost"] = json!(round_to(basis(rate) / cheapest, 2));
        }
        if let Some(tier) = source.tier_of(&rate.model) {
            row["steward_tier"] = json!(tier);
        }
        row
    };

    let alias_rows: Vec<Value> = aliases
        .iter()
        .map(|(alias, rate)| {
            let mut row = describe(rate);
            row["alias"] = json!(alias);
            row
        })
        .collect();

    let mut notes = Vec::new();
    push_note(&mut notes, freshness.note.clone());
    let mut other_rows = Vec::new();
    for model in &extra_models {
        // An alias named here is already in the alias rows above.
        if ALIAS_FAMILIES.contains(&model.to_lowercase().as_str()) {
            continue;
        }
        match card.rates.iter().find(|rate| &rate.model == model) {
            Some(rate) => other_rows.push(describe(rate)),
            None => notes.push(format!("No price row for {model:?}.")),
        }
    }

    let mut response = envelope(freshness.as_of, freshness.stale);
    response.insert(
        "pricing_file".to_owned(),
        json!({ "version": card.file_version, "published": card.file_published }),
    );
    response.insert("aliases".to_owned(), json!(alias_rows));
    if !other_rows.is_empty() {
        response.insert("models".to_owned(), json!(other_rows));
    }
    response.insert(
        "relative_cost_basis".to_owned(),
        json!(match mix {
            Some(mix) => json!({
                "kind": "blended",
                "description": format!("Price of one million tokens at this account's token mix over the last {BLEND_LOOKBACK_DAYS} days, relative to the cheapest alias."),
                "token_mix_pct": {
                    "input": round_to(mix.input * 100.0, 2),
                    "output": round_to(mix.output * 100.0, 2),
                    "cache_read": round_to(mix.cache_read * 100.0, 2),
                    "cache_write_5m": round_to(mix.cache_write_5m * 100.0, 2),
                    "cache_write_1h": round_to(mix.cache_write_1h * 100.0, 2),
                },
            }),
            None => json!({
                "kind": "output_price",
                "description": "No recent usage to take a token mix from; relative cost compares output prices.",
            }),
        }),
    );
    notes.push(
        "Each alias is mapped to the newest priced model of its family. Claude Code decides what an alias actually resolves to, which can differ by plan and version; relative cost assumes equal token counts across models, which overstates savings when a cheaper model needs more turns."
            .to_owned(),
    );
    response.insert("notes".to_owned(), json!(notes));
    Ok(Value::Object(response))
}

#[cfg(test)]
pub(crate) mod test_support {
    //! An in-memory [`BudgetDataSource`], standing in for the second
    //! implementation D12 promises: the tools are exercised here with
    //! no database at all.

    use chrono::NaiveDate;
    use tokenscale_core::RateLimitReading;

    use super::*;
    use crate::budget::WindowPoint;
    use crate::source::{
        Freshness, InferredSession, LatestRequest, RateCard, ReportReader, SessionProject,
        SessionReport, SourceResult,
    };

    #[derive(Default)]
    pub struct FakeSource {
        pub readings: Vec<RateLimitReading>,
        pub history: Vec<(String, WindowPoint)>,
        pub cells: Vec<(Option<String>, UsageCell)>,
        pub inferred: Option<InferredSession>,
        pub report: Option<SessionReport>,
        pub rates: Vec<ModelRate>,
        pub stale_note: Option<String>,
        pub now: Option<DateTime<Utc>>,
        pub reader: Option<ReportReader>,
        pub projects: Vec<SessionProject>,
        pub latest: Option<LatestRequest>,
        /// Another provider's readings, as `(provider, reading)`.
        pub provider_readings: Vec<(String, RateLimitReading)>,
        /// The provider each usage query asked for, in call order.
        pub providers_asked: std::cell::RefCell<Vec<Option<String>>>,
        /// Stored API usage, returned for any source name.
        pub api: ApiUsage,
    }

    /// History key: the window name, with `:scope` when scoped.
    pub fn history_key(window: &str, scope: Option<&str>) -> String {
        scope.map_or_else(|| window.to_owned(), |scope| format!("{window}:{scope}"))
    }

    impl BudgetDataSource for FakeSource {
        async fn api_usage(&self, _source: &str, _from: DateTime<Utc>) -> crate::source::SourceResult<ApiUsage> {
            Ok(self.api.clone())
        }

        async fn refresh(&self, _scope: RefreshScope) -> Freshness {
            Freshness {
                as_of: self.now.unwrap_or_else(Utc::now),
                stale: self.stale_note.is_some(),
                note: self.stale_note.clone(),
            }
        }

        async fn latest_windows(&self) -> SourceResult<Vec<RateLimitReading>> {
            Ok(self.readings.clone())
        }

        async fn window_history(
            &self,
            window: &str,
            scope: Option<&str>,
            since: DateTime<Utc>,
        ) -> SourceResult<Vec<WindowPoint>> {
            let key = history_key(window, scope);
            Ok(self
                .history
                .iter()
                .filter(|(name, point)| *name == key && point.observed_at >= since)
                .map(|(_, point)| point.clone())
                .collect())
        }

        async fn provider_windows(&self, provider: &str) -> SourceResult<Vec<RateLimitReading>> {
            Ok(self
                .provider_readings
                .iter()
                .filter(|(name, _)| name == provider)
                .map(|(_, reading)| reading.clone())
                .collect())
        }

        fn report_reader(&self) -> Option<ReportReader> {
            self.reader.clone()
        }

        async fn session_projects(&self, _query: &UsageQuery) -> SourceResult<Vec<SessionProject>> {
            Ok(self.projects.clone())
        }

        async fn latest_request(&self, _session_id: &str) -> SourceResult<Option<LatestRequest>> {
            Ok(self.latest.clone())
        }

        async fn usage(
            &self,
            query: &UsageQuery,
            grouping: UsageGrouping,
        ) -> SourceResult<Vec<UsageCell>> {
            self.providers_asked.borrow_mut().push(query.provider.clone());
            Ok(self
                .cells
                .iter()
                .filter(|(session, _)| {
                    query.session_id.is_none() || query.session_id == *session
                })
                .filter(|(_, cell)| {
                    query.project_id.is_none() || query.project_id == cell.group_key
                })
                .map(|(session, cell)| {
                    let mut cell = cell.clone();
                    // The fixture keeps the project in `group_key`; a
                    // session grouping keys on the session instead.
                    if grouping == UsageGrouping::Session {
                        cell.group_key.clone_from(session);
                    }
                    cell
                })
                .collect())
        }

        async fn infer_session(&self, _project_dir: &str) -> SourceResult<Option<InferredSession>> {
            Ok(self.inferred.clone())
        }

        async fn session_report(&self, _session_id: &str) -> SourceResult<Option<SessionReport>> {
            Ok(self.report.clone())
        }

        fn rate_card(&self, _on: NaiveDate) -> RateCard {
            RateCard {
                file_version: Some("test".to_owned()),
                file_published: None,
                rates: self.rates.clone(),
            }
        }

        fn tier_of(&self, model: &str) -> Option<String> {
            model.contains("haiku").then(|| "economy".to_owned())
        }
    }

    pub fn cell(model: &str, project: &str, sidechain: bool, fast: bool, cost: f64) -> UsageCell {
        UsageCell {
            group_key: Some(project.to_owned()),
            model: model.to_owned(),
            is_sidechain: sidechain,
            is_fast: fast,
            events: 10,
            input_tokens: 1_000,
            output_tokens: 2_000,
            cache_read_tokens: 90_000,
            cache_write_5m_tokens: 0,
            cache_write_1h_tokens: 7_000,
            cost_usd: cost,
            events_missing_pricing: 0,
            events_fast_premium_unsourced: 0,
            events_non_billable: 0,
            events_missing_captures: 0,
            first_event_at: None,
            last_event_at: None,
        }
    }

    pub fn rate(model: &str, valid_from: &str, input: f64, output: f64) -> ModelRate {
        ModelRate {
            model: model.to_owned(),
            display_name: model.to_owned(),
            valid_from: valid_from.to_owned(),
            input_usd_per_mtok: input,
            output_usd_per_mtok: output,
            cache_read_usd_per_mtok: input / 10.0,
            cache_write_5m_multiplier: 1.25,
            cache_write_1h_multiplier: 2.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;
    use tokenscale_core::rate_limit::{
        SOURCE_USAGE_REPORT, WINDOW_FIVE_HOUR, WINDOW_SEVEN_DAY, WINDOW_SEVEN_DAY_MODEL,
    };
    use tokenscale_core::RateLimitReading;

    use super::test_support::{cell, rate, FakeSource};
    use super::*;
    use crate::source::InferredSession;

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 5, 12, 30, 0).unwrap()
    }

    fn context() -> ToolContext {
        ToolContext {
            project_dir: Some("/work/repo".to_owned()),
            thresholds: BudgetThresholds::default(),
            now: now(),
        }
    }

    fn reading(window: &str, used_pct: f64, resets_in_hours: i64) -> RateLimitReading {
        RateLimitReading {
            observed_at: now() - Duration::minutes(1),
            host: "studio".to_owned(),
            session_id: "s1".to_owned(),
            limit_window: window.to_owned(),
            used_pct,
            resets_at: Some(now() + Duration::hours(resets_in_hours)),
            source: tokenscale_core::rate_limit::SOURCE_STATUSLINE.to_owned(),
            fresh_at: Some(now() - Duration::minutes(1)),
            scope: None,
            is_active: None,
            severity: None,
            model: None,
            cc_version: None,
            project_dir: None,
            fast_mode: None,
            effort: None,
            reported_session_cost_usd: None,
            session_duration_ms: None,
            session_api_duration_ms: None,
            spend_used_usd: None,
            spend_limit_usd: None,
            spend_period: None,
        }
    }

    #[tokio::test]
    async fn budget_status_reports_windows_pressure_and_policy() {
        let source = FakeSource {
            readings: vec![reading(WINDOW_FIVE_HOUR, 82.0, 1), reading(WINDOW_SEVEN_DAY, 30.0, 100)],
            now: Some(now()),
            ..FakeSource::default()
        };
        let mut context = context();
        context.thresholds.policy_note = Some("Subscription first.".to_owned());
        let result = call_tool(&source, &context, TOOL_BUDGET_STATUS, &json!({ "session_id": "abc" }))
            .await
            .unwrap();

        assert_eq!(result["regime"], "subscription_window");
        assert_eq!(result["pressure"], "high");
        assert_eq!(result["stale"], false);
        assert_eq!(result["windows"].as_array().unwrap().len(), 2);
        assert_eq!(result["windows"][0]["window"], "five_hour");
        assert_eq!(result["recommendation"]["subagent_model"], "haiku");
        assert_eq!(result["policy"], "Subscription first.");
        assert_eq!(result["session"]["session_id"], "abc");
        assert_eq!(result["session"]["resolved_by"], "argument");
        assert!(result["advice"].as_str().unwrap().contains("operator's decision"));
    }

    fn codex_reading(window: &str, used_pct: f64, minutes_old: i64) -> (String, RateLimitReading) {
        let mut row = reading(window, used_pct, if window == WINDOW_FIVE_HOUR { 1 } else { 100 });
        row.source = tokenscale_core::rate_limit::SOURCE_CODEX_SESSION.to_owned();
        row.observed_at = now() - Duration::minutes(minutes_old);
        row.fresh_at = Some(row.observed_at);
        ("openai".to_owned(), row)
    }

    #[tokio::test]
    async fn codex_limits_are_a_separate_section_and_never_move_claude_pressure() {
        let claude = vec![reading(WINDOW_FIVE_HOUR, 5.0, 1), reading(WINDOW_SEVEN_DAY, 10.0, 100)];
        let without_codex = FakeSource {
            readings: claude.clone(),
            now: Some(now()),
            ..FakeSource::default()
        };
        let with_codex = FakeSource {
            readings: claude,
            provider_readings: vec![
                codex_reading(WINDOW_FIVE_HOUR, 97.0, 1),
                codex_reading(WINDOW_SEVEN_DAY, 40.0, 1),
            ],
            now: Some(now()),
            ..FakeSource::default()
        };
        let before = call_tool(&without_codex, &context(), TOOL_BUDGET_STATUS, &json!({}))
            .await
            .unwrap();
        let after = call_tool(&with_codex, &context(), TOOL_BUDGET_STATUS, &json!({}))
            .await
            .unwrap();

        // No Codex readings, no section.
        assert!(before.get("openai").is_none());

        // Codex is critical; nothing of Claude's answer moves.
        let section = &after["openai"];
        assert_eq!(section["product"], "Codex");
        assert_eq!(section["pressure"], "critical");
        assert_eq!(section["stale"], false);
        assert_eq!(section["pressure_driver"]["window"], "five_hour");
        assert_eq!(section["windows"].as_array().unwrap().len(), 2);
        assert_eq!(section["windows"][0]["source"], "codex_session");
        assert_eq!(after["pressure"], "none");
        let mut after_without_section = after.clone();
        after_without_section.as_object_mut().unwrap().remove("openai");
        assert_eq!(after_without_section, before);

        // Steward: the section offers no model to route subagents to.
        let text = section.to_string();
        assert!(!text.contains("gpt-"), "{text}");
        assert!(!text.contains("subagent_model"), "{text}");
    }

    #[tokio::test]
    async fn idle_codex_readings_are_reported_as_stale() {
        let source = FakeSource {
            readings: vec![reading(WINDOW_FIVE_HOUR, 20.0, 4)],
            provider_readings: vec![codex_reading(WINDOW_SEVEN_DAY, 40.0, 3 * 24 * 60)],
            now: Some(now()),
            ..FakeSource::default()
        };
        let result = call_tool(&source, &context(), TOOL_BUDGET_STATUS, &json!({}))
            .await
            .unwrap();
        assert_eq!(result["stale"], false);
        assert_eq!(result["openai"]["stale"], true);
        assert_eq!(result["openai"]["windows"][0]["status"], "stale");
        assert_eq!(result["openai"]["notes"].as_array().unwrap().len(), 3);
    }

    #[tokio::test]
    async fn usage_summary_counts_claude_only_unless_a_provider_is_named() {
        let source = FakeSource {
            cells: vec![(Some("s1".to_owned()), cell("claude-opus-5-5", "/p", false, false, 2.0))],
            now: Some(now()),
            ..FakeSource::default()
        };
        let default = call_tool(&source, &context(), TOOL_USAGE_SUMMARY, &json!({})).await.unwrap();
        let codex = call_tool(&source, &context(), TOOL_USAGE_SUMMARY, &json!({ "provider": "openai" }))
            .await
            .unwrap();
        let by_provider =
            call_tool(&source, &context(), TOOL_USAGE_SUMMARY, &json!({ "group_by": "provider" }))
                .await
                .unwrap();
        let named_default =
            call_tool(&source, &context(), TOOL_USAGE_SUMMARY, &json!({ "provider": "anthropic" }))
                .await
                .unwrap();

        assert_eq!(default["provider"], "anthropic");
        assert_eq!(named_default["provider"], "anthropic");
        assert_eq!(codex["provider"], "openai");
        assert_eq!(by_provider["provider"], "all");
        assert_eq!(by_provider["group_by"], "provider");
        assert_eq!(
            *source.providers_asked.borrow(),
            vec![None, Some("openai".to_owned()), Some("all".to_owned()), None]
        );
        // The Claude-only answer carries no Codex note.
        assert!(!default["notes"].to_string().contains("Codex"));
        assert!(codex["notes"].to_string().contains("Codex"));

        let error = call_tool(&source, &context(), TOOL_USAGE_SUMMARY, &json!({ "provider": "google" }))
            .await
            .unwrap_err();
        assert!(matches!(error, ToolError::InvalidArgument(_)));
    }

    /// D40. API use is a report of its own: billed cost and the
    /// list-price check from the stored buckets, never mixed into the
    /// default answer, and stale when it was never or not recently read.
    #[tokio::test]
    async fn api_use_is_reported_apart_with_billed_cost_and_a_check() {
        use crate::source::PricedBucket;
        use tokenscale_core::{ApiCostLine, ApiUsageBucket};
        let hour = chrono::TimeZone::with_ymd_and_hms(&Utc, 2026, 12, 5, 9, 0, 0).unwrap();
        let bucket = |model: &str, tier: &str, requests, output, price: Option<f64>| PricedBucket {
            bucket: ApiUsageBucket {
                bucket_start: hour,
                bucket_seconds: 3600,
                project_id: "proj_a".to_owned(),
                api_key_id: "key_a".to_owned(),
                model: model.to_owned(),
                service_tier: tier.to_owned(),
                is_batch: false,
                requests,
                input_uncached_tokens: 96,
                input_cached_tokens: 8412,
                cache_write_30m_tokens: 2868,
                cache_write_12h_tokens: 0,
                output_tokens: output,
            },
            list_price_usd: price,
            fast_unsourced: false,
        };
        let line = |item: &str, amount: f64| ApiCostLine {
            day: hour.date_naive(),
            project_id: "proj_a".to_owned(),
            line_item: item.to_owned(),
            amount_usd: amount,
            list_amount_usd: Some(amount),
        };
        let source = FakeSource {
            cells: vec![(None, cell("claude-opus-5-5", "/p", false, false, 2.0))],
            now: Some(now()),
            api: ApiUsage {
                last_collected_at: Some(now() - Duration::minutes(30)),
                buckets: vec![
                    bucket("gpt-6.3-astra", "default", 9, 86, Some(0.036_252_8)),
                    bucket("gpt-6-luna", "default", 9, 371, Some(0.000_637_72)),
                ],
                cost_lines: vec![line("gpt-6.3-astra, output", 0.036_252_8), line("gpt-6-luna, output", 0.000_637_72)],
                project_labels: [("proj_a".to_owned(), "Usage test".to_owned())].into(),
            },
            ..FakeSource::default()
        };
        let api = |arguments: Value| {
            let source = &source;
            async move { call_tool(source, &context(), TOOL_USAGE_SUMMARY, &arguments).await }
        };

        let report = api(json!({ "source": "openai_api" })).await.unwrap();
        assert_eq!(report["source"], "openai_api");
        assert_eq!(report["stale"], false);
        assert_eq!(report["billed_cost_usd"], 0.036_891);
        assert_eq!(report["list_price_check_usd"], 0.036_891);
        assert_eq!(report["check_minus_billed_usd"], 0.0);
        assert_eq!(report["totals"]["requests"], 18);
        assert_eq!(report["totals"]["cache_write_tokens"], 5736);
        assert_eq!(report["groups"][0]["model"], "gpt-6.3-astra");
        assert_eq!(report["billed_line_items"][0]["line_item"], "gpt-6.3-astra, output");
        assert!(report["notes"][0].as_str().unwrap().contains("Do not add them together"));
        assert_eq!(report["notes"].as_array().unwrap().len(), 2, "no difference note: {report}");

        let by_project = api(json!({ "source": "openai_api", "group_by": "project" })).await.unwrap();
        assert_eq!(by_project["groups"][0]["project"], "Usage test (proj_a)");
        assert_eq!(by_project["groups"][0]["requests"], 18);
        let by_day = api(json!({ "source": "openai_api", "group_by": "day" })).await.unwrap();
        assert_eq!(by_day["groups"][0]["day"], "2026-12-05");

        // The default answer is untouched by API use.
        let default = api(json!({})).await.unwrap();
        assert_eq!(default["provider"], "anthropic");
        assert!(default.get("billed_cost_usd").is_none());
        assert!(!default.to_string().contains("gpt-6"));

        for bad in [
            json!({ "source": "openai_api", "group_by": "session" }),
            json!({ "source": "openai_api", "hours": 6 }),
            json!({ "source": "openai_api", "provider": "openai" }),
            json!({ "source": "anthropic_api" }),
        ] {
            assert!(matches!(api(bad.clone()).await, Err(ToolError::InvalidArgument(_))), "{bad}");
        }
    }

    #[tokio::test]
    async fn api_use_never_read_or_long_unread_is_stale_and_differences_are_noted() {
        use crate::source::PricedBucket;
        use tokenscale_core::{ApiCostLine, ApiUsageBucket};
        let never = FakeSource {
            now: Some(now()),
            ..FakeSource::default()
        };
        let report = call_tool(&never, &context(), TOOL_USAGE_SUMMARY, &json!({ "source": "openai_api" }))
            .await
            .unwrap();
        assert_eq!(report["stale"], true);
        assert!(report["as_of"].is_null());
        assert!(report["notes"][1].as_str().unwrap().contains("tokenscale collect openai-api"));

        let hour = chrono::TimeZone::with_ymd_and_hms(&Utc, 2026, 12, 4, 9, 0, 0).unwrap();
        let old = FakeSource {
            now: Some(now()),
            api: ApiUsage {
                last_collected_at: Some(now() - Duration::hours(40)),
                buckets: vec![PricedBucket {
                    bucket: ApiUsageBucket {
                        bucket_start: hour,
                        bucket_seconds: 3600,
                        project_id: String::new(),
                        api_key_id: String::new(),
                        model: "gpt-6.1-terra".to_owned(),
                        service_tier: "fast-tier".to_owned(),
                        is_batch: false,
                        requests: 3,
                        input_uncached_tokens: 10,
                        input_cached_tokens: 0,
                        cache_write_30m_tokens: 0,
                        cache_write_12h_tokens: 0,
                        output_tokens: 5,
                    },
                    list_price_usd: None,
                    fast_unsourced: false,
                }],
                cost_lines: vec![ApiCostLine {
                    day: hour.date_naive(),
                    project_id: String::new(),
                    line_item: "gpt-6.1-terra, input".to_owned(),
                    amount_usd: 4.0,
                    list_amount_usd: None,
                }],
                project_labels: BTreeMap::new(),
            },
            ..FakeSource::default()
        };
        let report = call_tool(&old, &context(), TOOL_USAGE_SUMMARY, &json!({ "source": "openai_api" }))
            .await
            .unwrap();
        assert_eq!(report["stale"], true);
        assert_eq!(report["billed_cost_usd"], 4.0);
        assert_eq!(report["list_price_check_usd"], 0.0);
        let notes = report["notes"].to_string();
        assert!(notes.contains("40 hours ago"), "{notes}");
        assert!(notes.contains("3 request(s) are on a model with no list price"), "{notes}");
        assert!(notes.contains("differs from the bill by -4.0000 USD"), "{notes}");
    }

    #[tokio::test]
    async fn budget_status_without_readings_explains_setup_and_is_stale() {
        let source = FakeSource {
            now: Some(now()),
            ..FakeSource::default()
        };
        let result = call_tool(&source, &context(), TOOL_BUDGET_STATUS, &Value::Null)
            .await
            .unwrap();
        assert_eq!(result["stale"], true);
        assert_eq!(result["pressure"], "none");
        assert!(result["notes"][0].as_str().unwrap().contains("tokenscale statusline"));
        assert!(result.get("session").is_none());
        // Both subscription windows are listed even with nothing known.
        let windows = result["windows"].as_array().unwrap();
        assert_eq!(windows.len(), 2);
        assert_eq!(windows[0]["window"], "five_hour");
        assert_eq!(windows[0]["status"], "no_reading");
    }

    fn report_reading(window: &str, scope: Option<&str>, used_pct: f64, active: bool) -> RateLimitReading {
        let mut reading = reading(window, used_pct, 61);
        reading.source = SOURCE_USAGE_REPORT.to_owned();
        reading.scope = scope.map(str::to_owned);
        reading.is_active = Some(active);
        reading.severity = Some("normal".to_owned());
        reading
    }

    fn good_reader() -> crate::source::ReportReader {
        crate::source::ReportReader {
            enabled: true,
            last_attempt_at: Some(now() - Duration::minutes(1)),
            last_success_at: Some(now() - Duration::minutes(1)),
            windows_listed: vec![
                (WINDOW_SEVEN_DAY.to_owned(), None),
                (WINDOW_SEVEN_DAY_MODEL.to_owned(), Some("Fable".to_owned())),
            ],
            extra_usage_enabled: Some(true),
            cc_version: Some("2.1.337".to_owned()),
            ..crate::source::ReportReader::default()
        }
    }

    #[tokio::test]
    async fn budget_status_follows_the_binding_per_model_limit() {
        // The studio on 2026-12-07: 43 percent for all models, 60 for
        // Fable and marked active, no five-hour row, and an idle
        // terminal session still redrawing an old five-hour figure.
        let mut redrawn = reading(WINDOW_FIVE_HOUR, 95.0, 2);
        redrawn.fresh_at = None;
        let source = FakeSource {
            readings: vec![
                redrawn,
                report_reading(WINDOW_SEVEN_DAY, None, 43.0, false),
                report_reading(WINDOW_SEVEN_DAY_MODEL, Some("Fable"), 60.0, true),
            ],
            reader: Some(good_reader()),
            now: Some(now()),
            ..FakeSource::default()
        };
        let result = call_tool(&source, &context(), TOOL_BUDGET_STATUS, &Value::Null)
            .await
            .unwrap();

        assert_eq!(result["stale"], false);
        assert_eq!(result["pressure_driver"]["window"], "seven_day_model");
        assert_eq!(result["pressure_driver"]["scope"], "Fable");
        assert_eq!(result["pressure_driver"]["reason"], "marked_active");
        // 60 percent with 61 of 168 hours left projects to 94: watch.
        assert_eq!(result["pressure"], "watch");
        assert_eq!(result["pressure_driver"]["pressure_basis"], "window_average");
        assert!(result["advice"].as_str().unwrap().contains("Fable usage only"));

        let windows = result["windows"].as_array().unwrap();
        assert_eq!(windows.len(), 3);
        let fable = &windows[1];
        assert_eq!(fable["source"], "usage_report");
        assert_eq!(fable["status"], "ok");
        assert_eq!(fable["is_active"], true);
        assert!(fable["projected_pct_at_reset_window_average"].as_f64().unwrap() > 90.0);
        assert!(fable["projected_pct_at_reset_recent_burn"].is_null());
        assert!(fable["sustainable_burn_pct_per_hour"].as_f64().unwrap() > 0.0);
        // The redrawn five-hour figure does not stand in for a window
        // the report no longer lists.
        let five_hour = &windows[2];
        assert_eq!(five_hour["window"], "five_hour");
        assert_eq!(five_hour["status"], "not_reported");
        assert!(five_hour["status_reason"].as_str().unwrap().contains("usage report"));
        assert!(five_hour.get("used_pct").is_none());

        assert_eq!(result["usage_report"]["status"], "ok");
        assert_eq!(result["extra_usage"]["enabled"], true);
        let notes = result["notes"].to_string();
        assert!(notes.contains("Extra usage is switched on"));
        assert!(!notes.contains("credits"));
    }

    #[tokio::test]
    async fn budget_status_never_presents_an_old_figure_as_current() {
        // The read failed; what is left is a figure of known age, two
        // hours old.
        let mut old = report_reading(WINDOW_SEVEN_DAY, None, 43.0, true);
        old.fresh_at = Some(now() - Duration::hours(2));
        let source = FakeSource {
            readings: vec![old],
            reader: Some(crate::source::ReportReader {
                last_attempt_at: Some(now() - Duration::minutes(1)),
                last_success_at: Some(now() - Duration::hours(2)),
                failed: true,
                reason: Some("Claude Code reported an error: Not logged in".to_owned()),
                windows_listed: vec![(WINDOW_SEVEN_DAY.to_owned(), None)],
                ..good_reader()
            }),
            now: Some(now()),
            ..FakeSource::default()
        };
        let result = call_tool(&source, &context(), TOOL_BUDGET_STATUS, &Value::Null)
            .await
            .unwrap();
        assert_eq!(result["stale"], true);
        assert_eq!(result["windows"][0]["status"], "stale");
        assert_eq!(result["windows"][0]["age_minutes"], 120);
        assert_eq!(result["usage_report"]["status"], "failed");
        let notes = result["notes"].to_string();
        assert!(notes.contains("Not logged in"), "{notes}");
        assert!(notes.contains("not known to be current"), "{notes}");

        // And a redraw of unknown age is unverified, never fresh.
        let mut redrawn = reading(WINDOW_SEVEN_DAY, 18.0, 61);
        redrawn.fresh_at = None;
        let source = FakeSource {
            readings: vec![redrawn],
            reader: Some(crate::source::ReportReader::default()),
            now: Some(now()),
            ..FakeSource::default()
        };
        let result = call_tool(&source, &context(), TOOL_BUDGET_STATUS, &Value::Null)
            .await
            .unwrap();
        assert_eq!(result["stale"], true);
        assert_eq!(result["windows"][0]["status"], "unverified");
        assert_eq!(result["windows"][1]["status"], "not_reported");
        assert_eq!(result["usage_report"]["status"], "off");
        assert!(result["notes"].to_string().contains("do not assume"));
    }

    #[tokio::test]
    async fn usage_summary_by_session_over_hours_names_the_threads() {
        let at = |minutes: i64| Some(now() - Duration::minutes(minutes));
        let mut gate = cell("claude-fable-5-2", "/work/repo", false, false, 30.0);
        gate.first_event_at = at(170);
        gate.last_event_at = at(5);
        let mut gate_subagents = cell("claude-haiku-5-5", "/work/repo", true, false, 10.0);
        gate_subagents.last_event_at = at(2);
        let mut local = cell("<synthetic>", "/work/repo", false, false, 0.0);
        local.events = 4;
        local.events_non_billable = 4;
        let source = FakeSource {
            cells: vec![
                (Some("gate".to_owned()), gate),
                (Some("gate".to_owned()), gate_subagents),
                (Some("gate".to_owned()), local),
                (Some("loop".to_owned()), cell("claude-opus-5-5", "/work/repo", false, false, 60.0)),
            ],
            projects: vec![
                crate::source::SessionProject {
                    session_id: "gate".to_owned(),
                    project_id: Some("/work/repo".to_owned()),
                    events: 18,
                },
                crate::source::SessionProject {
                    session_id: "gate".to_owned(),
                    project_id: Some("/work/other".to_owned()),
                    events: 2,
                },
                crate::source::SessionProject {
                    session_id: "loop".to_owned(),
                    project_id: Some("/work/repo".to_owned()),
                    events: 10,
                },
                crate::source::SessionProject {
                    session_id: "loop".to_owned(),
                    project_id: Some("/work/a".to_owned()),
                    events: 5,
                },
                crate::source::SessionProject {
                    session_id: "loop".to_owned(),
                    project_id: Some("/work/b".to_owned()),
                    events: 4,
                },
                crate::source::SessionProject {
                    session_id: "loop".to_owned(),
                    project_id: Some("/work/c".to_owned()),
                    events: 3,
                },
                crate::source::SessionProject {
                    session_id: "loop".to_owned(),
                    project_id: Some("/work/d".to_owned()),
                    events: 2,
                },
                crate::source::SessionProject {
                    session_id: "loop".to_owned(),
                    project_id: Some("/work/e".to_owned()),
                    events: 1,
                },
            ],
            now: Some(now()),
            ..FakeSource::default()
        };
        let result = call_tool(
            &source,
            &context(),
            TOOL_USAGE_SUMMARY,
            &json!({ "hours": 3, "group_by": "session" }),
        )
        .await
        .unwrap();

        assert_eq!(result["period"]["hours"], 3);
        assert_eq!(result["group_by"], "session");
        assert_eq!(result["total"]["cost_usd"], 100.0);
        assert!(result.get("average_cost_usd_per_day").is_none());
        assert_eq!(result["average_cost_usd_per_hour"], 33.33);
        let rows = result["rows"].as_array().unwrap();
        // Two sessions in one project directory, told apart.
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["session_id"], "loop");
        assert_eq!(rows[0]["cost_pct"], 60.0);
        assert_eq!(rows[0]["project"], "/work/repo");
        // A session that roamed: the next three directories, then a count.
        assert_eq!(rows[0]["other_projects"], json!(["/work/a", "/work/b", "/work/c"]));
        assert_eq!(rows[0]["other_projects_more"], 2);
        assert!(rows[1].get("other_projects_more").is_none());
        assert_eq!(rows[1]["session_id"], "gate");
        assert_eq!(rows[1]["models"], json!(["claude-fable-5-2", "claude-haiku-5-5"]));
        assert_eq!(rows[1]["subagent_cost_pct"], 25.0);
        assert_eq!(rows[1]["other_projects"], json!(["/work/other"]));
        assert_eq!(rows[1]["events"], 20);
        assert_eq!(rows[1]["last_event_at"], json!(now() - Duration::minutes(2)));
        let notes = result["notes"].to_string();
        assert!(notes.contains("4 local entries"), "{notes}");
        assert!(!notes.contains("no price row"), "{notes}");
    }

    #[tokio::test]
    async fn periods_are_one_of_days_hours_or_since() {
        let source = FakeSource {
            now: Some(now()),
            ..FakeSource::default()
        };
        let since = call_tool(
            &source,
            &context(),
            TOOL_USAGE_SUMMARY,
            &json!({ "since": "2026-12-05T09:30:00Z" }),
        )
        .await
        .unwrap();
        assert_eq!(since["period"]["hours"], 3.0);
        for arguments in [
            json!({ "days": 1, "hours": 3 }),
            json!({ "since": "yesterday" }),
            json!({ "since": "2027-01-01T00:00:00Z" }),
            json!({ "since": "2020-01-01T00:00:00Z" }),
            json!({ "hours": 0 }),
        ] {
            let error = call_tool(&source, &context(), TOOL_USAGE_SUMMARY, &arguments)
                .await
                .unwrap_err();
            assert!(matches!(error, ToolError::InvalidArgument(_)), "{arguments}");
        }
    }

    #[tokio::test]
    async fn a_usage_report_does_not_set_aside_what_it_cannot_speak_for() {
        // A gateway spend limit read a few minutes before the report.
        // The report never lists one, and that says nothing about it.
        let spend_limit = tokenscale_core::rate_limit::WINDOW_SPEND_LIMIT;
        let mut spend = reading(spend_limit, 40.0, 5);
        spend.observed_at = now() - Duration::minutes(10);
        spend.fresh_at = Some(spend.observed_at);
        let source = FakeSource {
            readings: vec![
                spend,
                report_reading(WINDOW_SEVEN_DAY, None, 43.0, false),
            ],
            reader: Some(good_reader()),
            now: Some(now()),
            ..FakeSource::default()
        };
        let result = call_tool(&source, &context(), TOOL_BUDGET_STATUS, &Value::Null)
            .await
            .unwrap();
        let windows = result["windows"].as_array().unwrap();
        assert!(
            windows
                .iter()
                .any(|window| window["window"] == spend_limit && window["used_pct"] == 40.0),
            "{windows:?}"
        );
    }

    #[tokio::test]
    async fn session_cost_prices_one_more_request() {
        let source = FakeSource {
            cells: vec![
                (Some("s1".to_owned()), cell("claude-fable-5-2", "/work/repo", false, false, 30.0)),
                (Some("s1".to_owned()), cell("claude-haiku-5-5", "/work/repo", true, false, 6.0)),
            ],
            latest: Some(crate::source::LatestRequest {
                at: now() - Duration::minutes(3),
                model: "claude-fable-5-2".to_owned(),
                context_tokens: 142_828,
                output_tokens: 900,
                cost_usd: 0.412_34,
                is_priced: true,
            }),
            now: Some(now()),
            ..FakeSource::default()
        };
        let result = call_tool(
            &source,
            &context(),
            TOOL_SESSION_COST,
            &json!({ "session_id": "s1", "hours": 3 }),
        )
        .await
        .unwrap();
        assert_eq!(result["period"]["hours"], 3);
        assert_eq!(result["requests"]["count"], 20);
        assert_eq!(result["requests"]["main_thread"], 10);
        assert_eq!(result["requests"]["mean_cost_usd"], 1.8);
        assert_eq!(result["requests"]["main_thread_mean_cost_usd"], 3.0);
        assert_eq!(result["context_tokens"], 142_828);
        assert_eq!(result["latest_main_thread_request"]["cost_usd"], 0.4123);
        assert!(result["latest_main_thread_request"].get("is_priced").is_none());

        let whole = call_tool(&source, &context(), TOOL_SESSION_COST, &json!({ "session_id": "s1" }))
            .await
            .unwrap();
        assert_eq!(whole["period"], "whole session");
    }

    #[tokio::test]
    async fn session_cost_splits_models_subagents_and_fast() {
        let source = FakeSource {
            cells: vec![
                (Some("s1".to_owned()), cell("claude-opus-5-5", "/work/repo", false, false, 30.0)),
                (Some("s1".to_owned()), cell("claude-haiku-5-5", "/work/repo", true, false, 6.0)),
                (Some("s1".to_owned()), cell("claude-opus-5-5", "/work/repo", false, true, 4.0)),
                (Some("other".to_owned()), cell("claude-opus-5-5", "/work/repo", false, false, 999.0)),
            ],
            inferred: Some(InferredSession {
                session_id: "s1".to_owned(),
                ambiguous: true,
            }),
            now: Some(now()),
            ..FakeSource::default()
        };
        let result = call_tool(&source, &context(), TOOL_SESSION_COST, &json!({}))
            .await
            .unwrap();

        assert_eq!(result["list_cost_usd"], 40.0);
        assert_eq!(result["session"]["resolved_by"], "project_dir");
        assert_eq!(result["session"]["ambiguous"], true);
        assert_eq!(result["by_model"][0]["model"], "claude-opus-5-5");
        assert_eq!(result["by_model"][0]["cost_usd"], 34.0);
        assert_eq!(result["by_model"][1]["steward_tier"], "economy");
        assert_eq!(result["subagent_share"]["cost_pct"], 15.0);
        assert_eq!(result["metered_fast_share"]["cost_usd"], 4.0);
    }

    #[tokio::test]
    async fn session_cost_without_any_session_is_a_correctable_error() {
        let source = FakeSource::default();
        let error = call_tool(&source, &context(), TOOL_SESSION_COST, &json!({}))
            .await
            .unwrap_err();
        assert!(matches!(error, ToolError::InvalidArgument(_)));
        assert!(error.to_string().contains("session_id"));
    }

    #[tokio::test]
    async fn usage_summary_ranks_and_rolls_up_the_tail() {
        let source = FakeSource {
            cells: vec![
                (None, cell("claude-opus-5-5", "/a", false, false, 50.0)),
                (None, cell("claude-sonnet-5-5", "/a", false, false, 30.0)),
                (None, cell("claude-haiku-5-5", "/b", true, false, 15.0)),
                (None, cell("claude-fable-5-2", "/b", false, false, 5.0)),
            ],
            now: Some(now()),
            ..FakeSource::default()
        };
        let result = call_tool(
            &source,
            &context(),
            TOOL_USAGE_SUMMARY,
            &json!({ "days": 10, "limit": 2 }),
        )
        .await
        .unwrap();

        assert_eq!(result["total"]["cost_usd"], 100.0);
        assert_eq!(result["average_cost_usd_per_day"], 10.0);
        let rows = result["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0]["model"], "claude-opus-5-5");
        assert_eq!(rows[0]["cost_pct"], 50.0);
        assert_eq!(rows[2]["model"], "(2 more)");
        assert_eq!(rows[2]["cost_usd"], 20.0);

        let by_project = call_tool(
            &source,
            &context(),
            TOOL_USAGE_SUMMARY,
            &json!({ "group_by": "project" }),
        )
        .await
        .unwrap();
        assert_eq!(by_project["rows"][0]["project"], "/a");
        assert_eq!(by_project["rows"][0]["cost_usd"], 80.0);
    }

    #[tokio::test]
    async fn usage_summary_rejects_bad_arguments() {
        let source = FakeSource::default();
        for arguments in [
            json!({ "days": 0 }),
            json!({ "days": "seven" }),
            json!({ "group_by": "branch" }),
            json!({ "limit": 500 }),
        ] {
            let error = call_tool(&source, &context(), TOOL_USAGE_SUMMARY, &arguments)
                .await
                .unwrap_err();
            assert!(matches!(error, ToolError::InvalidArgument(_)), "{arguments}");
        }
    }

    #[tokio::test]
    async fn model_rates_maps_aliases_to_newest_family_member() {
        let source = FakeSource {
            rates: vec![
                rate("claude-haiku-4-5", "2025-10-01", 1.0, 5.0),
                rate("claude-haiku-5-5", "2026-10-07", 1.0, 5.0),
                rate("claude-sonnet-5-5", "2026-10-08", 3.0, 15.0),
                rate("claude-opus-5-5", "2026-10-01", 5.0, 25.0),
            ],
            cells: vec![(None, cell("claude-opus-5-5", "/a", false, false, 1.0))],
            now: Some(now()),
            ..FakeSource::default()
        };
        let result = call_tool(
            &source,
            &context(),
            TOOL_MODEL_RATES,
            &json!({ "models": ["claude-haiku-4-5", "claude-nope", "haiku", "Opus"] }),
        )
        .await
        .unwrap();

        let aliases = result["aliases"].as_array().unwrap();
        assert_eq!(aliases.len(), 3, "no fable row was priced");
        assert_eq!(aliases[0]["alias"], "haiku");
        assert_eq!(aliases[0]["model"], "claude-haiku-5-5");
        assert_eq!(aliases[0]["relative_cost"], 1.0);
        assert_eq!(aliases[0]["steward_tier"], "economy");
        // Every rate scales with input price in the fixture, so the
        // blended ratio equals the input-price ratio.
        assert_eq!(aliases[1]["relative_cost"], 3.0);
        assert_eq!(aliases[2]["relative_cost"], 5.0);
        assert_eq!(result["relative_cost_basis"]["kind"], "blended");
        assert_eq!(result["models"][0]["model"], "claude-haiku-4-5");
        assert!(result["notes"][0].as_str().unwrap().contains("claude-nope"));
        // An alias named in `models` is already answered above and is
        // not reported as a missing price row.
        let notes = result["notes"].to_string();
        assert!(!notes.contains("\"haiku\"") && !notes.contains("Opus"), "{notes}");
    }

    #[tokio::test]
    async fn unknown_tool_and_non_object_arguments_are_distinguished() {
        let source = FakeSource::default();
        assert!(matches!(
            call_tool(&source, &context(), "estimate_task", &json!({})).await,
            Err(ToolError::UnknownTool(_))
        ));
        assert!(matches!(
            call_tool(&source, &context(), TOOL_MODEL_RATES, &json!([1])).await,
            Err(ToolError::InvalidArgument(_))
        ));
    }

    #[test]
    fn definitions_are_stable_and_well_formed() {
        let definitions = tool_definitions();
        let names: Vec<&str> = definitions
            .iter()
            .map(|definition| definition["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            [TOOL_BUDGET_STATUS, TOOL_SESSION_COST, TOOL_USAGE_SUMMARY, TOOL_MODEL_RATES]
        );
        for definition in &definitions {
            assert_eq!(definition["inputSchema"]["type"], "object");
            assert!(definition["description"].as_str().unwrap().len() > 40);
        }
    }
}
