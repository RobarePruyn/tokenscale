//! [`BudgetDataSource`] over the local SQLite database and the status
//! line spool. The only implementation in phase 2.
//!
//! Freshness without a daemon (D4), as built: window readings never
//! wait for a scan. The newest per-session state file the status line
//! wrote is read directly, and the spool is ingested (a `stat` per
//! file) so burn-rate history is current. Usage is different. An
//! incremental scan on a large database takes seconds, not
//! milliseconds (section 9.2 of the scoping doc), so before a tool
//! reads usage the source first asks the database when it was last
//! scanned. A running `tokenscale serve` scans on its own interval, and
//! then the connector never scans at all. Only when the last scan is
//! older than the floor does the connector run one itself.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use chrono::{DateTime, NaiveDate, Utc};
use tokenscale_core::{PricingFile, RateLimitReading};
use tokenscale_ingest_cc::collector::{
    is_collection_due, read_collector_snapshot, read_collector_status, run_collector,
    CollectorMode, CollectorOutcome, CollectorSettings,
};
use tokenscale_ingest_cc::run_scan_multi;
use tokenscale_ingest_cc::statusline::{
    ingest_statusline_spool, read_session_state, read_session_states, StatuslineSnapshot,
};
use tokenscale_core::rate_limit::PROVIDER_OPENAI;
use tokenscale_ingest_codex::run_codex_scan;
use tokenscale_store::{
    api_cost_lines_since, api_last_collected_at, api_usage_buckets_since,
    latest_provider_rate_limit_readings, latest_rate_limit_readings, most_recent_scan_at,
    provider_rate_limit_history, rate_limit_history, session_latest_request, session_project_rows,
    usage_cost_rows, Database, UsageFilter, UsageGroupBy,
};
use tokio::sync::Mutex;
use tracing::warn;

use crate::budget::WindowPoint;
use crate::source::{
    ApiUsage, BudgetDataSource, Freshness, InferredSession, LatestRequest, ModelRate, PricedBucket,
    RateCard, RefreshScope, ReportReader, SessionProject, SessionReport, SourceError, SourceResult,
    UsageCell, UsageGrouping, UsageQuery, ALL_PROVIDERS,
};

/// Ingest source kind of Claude Code transcripts in `_ingest_file_state`.
const CLAUDE_CODE_SOURCE: &str = "claude_code";

/// The provider whose rows the rate card lists, and whose usage every
/// figure here covers unless a query names another. Claude Code only
/// runs Anthropic models; Codex usage (provider `openai`) is counted
/// only when asked for, and its limits are reported in their own
/// section (D30).
const PROVIDER: &str = "anthropic";

/// The provider filter a usage query asks for: Claude only by default.
fn provider_filter(query: &UsageQuery) -> Option<String> {
    match query.provider.as_deref() {
        None => Some(PROVIDER.to_owned()),
        Some(ALL_PROVIDERS) => None,
        Some(provider) => Some(provider.to_owned()),
    }
}

/// A session seen in a project directory longer ago than this is not
/// offered as the caller's session.
const INFERENCE_MAX_AGE_HOURS: i64 = 12;

/// Two sessions both seen within this span in one project directory
/// make inference ambiguous.
const INFERENCE_AMBIGUITY_MINUTES: i64 = 30;

/// The longest a tool call waits on a usage report read it started.
const ON_DEMAND_READ_LIMIT: Duration = Duration::from_secs(15);

/// What the local source needs to know about this installation.
#[derive(Debug, Clone)]
pub struct LocalSourceSettings {
    pub claude_code_roots: Vec<PathBuf>,
    pub capture_raw_payloads: bool,
    pub statusline_spool_dirs: Vec<PathBuf>,
    /// How old the database's last scan may be before the connector
    /// runs one itself. Set above `serve`'s scan interval so a running
    /// server always satisfies it.
    pub scan_floor: Duration,
    /// The usage report collector, when it is switched on. A tool that
    /// reads windows runs it first if the last read is older than
    /// `collector_floor`, so the figures it returns are current.
    pub collector: Option<CollectorSettings>,
    pub collector_floor: Duration,
    /// Where Codex writes its session files. Read when a tool asks for
    /// Codex's limits, so those are as current as the last Codex
    /// response. Empty when Codex ingest is switched off.
    pub codex_roots: Vec<PathBuf>,
    /// This machine's name, recorded on the Codex limit readings.
    pub host: String,
    /// The operator's names for API projects, by project id.
    pub api_project_labels: std::collections::BTreeMap<String, String>,
}

