//! Budget arithmetic: turn a utilization reading into burn rate,
//! projection, and a pressure level. Pure functions over values, shared
//! by the MCP tools and the prompt hook, with no I/O.
//!
//! Anthropic reports a window as a used percentage and a reset time,
//! nothing else. Everything here is derived from those two numbers and
//! the clock, so every derived figure carries the basis it was computed
//! on and a confidence. Cost-denominated projection is deliberately
//! absent until calibration exists (D8 of
//! `docs/roadmap-budget-connector.md`).

use chrono::{DateTime, Duration, Utc};
use serde::Serialize;
use tokenscale_core::rate_limit::{
    WINDOW_FIVE_HOUR, WINDOW_SEVEN_DAY, WINDOW_SEVEN_DAY_MODEL, WINDOW_SPEND_LIMIT,
};
use tokenscale_core::RateLimitReading;

/// Usage inside a subscription's windows. Running out means waiting or
/// downshifting, not a bill.
pub const REGIME_SUBSCRIPTION: &str = "subscription_window";
/// Usage against a gateway spend limit: every token is billed.
pub const REGIME_METERED: &str = "metered_spend";

/// A window is not projected from its average until this much of it has
/// elapsed; earlier, a few minutes of work extrapolate to nonsense.
const MIN_ELAPSED_FRACTION_FOR_AVERAGE: f64 = 0.10;

/// A reading older than this no longer describes the present well
/// enough to act on without saying so.
pub const STALE_READING_SECONDS: i64 = 15 * 60;

/// Thresholds the connector and the hook judge against. Set from
/// `[budget]` in the config file.
#[derive(Debug, Clone, PartialEq)]
pub struct BudgetThresholds {
    /// A window at or above this used percentage is under pressure.
    pub window_warn_pct: f64,
    /// A window at or above this is nearly gone.
    pub window_critical_pct: f64,
    /// Claude Code's reported session cost at which the hook speaks, and
    /// again at each doubling. `None` turns the session notice off.
    pub session_cost_warn_usd: Option<f64>,
    /// Operator's policy sentence, repeated verbatim in advice so the
    /// thread reasons under the operator's rules.
    pub policy_note: Option<String>,
}

impl Default for BudgetThresholds {
    fn default() -> Self {
        Self {
            window_warn_pct: 70.0,
            window_critical_pct: 90.0,
            session_cost_warn_usd: Some(25.0),
            policy_note: None,
        }
    }
}

/// How hard a window (or the account) is being pressed, in ascending
/// order so the worst of several can be taken with `max`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Pressure {
    /// Nothing to act on.
    None,
    /// Projected to end the window close to full.
    Watch,
    /// Past the warn threshold, or projected to run out before reset.
    High,
    /// Past the critical threshold.
    Critical,
}

/// How much weight a projection deserves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    Low,
    Medium,
    High,
}

/// What a projection was computed from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectionBasis {
    /// The burn rate over the recent lookback, held to reset.
    RecentBurn,
    /// The average rate since the window opened, held to reset.
    WindowAverage,
}

/// What put a window at its pressure level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PressureBasis {
    /// The percent already used crossed a threshold.
    UsedPct,
    /// The projection from the recent burn rate did.
    RecentBurn,
    /// The projection from the window's average rate did.
    WindowAverage,
}

/// Whether a window's figure can be acted on as it stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowStatus {
    /// Known current within the last fifteen minutes.
    Ok,
    /// Known current at some earlier time; usage since is not in it.
    Stale,
    /// A value exists but nothing says when it was last current (D13).
    Unverified,
    /// The window's reset time has passed since the value was read.
    ResetSinceObservation,
    /// The newest read of the source did not list this window.
    NotReported,
    /// No source has ever supplied this window.
    NoReading,
}

/// Why one window speaks for the account's pressure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DriverReason {
    /// Claude Code marks this limit as the one that binds.
    MarkedActive,
    /// No limit is marked; this window is under the most pressure, or
    /// equally pressed and the most used.
    HighestPressure,
}

/// One point of a window's history, as the data source returns it.
#[derive(Debug, Clone, PartialEq)]
pub struct WindowPoint {
    pub observed_at: DateTime<Utc>,
    pub used_pct: f64,
    pub resets_at: Option<DateTime<Utc>>,
}

