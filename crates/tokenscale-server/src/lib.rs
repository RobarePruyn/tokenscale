//! `tokenscale-server` — axum HTTP server.
//!
//! Exposes the tokenscale REST API and serves the embedded React dashboard.
//!
//! Phase 1 endpoints:
//!
//! - `GET /api/v1/health`
//! - `GET /api/v1/usage/daily?from=&to=&provider=`
//! - `GET /api/v1/usage/by-model?from=&to=&provider=`
//! - `GET /api/v1/sessions/recent?limit=`
//!
//! The `provider` query parameter accepts `all` (default) or a specific
//! provider slug. Even though v1 has only `anthropic`, the parameter is
//! present from day one so the API surface does not change in v2.
//!
//! Static-asset serving: production builds embed `frontend/dist/` into the
//! binary at compile time via `rust-embed`. The wiring is in `embed.rs`.

pub mod cwd_resolver;
mod embed;
mod error;
pub mod notices;
mod routes;
mod state;

use std::net::SocketAddr;
use tracing::info;

pub use error::ApiError;
pub use state::AppState;

/// Build the axum router with all Phase 1 routes wired in. Exposed so tests
/// can drive it via `tower::ServiceExt::oneshot` without binding a port.
pub fn build_router(state: AppState) -> axum::Router {
    use axum::routing::get;
    use axum::Router;
    use tower_http::trace::TraceLayer;

    Router::new()
        .route("/api/v1/health", get(routes::health::handler))
        .route("/api/v1/usage/daily", get(routes::usage::daily_handler))
        .route(
            "/api/v1/usage/by-model",
            get(routes::usage::by_model_handler),
        )
        .route(
            "/api/v1/usage/sessions",
            get(routes::usage::sessions_handler),
        )
        .route(
            "/api/v1/sessions/recent",
            get(routes::sessions::recent_handler),
        )
        .route(
            "/api/v1/sessions/{session_id}/commits",
            get(routes::commits::handler),
        )
        .route("/api/v1/projects", get(routes::projects::list_handler))
        .route(
            "/api/v1/subscriptions",
            get(routes::subscriptions::list_handler).post(routes::subscriptions::create_handler),
        )
        .route(
            "/api/v1/subscriptions/{id}",
            axum::routing::delete(routes::subscriptions::delete_handler)
                .put(routes::subscriptions::update_handler),
        )
        .route(
            "/api/v1/billing/charges",
            get(routes::billing::list_charges_handler),
        )
        .route(
            "/api/v1/billing/charges/preview",
            axum::routing::post(routes::billing::preview_handler),
        )
        .route(
            "/api/v1/billing/charges/commit",
            axum::routing::post(routes::billing::commit_handler),
        )
        .route("/api/v1/docs/{slug}", get(routes::docs::handler))
        .route(
            "/api/v1/factors/active",
            get(routes::factors::active_handler),
        )
        .route("/api/v1/notices", get(routes::notices::list_handler))
        .route(
            "/api/v1/notices/{notice_id}/dismiss",
            axum::routing::post(routes::notices::dismiss_handler),
        )
        .fallback(embed::static_handler)
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

/// Bind to `bind_address` and serve until the process is signaled. Designed
/// to be called from the CLI's `tokenscale serve`.
pub async fn serve(state: AppState, bind_address: SocketAddr) -> anyhow::Result<()> {
    let app = build_router(state);
    let listener = tokio::net::TcpListener::bind(bind_address).await?;
    info!(address = %bind_address, "tokenscale server listening");
    axum::serve(listener, app).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::{to_bytes, Body};
    use axum::http::{Request, StatusCode};
    use serde_json::Value;
    use std::sync::Arc;
    use tokenscale_core::{EnvironmentalFactorsFile, PricingFile};
    use tokenscale_store::Database;
    use tower::util::ServiceExt;

    /// Production-flavored pricing fixture covering the four Anthropic
    /// models present in our live data. Used by tests that exercise the
    /// billable-total computation.
    const TEST_PRICING_TOML: &str = r#"
schema_version = 1
file_status = "production"

[providers.anthropic]
display_name = "Anthropic"

[providers.anthropic.models."claude-opus-4-7"]
display_name = "Claude Opus 4.7"
# Set valid_from to pre-date the test events (which use 2026-04-21).
# Under v0.1.13's time-anchored lookup, an event whose date is before
# the pricing row's valid_from no-longer-matches — D4 behavior. The
# test fixture date must be coherent with the event dates the tests
# emit, or the regression tests below false-fail with "no pricing".
valid_from = "2026-01-01"
input_usd_per_mtok = 15.00
output_usd_per_mtok = 75.00
cache_read_usd_per_mtok = 1.50
cache_write_5m_multiplier = 1.25
cache_write_1h_multiplier = 2.00
source_url = "https://example.test"
source_accessed_at = "2026-04-28"
"#;

    fn test_pricing() -> Arc<PricingFile> {
        Arc::new(PricingFile::parse(TEST_PRICING_TOML).unwrap())
    }

    /// Minimal factors fixture — placeholder shape, all-null values.
    /// Sufficient for tests that just need the AppState wired.
    const TEST_FACTORS_TOML: &str = r#"
schema_version = 1
file_status = "placeholder"
[providers.anthropic]
display_name = "Anthropic"
[providers.anthropic.models."claude-opus-4-7"]
display_name = "Claude Opus 4.7"
[[grid_factors."us-east-1"]]
display_name = "AWS US East"
[defaults]
fallback_pue = 1.15
"#;

    fn test_factors() -> Arc<EnvironmentalFactorsFile> {
        Arc::new(EnvironmentalFactorsFile::parse(TEST_FACTORS_TOML).unwrap())
    }

    /// Throwaway dismissal store backed by a unique tempfile path —
    /// tests don't exercise notice persistence, so the path just has to
    /// be unique-per-call (the load fails-soft on missing files).
    fn test_dismissal_store() -> Arc<crate::notices::DismissalStore> {
        let tmp = std::env::temp_dir().join(format!(
            "tokenscale-test-dismissed-{}.toml",
            uuid_like_suffix()
        ));
        Arc::new(crate::notices::DismissalStore::new(tmp))
    }

    /// Empty cwd resolver — tests don't exercise the resolution path,
    /// so every `resolve()` call falls through to raw. Avoids needing
    /// real git repos in tempdir for the handler-level tests; the
    /// resolver's own unit tests exercise the real shell-out path.
    fn test_resolver() -> Arc<crate::cwd_resolver::CwdResolver> {
        Arc::new(crate::cwd_resolver::CwdResolver::empty())
    }

    fn uuid_like_suffix() -> String {
        // Just a unique-enough suffix for parallel tests; doesn't need
        // to be a real UUID.
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        format!("{}-{}", std::process::id(), n)
    }

    async fn build_test_app() -> axum::Router {
        let database = Database::open_in_memory_for_tests().await.unwrap();
        build_router(AppState::new(database, test_pricing(), test_factors(), "us-east-1".to_owned(), test_dismissal_store(), test_resolver()))
    }

    #[tokio::test]
    async fn health_endpoint_returns_ok() {
        let app = build_test_app().await;
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/health")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["status"], "ok");
        assert_eq!(body["total_events"], 0);
        // v0.1.33 seeds the `codex` source under provider `openai`.
        assert_eq!(body["providers"], serde_json::json!(["anthropic", "openai"]));
        // Pricing block from the test fixture.
        assert_eq!(body["pricing"]["schema_version"], 1);
        assert_eq!(body["pricing"]["file_status"], "production");
        assert_eq!(body["pricing"]["model_count"], 1);
        assert_eq!(body["pricing"]["needs_review"], false);
        // Environmental block from the placeholder test factors fixture.
        assert_eq!(body["environmental"]["schema_version"], 1);
        assert_eq!(body["environmental"]["file_status"], "placeholder");
        assert_eq!(body["environmental"]["model_count"], 1);
        assert_eq!(body["environmental"]["region_count"], 1);
        assert_eq!(body["environmental"]["is_placeholder"], true);
        assert_eq!(body["environmental"]["needs_review"], true);
    }

    #[tokio::test]
    async fn daily_usage_endpoint_with_no_data_returns_empty_rows() {
        let app = build_test_app().await;
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/usage/daily?from=2026-04-20&to=2026-04-22")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["rows"], serde_json::json!([]));
        assert_eq!(body["models"], serde_json::json!([]));
    }

    #[tokio::test]
    async fn daily_usage_rejects_bad_date_format() {
        let app = build_test_app().await;
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/usage/daily?from=yesterday&to=today")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn daily_usage_filters_out_zero_total_models_and_returns_breakdown() {
        // Two models — one with real usage, one whose entire window is 0
        // tokens (the `<synthetic>` case Claude Code emits). The zero-total
        // model should not appear in the response. The real one should
        // come back with a per-token-type breakdown and a non-null
        // billable_total since the test pricing fixture covers it.
        use chrono::{TimeZone, Utc};
        use tokenscale_core::Event;
        use tokenscale_store::insert_events;

        let database = Database::open_in_memory_for_tests().await.unwrap();
        let make_event = |model: &str, request_id: &str, input: u64, output: u64| Event {
            source: "claude_code".to_owned(),
            occurred_at: Utc.with_ymd_and_hms(2026, 4, 21, 12, 0, 0).unwrap(),
            model: model.to_owned(),
            input_tokens: input,
            output_tokens: output,
            cache_read_tokens: 0,
            cache_write_5m_tokens: 0,
            cache_write_1h_tokens: 0,
            request_id: Some(request_id.to_owned()),
            content_hash: None,
            session_id: Some("s".to_owned()),
            project_id: Some("/p".to_owned()),
            workspace_id: None,
            api_key_id: None,
            uuid: None,
            parent_uuid: None,
            git_branch: None,
            raw: None,
            captures: tokenscale_core::EventCaptures::default(),
            usage: tokenscale_core::UsageExtras::default(),
        };
        insert_events(
            &database,
            &[
                make_event("claude-opus-4-7", "r1", 1_000, 100),
                make_event("<synthetic>", "r2", 0, 0),
                make_event("<synthetic>", "r3", 0, 0),
            ],
        )
        .await
        .unwrap();

        let app = build_router(AppState::new(database, test_pricing(), test_factors(), "us-east-1".to_owned(), test_dismissal_store(), test_resolver()));
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/usage/daily?from=2026-04-21&to=2026-04-21")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();

        // Synthetic gone, opus visible.
        assert_eq!(body["models"], serde_json::json!(["claude-opus-4-7"]));
        assert_eq!(body["modelsWithoutPricing"], serde_json::json!([]));
        assert_eq!(
            body["tokenTypes"],
            serde_json::json!([
                "input",
                "output",
                "cache_read",
                "cache_write_5m",
                "cache_write_1h"
            ])
        );

        // Per-token-type breakdown is present.
        let opus = &body["rows"][0]["byModel"]["claude-opus-4-7"];
        assert_eq!(opus["input"], 1_000);
        assert_eq!(opus["output"], 100);
        assert_eq!(opus["cache_read"], 0);
        assert_eq!(opus["cache_write_5m"], 0);
        assert_eq!(opus["cache_write_1h"], 0);
        // Billable total = 1000*1.0 + 100*5.0 = 1500
        assert_eq!(opus["billable_total"], 1_500);
    }

    #[tokio::test]
    async fn daily_usage_models_field_persists_when_project_filter_returns_nothing() {
        // Regression for the bug where clicking "Select none" on Projects
        // collapsed the Models chip list to empty. Models for the chip UI
        // come from the window — independent of the project filter — so
        // even when the project IN-clause matches no rows, the response's
        // `models` field still lists what's in the window.
        use chrono::{TimeZone, Utc};
        use tokenscale_core::Event;
        use tokenscale_store::insert_events;

        let database = Database::open_in_memory_for_tests().await.unwrap();
        insert_events(
            &database,
            &[Event {
                source: "claude_code".to_owned(),
                occurred_at: Utc.with_ymd_and_hms(2026, 4, 21, 12, 0, 0).unwrap(),
                model: "claude-opus-4-7".to_owned(),
                input_tokens: 1_000,
                output_tokens: 0,
                cache_read_tokens: 0,
                cache_write_5m_tokens: 0,
                cache_write_1h_tokens: 0,
                request_id: Some("r1".to_owned()),
                content_hash: None,
                session_id: Some("s".to_owned()),
                project_id: Some("/proj/alpha".to_owned()),
                workspace_id: None,
                api_key_id: None,
                uuid: None,
            parent_uuid: None,
            git_branch: None,
            raw: None,
            captures: tokenscale_core::EventCaptures::default(),
            usage: tokenscale_core::UsageExtras::default(),
            }],
        )
        .await
        .unwrap();

        let app = build_router(AppState::new(database, test_pricing(), test_factors(), "us-east-1".to_owned(), test_dismissal_store(), test_resolver()));
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/usage/daily?from=2026-04-21&to=2026-04-21&project=__none__")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();

        // No matching rows because of the project filter...
        assert_eq!(body["rows"], serde_json::json!([]));
        // ...but the Models chip list still reflects the window.
        assert_eq!(body["models"], serde_json::json!(["claude-opus-4-7"]));
    }

    #[tokio::test]
    async fn subscriptions_create_list_delete_roundtrip() {
        let database = Database::open_in_memory_for_tests().await.unwrap();
        let app = build_router(AppState::new(database, test_pricing(), test_factors(), "us-east-1".to_owned(), test_dismissal_store(), test_resolver()));

        // Empty list initially.
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/subscriptions")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["subscriptions"], serde_json::json!([]));

        // Create one.
        let create_body = serde_json::json!({
            "plan_name": "Claude Max",
            "monthly_usd": 200.0,
            "started_at": "2025-01-01",
            "ended_at": null,
        });
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/subscriptions")
                    .header("content-type", "application/json")
                    .body(Body::from(create_body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);
        let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let created: Value = serde_json::from_slice(&bytes).unwrap();
        let new_id = created["id"].as_i64().unwrap();
        assert_eq!(created["plan_name"], "Claude Max");

        // List has one.
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/subscriptions")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["subscriptions"].as_array().unwrap().len(), 1);

        // Delete it.
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("DELETE")
                    .uri(format!("/api/v1/subscriptions/{new_id}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);

        // Empty again.
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/subscriptions")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["subscriptions"], serde_json::json!([]));
    }

    #[tokio::test]
    async fn subscriptions_update_replaces_fields() {
        let database = Database::open_in_memory_for_tests().await.unwrap();
        let app = build_router(AppState::new(database, test_pricing(), test_factors(), "us-east-1".to_owned(), test_dismissal_store(), test_resolver()));

        // Create.
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/subscriptions")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::json!({
                            "plan_name": "Old", "monthly_usd": 100.0,
                            "started_at": "2025-01-01",
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let created: Value = serde_json::from_slice(&bytes).unwrap();
        let id = created["id"].as_i64().unwrap();

        // Update.
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri(format!("/api/v1/subscriptions/{id}"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::json!({
                            "plan_name": "New", "monthly_usd": 250.0,
                            "started_at": "2025-02-01",
                            "ended_at": "2025-12-31",
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let updated: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(updated["plan_name"], "New");
        assert!((updated["monthly_usd"].as_f64().unwrap() - 250.0).abs() < f64::EPSILON);
        assert_eq!(updated["started_at"], "2025-02-01");
        assert_eq!(updated["ended_at"], "2025-12-31");

        // Update unknown id → 400.
        let response = app
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/api/v1/subscriptions/99999")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::json!({
                            "plan_name": "Z", "monthly_usd": 1.0, "started_at": "2025-01-01",
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn subscriptions_create_rejects_bad_inputs() {
        let database = Database::open_in_memory_for_tests().await.unwrap();
        let app = build_router(AppState::new(database, test_pricing(), test_factors(), "us-east-1".to_owned(), test_dismissal_store(), test_resolver()));

        let bad_cases = [
            // Empty plan name
            serde_json::json!({"plan_name": "", "monthly_usd": 100.0, "started_at": "2025-01-01"}),
            // Negative monthly_usd
            serde_json::json!({"plan_name": "x", "monthly_usd": -1.0, "started_at": "2025-01-01"}),
            // Bad date format
            serde_json::json!({"plan_name": "x", "monthly_usd": 100.0, "started_at": "yesterday"}),
            // ended_at before started_at
            serde_json::json!({
                "plan_name": "x", "monthly_usd": 100.0,
                "started_at": "2025-06-01", "ended_at": "2025-01-01",
            }),
        ];

        for body in bad_cases {
            let response = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri("/api/v1/subscriptions")
                        .header("content-type", "application/json")
                        .body(Body::from(body.to_string()))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(
                response.status(),
                StatusCode::BAD_REQUEST,
                "expected bad request for {body}",
            );
        }
    }

    #[tokio::test]
    async fn projects_endpoint_returns_distinct_projects_with_totals() {
        use chrono::{TimeZone, Utc};
        use tokenscale_core::Event;
        use tokenscale_store::insert_events;

        let database = Database::open_in_memory_for_tests().await.unwrap();
        let make_event = |project: &str, request_id: &str, tokens: u64| Event {
            source: "claude_code".to_owned(),
            occurred_at: Utc.with_ymd_and_hms(2026, 4, 21, 12, 0, 0).unwrap(),
            model: "claude-opus-4-7".to_owned(),
            input_tokens: tokens,
            output_tokens: 0,
            cache_read_tokens: 0,
            cache_write_5m_tokens: 0,
            cache_write_1h_tokens: 0,
            request_id: Some(request_id.to_owned()),
            content_hash: None,
            session_id: Some("s".to_owned()),
            project_id: Some(project.to_owned()),
            workspace_id: None,
            api_key_id: None,
            uuid: None,
            parent_uuid: None,
            git_branch: None,
            raw: None,
            captures: tokenscale_core::EventCaptures::default(),
            usage: tokenscale_core::UsageExtras::default(),
        };
        insert_events(
            &database,
            &[
                make_event("/proj/big", "r1", 1_000),
                make_event("/proj/small", "r2", 10),
            ],
        )
        .await
        .unwrap();

        let app = build_router(AppState::new(database, test_pricing(), test_factors(), "us-east-1".to_owned(), test_dismissal_store(), test_resolver()));
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/projects?from=2026-04-21&to=2026-04-21")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();

        // Sorted by total tokens desc.
        assert_eq!(body["projects"][0]["project_id"], "/proj/big");
        assert_eq!(body["projects"][0]["total_tokens"], 1_000);
        assert_eq!(body["projects"][1]["project_id"], "/proj/small");
    }

    #[tokio::test]
    async fn daily_usage_filters_by_project_query_param() {
        use chrono::{TimeZone, Utc};
        use tokenscale_core::Event;
        use tokenscale_store::insert_events;

        let database = Database::open_in_memory_for_tests().await.unwrap();
        let make_event = |project: &str, request_id: &str, tokens: u64| Event {
            source: "claude_code".to_owned(),
            occurred_at: Utc.with_ymd_and_hms(2026, 4, 21, 12, 0, 0).unwrap(),
            model: "claude-opus-4-7".to_owned(),
            input_tokens: tokens,
            output_tokens: 0,
            cache_read_tokens: 0,
            cache_write_5m_tokens: 0,
            cache_write_1h_tokens: 0,
            request_id: Some(request_id.to_owned()),
            content_hash: None,
            session_id: Some("s".to_owned()),
            project_id: Some(project.to_owned()),
            workspace_id: None,
            api_key_id: None,
            uuid: None,
            parent_uuid: None,
            git_branch: None,
            raw: None,
            captures: tokenscale_core::EventCaptures::default(),
            usage: tokenscale_core::UsageExtras::default(),
        };
        insert_events(
            &database,
            &[
                make_event("/proj/alpha", "r1", 100),
                make_event("/proj/beta", "r2", 200),
            ],
        )
        .await
        .unwrap();

        let app = build_router(AppState::new(database, test_pricing(), test_factors(), "us-east-1".to_owned(), test_dismissal_store(), test_resolver()));

        // Filter to alpha only.
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/usage/daily?from=2026-04-21&to=2026-04-21&project=/proj/alpha")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        let opus = &body["rows"][0]["byModel"]["claude-opus-4-7"];
        assert_eq!(opus["input"], 100);

        // Filter to both via comma-separated list.
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/usage/daily?from=2026-04-21&to=2026-04-21&project=/proj/alpha,/proj/beta")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        let opus = &body["rows"][0]["byModel"]["claude-opus-4-7"];
        assert_eq!(opus["input"], 300);
    }

    #[tokio::test]
    async fn daily_usage_omits_billable_total_for_unpriced_models() {
        // A model present in the data but absent from the pricing file
        // should still appear in the response (its raw counts are
        // meaningful) but with no billable_total. The model's name lands
        // in modelsWithoutPricing so the dashboard can flag it.
        use chrono::{TimeZone, Utc};
        use tokenscale_core::Event;
        use tokenscale_store::insert_events;

        let database = Database::open_in_memory_for_tests().await.unwrap();
        insert_events(
            &database,
            &[Event {
                source: "claude_code".to_owned(),
                occurred_at: Utc.with_ymd_and_hms(2026, 4, 21, 12, 0, 0).unwrap(),
                model: "claude-future-9-9".to_owned(),
                input_tokens: 100,
                output_tokens: 0,
                cache_read_tokens: 0,
                cache_write_5m_tokens: 0,
                cache_write_1h_tokens: 0,
                request_id: Some("r-future".to_owned()),
                content_hash: None,
                session_id: Some("s".to_owned()),
                project_id: Some("/p".to_owned()),
                workspace_id: None,
                api_key_id: None,
                uuid: None,
            parent_uuid: None,
            git_branch: None,
            raw: None,
            captures: tokenscale_core::EventCaptures::default(),
            usage: tokenscale_core::UsageExtras::default(),
            }],
        )
        .await
        .unwrap();

        let app = build_router(AppState::new(database, test_pricing(), test_factors(), "us-east-1".to_owned(), test_dismissal_store(), test_resolver()));
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/usage/daily?from=2026-04-21&to=2026-04-21")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();

        let row = &body["rows"][0]["byModel"]["claude-future-9-9"];
        assert_eq!(row["input"], 100);
        // billable_total is absent rather than null in JSON via skip_serializing_if.
        assert!(row.get("billable_total").is_none());
        assert_eq!(
            body["modelsWithoutPricing"],
            serde_json::json!(["claude-future-9-9"])
        );
    }

    /// Production-shaped factor fixture with non-null Wh and grid values
    /// for one Anthropic model in us-east-1. Used by the impact-flow
    /// integration test below — gives `compute_impact`-equivalent math
    /// in SQL a real numeric anchor to assert against.
    const PROD_FACTORS_TOML: &str = r#"
schema_version = 1
file_status = "production"
file_version = "0.1"
file_published = "2026-04-28"
methodology = "google-comprehensive-aug-2025"
methodology_source = "https://arxiv.org/abs/2508.15734"

[providers.anthropic]
display_name = "Anthropic"

[providers.anthropic.models."claude-sonnet-4-6"]
display_name = "Claude Sonnet 4.6"
valid_from = "2026-01-01"
source_doc = "docs/sources.md#G.1"
wh_per_mtok_input = 0.5
wh_per_mtok_output = 2.0
wh_per_mtok_cache_read = 0.05
wh_per_mtok_cache_write_5m = 0.5
wh_per_mtok_cache_write_1h = 0.5
uncertainty_range_pct = 35
confidence = "secondary"

[[grid_factors."us-east-1"]]
display_name = "AWS US East"
valid_from = "2026-01-01"
co2e_kg_per_kwh = 0.30
water_l_per_kwh = 0.20
pue = 1.15
egrid_subregion = "SRVC"
egrid_subregion_full_name = "SERC Virginia/Carolina"
source_accessed_at = "2026-04-28"

[defaults]
fallback_pue = 1.15
fallback_wue_l_per_kwh = 0.15
"#;

    #[tokio::test]
    async fn daily_endpoint_attaches_impact_block_with_known_math() {
        // Mirrors the impact_query golden test: 1M input + 100K output
        // on Sonnet 4.6 in us-east-1 → energy 0.7 Wh, facility 0.805 Wh,
        // co2e 0.2415 g, water 0.000_161 L. Bucket-level uncertainty
        // tracks the model's 35% band.
        use chrono::{TimeZone, Utc};
        use tokenscale_core::{Event, EnvironmentalFactorsFile};
        use tokenscale_store::{insert_events, sync_environmental_factors};

        let database = Database::open_in_memory_for_tests().await.unwrap();
        let factors = Arc::new(EnvironmentalFactorsFile::parse(PROD_FACTORS_TOML).unwrap());
        sync_environmental_factors(&database, &factors).await.unwrap();
        insert_events(
            &database,
            &[Event {
                source: "claude_code".to_owned(),
                occurred_at: Utc.with_ymd_and_hms(2026, 4, 21, 12, 0, 0).unwrap(),
                model: "claude-sonnet-4-6".to_owned(),
                input_tokens: 1_000_000,
                output_tokens: 100_000,
                cache_read_tokens: 0,
                cache_write_5m_tokens: 0,
                cache_write_1h_tokens: 0,
                request_id: Some("r-impact".to_owned()),
                content_hash: None,
                session_id: None,
                project_id: None,
                workspace_id: None,
                api_key_id: None,
                uuid: None,
            parent_uuid: None,
            git_branch: None,
            raw: None,
            captures: tokenscale_core::EventCaptures::default(),
            usage: tokenscale_core::UsageExtras::default(),
            }],
        )
        .await
        .unwrap();

        let app = build_router(AppState::new(
            database,
            test_pricing(),
            factors,
            "us-east-1".to_owned(),
            test_dismissal_store(),
            test_resolver(),
        ));
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/usage/daily?from=2026-04-21&to=2026-04-21")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();

        assert_eq!(body["configuredRegion"], "us-east-1");
        assert_eq!(body["modelsWithoutFactors"], serde_json::json!([]));

        let cell = &body["rows"][0]["byModel"]["claude-sonnet-4-6"];
        let impact = &cell["impact"];
        let energy = impact["energy_wh"].as_f64().unwrap();
        let facility = impact["facility_wh"].as_f64().unwrap();
        let co2e = impact["co2eG"].as_f64().unwrap();
        let water = impact["waterL"].as_f64().unwrap();
        assert!((energy - 0.7).abs() < 1e-9, "energy_wh={energy}");
        assert!((facility - 0.805).abs() < 1e-9, "facility_wh={facility}");
        assert!((co2e - 0.2415).abs() < 1e-9, "co2e_g={co2e}");
        assert!((water - 0.000_161).abs() < 1e-12, "water_l={water}");
        assert_eq!(impact["maxUncertaintyPct"], 35);
        assert_eq!(impact["eventsMissingEnvFactor"], 0);
        assert_eq!(impact["eventsCount"], 1);
    }

    #[tokio::test]
    async fn daily_endpoint_lists_models_without_factors() {
        // A model present in the data but absent from the factor file
        // should appear in `modelsWithoutFactors`. The cell still gets an
        // impact block — energy is 0 since wh_per_mtok_* are missing.
        use chrono::{TimeZone, Utc};
        use tokenscale_core::{Event, EnvironmentalFactorsFile};
        use tokenscale_store::{insert_events, sync_environmental_factors};

        let database = Database::open_in_memory_for_tests().await.unwrap();
        let factors = Arc::new(EnvironmentalFactorsFile::parse(PROD_FACTORS_TOML).unwrap());
        sync_environmental_factors(&database, &factors).await.unwrap();
        insert_events(
            &database,
            &[Event {
                source: "claude_code".to_owned(),
                occurred_at: Utc.with_ymd_and_hms(2026, 4, 21, 12, 0, 0).unwrap(),
                model: "claude-haiku-99".to_owned(),
                input_tokens: 1_000,
                output_tokens: 0,
                cache_read_tokens: 0,
                cache_write_5m_tokens: 0,
                cache_write_1h_tokens: 0,
                request_id: Some("r-no-factor".to_owned()),
                content_hash: None,
                session_id: None,
                project_id: None,
                workspace_id: None,
                api_key_id: None,
                uuid: None,
            parent_uuid: None,
            git_branch: None,
            raw: None,
            captures: tokenscale_core::EventCaptures::default(),
            usage: tokenscale_core::UsageExtras::default(),
            }],
        )
        .await
        .unwrap();

        let app = build_router(AppState::new(
            database,
            test_pricing(),
            factors,
            "us-east-1".to_owned(),
            test_dismissal_store(),
            test_resolver(),
        ));
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/usage/daily?from=2026-04-21&to=2026-04-21")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();

        assert_eq!(
            body["modelsWithoutFactors"],
            serde_json::json!(["claude-haiku-99"])
        );
        let impact = &body["rows"][0]["byModel"]["claude-haiku-99"]["impact"];
        // D7: unfactored model reports null energy, not 0.
        assert!(impact["energy_wh"].is_null(), "unfactored energy must be null, got {}", impact["energy_wh"]);
        assert!(impact["facility_wh"].is_null());
        assert_eq!(impact["eventsMissingEnvFactor"], 1);
    }

    #[tokio::test]
    async fn health_endpoint_surfaces_phase2_environmental_metadata() {
        let database = Database::open_in_memory_for_tests().await.unwrap();
        let factors = Arc::new(EnvironmentalFactorsFile::parse(PROD_FACTORS_TOML).unwrap());
        let app = build_router(AppState::new(
            database,
            test_pricing(),
            factors,
            "us-east-1".to_owned(),
            test_dismissal_store(),
            test_resolver(),
        ));
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/health")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        let env = &body["environmental"];
        assert_eq!(env["file_version"], "0.1");
        assert_eq!(env["file_published"], "2026-04-28");
        assert_eq!(env["methodology"], "google-comprehensive-aug-2025");
        assert_eq!(env["configured_region"], "us-east-1");
        assert_eq!(env["configured_region_egrid_subregion"], "SRVC");
        assert_eq!(
            env["configured_region_egrid_subregion_full_name"],
            "SERC Virginia/Carolina"
        );
    }

    #[tokio::test]
    async fn billing_csv_preview_then_commit_inserts_charges_and_dismisses_conflicts() {
        // Seed a manual subscription that overlaps with one of the
        // CSV's subscription line items, then walk the user flow:
        // POST /preview → review → POST /commit with the manual sub
        // marked for dismissal. After commit the manual sub should
        // be gone and the charges should be in billing_charges.
        use tokenscale_store::insert_subscription;

        let database = Database::open_in_memory_for_tests().await.unwrap();
        insert_subscription(
            &database,
            "Claude Max (manual entry)",
            200.0,
            "2026-04-01",
            None,
        )
        .await
        .unwrap();
        let app = build_router(AppState::new(
            database.clone(),
            test_pricing(),
            test_factors(),
            "us-east-1".to_owned(),
            test_dismissal_store(),
            test_resolver(),
        ));

        let csv = "\
id,Date,Description,Amount,Currency
in_apr,2026-04-15,Claude Max Subscription,200.00,USD
in_apr_overage,2026-04-22,API usage overage,12.34,USD
";
        let preview_response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/billing/charges/preview")
                    .header("content-type", "application/json")
                    .body(Body::from(serde_json::json!({ "csv": csv }).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(preview_response.status(), StatusCode::OK);
        let bytes = to_bytes(preview_response.into_body(), 1024 * 1024)
            .await
            .unwrap();
        let preview: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(preview["charges"].as_array().unwrap().len(), 2);
        // One conflict: the manual Claude Max subscription overlaps
        // the CSV's subscription line.
        assert_eq!(preview["conflicting_subscriptions"].as_array().unwrap().len(), 1);
        let conflict_id = preview["conflicting_subscriptions"][0]["id"]
            .as_i64()
            .unwrap();
        assert!((preview["total_amount_usd"].as_f64().unwrap() - 212.34).abs() < 1e-9);

        // Commit — pass the previewed charges back unchanged + dismiss
        // the conflicting manual subscription.
        let commit_response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/billing/charges/commit")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::json!({
                            "charges": preview["charges"],
                            "dismiss_subscription_ids": [conflict_id],
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(commit_response.status(), StatusCode::OK);
        let bytes = to_bytes(commit_response.into_body(), 1024 * 1024)
            .await
            .unwrap();
        let commit: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(commit["inserted"], 2);
        assert_eq!(commit["skipped_duplicate"], 0);
        assert_eq!(commit["dismissed_subscriptions"], 1);

        // Verify the charges are queryable.
        let list_response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/billing/charges?from=2026-01-01&to=2026-12-31")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let bytes = to_bytes(list_response.into_body(), 1024 * 1024)
            .await
            .unwrap();
        let listing: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(listing["charges"].as_array().unwrap().len(), 2);

        // And the manual subscription is gone.
        let subs_response = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/subscriptions")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let bytes = to_bytes(subs_response.into_body(), 1024 * 1024)
            .await
            .unwrap();
        let subs: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(subs["subscriptions"], serde_json::json!([]));
    }

    #[tokio::test]
    async fn billing_csv_preview_rejects_malformed_input() {
        let app = build_test_app().await;
        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/billing/charges/preview")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::json!({ "csv": "id,description\nch_a,no date or amount" })
                            .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn recent_sessions_endpoint_with_no_data_returns_empty_rows() {
        let app = build_test_app().await;
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/sessions/recent?limit=10")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["rows"], serde_json::json!([]));
    }

    #[tokio::test]
    async fn recent_sessions_rejects_zero_limit() {
        let app = build_test_app().await;
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/sessions/recent?limit=0")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }
}
