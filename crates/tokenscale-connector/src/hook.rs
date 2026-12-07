//! The nudge hook (D7): a Claude Code `UserPromptSubmit` and
//! `SessionStart` hook that tells a thread about budget pressure when a
//! threshold is crossed, and tells it its own session id (D6).
//!
//! Silent by default. On a prompt it speaks only when something is new:
//! a window crossed the warn or critical threshold, a window became
//! projected to run out before reset, or the session's cost passed the
//! configured level (and again at each doubling). Each is said once per
//! window instance, remembered in a small file beside the status line's
//! session state. At session start, and after a `/clear` or compaction
//! (which are session starts to Claude Code), it restates the session
//! id and any standing pressure, since the context that held them is
//! gone.
//!
//! It reads only small files in the spool directory: each session's
//! status line state, and the usage report collector's last read and
//! status. No database, no scan. It never blocks a prompt: every
//! failure path prints nothing, and the caller exits 0. Starting the
//! collector in the background is the caller's business (the CLI does
//! it after this returns) and is never waited on.
//!
//! A figure of unknown age is never announced as pressure (D13): a
//! status line that only redraws repeats what its session last heard,
//! which may be days old.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokenscale_core::RateLimitReading;
use tokenscale_ingest_cc::collector::read_collector_status;
use tokenscale_ingest_cc::statusline::{
    hook_state_path, read_session_state, read_session_states, StatuslineSnapshot,
};

use crate::budget::{
    assess_window, overall_pressure, recommend, BudgetThresholds, Pressure, WindowAssessment,
    WindowStatus, REGIME_SUBSCRIPTION,
};

const EVENT_SESSION_START: &str = "SessionStart";
const EVENT_USER_PROMPT_SUBMIT: &str = "UserPromptSubmit";

/// What the hook needs to know about this installation.
#[derive(Debug, Clone)]
pub struct HookSettings {
    /// Every spool directory to read session state from. The first is
    /// this machine's, and is where the hook keeps its own memory.
    pub statusline_spool_dirs: Vec<PathBuf>,
    pub thresholds: BudgetThresholds,
}

/// What the hook has already told a session.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct HookMemory {
    /// The session id has been put into context since the last session
    /// start.
    #[serde(default)]
    announced: bool,
    /// Keys of the notices already given.
    #[serde(default)]
    said: BTreeSet<String>,
}

fn load_memory(path: &Path) -> HookMemory {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn store_memory(path: &Path, memory: &HookMemory) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension(format!("hook.tmp-{}", std::process::id()));
    std::fs::write(&temporary, serde_json::to_vec(memory).map_err(std::io::Error::other)?)?;
    std::fs::rename(&temporary, path)
}

/// The most current reading of each window (name plus scope) across
/// every session's state and the collector's last read.
fn newest_readings(states: &[StatuslineSnapshot]) -> Vec<RateLimitReading> {
    let mut newest: Vec<RateLimitReading> = Vec::new();
    for reading in states.iter().flat_map(StatuslineSnapshot::to_readings) {
        match newest.iter_mut().find(|existing| existing.same_window(&reading)) {
            Some(existing) if reading.is_more_current_than(existing) => *existing = reading,
            Some(_) => {}
            None => newest.push(reading),
        }
    }
    newest.sort_by(|left, right| {
        (&left.limit_window, &left.scope).cmp(&(&right.limit_window, &right.scope))
    });
    newest
}

fn window_label(window: &str, scope: Option<&str>) -> String {
    match (window, scope) {
        ("five_hour", _) => "5-hour window".to_owned(),
        ("seven_day", _) => "7-day window".to_owned(),
        ("seven_day_model", Some(scope)) => format!("7-day {scope} limit"),
        ("spend_limit", _) => "spend limit".to_owned(),
        (other, Some(scope)) => format!("{other} window ({scope})"),
        (other, None) => format!("{other} window"),
    }
}

fn duration_label(minutes: i64) -> String {
    let minutes = minutes.max(0);
    match (minutes / 1440, (minutes % 1440) / 60, minutes % 60) {
        (0, 0, minutes) => format!("{minutes}m"),
        (0, hours, minutes) => format!("{hours}h{minutes:02}m"),
        (days, hours, _) => format!("{days}d{hours}h"),
    }
}

