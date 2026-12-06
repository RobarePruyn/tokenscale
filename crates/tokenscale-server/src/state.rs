//! Shared application state passed through axum's `State` extractor.
//!
//! Keeping this in its own module prevents callers from reaching into
//! lib.rs to add ad-hoc fields; route handlers should accept `AppState`
//! rather than individual dependencies, so adding a new dependency is a
//! one-place change.

use std::sync::Arc;
use tokenscale_core::{EnvironmentalFactorsFile, PricingFile};
use tokenscale_store::Database;

use crate::cwd_resolver::{CwdResolver, SharedCwdResolver};
use crate::notices::DismissalStore;

#[derive(Clone)]
pub struct AppState {
    pub database: Database,
    /// Pricing snapshot loaded from `pricing.toml` at startup. `Arc` so the
    /// state is cheap to clone for every request, and so the snapshot can be
    /// hot-swapped later (Phase 3 reload-on-SIGHUP) without breaking
    /// in-flight handlers.
    pub pricing: Arc<PricingFile>,
    /// Environmental-factor snapshot loaded from `environmental-factors.toml`
    /// at startup. The factor *values* live in the DB (synced on boot); this
    /// snapshot carries the file-level metadata (methodology, file version,
    /// `[defaults]` fallbacks, display names) that the dashboard reads.
    pub factors: Arc<EnvironmentalFactorsFile>,
    /// Configured AWS region used as the grid-factor lookup key for every
    /// event. Derived from `[inference].default_inference_region` (with
    /// back-compat for the legacy top-level field). Anthropic does not
    /// disclose which region served any given request, so this is a declared
    /// user assumption — surfaced in the dashboard's environmental banner.
    pub inference_region: String,
    /// Persisted dismissal state for in-app release notices (e.g. the
    /// v0.1.11 pricing-correction notice). See `notices` module.
    pub dismissal_store: Arc<DismissalStore>,
    /// cwd → git toplevel resolver (granular-attribution Phase 1B-i,
    /// v0.1.15). Starts as whatever `new` was given (an empty resolver
    /// in `serve`) and is replaced when the background build finishes
    /// (v0.1.29, Issue #16). Handlers call `.current()` once per
    /// request. It is not refreshed after that: a `tokenscale serve`
    /// restart picks up new cwds and re-resolves projects that have
    /// moved on disk. See `docs/roadmap-1b-cwd-resolution.md` § D1.
    pub cwd_resolver: SharedCwdResolver,
}

impl AppState {
    #[must_use]
    pub fn new(
        database: Database,
        pricing: Arc<PricingFile>,
        factors: Arc<EnvironmentalFactorsFile>,
        inference_region: String,
        dismissal_store: Arc<DismissalStore>,
        cwd_resolver: Arc<CwdResolver>,
    ) -> Self {
        Self {
            database,
            pricing,
            factors,
            inference_region,
            dismissal_store,
            cwd_resolver: SharedCwdResolver::new(cwd_resolver),
        }
    }
}
