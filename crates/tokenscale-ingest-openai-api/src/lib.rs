//! `tokenscale-ingest-openai-api`: OpenAI's organization usage and
//! costs endpoints (`docs/roadmap-openai-codex-source.md`, section 10,
//! decisions D36 to D41).
//!
//! What it reads:
//!
//!   * `GET /v1/organization/usage/completions`, hourly buckets grouped
//!     by project, key, model, service tier and batch flag;
//!   * `GET /v1/organization/costs`, daily buckets grouped by project
//!     and line item.
//!
//! What it stores: bucket totals in `api_usage_buckets` and billed cost
//! in `api_cost_lines`. A read replaces every bucket and day it
//! returned, because a recent bucket can still grow.
//!
//! What it never stores (D38): the `user_id`, `user_email`,
//! `organization_name`, `organization_id` and `project_name` fields the
//! endpoints return. The requests do not group by user.
//!
//! The admin key (D39): [`HttpFetch::from_environment`] is the only
//! place it is read, and only from [`KEY_ENV`]. It is never written to
//! the database, a file or a log, and every error text from the
//! provider passes through [`redact`] first.

use std::collections::BTreeMap;

use chrono::{DateTime, Duration, DurationRound, NaiveDate, TimeZone, Utc};
use serde::Serialize;
use serde_json::Value;
use thiserror::Error;
use tokenscale_core::{ApiCostLine, ApiUsageBucket, SOURCE_OPENAI_API};
use tokenscale_store::{
    record_api_collected, replace_api_cost_lines, replace_api_usage_buckets, Database, StoreError,
};
use tracing::info;

/// The environment variable the admin key is read from. Nothing else
/// supplies it: not the config file, not an argument.
pub const KEY_ENV: &str = "OPENAI_ADMIN_KEY";

pub const USAGE_PATH: &str = "/v1/organization/usage/completions";
pub const COSTS_PATH: &str = "/v1/organization/costs";

const PROVIDER: &str = "openai";
const API_BASE: &str = "https://api.openai.com";
const HOUR_SECONDS: i64 = 3600;

/// Buckets per page asked of each endpoint; both are within the
/// documented maximums (168 hourly, 180 daily).
const USAGE_PAGE_LIMIT: &str = "168";
const COSTS_PAGE_LIMIT: &str = "31";

/// A read that needs more pages than this is stopped: something is
/// wrong with the cursor, and a partial read is not stored.
const MAX_PAGES: usize = 200;

#[derive(Debug, Error)]
pub enum CollectError {
    #[error("no admin key: the environment variable {KEY_ENV} is not set. It is read from the environment only, for example `op-env --strict --tpl <file> -- tokenscale collect openai-api`")]
    NoKey,

    #[error("OpenAI answered HTTP {status}: {body}")]
    Http { status: u16, body: String },

    #[error("could not reach OpenAI: {0}")]
    Transport(String),

    #[error("unexpected response shape: {0}")]
    Shape(String),

    #[error("store error: {0}")]
    Store(#[from] StoreError),
}

pub type Result<T> = std::result::Result<T, CollectError>;

/// Remove the key from text that is about to be logged or returned.
#[must_use]
pub fn redact(text: &str, key: &str) -> String {
    if key.is_empty() {
        text.to_owned()
    } else {
        text.replace(key, "[key]")
    }
}

/// One GET against the provider. A trait so the tests can replay
/// recorded pages without a key or a network.
#[allow(async_fn_in_trait)]
pub trait Fetch {
    async fn get(&self, path: &str, query: &[(&str, String)]) -> Result<Value>;
}

/// The real thing: HTTPS with the admin key as a bearer token.
pub struct HttpFetch {
    client: reqwest::Client,
    key: String,
}

impl HttpFetch {
    /// Build a fetcher from [`KEY_ENV`], or say that no key is set.
    pub fn from_environment() -> Result<Self> {
        let key = std::env::var(KEY_ENV).unwrap_or_default();
        if key.trim().is_empty() {
            return Err(CollectError::NoKey);
        }
        let client = reqwest::Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .build()
            .map_err(|error| CollectError::Transport(error.to_string()))?;
        Ok(Self {
            client,
            key: key.trim().to_owned(),
        })
    }
}

/// An error with its chain of causes on one line. `reqwest` puts the
/// useful part (DNS, TLS, timeout) in the causes, not in the message.
fn with_causes(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut cause = error.source();
    while let Some(inner) = cause {
        let part = inner.to_string();
        if !text.contains(&part) {
            text.push_str(": ");
            text.push_str(&part);
        }
        cause = inner.source();
    }
    text
}

/// How long one request may take. The usage endpoint has been seen to
/// take close to a minute for a 72-hour window (2026-12-22).
const REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);