/// The local database and spool, as a budget data source.
pub struct LocalSource {
    database: Database,
    pricing: PricingFile,
    settings: LocalSourceSettings,
    /// When this process last checked or ran a scan, and what it found.
    last_usage_refresh: Mutex<Option<(Instant, Freshness)>>,
}

impl LocalSource {
    #[must_use]
    pub fn new(database: Database, pricing: PricingFile, settings: LocalSourceSettings) -> Self {
        Self {
            database,
            pricing,
            settings,
            last_usage_refresh: Mutex::new(None),
        }
    }

    fn all_session_states(&self) -> Vec<StatuslineSnapshot> {
        self.settings
            .statusline_spool_dirs
            .iter()
            .flat_map(|spool_dir| read_session_states(spool_dir))
            .collect()
    }

    /// When the database last ingested a changed transcript.
    async fn last_scan_at(&self) -> Option<DateTime<Utc>> {
        most_recent_scan_at(&self.database, CLAUDE_CODE_SOURCE)
            .await
            .ok()
            .flatten()
    }

    /// Read the usage report now if the collector is on and its last
    /// attempt is older than the floor. Takes a few seconds when it
    /// runs. A failure is not reported here: it is in the collector's
    /// status, which `report_reader` returns.
    async fn collect_if_due(&self) {
        let Some(collector) = &self.settings.collector else {
            return;
        };
        if !is_collection_due(&collector.spool_dir, self.settings.collector_floor, Utc::now()) {
            return;
        }
        // A read takes about 3 seconds. A tool call should not wait a
        // full minute on one that hangs; the timer gives it the longer
        // limit.
        let mut collector = collector.clone();
        collector.timeout = collector.timeout.min(ON_DEMAND_READ_LIMIT);
        let min_interval = self.settings.collector_floor;
        let joined = tokio::task::spawn_blocking(move || {
            run_collector(&collector, CollectorMode::Throttled { min_interval })
        })
        .await;
        if let Err(error) = joined {
            warn!(%error, "budget connector: the usage report read did not complete");
        }
    }

    async fn ingest_spool(&self) -> Freshness {
        match ingest_statusline_spool(&self.database, &self.settings.statusline_spool_dirs).await {
            Ok(_) => Freshness {
                as_of: Utc::now(),
                stale: false,
                note: None,
            },
            Err(error) => {
                warn!(%error, "budget connector: status line spool ingest failed");
                Freshness {
                    as_of: Utc::now(),
                    stale: true,
                    note: Some(format!(
                        "Could not read the status line spool ({error}); burn rates rest on older history."
                    )),
                }
            }
        }
    }

    /// What a process older than the database reports instead of
    /// refreshing (D34). The figures are whatever the stored data
    /// holds: current if the upgraded service is scanning, older if
    /// nothing is.
    async fn outdated_process_freshness(&self) -> Freshness {
        let floor = chrono::Duration::from_std(self.settings.scan_floor)
            .unwrap_or_else(|_| chrono::Duration::seconds(120));
        let last_scan = self.last_scan_at().await;
        Freshness {
            as_of: last_scan.unwrap_or_else(Utc::now),
            stale: last_scan.is_none_or(|at| Utc::now() - at > floor),
            note: Some(format!(
                "tokenscale was upgraded while this session was running. This connector \
                 (tokenscale {}) is older than the database and no longer reads new data \
                 into it; figures are as of the last scan by the upgraded service. Restart \
                 the Claude Code session to load the new connector.",
                env!("CARGO_PKG_VERSION")
            )),
        }
    }

