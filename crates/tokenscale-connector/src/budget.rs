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
use tokenscale_core::rate_limit::{WINDOW_FIVE_HOUR, WINDOW_SEVEN_DAY, WINDOW_SPEND_LIMIT};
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
    pub regime: &'static str,
    pub used_pct: f64,
    pub resets_at: Option<DateTime<Utc>>,
    pub minutes_to_reset: Option<i64>,
    pub observed_at: DateTime<Utc>,
    pub observed_age_minutes: i64,
    /// The reset time has passed since this was observed, so the window
    /// has rolled over and `used_pct` describes the previous one.
    pub reset_since_observation: bool,
    /// Percentage points per hour over the recent lookback.
    pub recent_burn_pct_per_hour: Option<f64>,
    /// Percentage points per hour since the window opened.
    pub window_average_pct_per_hour: Option<f64>,
    pub projected_pct_at_reset: Option<f64>,
    pub projection_basis: Option<ProjectionBasis>,
    /// When the window reaches 100 percent at the projected rate, if
    /// that is before reset.
    pub exhausts_at: Option<DateTime<Utc>>,
    pub confidence: Confidence,
    pub pressure: Pressure,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spend_used_usd: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spend_limit_usd: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spend_period: Option<String>,
}

/// Length of a named window. A spend limit's period is not a fixed
/// length the connector knows, so it has none and is never projected.
#[must_use]
pub fn window_length(window: &str) -> Option<Duration> {
    match window {
        WINDOW_FIVE_HOUR => Some(Duration::hours(5)),
        WINDOW_SEVEN_DAY => Some(Duration::days(7)),
        _ => None,
    }
}

