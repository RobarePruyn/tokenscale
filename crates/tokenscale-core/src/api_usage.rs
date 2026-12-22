//! Usage and cost as a provider's organization API reports them
//! (`docs/roadmap-openai-codex-source.md`, section 10).
//!
//! These are totals per time bucket, not requests, and the cost lines
//! are money billed. Both are kept apart from `Event`, whose cost is a
//! list-price estimate.

use chrono::{DateTime, NaiveDate, Utc};
use serde::Serialize;

/// Source kind of OpenAI's organization usage and costs endpoints.
pub const SOURCE_OPENAI_API: &str = "openai_api";

/// Service tier values that mean Fast mode. A request asking for
/// `priority` is answered as `fast`, and the usage endpoint reports it
/// as `fast-tier` (observed 2026-12-21).
const FAST_TIERS: [&str; 3] = ["fast-tier", "fast", "priority"];

/// One usage total: a time bucket and the group it was reported for.
/// Group fields are empty where the provider gave none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ApiUsageBucket {
    pub bucket_start: DateTime<Utc>,
    pub bucket_seconds: i64,
    pub project_id: String,
    pub api_key_id: String,
    pub model: String,
    pub service_tier: String,
    pub is_batch: bool,
    pub requests: u64,
    /// Input tokens that were neither read from nor written to cache.
    pub input_uncached_tokens: u64,
    pub input_cached_tokens: u64,
    pub cache_write_30m_tokens: u64,
    pub cache_write_12h_tokens: u64,
    /// Includes reasoning tokens; the provider does not report them apart.
    pub output_tokens: u64,
}

impl ApiUsageBucket {
    /// Whether these requests ran in Fast mode.
    #[must_use]
    pub fn is_fast(&self) -> bool {
        FAST_TIERS.contains(&self.service_tier.as_str())
    }

    /// The provider's own `input_tokens`: every kind of input together.
    #[must_use]
    pub fn input_tokens_total(&self) -> u64 {
        self.input_uncached_tokens
            + self.input_cached_tokens
            + self.cache_write_30m_tokens
            + self.cache_write_12h_tokens
    }
}

/// What the provider charged for one line item on one UTC day.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ApiCostLine {
    pub day: NaiveDate,
    pub project_id: String,
    pub line_item: String,
    pub amount_usd: f64,
    /// List price before discounts, where the provider reports it.
    pub list_amount_usd: Option<f64>,
}