    async fn refresh_usage(&self) -> Freshness {
        let floor = chrono::Duration::from_std(self.settings.scan_floor)
            .unwrap_or_else(|_| chrono::Duration::seconds(120));
        if let Some(last_scan) = self.last_scan_at().await {
            if Utc::now() - last_scan < floor {
                // Someone (usually `serve`) scanned recently enough.
                return Freshness {
                    as_of: last_scan,
                    stale: false,
                    note: None,
                };
            }
        }
        match run_scan_multi(
            &self.database,
            &self.settings.claude_code_roots,
            self.settings.capture_raw_payloads,
        )
        .await
        {
            Ok(_) => Freshness {
                as_of: Utc::now(),
                stale: false,
                note: None,
            },
            Err(error) => {
                warn!(%error, "budget connector: incremental scan failed; answering from existing data");
                Freshness {
                    as_of: self.last_scan_at().await.unwrap_or_else(Utc::now),
                    stale: true,
                    note: Some(format!(
                        "Could not bring usage current ({error}); figures are from the last successful scan."
                    )),
                }
            }
        }
    }
}

fn normalized_dir(path: &str) -> &str {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        path
    } else {
        trimmed
    }
}

fn to_u64(value: i64) -> u64 {
    u64::try_from(value).unwrap_or(0)
}

impl BudgetDataSource for LocalSource {
    async fn refresh(&self, scope: RefreshScope) -> Freshness {
        // D34: once a newer tokenscale has migrated the database, this
        // process reads nothing more into it and says so.
        if let Ok(Some(_)) = self.database.newer_schema().await {
            return self.outdated_process_freshness().await;
        }
        match scope {
            RefreshScope::Windows => {
                self.collect_if_due().await;
                self.ingest_spool().await
            }
            RefreshScope::Usage => {
                // One check per floor interval per process, so a burst
                // of tool calls costs one decision.
                let mut last = self.last_usage_refresh.lock().await;
                if let Some((at, freshness)) = last.as_ref() {
                    if at.elapsed() < self.settings.scan_floor {
                        return freshness.clone();
                    }
                }
                let freshness = self.refresh_usage().await;
                *last = Some((Instant::now(), freshness.clone()));
                freshness
            }
        }
    }

    async fn latest_windows(&self) -> SourceResult<Vec<RateLimitReading>> {
        let mut newest: Vec<RateLimitReading> = latest_rate_limit_readings(&self.database)
            .await
            .map_err(SourceError::from_display)?;
        // The state files hold every session's last report and the
        // collector's last read, including ones that changed nothing
        // and so were never spooled. They carry the time each was last
        // known current, which is what makes a reading's age honest.
        for reading in self
            .all_session_states()
            .iter()
            .flat_map(StatuslineSnapshot::to_readings)
        {
            match newest.iter_mut().find(|existing| existing.same_window(&reading)) {
                Some(existing) if reading.is_more_current_than(existing) => *existing = reading,
                Some(_) => {}
                None => newest.push(reading),
            }
        }
        newest.sort_by(|left, right| {
            (&left.limit_window, &left.scope).cmp(&(&right.limit_window, &right.scope))
        });
        Ok(newest)
    }

    async fn window_history(
        &self,
        window: &str,
        scope: Option<&str>,
        since: DateTime<Utc>,
    ) -> SourceResult<Vec<WindowPoint>> {
        let points = rate_limit_history(&self.database, window, scope, since)
            .await
            .map_err(SourceError::from_display)?;
        Ok(points
            .into_iter()
            .map(|point| WindowPoint {
                observed_at: point.observed_at,
                used_pct: point.used_pct,
                resets_at: point.resets_at,
            })
            .collect())
    }

    async fn provider_windows(&self, provider: &str) -> SourceResult<Vec<RateLimitReading>> {
        let outdated = matches!(self.database.newer_schema().await, Ok(Some(_)));
        if provider == PROVIDER_OPENAI && !self.settings.codex_roots.is_empty() && !outdated {
            // A `stat` per session file when nothing changed. A failure
            // leaves the readings already stored, which carry their age.
            if let Err(error) =
                run_codex_scan(&self.database, &self.settings.codex_roots, &self.settings.host).await
            {
                warn!(%error, "budget connector: could not read Codex session files");
            }
        }
        latest_provider_rate_limit_readings(&self.database, provider)
            .await
            .map_err(SourceError::from_display)
    }