/// A window, assessed. Percentages are 0 to 100.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WindowAssessment {
    pub window: String,
    /// What a scoped window counts, e.g. a model's display name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    pub regime: &'static str,
    pub status: WindowStatus,
    /// Why the status is not `ok`, in words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status_reason: Option<String>,
    /// Where the value came from: `statusline` or `usage_report`.
    pub source: String,
    pub used_pct: f64,
    pub resets_at: Option<DateTime<Utc>>,
    pub minutes_to_reset: Option<i64>,
    /// When the value was last known to be current (D13). `None` when
    /// that is unknown.
    pub current_as_of: Option<DateTime<Utc>>,
    /// Minutes since `current_as_of`. `None` when unknown.
    pub age_minutes: Option<i64>,
    /// Claude Code marks the limit that binds. `None` when the source
    /// does not say.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_active: Option<bool>,
    /// Claude Code's own severity word for the limit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub severity: Option<String>,
    /// The reset time has passed since this was read, so the window has
    /// rolled over and `used_pct` describes the previous one.
    pub reset_since_observation: bool,
    /// Percentage points per hour over the recent lookback.
    pub recent_burn_pct_per_hour: Option<f64>,
    /// Percentage points per hour since the window opened.
    pub window_average_pct_per_hour: Option<f64>,
    /// Percent at reset if the recent burn rate holds.
    pub projected_pct_at_reset_recent_burn: Option<f64>,
    /// Percent at reset if the window's average rate holds.
    pub projected_pct_at_reset_window_average: Option<f64>,
    /// The projection the pressure level is judged on: the recent-burn
    /// one when it exists, else the window-average one.
    pub projected_pct_at_reset: Option<f64>,
    pub projection_basis: Option<ProjectionBasis>,
    /// The burn rate, in percentage points per hour, that would end the
    /// window exactly at the critical threshold. Burning slower than
    /// this keeps the window out of critical.
    pub sustainable_burn_pct_per_hour: Option<f64>,
    /// The critical threshold `sustainable_burn_pct_per_hour` aims at.
    pub sustainable_target_pct: f64,
    /// When the window reaches 100 percent at the projected rate, if
    /// that is before reset.
    pub exhausts_at: Option<DateTime<Utc>>,
    pub confidence: Confidence,
    pub pressure: Pressure,
    /// What put the window at that pressure. `None` at pressure `none`.
    pub pressure_basis: Option<PressureBasis>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spend_used_usd: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spend_limit_usd: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spend_period: Option<String>,
}

/// Length of a named window. A spend limit's period is not a fixed
/// length the connector knows, so it has none and is never projected;
/// the same goes for a window kind this build has no name for.
#[must_use]
pub fn window_length(window: &str) -> Option<Duration> {
    match window {
        WINDOW_FIVE_HOUR => Some(Duration::hours(5)),
        WINDOW_SEVEN_DAY | WINDOW_SEVEN_DAY_MODEL => Some(Duration::days(7)),
        _ => None,
    }
}

/// How far back "recent" reaches for a window, and the least span of
/// readings that makes a recent rate meaningful.
fn recent_lookback(window: &str) -> Option<(Duration, Duration)> {
    match window {
        WINDOW_FIVE_HOUR => Some((Duration::minutes(60), Duration::minutes(10))),
        WINDOW_SEVEN_DAY | WINDOW_SEVEN_DAY_MODEL => {
            Some((Duration::hours(24), Duration::hours(2)))
        }
        _ => None,
    }
}

/// Which regime a window belongs to.
#[must_use]
pub fn regime_of(window: &str) -> &'static str {
    if window == WINDOW_SPEND_LIMIT {
        REGIME_METERED
    } else {
        REGIME_SUBSCRIPTION
    }
}

#[allow(clippy::cast_precision_loss)]
fn hours(duration: Duration) -> f64 {
    duration.num_seconds() as f64 / 3600.0
}

/// Two reset times name the same window instance when they agree to the
/// minute; Claude Code reports whole seconds and the value is stable
/// within an instance.
fn same_instance(left: Option<DateTime<Utc>>, right: Option<DateTime<Utc>>) -> bool {
    match (left, right) {
        (Some(left), Some(right)) => (left - right).num_seconds().abs() < 60,
        _ => false,
    }
}