/// Pauses before the second, third and fourth attempt at one request.
const RETRY_PAUSES_SECONDS: [u64; 3] = [3, 10, 30];

impl CollectError {
    /// Worth asking again: the provider failed or was not reached. A
    /// refusal (401, 403, 400) is not.
    #[must_use]
    pub fn is_transient(&self) -> bool {
        match self {
            Self::Transport(_) => true,
            Self::Http { status, .. } => *status == 429 || *status >= 500,
            _ => false,
        }
    }
}

impl HttpFetch {
    async fn get_once(&self, path: &str, query: &[(&str, String)]) -> Result<Value> {
        let response = self
            .client
            .get(format!("{API_BASE}{path}"))
            .bearer_auth(&self.key)
            .query(query)
            .send()
            .await
            .map_err(|error| CollectError::Transport(redact(&with_causes(&error), &self.key)))?;
        let status = response.status();
        let body = response
            .text()
            .await
            .map_err(|error| CollectError::Transport(redact(&with_causes(&error), &self.key)))?;
        if !status.is_success() {
            let short: String = body.chars().take(300).collect();
            return Err(CollectError::Http {
                status: status.as_u16(),
                body: redact(&short, &self.key),
            });
        }
        serde_json::from_str(&body)
            .map_err(|error| CollectError::Shape(format!("response is not JSON: {error}")))
    }
}

impl Fetch for HttpFetch {
    /// Up to four attempts for a failure that may pass (5xx, 429, no
    /// answer). The requests only read, so asking again is safe.
    async fn get(&self, path: &str, query: &[(&str, String)]) -> Result<Value> {
        let mut pauses = RETRY_PAUSES_SECONDS.iter();
        loop {
            match self.get_once(path, query).await {
                Err(error) if error.is_transient() => match pauses.next() {
                    Some(seconds) => {
                        tracing::warn!(path, %error, retry_in_seconds = seconds, "OpenAI request failed; retrying");
                        tokio::time::sleep(std::time::Duration::from_secs(*seconds)).await;
                    }
                    None => return Err(error),
                },
                other => return other,
            }
        }
    }
}

/// One page of the usage endpoint, reduced to what is stored.
#[derive(Debug, Default, PartialEq)]
pub struct UsagePage {
    /// Every bucket the page returned, with or without results.
    pub buckets: Vec<DateTime<Utc>>,
    pub rows: Vec<ApiUsageBucket>,
    pub next_page: Option<String>,
}

/// One page of the costs endpoint, reduced to what is stored.
#[derive(Debug, Default, PartialEq)]
pub struct CostsPage {
    /// Every day the page returned, with or without results.
    pub days: Vec<NaiveDate>,
    pub lines: Vec<ApiCostLine>,
    pub next_page: Option<String>,
}

fn page_data(page: &Value) -> Result<&Vec<Value>> {
    page.get("data")
        .and_then(Value::as_array)
        .ok_or_else(|| CollectError::Shape("no `data` array".to_owned()))
}

fn bucket_start(bucket: &Value) -> Result<DateTime<Utc>> {
    bucket
        .get("start_time")
        .and_then(Value::as_i64)
        .and_then(|seconds| Utc.timestamp_opt(seconds, 0).single())
        .ok_or_else(|| CollectError::Shape("a bucket has no `start_time`".to_owned()))
}

fn next_page(page: &Value) -> Option<String> {
    let more = page.get("has_more").and_then(Value::as_bool).unwrap_or(false);
    page.get("next_page")
        .and_then(Value::as_str)
        .filter(|cursor| more && !cursor.is_empty())
        .map(str::to_owned)
}