    async fn api_usage(&self, source: &str, from: DateTime<Utc>) -> SourceResult<ApiUsage> {
        let provider = tokenscale_core::rate_limit::PROVIDER_OPENAI;
        let buckets = api_usage_buckets_since(&self.database, source, from)
            .await
            .map_err(SourceError::from_display)?
            .into_iter()
            .map(|bucket| {
                let price = self.pricing.bucket_list_price(provider, &bucket);
                PricedBucket {
                    list_price_usd: price.map(|price| price.usd),
                    fast_unsourced: price.is_some_and(|price| price.fast_unsourced),
                    bucket,
                }
            })
            .collect();
        Ok(ApiUsage {
            last_collected_at: api_last_collected_at(&self.database, source)
                .await
                .map_err(SourceError::from_display)?,
            buckets,
            cost_lines: api_cost_lines_since(&self.database, source, from.date_naive())
                .await
                .map_err(SourceError::from_display)?,
            project_labels: self.settings.api_project_labels.clone(),
        })
    }

    async fn provider_window_history(
        &self,
        provider: &str,
        window: &str,
        scope: Option<&str>,
        since: DateTime<Utc>,
    ) -> SourceResult<Vec<WindowPoint>> {
        let points = provider_rate_limit_history(&self.database, provider, window, scope, since)
            .await
            .map_err(SourceError::from_display)?;
        Ok(points
            .into_iter()
            .map(|point| WindowPoint {
                observed_at: point.observed_at,
                used_pct: point.used_pct,
                resets_at: point.resets_at,
            })
            .collect())
    }

    async fn usage(
        &self,
        query: &UsageQuery,
        grouping: UsageGrouping,
    ) -> SourceResult<Vec<UsageCell>> {
        let filter = UsageFilter {
            from: query.from,
            to: query.to,
            session_id: query.session_id.clone(),
            project_id: query.project_id.clone(),
            provider: provider_filter(query),
        };
        let group_by = match grouping {
            UsageGrouping::None => UsageGroupBy::None,
            UsageGrouping::Project => UsageGroupBy::Project,
            UsageGrouping::Session => UsageGroupBy::Session,
            UsageGrouping::Provider => UsageGroupBy::Provider,
        };
        let rows = usage_cost_rows(&self.database, &filter, group_by)
            .await
            .map_err(SourceError::from_display)?;
        Ok(rows
            .into_iter()
            .map(|row| UsageCell {
                group_key: row.group_key,
                model: row.model,
                is_sidechain: row.is_sidechain,
                is_fast: row.is_fast,
                events: to_u64(row.events),
                input_tokens: to_u64(row.input_tokens),
                output_tokens: to_u64(row.output_tokens),
                cache_read_tokens: to_u64(row.cache_read_tokens),
                cache_write_5m_tokens: to_u64(row.cache_write_5m_tokens),
                cache_write_1h_tokens: to_u64(row.cache_write_1h_tokens),
                cost_usd: row.cost_usd,
                events_missing_pricing: to_u64(row.events_missing_pricing),
                events_fast_premium_unsourced: to_u64(row.events_fast_premium_unsourced),
                events_non_billable: to_u64(row.events_non_billable),
                events_missing_captures: to_u64(row.events_missing_captures),
                first_event_at: row.first_event_at,
                last_event_at: row.last_event_at,
            })
            .collect())
    }

    fn report_reader(&self) -> Option<ReportReader> {
        let spool_dir = self.settings.statusline_spool_dirs.first()?;
        let status = read_collector_status(spool_dir);
        let snapshot = read_collector_snapshot(spool_dir);
        let enabled = self.settings.collector.is_some();
        if !enabled && status.is_none() && snapshot.is_none() {
            return Some(ReportReader::default());
        }
        Some(ReportReader {
            enabled,
            last_attempt_at: status.as_ref().map(|status| status.last_attempt_at),
            last_success_at: status.as_ref().and_then(|status| status.last_success_at),
            failed: status
                .as_ref()
                .is_some_and(|status| status.outcome == CollectorOutcome::Failed),
            suspended: status
                .as_ref()
                .is_some_and(|status| status.outcome == CollectorOutcome::Suspended),
            reason: status.as_ref().and_then(|status| status.reason.clone()),
            windows_listed: status
                .as_ref()
                .map(|status| {
                    status
                        .windows_listed
                        .iter()
                        .map(|key| (key.window.clone(), key.scope.clone()))
                        .collect()
                })
                .unwrap_or_default(),
            rows_skipped: status
                .as_ref()
                .map(|status| status.rows_skipped.clone())
                .unwrap_or_default(),
            extra_usage_enabled: snapshot.as_ref().and_then(|snapshot| snapshot.extra_usage_enabled),
            cc_version: status.and_then(|status| status.cc_version),
        })
    }

