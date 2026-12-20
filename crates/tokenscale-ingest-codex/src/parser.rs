//! Parse one Codex session file into events (D26).
//!
//! The parser reads lines in order and keeps the context a usage record
//! needs: the thread's `session_meta` (thread id, fork parent, working
//! directory, git branch, client), the latest `turn_context` (working
//! directory, model) and the latest `thread_settings_applied` (service
//! tier, reasoning effort). Each `token_usage_record` then becomes one
//! [`Event`], and each `token_count` message yields the account's limit
//! windows as Codex reported them after that response (D29). Every
//! other line type is passed over unread beyond its `type` field.
//!
//! Input is untrusted: a line that does not parse, a record without a
//! response id, or counts that cannot be true (cached plus cache-write
//! above input, reasoning above output) are counted and skipped, never
//! clamped. Nothing from a line is kept beyond the fields named here.

use chrono::{DateTime, Utc};
use serde_json::Value;
use tokenscale_core::{Event, EventCaptures, UsageExtras};

/// `sources.kind` of Codex events.
pub const SOURCE_KIND: &str = "codex";

/// Everything one session file yields.
#[derive(Debug, Default)]
pub struct ParsedRollout {
    pub events: Vec<Event>,
    /// `(thread id, parent thread id)` when the file is a fork.
    pub lineage: Option<(String, String)>,
    /// Usage records refused: no response id, no time, or impossible
    /// counts.
    pub records_rejected: usize,
    /// Lines that are not JSON objects. A partly written last line
    /// lands here and is read in full on the next scan.
    pub lines_malformed: usize,
    /// Responses that reported a non-zero cache write. Every one seen
    /// before 2026-12-15 reported zero; the first ones deserve a look
    /// (D26a).
    pub cache_write_responses: usize,
    /// The account's limit windows, one entry per window per report
    /// (D29). Codex writes a report after every response.
    pub limits: Vec<LimitObservation>,
    /// Limit windows refused: no time, no length, or a percentage that
    /// is not a number from zero up.
    pub limits_rejected: usize,
}

/// One limit window as Codex reported it. Codex names its windows
/// `primary` and `secondary`; only the length is kept, because the
/// length is what identifies a window (D29).
#[derive(Debug, Clone, PartialEq)]
pub struct LimitObservation {
    pub observed_at: DateTime<Utc>,
    pub thread_id: Option<String>,
    pub window_minutes: i64,
    pub used_pct: f64,
    pub resets_at: Option<DateTime<Utc>>,
    /// Which limit this is, in Codex's word. `codex` is the account's
    /// own; anything else is a separate limit.
    pub limit_id: Option<String>,
    pub model: Option<String>,
    pub project_dir: Option<String>,
}

#[derive(Default)]
struct Context {
    thread_id: Option<String>,
    cwd: Option<String>,
    git_branch: Option<String>,
    originator: Option<String>,
    model: Option<String>,
    service_tier: Option<String>,
    effort: Option<String>,
}