fn text(result: &Value, field: &str) -> String {
    result
        .get(field)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn tokens(result: &Value, field: &str) -> u64 {
    result.get(field).and_then(Value::as_u64).unwrap_or(0)
}

/// A dollar amount, which the endpoint gives as a number and which is
/// read from a string too in case that changes.
fn amount(result: &Value, field: &str) -> Option<f64> {
    let value = result.get(field)?.get("value")?;
    value
        .as_f64()
        .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
}

/// Read one usage page. Only the fields named here are taken; the
/// user id the endpoint also returns is not read.
pub fn parse_usage_page(page: &Value) -> Result<UsagePage> {
    let mut parsed = UsagePage {
        next_page: next_page(page),
        ..UsagePage::default()
    };
    for bucket in page_data(page)? {
        let start = bucket_start(bucket)?;
        parsed.buckets.push(start);
        for result in bucket.get("results").and_then(Value::as_array).into_iter().flatten() {
            // The uncached count is given outright; where it is absent,
            // derive it, since `input_tokens` includes the cached and
            // cache-write tokens.
            let cached = tokens(result, "input_cached_tokens");
            let written_short = tokens(result, "input_cache_write_30m_tokens");
            let written_long = tokens(result, "input_cache_write_12h_tokens");
            let uncached = result
                .get("input_uncached_tokens")
                .and_then(Value::as_u64)
                .unwrap_or_else(|| {
                    tokens(result, "input_tokens").saturating_sub(cached + written_short + written_long)
                });
            parsed.rows.push(ApiUsageBucket {
                bucket_start: start,
                bucket_seconds: HOUR_SECONDS,
                project_id: text(result, "project_id"),
                api_key_id: text(result, "api_key_id"),
                model: text(result, "model"),
                service_tier: text(result, "service_tier"),
                is_batch: result.get("batch").and_then(Value::as_bool).unwrap_or(false),
                requests: tokens(result, "num_model_requests"),
                input_uncached_tokens: uncached,
                input_cached_tokens: cached,
                cache_write_30m_tokens: written_short,
                cache_write_12h_tokens: written_long,
                output_tokens: tokens(result, "output_tokens"),
            });
        }
    }
    Ok(parsed)
}

/// Read one costs page. The names and e-mail address the endpoint also
/// returns are not read.
pub fn parse_costs_page(page: &Value) -> Result<CostsPage> {
    let mut parsed = CostsPage {
        next_page: next_page(page),
        ..CostsPage::default()
    };
    for bucket in page_data(page)? {
        let day = bucket_start(bucket)?.date_naive();
        parsed.days.push(day);
        for result in bucket.get("results").and_then(Value::as_array).into_iter().flatten() {
            let Some(amount_usd) = amount(result, "amount") else {
                return Err(CollectError::Shape("a cost result has no amount".to_owned()));
            };
            parsed.lines.push(ApiCostLine {
                day,
                project_id: text(result, "project_id"),
                line_item: text(result, "line_item"),
                amount_usd,
                list_amount_usd: amount(result, "list_amount"),
            });
        }
    }
    Ok(parsed)
}

/// How far back one read reaches. Older buckets and days already stored
/// are left as they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CollectWindow {
    pub usage_hours: i64,
    pub cost_days: i64,
}

impl Default for CollectWindow {
    /// 48 hours of usage and 7 days of cost: the provider does not say
    /// how long a closed bucket can still change, so each read covers
    /// more than the newest one.
    fn default() -> Self {
        Self {
            usage_hours: 48,
            cost_days: 7,
        }
    }
}

impl CollectWindow {
    /// A window of whole days, for a first read or a backfill.
    #[must_use]
    pub fn days(days: i64) -> Self {
        Self {
            usage_hours: days.max(1) * 24,
            cost_days: days.max(1),
        }
    }
}

/// What one read did.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CollectSummary {
    pub usage_from: DateTime<Utc>,
    pub usage_buckets_read: usize,
    pub usage_rows_stored: usize,
    pub requests_in_window: u64,
    pub cost_from: NaiveDate,
    pub cost_days_read: usize,
    pub cost_lines_stored: usize,
    pub billed_usd_in_window: f64,
    pub collected_at: DateTime<Utc>,
}