/// One sentence describing a window.
fn describe(assessment: &WindowAssessment) -> String {
    let mut sentence = format!(
        "{} {:.0}% used",
        window_label(&assessment.window, assessment.scope.as_deref()),
        assessment.used_pct
    );
    if let Some(minutes) = assessment.minutes_to_reset {
        let _ = write!(sentence, ", resets in {}", duration_label(minutes));
    }
    if let Some(projected) = assessment.projected_pct_at_reset {
        if projected >= 100.0 {
            let _ = write!(sentence, ", projected {projected:.0}% at reset");
        }
    }
    if assessment.status == WindowStatus::Stale {
        if let Some(age) = assessment.age_minutes {
            let _ = write!(sentence, " (as of {} ago)", duration_label(age));
        }
    }
    sentence.push('.');
    sentence
}

/// The notice level a window is at, as the suffix of its memory key.
fn window_level(assessment: &WindowAssessment, thresholds: &BudgetThresholds) -> Option<&'static str> {
    // A window that has reset, or a figure nobody can date, is not
    // grounds for a notice.
    if assessment.reset_since_observation || assessment.status == WindowStatus::Unverified {
        None
    } else if assessment.used_pct >= thresholds.window_critical_pct {
        Some("critical")
    } else if assessment.used_pct >= thresholds.window_warn_pct {
        Some("warn")
    } else if assessment.pressure >= Pressure::High {
        Some("projected")
    } else {
        None
    }
}

/// Levels a notice at `level` also covers, so reaching critical does
/// not later trigger a separate warn notice for the same window.
fn covered_levels(level: &str) -> &'static [&'static str] {
    match level {
        "critical" => &["critical", "warn", "projected"],
        "warn" => &["warn", "projected"],
        _ => &["projected"],
    }
}

fn window_key(assessment: &WindowAssessment, level: &str) -> String {
    let instance = assessment
        .resets_at
        .map_or(0, |resets_at| resets_at.timestamp() / 60);
    match &assessment.scope {
        Some(scope) => format!("{}/{}:{}:{}", assessment.window, scope, instance, level),
        None => format!("{}:{}:{}", assessment.window, instance, level),
    }
}