fn text(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

/// Codex gives a chat without a project its own folder,
/// `~/Documents/Codex/<date>/<words from the first message>`. That last
/// part is a preview of the conversation, which this source never stores
/// (D25), so such a path is cut back to the `Codex` folder itself.
const CHAT_FOLDER_MARKER: &str = "/Documents/Codex/";

fn working_directory(value: Option<&Value>) -> Option<String> {
    let path = text(value)?;
    Some(match path.find(CHAT_FOLDER_MARKER) {
        Some(index) => path[..index + CHAT_FOLDER_MARKER.len() - 1].to_owned(),
        None => path,
    })
}

fn count(usage: &Value, key: &str) -> Option<u64> {
    match usage.get(key) {
        None | Some(Value::Null) => Some(0),
        Some(value) => value.as_u64(),
    }
}

/// Parse a whole session file. Never fails: problems are counted in the
/// result.
#[must_use]
pub fn parse_rollout(contents: &str) -> ParsedRollout {
    let mut parsed = ParsedRollout::default();
    let mut context = Context::default();

    for line in contents.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let Ok(Value::Object(object)) = serde_json::from_str::<Value>(line) else {
            parsed.lines_malformed += 1;
            continue;
        };
        let payload = object.get("payload").unwrap_or(&Value::Null);
        match object.get("type").and_then(Value::as_str) {
            Some("session_meta") => {
                context.thread_id = text(payload.get("id")).or(context.thread_id.take());
                context.cwd = working_directory(payload.get("cwd")).or(context.cwd.take());
                context.git_branch = text(payload.get("git").and_then(|git| git.get("branch")))
                    .or(context.git_branch.take());
                context.originator =
                    text(payload.get("originator")).or(context.originator.take());
                if let (Some(child), Some(parent)) =
                    (context.thread_id.clone(), text(payload.get("forked_from_id")))
                {
                    if child != parent {
                        parsed.lineage = Some((child, parent));
                    }
                }
            }
            Some("turn_context") => {
                context.cwd = working_directory(payload.get("cwd")).or(context.cwd.take());
                context.model = text(payload.get("model")).or(context.model.take());
            }
            Some("event_msg")
                if payload.get("type").and_then(Value::as_str)
                    == Some("thread_settings_applied") =>
            {
                let settings = payload.get("thread_settings").unwrap_or(&Value::Null);
                if let Some(tier) = text(settings.get("service_tier")) {
                    context.service_tier = Some(tier);
                }
                if let Some(effort) = text(
                    settings
                        .get("collaboration_mode")
                        .and_then(|mode| mode.get("settings"))
                        .and_then(|settings| settings.get("reasoning_effort")),
                ) {
                    context.effort = Some(effort);
                }
            }
            Some("event_msg")
                if payload.get("type").and_then(Value::as_str) == Some("token_count") =>
            {
                if let Some(limits) = payload.get("rate_limits").filter(|limits| limits.is_object()) {
                    limits_from_report(object.get("timestamp"), limits, &context, &mut parsed);
                }
            }
            Some("token_usage_record") => {
                match event_from_record(object.get("timestamp"), payload, &context) {
                    Some(event) => {
                        if event.cache_write_5m_tokens > 0 {
                            parsed.cache_write_responses += 1;
                        }
                        parsed.events.push(event);
                    }
                    None => parsed.records_rejected += 1,
                }
            }
            _ => {}
        }
    }
    parsed
}

/// The windows of one `rate_limits` report. A window that cannot be
/// read is counted and skipped; the other still lands.
fn limits_from_report(
    timestamp: Option<&Value>,
    limits: &Value,
    context: &Context,
    parsed: &mut ParsedRollout,
) {
    let observed_at = timestamp
        .and_then(Value::as_str)
        .and_then(|text| DateTime::parse_from_rfc3339(text).ok())
        .map(|time| time.with_timezone(&Utc));
    let limit_id = text(limits.get("limit_id"));
    for label in ["primary", "secondary"] {
        let Some(window) = limits.get(label).filter(|window| window.is_object()) else {
            continue;
        };
        let used_pct = window
            .get("used_percent")
            .and_then(Value::as_f64)
            .filter(|used| used.is_finite() && *used >= 0.0);
        let window_minutes = window
            .get("window_minutes")
            .and_then(Value::as_i64)
            .filter(|minutes| *minutes > 0);
        let (Some(observed_at), Some(used_pct), Some(window_minutes)) =
            (observed_at, used_pct, window_minutes)
        else {
            parsed.limits_rejected += 1;
            continue;
        };
        parsed.limits.push(LimitObservation {
            observed_at,
            thread_id: context.thread_id.clone(),
            window_minutes,
            used_pct,
            resets_at: window
                .get("resets_at")
                .and_then(Value::as_i64)
                .and_then(|seconds| DateTime::from_timestamp(seconds, 0)),
            limit_id: limit_id.clone(),
            model: context.model.clone(),
            project_dir: context.cwd.clone(),
        });
    }
}