/// Follow one endpoint's pages to the end and hand each to `take`.
async fn every_page<F: Fetch>(
    fetch: &F,
    path: &str,
    base_query: &[(&str, String)],
    mut take: impl FnMut(&Value) -> Result<Option<String>>,
) -> Result<()> {
    let mut cursor: Option<String> = None;
    for _ in 0..MAX_PAGES {
        let mut query = base_query.to_vec();
        if let Some(page) = &cursor {
            query.push(("page", page.clone()));
        }
        let page = fetch.get(path, &query).await?;
        cursor = take(&page)?;
        if cursor.is_none() {
            return Ok(());
        }
    }
    Err(CollectError::Shape(format!(
        "{path} did not end within {MAX_PAGES} pages"
    )))
}

/// The stored identity of a usage row.
type UsageKey = (DateTime<Utc>, String, String, String, String, bool);

/// Read both endpoints for `window` ending at `now` and store what they
/// returned. Nothing is stored unless every page of both endpoints was
/// read, so a failure part-way leaves the tables as they were.
#[allow(clippy::too_many_lines)]
pub async fn collect_openai_api<F: Fetch>(
    database: &Database,
    fetch: &F,
    now: DateTime<Utc>,
    window: CollectWindow,
) -> Result<CollectSummary> {
    // D34: write nothing under a schema this build does not know.
    database.ensure_schema_known().await?;

    let usage_from = (now - Duration::hours(window.usage_hours))
        .duration_trunc(Duration::hours(1))
        .map_err(|error| CollectError::Shape(error.to_string()))?;
    let cost_from = (now - Duration::days(window.cost_days)).date_naive();
    let cost_from_seconds = cost_from
        .and_hms_opt(0, 0, 0)
        .map_or(0, |midnight| midnight.and_utc().timestamp());

    // Rows are summed by their stored key, so a group that the provider
    // split across pages cannot collide with itself.
    let mut usage_buckets: Vec<DateTime<Utc>> = Vec::new();
    let mut usage_rows: BTreeMap<UsageKey, ApiUsageBucket> = BTreeMap::new();
    let usage_query = [
        ("start_time", usage_from.timestamp().to_string()),
        ("end_time", now.timestamp().to_string()),
        ("bucket_width", "1h".to_owned()),
        ("limit", USAGE_PAGE_LIMIT.to_owned()),
        ("group_by[]", "project_id".to_owned()),
        ("group_by[]", "api_key_id".to_owned()),
        ("group_by[]", "model".to_owned()),
        ("group_by[]", "service_tier".to_owned()),
        ("group_by[]", "batch".to_owned()),
    ];
    every_page(fetch, USAGE_PATH, &usage_query, |page| {
        let parsed = parse_usage_page(page)?;
        usage_buckets.extend(parsed.buckets);
        for row in parsed.rows {
            let key = (
                row.bucket_start,
                row.project_id.clone(),
                row.api_key_id.clone(),
                row.model.clone(),
                row.service_tier.clone(),
                row.is_batch,
            );
            match usage_rows.get_mut(&key) {
                Some(existing) => {
                    existing.requests += row.requests;
                    existing.input_uncached_tokens += row.input_uncached_tokens;
                    existing.input_cached_tokens += row.input_cached_tokens;
                    existing.cache_write_30m_tokens += row.cache_write_30m_tokens;
                    existing.cache_write_12h_tokens += row.cache_write_12h_tokens;
                    existing.output_tokens += row.output_tokens;
                }
                None => {
                    usage_rows.insert(key, row);
                }
            }
        }
        Ok(parsed.next_page)
    })
    .await?;

    let mut cost_days: Vec<NaiveDate> = Vec::new();
    let mut cost_lines: BTreeMap<(NaiveDate, String, String), ApiCostLine> = BTreeMap::new();
    let costs_query = [
        ("start_time", cost_from_seconds.to_string()),
        ("end_time", now.timestamp().to_string()),
        ("bucket_width", "1d".to_owned()),
        ("limit", COSTS_PAGE_LIMIT.to_owned()),
        ("group_by[]", "project_id".to_owned()),
        ("group_by[]", "line_item".to_owned()),
    ];
    every_page(fetch, COSTS_PATH, &costs_query, |page| {
        let parsed = parse_costs_page(page)?;
        cost_days.extend(parsed.days);
        for line in parsed.lines {
            let key = (line.day, line.project_id.clone(), line.line_item.clone());
            match cost_lines.get_mut(&key) {
                Some(existing) => {
                    existing.amount_usd += line.amount_usd;
                    existing.list_amount_usd = match (existing.list_amount_usd, line.list_amount_usd) {
                        (Some(left), Some(right)) => Some(left + right),
                        (left, right) => left.or(right),
                    };
                }
                None => {
                    cost_lines.insert(key, line);
                }
            }
        }
        Ok(parsed.next_page)
    })
    .await?;

    usage_buckets.sort_unstable();
    usage_buckets.dedup();
    cost_days.sort_unstable();
    cost_days.dedup();
    let usage_rows: Vec<ApiUsageBucket> = usage_rows.into_values().collect();
    let cost_lines: Vec<ApiCostLine> = cost_lines.into_values().collect();
    let returned: Vec<(DateTime<Utc>, i64)> = usage_buckets
        .iter()
        .map(|start| (*start, HOUR_SECONDS))
        .collect();

    let usage_rows_stored = replace_api_usage_buckets(
        database,
        SOURCE_OPENAI_API,
        PROVIDER,
        &returned,
        &usage_rows,
        now,
    )
    .await?;
    let cost_lines_stored =
        replace_api_cost_lines(database, SOURCE_OPENAI_API, PROVIDER, &cost_days, &cost_lines, now)
            .await?;
    record_api_collected(database, SOURCE_OPENAI_API, now).await?;

    let summary = CollectSummary {
        usage_from,
        usage_buckets_read: usage_buckets.len(),
        usage_rows_stored,
        requests_in_window: usage_rows.iter().map(|row| row.requests).sum(),
        cost_from,
        cost_days_read: cost_days.len(),
        cost_lines_stored,
        billed_usd_in_window: cost_lines.iter().map(|line| line.amount_usd).sum(),
        collected_at: now,
    };
    info!(?summary, "read OpenAI organization usage and costs");
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use tokenscale_store::{api_cost_lines_since, api_last_collected_at, api_usage_buckets_since};

    const USAGE_1: &str = include_str!("../tests/fixtures/usage_page_1.json");
    const USAGE_2: &str = include_str!("../tests/fixtures/usage_page_2.json");
    const COSTS_1: &str = include_str!("../tests/fixtures/costs_page_1.json");

    /// Replays the recorded pages of 2026-12-21 (ids replaced) and
    /// records what was asked.
    /// One request: the path and its query pairs.
    type Asked = (String, Vec<(String, String)>);

    #[derive(Default)]
    struct Replay {
        asked: RefCell<Vec<Asked>>,
        fail_second_usage_page: bool,
    }

    impl Fetch for Replay {
        async fn get(&self, path: &str, query: &[(&str, String)]) -> Result<Value> {
            self.asked.borrow_mut().push((
                path.to_owned(),
                query.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect(),
            ));
            let page = query.iter().find(|(k, _)| *k == "page").map(|(_, v)| v.as_str());
            let body = match (path, page) {
                (USAGE_PATH, None) => USAGE_1,
                (USAGE_PATH, Some("page_FIXTURE_2")) if self.fail_second_usage_page => {
                    return Err(CollectError::Http {
                        status: 500,
                        body: "upstream".to_owned(),
                    })
                }
                (USAGE_PATH, Some("page_FIXTURE_2")) => USAGE_2,
                (COSTS_PATH, None) => COSTS_1,
                other => panic!("unexpected request {other:?}"),
            };
            Ok(serde_json::from_str(body).unwrap())
        }
    }

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 21, 22, 32, 43).unwrap()
    }

    /// The release gate of section 10, on the recorded pages: 20
    /// requests, 22,780 input tokens (220 uncached, 16,824 cached,
    /// 5,736 written), 467 output, 0.03752232 USD. A second read
    /// changes nothing.
    #[tokio::test]
    async fn the_usage_test_day_is_stored_exactly_and_rereads_change_nothing() {
        let database = Database::open_in_memory_for_tests().await.unwrap();
        let fetch = Replay::default();
        let first = collect_openai_api(&database, &fetch, now(), CollectWindow::default())
            .await
            .unwrap();
        assert_eq!(first.usage_buckets_read, 3, "two pages, three hourly buckets");
        assert_eq!((first.usage_rows_stored, first.requests_in_window), (4, 20));
        assert_eq!((first.cost_days_read, first.cost_lines_stored), (2, 20));
        assert!((first.billed_usd_in_window - 0.037_522_32).abs() < 1e-12);

        let from = Utc.with_ymd_and_hms(2026, 12, 1, 0, 0, 0).unwrap();
        let read = |database: Database| async move {
            (
                api_usage_buckets_since(&database, SOURCE_OPENAI_API, from).await.unwrap(),
                api_cost_lines_since(&database, SOURCE_OPENAI_API, from.date_naive()).await.unwrap(),
            )
        };
        let (buckets, lines) = read(database.clone()).await;
        let sum = |field: fn(&ApiUsageBucket) -> u64| buckets.iter().map(field).sum::<u64>();
        assert_eq!(sum(|b| b.requests), 20);
        assert_eq!(sum(|b| b.input_uncached_tokens), 220);
        assert_eq!(sum(|b| b.input_cached_tokens), 16_824);
        assert_eq!(sum(|b| b.cache_write_30m_tokens), 5_736);
        assert_eq!(sum(|b| b.cache_write_12h_tokens), 0);
        assert_eq!(sum(ApiUsageBucket::input_tokens_total), 22_780);
        assert_eq!(sum(|b| b.output_tokens), 467);
        assert_eq!(buckets.iter().filter(|b| b.is_fast()).map(|b| b.requests).sum::<u64>(), 2);
        assert!(buckets.iter().all(|b| b.bucket_seconds == 3600 && !b.is_batch));
        let billed: f64 = lines.iter().map(|line| line.amount_usd).sum();
        assert!((billed - 0.037_522_32).abs() < 1e-12);
        assert!(lines.iter().all(|line| line.list_amount_usd == Some(line.amount_usd)));

        // The stored buckets, priced from the shipped file, equal the bill.
        let pricing = tokenscale_core::PricingFile::embedded_default().unwrap();
        let estimate: f64 = buckets
            .iter()
            .map(|bucket| pricing.bucket_list_price("openai", bucket).unwrap().usd)
            .sum();
        assert!((estimate - billed).abs() < 1e-12, "estimate={estimate} billed={billed}");

        let second = collect_openai_api(&database, &fetch, now(), CollectWindow::default())
            .await
            .unwrap();
        assert_eq!(second, first);
        assert_eq!(read(database.clone()).await, (buckets, lines));
        assert_eq!(
            api_last_collected_at(&database, SOURCE_OPENAI_API).await.unwrap(),
            Some(now())
        );
    }

    /// What is asked of the provider: hourly usage from 48 hours back on
    /// an hour boundary, daily cost from 7 days back, never grouped by
    /// user, and the cursor passed back as `page`.
    #[tokio::test]
    async fn the_requests_cover_the_window_and_never_group_by_user() {
        let database = Database::open_in_memory_for_tests().await.unwrap();
        let fetch = Replay::default();
        collect_openai_api(&database, &fetch, now(), CollectWindow::default())
            .await
            .unwrap();
        let asked = fetch.asked.borrow();
        let value = |index: usize, key: &str| -> Vec<String> {
            asked[index].1.iter().filter(|(k, _)| k == key).map(|(_, v)| v.clone()).collect()
        };
        assert_eq!(asked.len(), 3);
        assert_eq!(asked[0].0, USAGE_PATH);
        let from = Utc.with_ymd_and_hms(2026, 12, 19, 22, 0, 0).unwrap();
        assert_eq!(value(0, "start_time"), [from.timestamp().to_string()]);
        assert_eq!(value(0, "bucket_width"), ["1h"]);
        assert_eq!(
            value(0, "group_by[]"),
            ["project_id", "api_key_id", "model", "service_tier", "batch"]
        );
        assert_eq!(value(1, "page"), ["page_FIXTURE_2"]);
        assert_eq!(asked[2].0, COSTS_PATH);
        let day = Utc.with_ymd_and_hms(2026, 12, 14, 0, 0, 0).unwrap();
        assert_eq!(value(2, "start_time"), [day.timestamp().to_string()]);
        assert_eq!(value(2, "bucket_width"), ["1d"]);
        assert_eq!(value(2, "group_by[]"), ["project_id", "line_item"]);
        for (_, query) in asked.iter() {
            assert!(!query.iter().any(|(_, v)| v.contains("user")));
        }
    }

    /// D38. The recorded pages carry a user id, an e-mail address and
    /// the organization's and project's names. None reaches the database.
    #[tokio::test]
    async fn no_person_or_name_from_the_response_is_stored() {
        for needle in [
            "FIXTUREPERSON",
            "person@fixture.invalid",
            "Fixture Organization Name",
            "Fixture Project Name",
            "FIXTUREORG",
        ] {
            assert!(
                [USAGE_1, COSTS_1].iter().any(|page| page.contains(needle)),
                "the fixture should contain {needle}"
            );
        }
        let database = Database::open_in_memory_for_tests().await.unwrap();
        collect_openai_api(&database, &Replay::default(), now(), CollectWindow::default())
            .await
            .unwrap();
        for table in ["api_usage_buckets", "api_cost_lines", "_tokenscale_meta"] {
            let columns: Vec<String> =
                sqlx::query_scalar(&format!("SELECT name FROM pragma_table_info('{table}')"))
                    .fetch_all(database.pool())
                    .await
                    .unwrap();
            let all = columns
                .iter()
                .map(|column| format!("COALESCE(CAST({column} AS TEXT), '')"))
                .collect::<Vec<_>>()
                .join(" || '|' || ");
            let rows: Vec<String> = sqlx::query_scalar(&format!("SELECT {all} FROM {table}"))
                .fetch_all(database.pool())
                .await
                .unwrap();
            let dump = rows.join("\n");
            for needle in ["FIXTUREPERSON", "fixture.invalid", "Fixture", "FIXTUREORG"] {
                assert!(!dump.contains(needle), "{table} holds {needle}");
            }
        }
    }

    /// A read that fails part-way stores nothing and records no success.
    #[tokio::test]
    async fn a_failed_page_leaves_the_tables_untouched() {
        let database = Database::open_in_memory_for_tests().await.unwrap();
        let fetch = Replay {
            fail_second_usage_page: true,
            ..Replay::default()
        };
        let error = collect_openai_api(&database, &fetch, now(), CollectWindow::default())
            .await
            .unwrap_err();
        assert!(matches!(error, CollectError::Http { status: 500, .. }));
        let from = Utc.with_ymd_and_hms(2026, 12, 1, 0, 0, 0).unwrap();
        assert!(api_usage_buckets_since(&database, SOURCE_OPENAI_API, from).await.unwrap().is_empty());
        assert_eq!(api_last_collected_at(&database, SOURCE_OPENAI_API).await.unwrap(), None);
    }

    #[test]
    fn the_key_is_removed_from_any_text() {
        // A stand-in, deliberately not shaped like a real key.
        let key = "PLACEHOLDER-ADMIN-CREDENTIAL-FOR-TESTS";
        let body = format!("Incorrect API key provided: {key}. Find your key at ...");
        let cleaned = redact(&body, key);
        assert!(!cleaned.contains(key));
        assert!(cleaned.contains("[key]"));
        assert_eq!(redact("nothing to hide", ""), "nothing to hide");
        let error = CollectError::Http {
            status: 401,
            body: cleaned,
        };
        assert!(!error.to_string().contains(key));
        assert!(CollectError::NoKey.to_string().contains(KEY_ENV));
    }

    #[test]
    fn a_window_in_days_covers_both_endpoints() {
        assert_eq!(CollectWindow::days(30), CollectWindow { usage_hours: 720, cost_days: 30 });
        assert_eq!(CollectWindow::days(0), CollectWindow { usage_hours: 24, cost_days: 1 });
    }

    #[test]
    fn a_page_without_data_is_a_shape_error() {
        let error = parse_usage_page(&serde_json::json!({ "object": "page" })).unwrap_err();
        assert!(matches!(error, CollectError::Shape(_)));
    }

    #[test]
    fn only_provider_failures_are_retried() {
        let http = |status| CollectError::Http { status, body: String::new() };
        assert!(http(500).is_transient());
        assert!(http(504).is_transient());
        assert!(http(429).is_transient());
        assert!(CollectError::Transport("timed out".into()).is_transient());
        assert!(!http(401).is_transient());
        assert!(!http(400).is_transient());
        assert!(!CollectError::NoKey.is_transient());
        assert!(!CollectError::Shape("x".into()).is_transient());
    }
}