/// Which doubling of the session cost threshold a cost has reached:
/// 0 at the threshold, 1 at twice it, and so on.
fn cost_step(cost: f64, threshold: f64) -> Option<u32> {
    if threshold <= 0.0 || cost < threshold {
        return None;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Some((cost / threshold).log2().floor() as u32)
}

/// Run the hook on the JSON Claude Code wrote to its stdin. Returns the
/// text to print, or `None` to print nothing.
#[must_use]
pub fn run_hook(input: &str, settings: &HookSettings, now: DateTime<Utc>) -> Option<String> {
    let document: Value = serde_json::from_str(input).ok()?;
    let session_id = document.get("session_id")?.as_str()?;
    let event = document.get("hook_event_name")?.as_str()?;
    let is_session_start = match event {
        EVENT_SESSION_START => true,
        EVENT_USER_PROMPT_SUBMIT => false,
        _ => return None,
    };
    let memory_dir = settings.statusline_spool_dirs.first()?;
    let memory_path = hook_state_path(memory_dir, session_id);
    let mut memory = load_memory(&memory_path);
    let before = memory.clone();

    let states: Vec<StatuslineSnapshot> = settings
        .statusline_spool_dirs
        .iter()
        .flat_map(|spool_dir| read_session_states(spool_dir))
        .collect();
    // A usage report newer than a reading, and not listing its window,
    // replaces it: Claude Code drops a limit that no longer applies.
    let report = read_collector_status(memory_dir);
    let superseded = |reading: &RateLimitReading| {
        report.as_ref().is_some_and(|report| {
            report.last_success_at.is_some_and(|read_at| {
                tokenscale_core::rate_limit::usage_report_covers(&reading.limit_window)
                    && reading.fresh_at.is_none_or(|fresh_at| fresh_at < read_at)
                    && !report.windows_listed.iter().any(|key| {
                        key.window == reading.limit_window && key.scope == reading.scope
                    })
            })
        })
    };
    let assessments: Vec<WindowAssessment> = newest_readings(&states)
        .iter()
        .filter(|reading| !superseded(reading))
        .map(|reading| assess_window(reading, &[], now, &settings.thresholds))
        .collect();

    let mut sentences: Vec<String> = Vec::new();
    let mut noticed: Vec<&WindowAssessment> = Vec::new();
    for assessment in &assessments {
        let Some(level) = window_level(assessment, &settings.thresholds) else {
            continue;
        };
        let is_new = memory.said.insert(window_key(assessment, level));
        for covered in covered_levels(level) {
            memory.said.insert(window_key(assessment, covered));
        }
        // A session start restates standing pressure: the context that
        // carried the earlier notice may be gone.
        if is_new || is_session_start {
            sentences.push(describe(assessment));
            noticed.push(assessment);
        }
    }

    if !noticed.is_empty() {
        let pressure = overall_pressure(&noticed.iter().map(|a| (*a).clone()).collect::<Vec<_>>());
        let regime = noticed
            .iter()
            .find(|assessment| assessment.regime == REGIME_SUBSCRIPTION)
            .map_or(noticed[0].regime, |assessment| assessment.regime);
        if let Some(recommendation) = recommend(pressure, regime) {
            sentences.push(recommendation.rationale.to_owned());
        }
        if let Some(policy_note) = &settings.thresholds.policy_note {
            sentences.push(format!("Policy: {policy_note}"));
        }
    }

    let own_state = settings
        .statusline_spool_dirs
        .iter()
        .filter_map(|spool_dir| read_session_state(spool_dir, session_id))
        .max_by_key(|state| state.observed_at);
    if let (Some(threshold), Some(cost)) = (
        settings.thresholds.session_cost_warn_usd,
        own_state.as_ref().and_then(|state| state.session_cost_usd),
    ) {
        if let Some(step) = cost_step(cost, threshold) {
            // Every step up to the current one is covered, so a session
            // that jumps two doublings is told once.
            let is_new = (0..=step).fold(false, |any_new, covered| {
                memory.said.insert(format!("cost:{covered}")) || any_new
            });
            if is_new {
                sentences.push(format!(
                    "This session has cost about ${cost:.0} at API list price (Claude Code's estimate). Consider whether the remaining work needs the current model, and route subtasks to cheaper subagent models."
                ));
            }
        }
    }

    if is_session_start || !memory.announced {
        memory.announced = true;
        sentences.push(format!(
            "tokenscale session_id: {session_id} (pass it as session_id to the tokenscale tools; budget_status has detail). If those tools are not loaded in this session, `tokenscale budget status --session-id {session_id}` in a shell gives the same answer."
        ));
    } else if !sentences.is_empty() {
        sentences.push("The tokenscale budget_status tool has detail.".to_owned());
    }

    if sentences.is_empty() {
        return None;
    }
    // Remember before speaking. If the memory cannot be written the
    // hook would repeat itself on every prompt, which is the behavior
    // D7 rejected, so it stays quiet instead.
    if memory != before && store_memory(&memory_path, &memory).is_err() {
        return None;
    }

    Some(
        json!({
            "hookSpecificOutput": {
                "hookEventName": event,
                "additionalContext": format!("[tokenscale budget] {}", sentences.join(" ")),
            }
        })
        .to_string(),
    )
}

#[cfg(test)]
mod tests {
    use chrono::{Duration, TimeZone};
    use tokenscale_ingest_cc::statusline::{self, WindowReading};

    use super::*;

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 5, 12, 30, 0).unwrap()
    }

    fn snapshot(session: &str, five_hour_pct: f64, cost: f64) -> StatuslineSnapshot {
        StatuslineSnapshot {
            v: statusline::SPOOL_FORMAT_VERSION,
            observed_at: now(),
            source: tokenscale_core::rate_limit::SOURCE_STATUSLINE.to_owned(),
            fresh_at: None,
            values_changed_at: None,
            spooled_at: None,
            extra_usage_enabled: None,
            usage_report: None,
            host: "studio".to_owned(),
            session_id: session.to_owned(),
            cc_version: None,
            model_id: Some("claude-opus-5-5".to_owned()),
            model_name: None,
            project_dir: Some("/work/repo".to_owned()),
            fast_mode: None,
            effort: None,
            session_cost_usd: Some(cost),
            session_duration_ms: None,
            session_api_duration_ms: None,
            windows: vec![
                WindowReading {
                    window: "five_hour".to_owned(),
                    used_pct: five_hour_pct,
                    // Window 10:00 to 15:00, half elapsed.
                    resets_at: Some((now() + Duration::minutes(150)).timestamp()),
                    used_usd: None,
                    limit_usd: None,
                    period: None,
                    scope: None,
                    is_active: None,
                    severity: None,
                },
                WindowReading {
                    window: "seven_day".to_owned(),
                    used_pct: 20.0,
                    resets_at: Some((now() + Duration::days(3)).timestamp()),
                    used_usd: None,
                    limit_usd: None,
                    period: None,
                    scope: None,
                    is_active: None,
                    severity: None,
                },
            ],
        }
    }

    /// Record a snapshot the way a live session produces one: a status
    /// line run at session start with no windows yet, then this one, so
    /// the values are known current (D13).
    fn record_snapshot(dir: &Path, snapshot: &StatuslineSnapshot) -> std::io::Result<bool> {
        if read_session_state(dir, &snapshot.session_id).is_none() {
            let mut opening = snapshot.clone();
            opening.windows.clear();
            opening.session_cost_usd = None;
            statusline::record_snapshot(dir, &opening)?;
        }
        statusline::record_snapshot(dir, snapshot)
    }

    fn settings(dir: &Path) -> HookSettings {
        HookSettings {
            statusline_spool_dirs: vec![dir.to_path_buf()],
            thresholds: BudgetThresholds {
                policy_note: Some("Subscription first.".to_owned()),
                ..BudgetThresholds::default()
            },
        }
    }

    fn prompt(session: &str) -> String {
        json!({ "session_id": session, "hook_event_name": "UserPromptSubmit", "prompt": "hi" })
            .to_string()
    }

    fn context_of(output: &str) -> String {
        let parsed: Value = serde_json::from_str(output).unwrap();
        parsed["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    #[test]
    fn first_prompt_announces_the_session_id_once_and_is_then_silent() {
        let dir = tempfile::tempdir().unwrap();
        record_snapshot(dir.path(), &snapshot("s1", 20.0, 1.0)).unwrap();
        let settings = settings(dir.path());

        let first = run_hook(&prompt("s1"), &settings, now()).unwrap();
        let parsed: Value = serde_json::from_str(&first).unwrap();
        assert_eq!(parsed["hookSpecificOutput"]["hookEventName"], "UserPromptSubmit");
        let text = context_of(&first);
        assert!(text.contains("session_id: s1"), "{text}");
        assert!(!text.contains("window"), "no pressure, no window talk: {text}");

        assert_eq!(run_hook(&prompt("s1"), &settings, now()), None);
    }

    #[test]
    fn crossing_warn_speaks_once_then_again_only_at_critical() {
        let dir = tempfile::tempdir().unwrap();
        let settings = settings(dir.path());
        record_snapshot(dir.path(), &snapshot("s1", 20.0, 1.0)).unwrap();
        run_hook(&prompt("s1"), &settings, now()).unwrap();

        record_snapshot(dir.path(), &snapshot("s1", 75.0, 1.0)).unwrap();
        let text = context_of(&run_hook(&prompt("s1"), &settings, now()).unwrap());
        assert!(text.contains("5-hour window 75% used"), "{text}");
        assert!(text.contains("resets in 2h30m"), "{text}");
        assert!(text.contains("projected 150% at reset"), "{text}");
        assert!(text.contains("Policy: Subscription first."), "{text}");
        assert!(!text.contains("7-day"), "{text}");
        assert!(!text.contains("session_id"), "already announced: {text}");

        record_snapshot(dir.path(), &snapshot("s1", 80.0, 1.0)).unwrap();
        assert_eq!(run_hook(&prompt("s1"), &settings, now()), None);

        record_snapshot(dir.path(), &snapshot("s1", 92.0, 1.0)).unwrap();
        let text = context_of(&run_hook(&prompt("s1"), &settings, now()).unwrap());
        assert!(text.contains("92% used"), "{text}");
        assert_eq!(run_hook(&prompt("s1"), &settings, now()), None);
    }

    #[test]
    fn projection_alone_triggers_and_critical_later_does_not_repeat_warn() {
        let dir = tempfile::tempdir().unwrap();
        let settings = settings(dir.path());
        // 55 percent with half the window gone: projected 110.
        record_snapshot(dir.path(), &snapshot("s1", 55.0, 1.0)).unwrap();
        let text = context_of(&run_hook(&prompt("s1"), &settings, now()).unwrap());
        assert!(text.contains("projected 110% at reset"), "{text}");

        record_snapshot(dir.path(), &snapshot("s1", 95.0, 1.0)).unwrap();
        assert!(run_hook(&prompt("s1"), &settings, now()).is_some());
        record_snapshot(dir.path(), &snapshot("s1", 96.0, 1.0)).unwrap();
        assert_eq!(run_hook(&prompt("s1"), &settings, now()), None);
    }

    #[test]
    fn another_sessions_reading_counts_because_utilization_is_account_wide() {
        let dir = tempfile::tempdir().unwrap();
        let settings = settings(dir.path());
        record_snapshot(dir.path(), &snapshot("other", 85.0, 1.0)).unwrap();
        let text = context_of(&run_hook(&prompt("mine"), &settings, now()).unwrap());
        assert!(text.contains("85% used"), "{text}");
        assert!(text.contains("session_id: mine"), "{text}");
    }

    #[test]
    fn session_cost_speaks_at_the_threshold_and_each_doubling() {
        let dir = tempfile::tempdir().unwrap();
        let settings = settings(dir.path());
        record_snapshot(dir.path(), &snapshot("s1", 10.0, 24.0)).unwrap();
        run_hook(&prompt("s1"), &settings, now()).unwrap();

        record_snapshot(dir.path(), &snapshot("s1", 10.0, 26.0)).unwrap();
        let text = context_of(&run_hook(&prompt("s1"), &settings, now()).unwrap());
        assert!(text.contains("about $26"), "{text}");
        record_snapshot(dir.path(), &snapshot("s1", 10.0, 40.0)).unwrap();
        assert_eq!(run_hook(&prompt("s1"), &settings, now()), None);
        record_snapshot(dir.path(), &snapshot("s1", 10.0, 120.0)).unwrap();
        assert!(run_hook(&prompt("s1"), &settings, now()).is_some());
        record_snapshot(dir.path(), &snapshot("s1", 10.0, 130.0)).unwrap();
        assert_eq!(run_hook(&prompt("s1"), &settings, now()), None);
        assert_eq!(cost_step(24.0, 25.0), None);
        assert_eq!(cost_step(25.0, 25.0), Some(0));
        assert_eq!(cost_step(120.0, 25.0), Some(2));
    }

    #[test]
    fn session_start_restates_id_and_standing_pressure() {
        let dir = tempfile::tempdir().unwrap();
        let settings = settings(dir.path());
        record_snapshot(dir.path(), &snapshot("s1", 75.0, 1.0)).unwrap();
        run_hook(&prompt("s1"), &settings, now()).unwrap();
        assert_eq!(run_hook(&prompt("s1"), &settings, now()), None);

        let start = json!({ "session_id": "s1", "hook_event_name": "SessionStart", "source": "compact" })
            .to_string();
        let output = run_hook(&start, &settings, now()).unwrap();
        let parsed: Value = serde_json::from_str(&output).unwrap();
        assert_eq!(parsed["hookSpecificOutput"]["hookEventName"], "SessionStart");
        let text = context_of(&output);
        assert!(text.contains("session_id: s1"), "{text}");
        assert!(text.contains("75% used"), "{text}");
    }

    #[test]
    fn a_reset_window_and_a_new_instance_are_handled() {
        let dir = tempfile::tempdir().unwrap();
        let settings = settings(dir.path());
        record_snapshot(dir.path(), &snapshot("s1", 95.0, 1.0)).unwrap();
        run_hook(&prompt("s1"), &settings, now()).unwrap();

        // Three hours on, the five-hour window has reset: nothing known.
        let later = now() + Duration::hours(3);
        assert_eq!(run_hook(&prompt("s1"), &settings, later), None);

        // A reading in the new instance crosses warn again: said again.
        let mut fresh = snapshot("s1", 71.0, 1.0);
        fresh.observed_at = later;
        fresh.windows[0].resets_at = Some((later + Duration::hours(1)).timestamp());
        record_snapshot(dir.path(), &fresh).unwrap();
        let text = context_of(&run_hook(&prompt("s1"), &settings, later).unwrap());
        assert!(text.contains("71% used"), "{text}");
    }

    #[test]
    fn garbage_other_events_and_missing_spool_print_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let settings = settings(dir.path());
        assert_eq!(run_hook("", &settings, now()), None);
        assert_eq!(run_hook("{not json", &settings, now()), None);
        assert_eq!(run_hook(r#"{"hook_event_name":"UserPromptSubmit"}"#, &settings, now()), None);
        assert_eq!(
            run_hook(
                r#"{"session_id":"s1","hook_event_name":"PreToolUse"}"#,
                &settings,
                now()
            ),
            None
        );
        let none = HookSettings {
            statusline_spool_dirs: Vec::new(),
            thresholds: BudgetThresholds::default(),
        };
        assert_eq!(run_hook(&prompt("s1"), &none, now()), None);
    }

    #[test]
    fn unwritable_memory_keeps_the_hook_quiet() {
        let dir = tempfile::tempdir().unwrap();
        // A file where the sessions directory should be: nothing can be
        // read from it or written under it.
        std::fs::write(dir.path().join("sessions"), b"not a directory").unwrap();
        assert_eq!(run_hook(&prompt("s1"), &settings(dir.path()), now()), None);
    }

    #[test]
    fn durations_read_naturally() {
        assert_eq!(duration_label(45), "45m");
        assert_eq!(duration_label(150), "2h30m");
        assert_eq!(duration_label(3 * 1440 + 125), "3d2h");
    }

    #[test]
    fn a_redraw_of_unknown_age_is_never_announced_as_pressure() {
        let dir = tempfile::tempdir().unwrap();
        let settings = settings(dir.path());
        // An idle terminal session, first seen already at 95 percent:
        // nothing says when that was true.
        statusline::record_snapshot(dir.path(), &snapshot("idle", 95.0, 1.0)).unwrap();
        let text = context_of(&run_hook(&prompt("mine"), &settings, now()).unwrap());
        assert!(text.contains("session_id: mine"), "{text}");
        assert!(!text.contains("95%"), "{text}");
        assert!(text.contains("tokenscale budget status --session-id mine"), "{text}");
    }

    #[test]
    fn a_per_model_limit_from_the_usage_report_is_named() {
        use tokenscale_core::rate_limit::{SOURCE_USAGE_REPORT, WINDOW_SEVEN_DAY_MODEL};
        use tokenscale_ingest_cc::collector::COLLECTOR_SESSION_ID;

        let dir = tempfile::tempdir().unwrap();
        let settings = settings(dir.path());
        let mut report = snapshot(COLLECTOR_SESSION_ID, 10.0, 0.0);
        report.source = SOURCE_USAGE_REPORT.to_owned();
        report.session_cost_usd = None;
        report.project_dir = None;
        report.windows = vec![
            WindowReading {
                window: "seven_day".to_owned(),
                used_pct: 43.0,
                resets_at: Some((now() + Duration::days(3)).timestamp()),
                used_usd: None,
                limit_usd: None,
                period: None,
                scope: None,
                is_active: Some(false),
                severity: Some("normal".to_owned()),
            },
            WindowReading {
                window: WINDOW_SEVEN_DAY_MODEL.to_owned(),
                used_pct: 74.0,
                resets_at: Some((now() + Duration::days(3)).timestamp()),
                used_usd: None,
                limit_usd: None,
                period: None,
                scope: Some("Fable".to_owned()),
                is_active: Some(true),
                severity: Some("normal".to_owned()),
            },
        ];
        // A usage report is current when read; no warm-up needed.
        statusline::record_snapshot(dir.path(), &report).unwrap();

        let text = context_of(&run_hook(&prompt("s1"), &settings, now()).unwrap());
        assert!(text.contains("7-day Fable limit 74% used"), "{text}");
        assert!(!text.contains("43%"), "{text}");
        // Said once for this limit and instance.
        assert_eq!(run_hook(&prompt("s1"), &settings, now()), None);
    }
}