/// Recent burn rate in percentage points per hour, with the number of
/// readings it rests on, from the history points of the same window
/// instance.
///
/// History holds a point each time the value changed and, while a
/// source kept reading an unchanged value, one about every half hour.
/// The baseline is the last point at or before the start of the
/// lookback, at its own time, or the first point inside the lookback
/// when nothing earlier exists. Under steady reading that point lies
/// within half an hour of the lookback's start. After a stretch in
/// which nothing was read it lies further back, and the rate is then
/// the average since that reading: a rise that happened unobserved is
/// never charged to the lookback alone. `as_of` is when the reading was
/// last known current.
fn recent_burn(
    reading: &RateLimitReading,
    as_of: DateTime<Utc>,
    history: &[WindowPoint],
) -> Option<(f64, usize)> {
    let (lookback, minimum_span) = recent_lookback(&reading.limit_window)?;
    let lookback_start = as_of - lookback;
    let mut points: Vec<&WindowPoint> = history
        .iter()
        .filter(|point| same_instance(point.resets_at, reading.resets_at))
        .filter(|point| point.observed_at <= as_of)
        .collect();
    points.sort_by_key(|point| point.observed_at);

    let before = points
        .iter()
        .rev()
        .find(|point| point.observed_at <= lookback_start);
    let inside = points
        .iter()
        .filter(|point| point.observed_at > lookback_start)
        .count();
    let baseline = match before {
        Some(point) => point,
        None => points.first()?,
    };
    let (baseline_at, baseline_pct) = (baseline.observed_at, baseline.used_pct);
    let span = as_of - baseline_at;
    if span < minimum_span {
        return None;
    }
    let rate = (reading.used_pct - baseline_pct) / hours(span);
    // A falling percentage inside one instance is a reporting artifact,
    // not a negative burn.
    (rate >= 0.0).then_some((rate, inside + usize::from(before.is_some()) + 1))
}

fn age_label(age: Duration) -> String {
    let minutes = age.num_minutes().max(0);
    match (minutes / 1440, (minutes % 1440) / 60, minutes % 60) {
        (0, 0, minutes) => format!("{minutes} min"),
        (0, hours, minutes) => format!("{hours} h {minutes:02} min"),
        (days, hours, _) => format!("{days} d {hours} h"),
    }
}

