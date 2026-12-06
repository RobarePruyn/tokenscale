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
use tokenscale_ingest_cc::run_scan_multi;
use tokenscale_ingest_cc::statusline::{
    ingest_statusline_spool, read_session_state, read_session_states, StatuslineSnapshot,
};
use tokenscale_store::{
    latest_rate_limit_readings, most_recent_scan_at, rate_limit_history, usage_cost_rows,
    Database, UsageFilter, UsageGroupBy,
};
use tokio::sync::Mutex;
use tracing::warn;

use crate::budget::WindowPoint;
use crate::source::{
    BudgetDataSource, Freshness, InferredSession, ModelRate, RateCard, RefreshScope,
    SessionReport, SourceError, SourceResult, UsageCell, UsageGrouping, UsageQuery,
};

/// Ingest source kind of Claude Code transcripts in `_ingest_file_state`.
const CLAUDE_CODE_SOURCE: &str = "claude_code";

/// The provider whose rows the rate card lists. Claude Code only runs
/// Anthropic models.
const PROVIDER: &str = "anthropic";

/// A session seen in a project directory longer ago than this is not
/// offered as the caller's session.
const INFERENCE_MAX_AGE_HOURS: i64 = 12;

/// Two sessions both seen within this span in one project directory
/// make inference ambiguous.
const INFERENCE_AMBIGUITY_MINUTES: i64 = 30;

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
        match scope {
            RefreshScope::Windows => self.ingest_spool().await,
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
        // The state files hold every session's last report, including
        // reports that changed nothing and so were never spooled. They
        // are what makes the reading's age honest.
        for reading in self
            .all_session_states()
            .iter()
            .flat_map(StatuslineSnapshot::to_readings)
        {
            match newest
                .iter_mut()
                .find(|existing| existing.limit_window == reading.limit_window)
            {
                Some(existing) if existing.observed_at < reading.observed_at => *existing = reading,
                Some(_) => {}
                None => newest.push(reading),
            }
        }
        newest.sort_by(|left, right| left.limit_window.cmp(&right.limit_window));
        Ok(newest)
    }

    async fn window_history(
        &self,
        window: &str,
        since: DateTime<Utc>,
    ) -> SourceResult<Vec<WindowPoint>> {
        let points = rate_limit_history(&self.database, window, since)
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
        };
        let group_by = match grouping {
            UsageGrouping::None => UsageGroupBy::None,
            UsageGrouping::Project => UsageGroupBy::Project,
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
                events_missing_captures: to_u64(row.events_missing_captures),
                first_event_at: row.first_event_at,
                last_event_at: row.last_event_at,
            })
            .collect())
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
