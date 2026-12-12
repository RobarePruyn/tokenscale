//! `Event` — the canonical per-usage record produced by every ingest crate.
//!
//! An `Event` is provider-agnostic: ingest-cc produces them from local Claude
//! Code JSONL, ingest-api produces them from the Anthropic Admin API, and any
//! v2 provider crate (OpenAI, Bedrock, …) produces them from its own source.
//! All downstream computation — cost, environmental impact, time-series
//! aggregation — operates on these.
//!
//! The `source` field carries the ingest-source `kind`, which the database
//! foreign-keys to the `sources` table to recover provider, display name, and
//! enabled-state.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// One usage event.
///
/// Fields map 1:1 to the `events` table columns. See
/// `migrations/20260428000001_initial.sql`.
///
/// Idempotency: an `Event` with `request_id = Some(_)` is deduped on
/// `(source, request_id)`. An `Event` with `request_id = None` MUST carry a
/// `content_hash` so the partial-unique-index dedupe can take effect; the
/// ingest layer is responsible for computing that hash before insert.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    /// Foreign key to `sources.kind`. e.g., `"claude_code"`, `"admin_api"`.
    pub source: String,

    /// When the underlying API call occurred. UTC, ISO-8601 on the wire.
    pub occurred_at: DateTime<Utc>,

    /// Model identifier as reported by the source. e.g., `"claude-opus-4-7"`.
    pub model: String,

    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_5m_tokens: u64,
    pub cache_write_1h_tokens: u64,

    /// Stable request identifier when the source provides one (e.g., the
    /// Anthropic `request_id`). When present, this is the dedupe key.
    pub request_id: Option<String>,

    /// SHA-256 over a deterministic projection of the row, used as the
    /// dedupe key when `request_id` is unavailable. The ingest layer fills
    /// this in; consumers should treat it as opaque.
    pub content_hash: Option<String>,

    pub session_id: Option<String>,

    /// Human-readable project identifier — for Claude Code this is the `cwd`
    /// at the time of the call, not the directory-name slug.
    pub project_id: Option<String>,

    /// Admin API only — workspace UUID, when provided.
    pub workspace_id: Option<String>,

    /// Admin API only — API key UUID, when provided.
    pub api_key_id: Option<String>,

    /// Per-message UUID emitted by Claude Code in each JSONL line's
    /// `uuid` field (v0.1.16+). Forward-only: events ingested before
    /// v0.1.16 carry `None` here, by design. The UNIQUE partial index
    /// `events_source_uuid_unique` enforces dedup on non-NULL values
    /// going forward — the actual defense against the
    /// same-message-different-requestId duplicate case flagged in
    /// Phase 0. See `docs/roadmap-1b-ii-parser-captures.md`.
    pub uuid: Option<String>,

    /// The `parentUuid` field from each JSONL line — the uuid of the
    /// preceding turn in a CC session. `None` on the first turn of a
    /// session (no parent) and on every pre-v0.1.16 event. Captured
    /// for future per-thread reconstruction work; not surfaced in
    /// v0.1.16's dashboard.
    pub parent_uuid: Option<String>,

    /// The `gitBranch` field from each JSONL line — the git branch
    /// active in the session's cwd at call time. `None` for cwds that
    /// aren't in a git repo and for every pre-v0.1.16 event. Captured
    /// for a future "filter by branch" surface; not used in v0.1.16.
    pub git_branch: Option<String>,

    /// Original payload as a JSON string. The ingester populates this only
    /// when `ingest.store_raw = true`. Useful for debugging schema drift and
    /// for re-deriving fields the parser missed; trades disk for diagnostics.
    /// See README "Privacy" for the data-sensitivity discussion.
    pub raw: Option<String>,

    /// Request metadata Claude Code records beside the usage numbers
    /// (v0.1.27). Flattened so the serialized shape stays one flat
    /// object, matching the `events` columns.
    #[serde(default, flatten)]
    pub captures: EventCaptures,

    /// Usage-object fields captured verbatim from v0.1.31 on (D15 of
    /// `docs/roadmap-usage-schema-cost-energy.md`). Flattened for the
    /// same reason as `captures`.
    #[serde(default, flatten)]
    pub usage: UsageExtras,
}