/// Assess one window reading against the clock and its history.
/// `history` may be empty (the hook has none); the assessment then
/// rests on the window average alone.
///
/// Every time-dependent figure is anchored at `reading.fresh_at`, when
/// the value was last known current, never at when a status line last
/// redrew (D13). A reading of unknown age is reported with its
/// percentage and nothing derived from time.
#[must_use]
#[allow(clippy::too_many_lines)] // One assessment, built top to bottom.
pub fn assess_window(
    reading: &RateLimitReading,
    history: &[WindowPoint],
    now: DateTime<Utc>,
    thresholds: &BudgetThresholds,
) -> WindowAssessment {
    let age = reading.fresh_at.map(|fresh_at| (now - fresh_at).max(Duration::zero()));
    let reset_since_observation = reading.resets_at.is_some_and(|resets_at| resets_at <= now);
    let to_reset = reading
        .resets_at
        .filter(|_| !reset_since_observation)
        .map(|resets_at| resets_at - now);
    let stale = age.is_some_and(|age| age.num_seconds() > STALE_READING_SECONDS);

    let (status, status_reason) = if reset_since_observation {
        (
            WindowStatus::ResetSinceObservation,
            Some("The window has reset since this value was read; it describes the previous window.".to_owned()),
        )
    } else {
        match age {
            None => (
                WindowStatus::Unverified,
                Some("The session that reported this value has shown no API activity since tokenscale began tracking it, so its age is unknown. It may be days old.".to_owned()),
            ),
            Some(age) if stale => (
                WindowStatus::Stale,
                Some(format!(
                    "Last known current {} ago. Utilization is account-wide, so usage since then is not in it.",
                    age_label(age)
                )),
            ),
            Some(_) => (WindowStatus::Ok, None),
        }
    };

    let mut assessment = WindowAssessment {
        window: reading.limit_window.clone(),
        scope: reading.scope.clone(),
        regime: regime_of(&reading.limit_window),
        status,
        status_reason,
        source: reading.source.clone(),
        used_pct: reading.used_pct,
        resets_at: reading.resets_at,
        minutes_to_reset: to_reset.map(|remaining| remaining.num_minutes()),
        current_as_of: reading.fresh_at,
        age_minutes: age.map(|age| age.num_minutes()),
        is_active: reading.is_active,
        severity: reading.severity.clone(),
        reset_since_observation,
        recent_burn_pct_per_hour: None,
        window_average_pct_per_hour: None,
        projected_pct_at_reset_recent_burn: None,
        projected_pct_at_reset_window_average: None,
        projected_pct_at_reset: None,
        projection_basis: None,
        sustainable_burn_pct_per_hour: None,
        sustainable_target_pct: thresholds.window_critical_pct,
        exhausts_at: None,
        confidence: Confidence::Low,
        pressure: Pressure::None,
        pressure_basis: None,
        spend_used_usd: reading.spend_used_usd,
        spend_limit_usd: reading.spend_limit_usd,
        spend_period: reading.spend_period.clone(),
    };

    if reset_since_observation {
        // The number describes a window that no longer exists. Report
        // it, flagged, and claim nothing about the present.
        return assessment;
    }

    let mut chosen: Option<(f64, f64, ProjectionBasis)> = None;
    let mut recent = None;
    if let Some(as_of) = reading.fresh_at {
        recent = recent_burn(reading, as_of, history);
        assessment.recent_burn_pct_per_hour = recent.map(|(rate, _)| round_to(rate, 2));

        // Elapsed and remaining time both run to and from `as_of`: the
        // percentage is only known as of then, and anchoring there keeps
        // an old reading from silently shrinking the horizon.
        let remaining = reading
            .resets_at
            .map(|resets_at| hours(resets_at - as_of).max(0.0));
        let elapsed = window_length(&reading.limit_window)
            .zip(reading.resets_at)
            .map(|(length, resets_at)| (as_of - (resets_at - length), length))
            .filter(|(elapsed, _)| *elapsed > Duration::zero());

        let mut from_average = None;
        if let Some((elapsed, length)) = elapsed {
            let average = reading.used_pct / hours(elapsed);
            assessment.window_average_pct_per_hour = Some(round_to(average, 2));
            let fraction = hours(elapsed) / hours(length);
            if fraction >= MIN_ELAPSED_FRACTION_FOR_AVERAGE {
                from_average = Some((average, reading.used_pct / fraction));
            }
        }
        let from_recent = recent
            .zip(remaining)
            .map(|((rate, _), remaining)| (rate, reading.used_pct + rate * remaining));

        assessment.projected_pct_at_reset_recent_burn =
            from_recent.map(|(_, projected)| round_to(projected, 1));
        assessment.projected_pct_at_reset_window_average =
            from_average.map(|(_, projected)| round_to(projected, 1));
        chosen = from_recent
            .map(|(rate, projected)| (rate, projected, ProjectionBasis::RecentBurn))
            .or(from_average
                .map(|(rate, projected)| (rate, projected, ProjectionBasis::WindowAverage)));

        if let Some(remaining) = remaining.filter(|remaining| *remaining > 0.0) {
            if reading.used_pct < thresholds.window_critical_pct {
                assessment.sustainable_burn_pct_per_hour = Some(round_to(
                    (thresholds.window_critical_pct - reading.used_pct) / remaining,
                    2,
                ));
            }
        }

        if let Some((rate, projected, basis)) = chosen {
            assessment.projected_pct_at_reset = Some(round_to(projected, 1));
            assessment.projection_basis = Some(basis);
            if projected >= 100.0 && rate > 0.0 && reading.used_pct < 100.0 {
                let hours_to_full = (100.0 - reading.used_pct) / rate;
                #[allow(clippy::cast_possible_truncation)]
                let seconds_to_full = (hours_to_full * 3600.0) as i64;
                assessment.exhausts_at = Some(as_of + Duration::seconds(seconds_to_full));
            }
        }
    }

    assessment.confidence = match (assessment.projection_basis, recent) {
        _ if stale || reading.fresh_at.is_none() => Confidence::Low,
        (Some(ProjectionBasis::RecentBurn), Some((_, readings))) if readings >= 3 => {
            Confidence::High
        }
        (Some(_), _) => Confidence::Medium,
        (None, _) => Confidence::Low,
    };

    let projected = chosen.map_or(0.0, |(_, projected, _)| projected);
    let projection_basis = chosen.map(|(_, _, basis)| match basis {
        ProjectionBasis::RecentBurn => PressureBasis::RecentBurn,
        ProjectionBasis::WindowAverage => PressureBasis::WindowAverage,
    });
    (assessment.pressure, assessment.pressure_basis) =
        if reading.used_pct >= thresholds.window_critical_pct {
            (Pressure::Critical, Some(PressureBasis::UsedPct))
        } else if reading.used_pct >= thresholds.window_warn_pct {
            (Pressure::High, Some(PressureBasis::UsedPct))
        } else if projected >= 100.0 {
            (Pressure::High, projection_basis)
        } else if projected >= 85.0 {
            (Pressure::Watch, projection_basis)
        } else {
            (Pressure::None, None)
        };

    assessment
}