/// How far back "recent" reaches for a window, and the least span of
/// readings that makes a recent rate meaningful.
fn recent_lookback(window: &str) -> Option<(Duration, Duration)> {
    match window {
        WINDOW_FIVE_HOUR => Some((Duration::minutes(60), Duration::minutes(10))),
        WINDOW_SEVEN_DAY => Some((Duration::hours(24), Duration::hours(2))),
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
/// instance inside the lookback.
fn recent_burn(
    reading: &RateLimitReading,
    history: &[WindowPoint],
) -> Option<(f64, usize)> {
    let (lookback, minimum_span) = recent_lookback(&reading.limit_window)?;
    let earliest_allowed = reading.observed_at - lookback;
    let mut points: Vec<&WindowPoint> = history
        .iter()
        .filter(|point| same_instance(point.resets_at, reading.resets_at))
        .filter(|point| point.observed_at >= earliest_allowed)
        .filter(|point| point.observed_at <= reading.observed_at)
        .collect();
    points.sort_by_key(|point| point.observed_at);
    let first = points.first()?;
    let span = reading.observed_at - first.observed_at;
    if span < minimum_span {
        return None;
    }
    let rate = (reading.used_pct - first.used_pct) / hours(span);
    // A falling percentage inside one instance is a reporting artifact,
    // not a negative burn.
    (rate >= 0.0).then_some((rate, points.len() + 1))
}

/// Assess one window reading against the clock and its history.
/// `history` may be empty (the hook has none); the assessment then
/// rests on the window average alone.
#[must_use]
pub fn assess_window(
    reading: &RateLimitReading,
    history: &[WindowPoint],
    now: DateTime<Utc>,
    thresholds: &BudgetThresholds,
) -> WindowAssessment {
    let observed_age = now - reading.observed_at;
    let reset_since_observation = reading.resets_at.is_some_and(|resets_at| resets_at <= now);
    let to_reset = reading
        .resets_at
        .filter(|_| !reset_since_observation)
        .map(|resets_at| resets_at - now);

    let mut assessment = WindowAssessment {
        window: reading.limit_window.clone(),
        regime: regime_of(&reading.limit_window),
        used_pct: reading.used_pct,
        resets_at: reading.resets_at,
        minutes_to_reset: to_reset.map(|remaining| remaining.num_minutes()),
        observed_at: reading.observed_at,
        observed_age_minutes: observed_age.num_minutes().max(0),
        reset_since_observation,
        recent_burn_pct_per_hour: None,
        window_average_pct_per_hour: None,
        projected_pct_at_reset: None,
        projection_basis: None,
        exhausts_at: None,
        confidence: Confidence::Low,
        pressure: Pressure::None,
        spend_used_usd: reading.spend_used_usd,
        spend_limit_usd: reading.spend_limit_usd,
        spend_period: reading.spend_period.clone(),
    };

    if reset_since_observation {
        // The number describes a window that no longer exists. Report
        // it, flagged, and claim nothing about the present.
        return assessment;
    }

    let recent = recent_burn(reading, history);
    assessment.recent_burn_pct_per_hour = recent.map(|(rate, _)| round_to(rate, 2));

    // Elapsed time is measured to the observation, not to now: the
    // percentage is only known as of when it was read.
    let elapsed = window_length(&reading.limit_window)
        .zip(reading.resets_at)
        .map(|(length, resets_at)| (reading.observed_at - (resets_at - length), length));
    let mut elapsed_fraction = None;
    if let Some((elapsed, length)) = elapsed {
        if elapsed > Duration::zero() {
            assessment.window_average_pct_per_hour =
                Some(round_to(reading.used_pct / hours(elapsed), 2));
            elapsed_fraction = Some(hours(elapsed) / hours(length));
        }
    }

    // Remaining time for projection also runs from the observation, so
    // a stale reading does not silently shrink the horizon.
    let hours_from_observation_to_reset = reading
        .resets_at
        .map(|resets_at| hours(resets_at - reading.observed_at).max(0.0));

    let projection = match (recent, hours_from_observation_to_reset) {
        (Some((rate, _)), Some(remaining)) => {
            Some((rate, reading.used_pct + rate * remaining, ProjectionBasis::RecentBurn))
        }
        _ => match (elapsed_fraction, assessment.window_average_pct_per_hour) {
            (Some(fraction), Some(average)) if fraction >= MIN_ELAPSED_FRACTION_FOR_AVERAGE => {
                Some((average, reading.used_pct / fraction, ProjectionBasis::WindowAverage))
            }
            _ => None,
        },
    };

    if let Some((rate, projected, basis)) = projection {
        assessment.projected_pct_at_reset = Some(round_to(projected, 1));
        assessment.projection_basis = Some(basis);
        if projected >= 100.0 && rate > 0.0 && reading.used_pct < 100.0 {
            let hours_to_full = (100.0 - reading.used_pct) / rate;
            #[allow(clippy::cast_possible_truncation)]
            let seconds_to_full = (hours_to_full * 3600.0) as i64;
            assessment.exhausts_at = Some(reading.observed_at + Duration::seconds(seconds_to_full));
        }
    }

    let stale = observed_age.num_seconds() > STALE_READING_SECONDS;
    assessment.confidence = match (assessment.projection_basis, recent) {
        _ if stale => Confidence::Low,
        (Some(ProjectionBasis::RecentBurn), Some((_, readings))) if readings >= 3 => {
            Confidence::High
        }
        (Some(_), _) => Confidence::Medium,
        (None, _) => Confidence::Low,
    };

    let projected = assessment.projected_pct_at_reset.unwrap_or(0.0);
    assessment.pressure = if reading.used_pct >= thresholds.window_critical_pct {
        Pressure::Critical
    } else if reading.used_pct >= thresholds.window_warn_pct || projected >= 100.0 {
        Pressure::High
    } else if projected >= 85.0 {
        Pressure::Watch
    } else {
        Pressure::None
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

/// The worst pressure across assessed windows.
#[must_use]
pub fn overall_pressure(assessments: &[WindowAssessment]) -> Pressure {
    assessments
        .iter()
        .map(|assessment| assessment.pressure)
        .max()
        .unwrap_or(Pressure::None)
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
        assert_eq!(assessed.observed_age_minutes, 60);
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