fn event_from_record(timestamp: Option<&Value>, payload: &Value, context: &Context) -> Option<Event> {
    let occurred_at: DateTime<Utc> = timestamp
        .and_then(Value::as_str)
        .and_then(|text| DateTime::parse_from_rfc3339(text).ok())?
        .with_timezone(&Utc);
    let response_id = text(payload.get("response_id"))?;
    let model = text(payload.get("model")).or_else(|| context.model.clone())?;
    let usage = payload.get("usage").filter(|usage| usage.is_object())?;

    let input = count(usage, "input_tokens")?;
    let cached = count(usage, "cached_input_tokens")?;
    let cache_write = count(usage, "cache_write_input_tokens")?;
    let output = count(usage, "output_tokens")?;
    let reasoning = count(usage, "reasoning_output_tokens")?;
    let uncached = input.checked_sub(cached)?.checked_sub(cache_write)?;
    if reasoning > output {
        return None;
    }

    let speed = context.service_tier.as_deref().map(|tier| {
        if matches!(tier, "priority" | "fast") {
            "fast".to_owned()
        } else {
            "standard".to_owned()
        }
    });

    Some(Event {
        source: SOURCE_KIND.to_owned(),
        occurred_at,
        model,
        input_tokens: uncached,
        output_tokens: output,
        cache_read_tokens: cached,
        cache_write_5m_tokens: cache_write,
        cache_write_1h_tokens: 0,
        request_id: Some(response_id),
        content_hash: None,
        session_id: text(payload.get("thread_id")).or_else(|| context.thread_id.clone()),
        project_id: context.cwd.clone(),
        workspace_id: None,
        api_key_id: None,
        uuid: None,
        parent_uuid: None,
        git_branch: context.git_branch.clone(),
        // D25: never a raw line, whatever `ingest.store_raw` says.
        raw: None,
        captures: EventCaptures {
            effort: context.effort.clone(),
            speed,
            service_tier: context.service_tier.clone(),
            requested_model: None,
            thinking_tokens: Some(reasoning),
            is_sidechain: None,
            entrypoint: context.originator.clone(),
        },
        usage: UsageExtras::default(),
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A redacted session file in the shape Codex 0.177.4 writes: every
    /// id and text value replaced, counts kept. `PROMPT TEXT` stands in
    /// for content that must never reach the database.
    pub(crate) fn fixture(thread: &str, parent: Option<&str>, records: &[(&str, &str, [u64; 5])]) -> String {
        let fork = parent.map_or(String::new(), |parent| {
            format!(r#","forked_from_id":"{parent}","forked_from_ordinal_exclusive":81"#)
        });
        let mut lines = vec![
            format!(
                r#"{{"timestamp":"2026-12-14T14:08:43.000Z","ordinal":0,"type":"session_meta","payload":{{"id":"{thread}","session_id":"{thread}"{fork},"cwd":"/work/repo","originator":"codex-tui","source":"vscode","model_provider":"openai","base_instructions":{{"text":"PROMPT TEXT"}},"git":{{"branch":"main","commit_hash":"abc"}}}}}}"#
            ),
            r#"{"timestamp":"2026-12-14T14:08:44.000Z","ordinal":1,"type":"turn_context","payload":{"turn_id":"t1","cwd":"/work/repo/sub","model":"gpt-6.3-astra"}}"#.to_owned(),
            r#"{"timestamp":"2026-12-14T14:08:45.000Z","ordinal":2,"type":"event_msg","payload":{"type":"thread_settings_applied","thread_id":"x","thread_settings":{"model":"gpt-6.3-astra","service_tier":"default","collaboration_mode":{"settings":{"reasoning_effort":"high","developer_instructions":"PROMPT TEXT"}}}}}"#.to_owned(),
            r#"{"timestamp":"2026-12-14T14:08:46.000Z","ordinal":3,"type":"response_item","payload":{"type":"message","content":"PROMPT TEXT"}}"#.to_owned(),
        ];
        for (index, (time, response_id, [input, cached, cache_write, output, reasoning])) in
            records.iter().enumerate()
        {
            lines.push(format!(
                r#"{{"timestamp":"{time}","ordinal":{},"type":"token_usage_record","payload":{{"thread_id":"{thread}","turn_id":"t1","session_id":"{thread}","response_id":"{response_id}","model":"gpt-6.3-astra","usage":{{"input_tokens":{input},"cached_input_tokens":{cached},"cache_write_input_tokens":{cache_write},"output_tokens":{output},"reasoning_output_tokens":{reasoning},"total_tokens":{}}},"thread_token_usage":{{"input_tokens":999999,"output_tokens":999999}}}}}}"#,
                index + 10,
                input + output,
            ));
            lines.push(format!(
                r#"{{"timestamp":"{time}","type":"event_msg","payload":{{"type":"token_count","info":{{"last_token_usage":{{"input_tokens":{input}}}}},"rate_limits":{{"limit_id":"codex","limit_name":null,"primary":{{"used_percent":11.0,"window_minutes":300,"resets_at":1797274097}},"secondary":{{"used_percent":2.0,"window_minutes":10080,"resets_at":1797860897}},"credits":{{"has_credits":false,"unlimited":false,"balance":"0"}},"plan_type":"plus","rate_limit_reached_type":null}}}}}}"#
            ));
        }
        lines.join("\n") + "\n"
    }

    #[test]
    fn records_become_events_with_uncached_input() {
        let parsed = parse_rollout(&fixture(
            "thread-a",
            None,
            &[
                ("2026-12-14T14:09:19.494Z", "resp-1", [13_658, 11_008, 0, 128, 0]),
                ("2026-12-14T14:09:26.770Z", "resp-2", [15_506, 11_008, 500, 96, 10]),
            ],
        ));
        assert_eq!(parsed.events.len(), 2);
        assert_eq!(parsed.records_rejected, 0);
        assert_eq!(parsed.lines_malformed, 0);
        assert_eq!(parsed.lineage, None);
        assert_eq!(parsed.cache_write_responses, 1);

        let first = &parsed.events[0];
        assert_eq!(first.source, "codex");
        assert_eq!(first.model, "gpt-6.3-astra");
        assert_eq!(first.input_tokens, 2_650);
        assert_eq!(first.cache_read_tokens, 11_008);
        assert_eq!(first.output_tokens, 128);
        assert_eq!(first.request_id.as_deref(), Some("resp-1"));
        assert_eq!(first.session_id.as_deref(), Some("thread-a"));
        assert_eq!(first.project_id.as_deref(), Some("/work/repo/sub"));
        assert_eq!(first.git_branch.as_deref(), Some("main"));
        assert_eq!(first.captures.speed.as_deref(), Some("standard"));
        assert_eq!(first.captures.service_tier.as_deref(), Some("default"));
        assert_eq!(first.captures.effort.as_deref(), Some("high"));
        assert_eq!(first.captures.entrypoint.as_deref(), Some("codex-tui"));
        assert_eq!(first.raw, None);

        let second = &parsed.events[1];
        assert_eq!(second.input_tokens, 15_506 - 11_008 - 500);
        assert_eq!(second.cache_write_5m_tokens, 500);
        assert_eq!(second.captures.thinking_tokens, Some(10));
    }

    #[test]
    fn each_report_yields_its_windows_by_length() {
        let parsed = parse_rollout(&fixture(
            "thread-a",
            None,
            &[
                ("2026-12-14T14:09:19.494Z", "resp-1", [100, 0, 0, 10, 0]),
                ("2026-12-14T14:09:26.770Z", "resp-2", [100, 0, 0, 10, 0]),
            ],
        ));
        assert_eq!(parsed.limits.len(), 4);
        assert_eq!(parsed.limits_rejected, 0);
        let first = &parsed.limits[0];
        assert_eq!(first.window_minutes, 300);
        assert!((first.used_pct - 11.0).abs() < f64::EPSILON);
        assert_eq!(first.observed_at.to_rfc3339(), "2026-12-14T14:09:19.494+00:00");
        assert_eq!(
            first.resets_at.map(|time| time.timestamp()),
            Some(1_797_274_097)
        );
        assert_eq!(first.limit_id.as_deref(), Some("codex"));
        assert_eq!(first.thread_id.as_deref(), Some("thread-a"));
        assert_eq!(first.model.as_deref(), Some("gpt-6.3-astra"));
        assert_eq!(first.project_dir.as_deref(), Some("/work/repo/sub"));
        assert_eq!(parsed.limits[1].window_minutes, 10_080);
        assert!((parsed.limits[1].used_pct - 2.0).abs() < f64::EPSILON);
    }

    #[test]
    fn a_window_that_cannot_be_read_is_counted_and_the_other_kept() {
        let contents = fixture(
            "thread-a",
            None,
            &[("2026-12-14T14:09:19.494Z", "resp-1", [100, 0, 0, 10, 0])],
        )
        .replace(r#""used_percent":11.0"#, r#""used_percent":-4"#)
        .replace(r#""resets_at":1797860897"#, r#""resets_at":null"#);
        let parsed = parse_rollout(&contents);
        assert_eq!(parsed.limits_rejected, 1);
        assert_eq!(parsed.limits.len(), 1);
        assert_eq!(parsed.limits[0].window_minutes, 10_080);
        assert_eq!(parsed.limits[0].resets_at, None);
    }

    #[test]
    fn no_content_reaches_an_event() {
        let parsed = parse_rollout(&fixture(
            "thread-a",
            None,
            &[("2026-12-14T14:09:19.494Z", "resp-1", [100, 0, 0, 10, 0])],
        ));
        let serialized = serde_json::to_string(&parsed.events).unwrap();
        assert!(!serialized.contains("PROMPT TEXT"), "{serialized}");
    }

    #[test]
    fn a_fork_records_its_parent() {
        let parsed = parse_rollout(&fixture(
            "thread-b",
            Some("thread-a"),
            &[("2026-12-14T14:16:11.221Z", "resp-3", [33_438, 11_008, 0, 193, 0])],
        ));
        assert_eq!(
            parsed.lineage,
            Some(("thread-b".to_owned(), "thread-a".to_owned()))
        );
    }

    #[test]
    fn priority_tier_is_fast() {
        let contents = fixture(
            "thread-a",
            None,
            &[("2026-12-14T14:09:19.494Z", "resp-1", [100, 0, 0, 10, 0])],
        )
        .replace(r#""service_tier":"default""#, r#""service_tier":"priority""#);
        let parsed = parse_rollout(&contents);
        assert_eq!(parsed.events[0].captures.speed.as_deref(), Some("fast"));
        assert_eq!(parsed.events[0].captures.service_tier.as_deref(), Some("priority"));
    }

    #[test]
    fn impossible_or_incomplete_records_are_counted_not_clamped() {
        let mut contents = fixture(
            "thread-a",
            None,
            &[
                // cached + cache write above input
                ("2026-12-14T14:09:19.494Z", "resp-1", [100, 90, 20, 10, 0]),
                // reasoning above output
                ("2026-12-14T14:09:20.494Z", "resp-2", [100, 0, 0, 10, 11]),
                ("2026-12-14T14:09:21.494Z", "resp-3", [100, 0, 0, 10, 0]),
            ],
        );
        contents.push_str(r#"{"timestamp":"2026-12-14T14:09:22Z","type":"token_usage_record","payload":{"model":"gpt-6.3-astra","usage":{"input_tokens":5}}}"#);
        contents.push('\n');
        contents.push_str(r#"{"timestamp":"2026-12-14T14:09:23Z","type":"token_usage_rec"#);
        let parsed = parse_rollout(&contents);
        assert_eq!(parsed.events.len(), 1);
        assert_eq!(parsed.events[0].request_id.as_deref(), Some("resp-3"));
        assert_eq!(parsed.records_rejected, 3);
        assert_eq!(parsed.lines_malformed, 1);
    }

    #[test]
    fn codex_chat_folders_lose_their_message_words() {
        let contents = fixture(
            "thread-a",
            None,
            &[("2026-12-14T14:09:19.494Z", "resp-1", [100, 0, 0, 10, 0])],
        )
        .replace(
            r#""cwd":"/work/repo/sub""#,
            r#""cwd":"/Users/someone/Documents/Codex/2026-12-14/words-from-the-first-message""#,
        );
        let parsed = parse_rollout(&contents);
        assert_eq!(
            parsed.events[0].project_id.as_deref(),
            Some("/Users/someone/Documents/Codex")
        );
        assert!(!serde_json::to_string(&parsed.events).unwrap().contains("first-message"));
    }
}