/// Round for presentation; the connector's numbers are estimates and
/// spurious digits waste the reader's context.
#[must_use]
pub fn round_to(value: f64, places: i32) -> f64 {
    let factor = 10f64.powi(places);
    (value * factor).round() / factor
}

/// The window that speaks for the account, as an index into
/// `assessments`, and why (D14).
///
/// Claude Code marks the limit that binds; when it does, pressure
/// follows that row (the worst of them if several are marked). When no
/// row is marked, which is every status line reading, pressure follows
/// the window under the most pressure, and among equals the most used.
/// A window that has reset since it was read never drives, and a
/// reading of unknown age drives only when no reading of known age
/// exists at all: a figure that may be days old must not outrank one
/// that was just read.
#[must_use]
pub fn pressure_driver(assessments: &[WindowAssessment]) -> Option<(usize, DriverReason)> {
    fn worst<'a>(
        candidates: impl Iterator<Item = (usize, &'a WindowAssessment)>,
    ) -> Option<usize> {
        candidates
            .max_by(|(_, left), (_, right)| {
                left.pressure
                    .cmp(&right.pressure)
                    .then(left.used_pct.total_cmp(&right.used_pct))
            })
            .map(|(index, _)| index)
    }
    let live = || {
        assessments
            .iter()
            .enumerate()
            .filter(|(_, assessment)| !assessment.reset_since_observation)
    };
    let dated = || live().filter(|(_, assessment)| assessment.status != WindowStatus::Unverified);
    if let Some(index) = worst(dated().filter(|(_, assessment)| assessment.is_active == Some(true))) {
        return Some((index, DriverReason::MarkedActive));
    }
    worst(dated())
        .or_else(|| worst(live()))
        .map(|index| (index, DriverReason::HighestPressure))
}

/// The account's pressure: that of the window [`pressure_driver`] picks.
#[must_use]
pub fn overall_pressure(assessments: &[WindowAssessment]) -> Pressure {
    pressure_driver(assessments).map_or(Pressure::None, |(index, _)| assessments[index].pressure)
}

/// What a thread can do about the pressure it is under. Advisory only
/// (D10): the connector names a subagent model alias and an effort, it
/// never changes anything.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Recommendation {
    /// Claude Code model alias to pass when spawning subagents.
    pub subagent_model: &'static str,
    pub effort: &'static str,
    pub rationale: &'static str,
}