    async fn session_projects(&self, query: &UsageQuery) -> SourceResult<Vec<SessionProject>> {
        let filter = UsageFilter {
            from: query.from,
            to: query.to,
            session_id: query.session_id.clone(),
            project_id: query.project_id.clone(),
            provider: provider_filter(query),
        };
        let rows = session_project_rows(&self.database, &filter)
            .await
            .map_err(SourceError::from_display)?;
        Ok(rows
            .into_iter()
            .map(|row| SessionProject {
                session_id: row.session_id,
                project_id: row.project_id,
                events: to_u64(row.events),
            })
            .collect())
    }

    async fn latest_request(&self, session_id: &str) -> SourceResult<Option<LatestRequest>> {
        let row = session_latest_request(&self.database, session_id)
            .await
            .map_err(SourceError::from_display)?;
        Ok(row.map(|row| LatestRequest {
            at: row.occurred_at,
            model: row.model,
            context_tokens: to_u64(row.context_tokens),
            output_tokens: to_u64(row.output_tokens),
            cost_usd: row.cost_usd,
            is_priced: row.is_priced,
        }))
    }

    async fn infer_session(&self, project_dir: &str) -> SourceResult<Option<InferredSession>> {
        let now = Utc::now();
        let wanted = normalized_dir(project_dir);
        let mut candidates: Vec<StatuslineSnapshot> = self
            .all_session_states()
            .into_iter()
            .filter(|state| {
                state
                    .project_dir
                    .as_deref()
                    .is_some_and(|dir| normalized_dir(dir) == wanted)
            })
            .filter(|state| (now - state.observed_at).num_hours() < INFERENCE_MAX_AGE_HOURS)
            .collect();
        candidates.sort_by_key(|state| std::cmp::Reverse(state.observed_at));

        let Some(newest) = candidates.first() else {
            return Ok(None);
        };
        let recently_active = candidates
            .iter()
            .filter(|state| (now - state.observed_at).num_minutes() < INFERENCE_AMBIGUITY_MINUTES)
            .count();
        Ok(Some(InferredSession {
            session_id: newest.session_id.clone(),
            ambiguous: recently_active > 1,
        }))
    }

    async fn session_report(&self, session_id: &str) -> SourceResult<Option<SessionReport>> {
        let newest = self
            .settings
            .statusline_spool_dirs
            .iter()
            .filter_map(|spool_dir| read_session_state(spool_dir, session_id))
            .max_by_key(|state| state.observed_at);
        Ok(newest.map(|state| SessionReport {
            observed_at: state.observed_at,
            model: state.model_id,
            effort: state.effort,
            fast_mode: state.fast_mode,
            project_dir: state.project_dir,
            reported_cost_usd: state.session_cost_usd,
            duration_ms: state.session_duration_ms,
            api_duration_ms: state.session_api_duration_ms,
        }))
    }

    fn rate_card(&self, on: NaiveDate) -> RateCard {
        let as_of = on.format("%Y-%m-%d").to_string();
        let rates = self
            .pricing
            .providers
            .get(PROVIDER)
            .map(|provider| {
                provider
                    .models
                    .keys()
                    .filter_map(|model| {
                        let row = self.pricing.lookup(PROVIDER, model, &as_of)?;
                        Some(ModelRate {
                            model: model.clone(),
                            display_name: row.display_name.clone(),
                            valid_from: row.valid_from.clone(),
                            input_usd_per_mtok: row.input_usd_per_mtok,
                            output_usd_per_mtok: row.output_usd_per_mtok,
                            cache_read_usd_per_mtok: row.cache_read_usd_per_mtok,
                            cache_write_5m_multiplier: row.cache_write_5m_multiplier,
                            cache_write_1h_multiplier: row.cache_write_1h_multiplier,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        RateCard {
            file_version: self.pricing.file_version.clone(),
            file_published: self.pricing.file_published.clone(),
            rates,
        }
    }

    fn tier_of(&self, _model: &str) -> Option<String> {
        // Steward publishes no tier assignments yet (service spec D6).
        None
    }
}