/// Fields of `message.usage` beyond the token counts, captured verbatim
/// (D15) plus the parser's reconciliation outcome (D17). None of them
/// changes a token count except through D17, which the reconciliation
/// flags record.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageExtras {
    /// `usage.inference_geo` as written: `global`, `us`,
    /// `not_available`, or an empty string. `None` when the key is
    /// absent. Only `us` carries a price modifier.
    pub inference_geo: Option<String>,
    /// `usage.server_tool_use.web_search_requests`. Claude Code writes
    /// zero here even when its WebSearch tool ran (the search happens
    /// in a request the transcript does not record).
    pub web_search_requests: Option<u64>,
    /// `usage.server_tool_use.web_fetch_requests`.
    pub web_fetch_requests: Option<u64>,
    /// Length of `usage.iterations`. `None` when absent or null.
    pub iteration_count: Option<u64>,
    /// Comma-separated reconciliation flags in a fixed order (see
    /// [`ReconciliationFlag`]); `None` when the usage object is
    /// internally consistent.
    pub usage_reconciliation: Option<String>,
    /// `usage.iterations` as JSON text, kept only when it carries
    /// information the token columns do not: more than one iteration,
    /// or any reconciliation flag.
    pub iterations_json: Option<String>,
    /// `usage.fallback_credit` as JSON text when the key is present,
    /// `null` included. Undocumented upstream; not interpreted.
    pub fallback_credit_json: Option<String>,
}

impl UsageExtras {
    /// True when no field was captured: an older Claude Code line.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// The parser's checks on one usage object (D17). The stored names are
/// the `as_str` values, joined with commas in declaration order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReconciliationFlag {
    /// `cache_creation.ephemeral_5m + ephemeral_1h` differs from
    /// `cache_creation_input_tokens`. The total was stored, split by
    /// the breakdown's proportions.
    BreakdownTotalMismatch,
    /// Every top-level token count is zero while an iteration carries
    /// tokens. Stored as reported (zero); not repaired.
    TopZeroIterationsNonzero,
    /// The top-level counts are not the sum of the iterations (seen on
    /// model fallback, where the top level is the last iteration).
    /// Iterations are never added to the totals.
    TopNotIterationSum,
}

impl ReconciliationFlag {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::BreakdownTotalMismatch => "breakdown_total_mismatch",
            Self::TopZeroIterationsNonzero => "top_zero_iterations_nonzero",
            Self::TopNotIterationSum => "top_not_iteration_sum",
        }
    }
}

/// Per-request metadata captured from Claude Code JSONL (v0.1.27, D3 of
/// `docs/roadmap-budget-connector.md`). Every field is optional: older
/// Claude Code versions did not write them, other ingest sources never
/// will, and a value of an unexpected JSON type is dropped to `None`
/// rather than failing the line.
///
/// None of these fields takes part in dedupe or in the content hash.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventCaptures {
    /// Session reasoning effort at call time: `low`, `medium`, `high`,
    /// `xhigh`, or `max`.
    pub effort: Option<String>,

    /// `message.usage.speed`: `standard` or `fast`. Fast-mode requests
    /// bill as metered usage outside a subscription, so this separates
    /// subscription-covered traffic from pay-as-you-go spend.
    pub speed: Option<String>,

    /// `message.usage.service_tier` as the API reported it.
    pub service_tier: Option<String>,

    /// The model the client asked for, including any context-window
    /// suffix such as `claude-opus-5-5[1m]`. `model` holds what served.
    pub requested_model: Option<String>,

    /// `message.usage.output_tokens_details.thinking_tokens`. A subset
    /// of `output_tokens`, not an addition to it.
    pub thinking_tokens: Option<u64>,

    /// True for subagent (sidechain) traffic, where the calling thread
    /// had a model choice.
    pub is_sidechain: Option<bool>,

    /// Client surface: `cli`, `claude-vscode`, `sdk-cli`,
    /// `claude-desktop`.
    pub entrypoint: Option<String>,
}

impl EventCaptures {
    /// True when no field was captured. The backfill skips such rows so
    /// it does not rewrite a row to store nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

impl Event {
    /// Total tokens across all token types. Useful for top-line aggregations
    /// in the dashboard.
    #[must_use]
    pub fn total_tokens(&self) -> u64 {
        self.input_tokens
            + self.output_tokens
            + self.cache_read_tokens
            + self.cache_write_5m_tokens
            + self.cache_write_1h_tokens
    }

    /// True if this event has no dedupe key set. Useful in tests; an event
    /// without either a `request_id` or a `content_hash` would silently
    /// duplicate on re-ingest, so the ingest layer must reject it.
    #[must_use]
    pub fn has_dedupe_key(&self) -> bool {
        self.request_id.is_some() || self.content_hash.is_some()
    }
}

/// Ingest-source identifiers known at v1. Adding a v2 source is a row in
/// `sources`, not a variant here — this enum is for the ingest crates'
/// convenience, not as a database constraint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    ClaudeCode,
    AdminApi,
}

impl SourceKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude_code",
            Self::AdminApi => "admin_api",
        }
    }
}