/// A recommendation for the given pressure, or `None` when there is
/// nothing to change.
#[must_use]
pub fn recommend(pressure: Pressure, regime: &str) -> Option<Recommendation> {
    if regime == REGIME_METERED {
        return match pressure {
            Pressure::None | Pressure::Watch => None,
            Pressure::High | Pressure::Critical => Some(Recommendation {
                subagent_model: "haiku",
                effort: "medium",
                rationale: "Metered spend is near its limit; every token is billed. Use the cheapest model that can do each subtask and defer what can wait.",
            }),
        };
    }
    match pressure {
        Pressure::None => None,
        Pressure::Watch => Some(Recommendation {
            subagent_model: "sonnet",
            effort: "medium",
            rationale: "On course to end the window close to full. Route search, reading, and mechanical subtasks to a cheaper subagent model.",
        }),
        Pressure::High => Some(Recommendation {
            subagent_model: "haiku",
            effort: "medium",
            rationale: "Window is past the warn threshold or projected to run out before reset. Use haiku for search and mechanical subtasks, sonnet where a subtask needs judgment, and defer heavy work that can wait for the reset.",
        }),
        Pressure::Critical => Some(Recommendation {
            subagent_model: "haiku",
            effort: "low",
            rationale: "Window is nearly exhausted. Finish or checkpoint the current step, avoid spawning subagents, and defer the rest until the reset.",
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(hour: u32, minute: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 5, hour, minute, 0).unwrap()
    }

    fn reading(window: &str, observed: DateTime<Utc>, used_pct: f64, resets: DateTime<Utc>) -> RateLimitReading {
        RateLimitReading {
            observed_at: observed,
            host: "studio".to_owned(),
            session_id: "s1".to_owned(),
            limit_window: window.to_owned(),
            used_pct,
            resets_at: Some(resets),
            source: tokenscale_core::rate_limit::SOURCE_STATUSLINE.to_owned(),
            fresh_at: Some(observed),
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

    fn point(observed: DateTime<Utc>, used_pct: f64, resets: DateTime<Utc>) -> WindowPoint {
        WindowPoint {
            observed_at: observed,
            used_pct,
            resets_at: Some(resets),
        }
    }

    #[test]
    fn window_average_projects_linearly() {
        // Window 10:00 to 15:00. At 12:30, half elapsed, 40 percent used.
        let assessed = assess_window(
            &reading(WINDOW_FIVE_HOUR, at(12, 30), 40.0, at(15, 0)),
            &[],
            at(12, 31),
            &BudgetThresholds::default(),
        );
        assert_eq!(assessed.projected_pct_at_reset, Some(80.0));
        assert_eq!(assessed.projection_basis, Some(ProjectionBasis::WindowAverage));
        assert_eq!(assessed.window_average_pct_per_hour, Some(16.0));
        assert_eq!(assessed.pressure, Pressure::None);
        assert_eq!(assessed.confidence, Confidence::Medium);
        assert_eq!(assessed.exhausts_at, None);
        assert_eq!(assessed.minutes_to_reset, Some(149));
    }

    #[test]
    fn recent_burn_overrides_the_average_and_dates_exhaustion() {
        // 40 percent at 12:30 but 20 points burned in the last half hour.
        let resets = at(15, 0);
        let history = [
            point(at(12, 0), 20.0, resets),
            point(at(12, 15), 30.0, resets),
        ];
        let assessed = assess_window(
            &reading(WINDOW_FIVE_HOUR, at(12, 30), 40.0, resets),
            &history,
            at(12, 30),
            &BudgetThresholds::default(),
        );
        assert_eq!(assessed.recent_burn_pct_per_hour, Some(40.0));
        assert_eq!(assessed.projection_basis, Some(ProjectionBasis::RecentBurn));
        // 40 + 40 per hour for 2.5 hours.
        assert_eq!(assessed.projected_pct_at_reset, Some(140.0));
        // 60 points left at 40 per hour: 90 minutes.
        assert_eq!(assessed.exhausts_at, Some(at(14, 0)));
        assert_eq!(assessed.pressure, Pressure::High);
        assert_eq!(assessed.confidence, Confidence::High);
    }

    #[test]
    fn history_from_a_previous_window_instance_is_ignored() {
        let history = [point(at(12, 0), 95.0, at(12, 10))];
        let assessed = assess_window(
            &reading(WINDOW_FIVE_HOUR, at(12, 30), 5.0, at(17, 10)),
            &history,
            at(12, 30),
            &BudgetThresholds::default(),
        );
        assert_eq!(assessed.recent_burn_pct_per_hour, None);
        // Twenty minutes into a five-hour window: too early to project.
        assert_eq!(assessed.projected_pct_at_reset, None);
        assert_eq!(assessed.confidence, Confidence::Low);
    }

    #[test]
    fn thresholds_set_pressure() {
        let thresholds = BudgetThresholds::default();
        let high = assess_window(
            &reading(WINDOW_SEVEN_DAY, at(12, 0), 72.0, at(12, 0) + Duration::hours(1)),
            &[],
            at(12, 0),
            &thresholds,
        );
        assert_eq!(high.pressure, Pressure::High);
        let critical = assess_window(
            &reading(WINDOW_SEVEN_DAY, at(12, 0), 93.0, at(12, 0) + Duration::hours(1)),
            &[],
            at(12, 0),
            &thresholds,
        );
        assert_eq!(critical.pressure, Pressure::Critical);
        assert_eq!(overall_pressure(&[high, critical]), Pressure::Critical);
    }

    #[test]
    fn a_window_that_has_reset_claims_nothing() {
        let assessed = assess_window(
            &reading(WINDOW_FIVE_HOUR, at(9, 0), 95.0, at(10, 0)),
            &[],
            at(12, 0),
            &BudgetThresholds::default(),
        );
        assert!(assessed.reset_since_observation);
        assert_eq!(assessed.pressure, Pressure::None);
        assert_eq!(assessed.projected_pct_at_reset, None);
        assert_eq!(assessed.minutes_to_reset, None);
    }

    #[test]
    fn a_stale_reading_lowers_confidence() {
        let assessed = assess_window(
            &reading(WINDOW_FIVE_HOUR, at(12, 30), 40.0, at(15, 0)),
            &[],
            at(13, 30),
            &BudgetThresholds::default(),
        );
        assert_eq!(assessed.confidence, Confidence::Low);
        assert_eq!(assessed.age_minutes, Some(60));
        assert_eq!(assessed.status, WindowStatus::Stale);
        assert!(assessed.status_reason.unwrap().contains("1 h 00 min ago"));
    }

    #[test]
    fn a_reading_of_unknown_age_claims_nothing_about_time() {
        // The redraw case: observed a minute ago, last current nobody knows.
        let mut redrawn = reading(WINDOW_SEVEN_DAY, at(12, 29), 18.0, at(12, 0) + Duration::days(3));
        redrawn.fresh_at = None;
        let history = [point(at(1, 0), 9.0, at(12, 0) + Duration::days(3))];
        let assessed = assess_window(&redrawn, &history, at(12, 30), &BudgetThresholds::default());
        assert_eq!(assessed.status, WindowStatus::Unverified);
        assert_eq!(assessed.age_minutes, None);
        assert_eq!(assessed.recent_burn_pct_per_hour, None);
        assert_eq!(assessed.projected_pct_at_reset, None);
        assert_eq!(assessed.confidence, Confidence::Low);
        assert_eq!(assessed.pressure, Pressure::None);
        // The percentage itself still counts against the thresholds.
        redrawn.used_pct = 95.0;
        let assessed = assess_window(&redrawn, &[], at(12, 30), &BudgetThresholds::default());
        assert_eq!(assessed.pressure, Pressure::Critical);
        assert_eq!(assessed.pressure_basis, Some(PressureBasis::UsedPct));
    }

    #[test]
    fn both_projections_are_reported_with_the_one_that_drives() {
        // Window 10:00 to 15:00, 40 percent at 12:30: average projects 80,
        // recent burn (40 per hour) projects 140.
        let resets = at(15, 0);
        let history = [point(at(12, 0), 20.0, resets)];
        let assessed = assess_window(
            &reading(WINDOW_FIVE_HOUR, at(12, 30), 40.0, resets),
            &history,
            at(12, 30),
            &BudgetThresholds::default(),
        );
        assert_eq!(assessed.projected_pct_at_reset_window_average, Some(80.0));
        assert_eq!(assessed.projected_pct_at_reset_recent_burn, Some(140.0));
        assert_eq!(assessed.projected_pct_at_reset, Some(140.0));
        assert_eq!(assessed.pressure, Pressure::High);
        assert_eq!(assessed.pressure_basis, Some(PressureBasis::RecentBurn));
        // 50 points of room to the 90 percent threshold over 2.5 hours.
        assert_eq!(assessed.sustainable_burn_pct_per_hour, Some(20.0));
        assert!((assessed.sustainable_target_pct - 90.0).abs() < f64::EPSILON);
    }

    #[test]
    fn recent_burn_starts_from_the_reading_at_the_start_of_the_lookback() {
        // Seven-day window, read steadily. It was confirmed at 40 a
        // quarter of an hour before the 24-hour lookback began, changed
        // to 43 two hours ago, and was read as 43 just now. That is 3
        // points over 24 and a quarter hours, not 3 points in 2 hours.
        let resets = at(12, 0) + Duration::days(3);
        let now = at(12, 0);
        let history = [
            point(now - Duration::hours(30), 40.0, resets),
            point(now - Duration::minutes(24 * 60 + 15), 40.0, resets),
            point(now - Duration::hours(2), 43.0, resets),
        ];
        let assessed = assess_window(
            &reading(WINDOW_SEVEN_DAY, now, 43.0, resets),
            &history,
            now,
            &BudgetThresholds::default(),
        );
        assert_eq!(assessed.recent_burn_pct_per_hour, Some(0.12));
    }

    #[test]
    fn a_rise_during_an_unread_stretch_is_not_charged_to_the_lookback() {
        // Nothing was read for sixty hours. The value went from 20 to 44
        // somewhere in that stretch and to 45 since. The honest rate is
        // the average since the last reading before the lookback, 25
        // points over 62 hours, not 25 points in the last 24.
        let resets = at(12, 0) + Duration::days(3);
        let now = at(12, 0);
        let history = [
            point(now - Duration::hours(62), 20.0, resets),
            point(now - Duration::hours(2), 44.0, resets),
        ];
        let assessed = assess_window(
            &reading(WINDOW_SEVEN_DAY, now, 45.0, resets),
            &history,
            now,
            &BudgetThresholds::default(),
        );
        assert_eq!(assessed.recent_burn_pct_per_hour, Some(0.4));
    }

    #[test]
    fn two_idle_sessions_disagreeing_is_not_a_burn_rate() {
        // What happened on 2026-12-06: three redraws at one instant said
        // 9, 9 and 18, none of known age. With no point of known age in
        // the history there is no recent burn to report.
        let resets = at(12, 0) + Duration::days(3);
        let assessed = assess_window(
            &reading(WINDOW_SEVEN_DAY, at(12, 0), 18.0, resets),
            &[],
            at(12, 0),
            &BudgetThresholds::default(),
        );
        assert_eq!(assessed.recent_burn_pct_per_hour, None);
        assert_eq!(assessed.projection_basis, Some(ProjectionBasis::WindowAverage));
    }

    #[test]
    fn pressure_follows_the_limit_claude_code_marks_as_binding() {
        let thresholds = BudgetThresholds::default();
        let resets = at(12, 0) + Duration::days(3);
        let mut all_models = reading(WINDOW_SEVEN_DAY, at(12, 0), 75.0, resets);
        all_models.is_active = Some(false);
        let mut fable = reading(WINDOW_SEVEN_DAY_MODEL, at(12, 0), 60.0, resets);
        fable.scope = Some("Fable".to_owned());
        fable.is_active = Some(true);
        let assessed = [
            assess_window(&all_models, &[], at(12, 0), &thresholds),
            assess_window(&fable, &[], at(12, 0), &thresholds),
        ];
        assert_eq!(assessed[0].pressure, Pressure::High);
        assert_eq!(pressure_driver(&assessed), Some((1, DriverReason::MarkedActive)));
        assert_eq!(overall_pressure(&assessed), assessed[1].pressure);

        // Nothing marked: the window under the most pressure, and among
        // equals the most used.
        let unmarked = [
            assess_window(&reading(WINDOW_SEVEN_DAY, at(12, 0), 50.0, resets), &[], at(12, 0), &thresholds),
            assess_window(&reading(WINDOW_FIVE_HOUR, at(12, 0), 72.0, at(15, 0)), &[], at(12, 0), &thresholds),
        ];
        assert_eq!(pressure_driver(&unmarked), Some((1, DriverReason::HighestPressure)));
        assert_eq!(pressure_driver(&[]), None);
    }

    #[test]
    fn a_reading_of_unknown_age_drives_only_when_nothing_else_is_known() {
        let thresholds = BudgetThresholds::default();
        let resets = at(12, 0) + Duration::days(3);
        // An idle session's 95 percent, age unknown, beside a seven-day
        // figure read just now.
        let mut redrawn = reading(WINDOW_FIVE_HOUR, at(12, 0), 95.0, at(15, 0));
        redrawn.fresh_at = None;
        let current = reading(WINDOW_SEVEN_DAY, at(12, 0), 30.0, resets);
        let assessed = [
            assess_window(&redrawn, &[], at(12, 0), &thresholds),
            assess_window(&current, &[], at(12, 0), &thresholds),
        ];
        assert_eq!(assessed[0].status, WindowStatus::Unverified);
        assert_eq!(pressure_driver(&assessed), Some((1, DriverReason::HighestPressure)));
        assert_eq!(overall_pressure(&assessed), assessed[1].pressure);

        // Alone, it is still the best there is, and it is said to be
        // unverified.
        let alone = [assess_window(&redrawn, &[], at(12, 0), &thresholds)];
        assert_eq!(pressure_driver(&alone), Some((0, DriverReason::HighestPressure)));
    }

    #[test]
    fn spend_limits_are_metered_and_never_projected() {
        let mut spend = reading(WINDOW_SPEND_LIMIT, at(12, 0), 95.0, at(23, 0));
        spend.spend_used_usd = Some(95.0);
        spend.spend_limit_usd = Some(100.0);
        let assessed = assess_window(&spend, &[], at(12, 0), &BudgetThresholds::default());
        assert_eq!(assessed.regime, REGIME_METERED);
        assert_eq!(assessed.projected_pct_at_reset, None);
        assert_eq!(assessed.pressure, Pressure::Critical);
        assert_eq!(
            recommend(assessed.pressure, assessed.regime).unwrap().subagent_model,
            "haiku"
        );
    }

    #[test]
    fn no_pressure_means_no_recommendation() {
        assert_eq!(recommend(Pressure::None, REGIME_SUBSCRIPTION), None);
        assert!(recommend(Pressure::Watch, REGIME_SUBSCRIPTION).is_some());
    }
}
