//! Axum HTTP Server, CSP Middleware, Thin Frontend Shell, Admin Manager & Offline DB Browser.
//! Owned by Agent 3 (Interface & Server).

pub mod admin;
pub mod admin_html;
pub mod api_v1;
pub mod browser;
pub mod browser_html;
pub mod coerce;
pub mod command;
pub mod config;
pub mod crons;
pub mod db_manager;
pub mod docs;
pub mod handlers;
pub mod health;
pub mod html;
pub mod migrations;
pub mod network;
pub mod public_portal;
pub mod realtime;
pub mod scram;
pub mod security;
pub mod session;
pub mod storage;
pub mod triggers;

use std::sync::atomic::AtomicUsize;
use std::sync::Arc;
use std::time::Instant;

use axum::extract::{Request, State};
use axum::http::{header, HeaderName, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::Router;
use rand::RngCore;
use sha2::Digest;
use tokio::sync::RwLock;

use crate::ai::CompositeErrorSink;
use crate::contracts::{
    InferenceProvider, StorageProvider, TesseraError, TesseraResult, CSP_HEADER_VALUE,
};
use crate::io::IoEngine;
use crate::query::PlaneAEngine;
use crate::server::db_manager::DbRegistry;
use crate::server::html::DbletTemplateCache;

pub use config::{validate_bind_address, ServerConfig};

/// Shared runtime state wired into the Axum router.
pub struct AppState {
    pub engine: Arc<PlaneAEngine>,
    pub io: Arc<IoEngine>,
    pub db_registry: Arc<DbRegistry>,
    pub inference: RwLock<Option<Arc<dyn InferenceProvider>>>,
    pub error_sink: Arc<CompositeErrorSink>,
    pub config: ServerConfig,
    pub setup_token: RwLock<Option<String>>,
    pub(crate) templates: DbletTemplateCache,
    pub started_at: Instant,
    pub active_pgwire_connections: AtomicUsize,
    pub auth_rate_limiter: public_portal::RateLimiter,
    pub(crate) jwt_secret: [u8; 32],
}

fn init_jwt_secret() -> [u8; 32] {
    if let Ok(raw) = std::env::var("TESSERA_SESSION_SECRET") {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            let mut hasher = sha2::Sha256::new();
            hasher.update(b"tessera-jwt-v1:");
            hasher.update(trimmed.as_bytes());
            return hasher.finalize().into();
        }
    }
    let mut buf = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut buf);
    buf
}

impl AppState {
    /// Creates a new `AppState`. If zero users exist in `_ai_users`, generates and stores a
    /// single-use cryptographic first-boot setup token (zero default passwords — Gate 3.7).
    pub fn new(
        engine: Arc<PlaneAEngine>,
        config: ServerConfig,
        inference: Option<Arc<dyn InferenceProvider>>,
    ) -> Self {
        let primary_path = engine.storage.path().to_path_buf();
        let workspace_root = primary_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from("."));
        Self::with_workspace_root(engine, config, inference, workspace_root)
    }

    pub fn with_workspace_root(
        engine: Arc<PlaneAEngine>,
        config: ServerConfig,
        inference: Option<Arc<dyn InferenceProvider>>,
        workspace_root: std::path::PathBuf,
    ) -> Self {
        Self::with_workspace_root_and_db_key(engine, config, inference, workspace_root, None)
    }

    pub fn with_workspace_root_and_db_key(
        engine: Arc<PlaneAEngine>,
        config: ServerConfig,
        inference: Option<Arc<dyn InferenceProvider>>,
        workspace_root: std::path::PathBuf,
        db_key: Option<String>,
    ) -> Self {
        let initial_token = match engine.rbac.has_any_users() {
            Ok(false) => Some(engine.rbac.generate_setup_token()),
            _ => None,
        };

        let org = engine.settings.get().unwrap_or_default();
        let error_sink = Arc::new(CompositeErrorSink::new(
            Arc::clone(&engine.storage) as Arc<dyn StorageProvider>,
            config.error_sinks.clone(),
            org.admin_alert_email,
            org.error_webhook_url,
        ));
        let io = Arc::new(IoEngine::new(Arc::clone(&engine)));
        let db_registry = Arc::new(
            DbRegistry::with_workspace_root(Arc::clone(&engine), Arc::clone(&io), workspace_root)
                .with_db_key(db_key),
        );

        Self {
            engine,
            io,
            db_registry,
            inference: RwLock::new(inference),
            error_sink,
            config,
            setup_token: RwLock::new(initial_token),
            templates: DbletTemplateCache::new(),
            started_at: Instant::now(),
            active_pgwire_connections: AtomicUsize::new(0),
            auth_rate_limiter: public_portal::RateLimiter::new(10_000),
            jwt_secret: init_jwt_secret(),
        }
    }

    /// Returns the active one-time first-boot setup token if root Admin has not yet been claimed.
    pub fn current_setup_token(&self) -> Option<String> {
        self.setup_token
            .try_read()
            .ok()
            .and_then(|g| g.clone())
            .or_else(|| self.engine.rbac.current_setup_token())
    }
}

/// Mandatory CSP middleware enforcing Gate 3.6 on every `text/html` response:
/// `Content-Security-Policy: default-src 'self'; script-src 'self'; object-src 'none';`.
async fn csp_middleware(req: Request, next: Next) -> Response {
    let mut res = next.run(req).await;
    let is_html = res
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|ct| ct.to_ascii_lowercase().contains("text/html"))
        .unwrap_or(false);

    if is_html && !res.headers().contains_key(header::CONTENT_SECURITY_POLICY) {
        res.headers_mut().insert(
            HeaderName::from_static("content-security-policy"),
            HeaderValue::from_static(CSP_HEADER_VALUE),
        );
    }
    res.headers_mut().insert(
        HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    );
    res
}

/// Defense-in-depth CSRF guard on state-changing requests (excluding `/api/v1/*` machine API routes).
/// Rejects `Sec-Fetch-Site: cross-site` and mismatched `Origin` vs `Host` headers with `403 Forbidden`.
async fn csrf_guard_middleware(req: Request, next: Next) -> Response {
    let method = req.method().clone();
    let is_state_changing = matches!(
        method,
        axum::http::Method::POST
            | axum::http::Method::PUT
            | axum::http::Method::PATCH
            | axum::http::Method::DELETE
    );
    let path = req.uri().path();
    if is_state_changing && !path.starts_with("/api/v1/") {
        let headers = req.headers();
        if let Some(sfs) = headers.get("sec-fetch-site").and_then(|v| v.to_str().ok()) {
            if sfs.trim().eq_ignore_ascii_case("cross-site") {
                return (
                    axum::http::StatusCode::FORBIDDEN,
                    "Cross-site request blocked by CSRF policy (Sec-Fetch-Site)",
                )
                    .into_response();
            }
        }
        if let Some(origin_raw) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
            let origin_ok = reqwest::Url::parse(origin_raw.trim())
                .ok()
                .and_then(|u| {
                    let oh = u.host_str()?.to_string();
                    let origin_authority = match u.port() {
                        Some(p) => format!("{oh}:{p}"),
                        None => oh,
                    };
                    let host_hdr = headers
                        .get(header::HOST)
                        .and_then(|v| v.to_str().ok())?
                        .trim();
                    Some(origin_authority.eq_ignore_ascii_case(host_hdr))
                })
                .unwrap_or(false);
            if !origin_ok {
                return (
                    axum::http::StatusCode::FORBIDDEN,
                    "Cross-origin request blocked by CSRF policy (Origin mismatch)",
                )
                    .into_response();
            }
        }
    }
    next.run(req).await
}

fn apply_cors_headers(headers: &mut axum::http::HeaderMap, allow_origin: HeaderValue) {
    headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, allow_origin);
    headers.insert(header::VARY, HeaderValue::from_static("Origin"));
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, POST, PUT, PATCH, DELETE, OPTIONS"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static(
            "Authorization, Content-Type, Prefer, Last-Event-ID, X-API-Key, X-Object-Path, X-Tessera-Signature, X-Tessera-Timestamp",
        ),
    );
    headers.insert(
        header::ACCESS_CONTROL_EXPOSE_HEADERS,
        HeaderValue::from_static("X-Total-Count, Content-Range, ETag, Location"),
    );
    headers.insert(
        header::ACCESS_CONTROL_MAX_AGE,
        HeaderValue::from_static("3600"),
    );
}

/// Configurable fail-closed CORS middleware for `/api/v1/*`, `/storage/v1/*`, and `/public/*`.
async fn cors_middleware(State(state): State<Arc<AppState>>, req: Request, next: Next) -> Response {
    let path = req.uri().path();
    let is_cors_path = path.starts_with("/api/v1/")
        || path.starts_with("/storage/v1/")
        || path == "/public"
        || path.starts_with("/public/");
    if !is_cors_path {
        return next.run(req).await;
    }

    let Some(origin) = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
    else {
        return next.run(req).await;
    };

    let db_param = req.uri().query().and_then(|q| {
        q.split('&').find_map(|pair| {
            let (k, v) = pair.split_once('=')?;
            if k == "db" && !v.trim().is_empty() {
                Some(v.trim())
            } else {
                None
            }
        })
    });
    let active_engine = db_param
        .and_then(|d| state.db_registry.resolve(Some(d)).ok().map(|(_, e, _)| e))
        .unwrap_or_else(|| Arc::clone(&state.engine));
    let net_rules = active_engine
        .settings
        .get_network_rules()
        .unwrap_or_default();

    let origin_norm = origin.trim_end_matches('/');
    let mut matched_exact = false;
    let mut matched_wildcard = false;
    for allowed in state
        .config
        .cors_origins
        .iter()
        .chain(net_rules.allowed_cors_origins.iter())
    {
        let a = allowed.trim().trim_end_matches('/');
        if a.is_empty() {
            continue;
        }
        if a == "*" {
            matched_wildcard = true;
            continue;
        }
        if a.eq_ignore_ascii_case(origin_norm) {
            matched_exact = true;
            break;
        }
    }

    let allow_origin = if matched_exact {
        match HeaderValue::from_str(&origin) {
            Ok(v) => v,
            Err(_) => return next.run(req).await,
        }
    } else if matched_wildcard {
        HeaderValue::from_static("*")
    } else {
        // Origin is NOT in the allowlist: fail-closed (do not emit Access-Control-Allow-Origin).
        return next.run(req).await;
    };

    if req.method() == Method::OPTIONS {
        let mut res = (StatusCode::NO_CONTENT, ()).into_response();
        apply_cors_headers(res.headers_mut(), allow_origin);
        return res;
    }

    let mut res = next.run(req).await;
    apply_cors_headers(res.headers_mut(), allow_origin);
    res
}

/// Constructs the complete Axum router for Tessera (Thin Shell, DBlets, Mutations, Admin,
/// Offline DB Browser, and opt-in MCP).
pub fn build_router(state: Arc<AppState>) -> Router {
    Router::new()
        // Static & dynamic Theme Contract v1 assets
        .route("/assets/htmx.js", get(handlers::asset_htmx_js))
        .route("/assets/tessera.css", get(handlers::asset_tessera_css))
        .route("/assets/theme.css", get(handlers::asset_theme_css))
        // Auth & Blank-Slate Thin Frontend Shell
        .route("/", get(handlers::index))
        .route("/app", get(handlers::app_workspace))
        .route(
            "/login",
            get(handlers::login_get).post(handlers::login_post),
        )
        .route("/logout", post(handlers::logout_post))
        // Wave 1: Public Front Page (`/public`), Instant Public Forms & Reports (`/public/{slug}`) + Per-DB OAuth/SSO
        .route("/public", get(public_portal::public_home_get))
        .route("/public/{slug}", get(public_portal::public_view_get))
        .route(
            "/public/{slug}/submit",
            post(public_portal::public_form_submit),
        )
        .route("/auth/oauth/start", get(public_portal::oauth_start))
        .route("/auth/oauth/callback", get(public_portal::oauth_callback))
        // Decoupled On-Disk User Guide (`/help`, zero binary bloat)
        .route("/help", get(docs::help_index))
        .route("/help/{slug}", get(docs::help_chapter))
        // Fast-path DBlet hydration (<5ms) & Prompt compiler
        .route("/view/{slug}", get(handlers::view_dblet))
        .route("/view/{slug}/pin", post(handlers::pin_dblet_self))
        .route("/view/{slug}/personal", post(handlers::save_personal_view))
        .route(
            "/view/{slug}/personal/reset",
            post(handlers::reset_personal_view),
        )
        .route("/prompt", post(handlers::compile_prompt))
        .route(
            "/voice/transcribe",
            post(handlers::voice_transcribe)
                .layer(axum::extract::DefaultBodyLimit::max(4 * 1024 * 1024)),
        )
        // Fast-path ACID mutations (zero LLM calls on happy path)
        .route("/mutate/{table}", post(handlers::mutate_table))
        // First-boot Admin claim & Admin Manager
        .route(
            "/_admin/setup",
            get(admin::setup_get).post(admin::setup_post),
        )
        .route("/_admin", get(admin::admin_dashboard))
        .route("/_admin/command", post(command::admin_command_post))
        .route("/_admin/inference", post(admin::admin_save_inference))
        .route(
            "/_admin/inference/health",
            post(admin::admin_inference_health),
        )
        .route("/_admin/schema", post(admin::admin_apply_schema))
        .route(
            "/_admin/schema/template",
            post(admin::admin_import_schema_template),
        )
        .route("/_admin/schema/draft", post(admin::admin_draft_schema))
        .route("/_admin/schema/lock", post(admin::admin_lock_schema))
        .route("/_admin/roles", post(admin::admin_save_role))
        .route("/_admin/users", post(admin::admin_create_user))
        .route("/_admin/policies", post(admin::admin_save_policy))
        .route("/_admin/settings", post(admin::admin_save_settings))
        .route(
            "/_admin/public",
            post(public_portal::admin_save_public_view),
        )
        .route(
            "/_admin/public/{slug}/delete",
            post(public_portal::admin_delete_public_view),
        )
        .route(
            "/_admin/public-home",
            post(public_portal::admin_save_public_home),
        )
        .route(
            "/_admin/public-home/enhance",
            post(public_portal::admin_enhance_public_home),
        )
        .route(
            "/_admin/public-home/reset-ai",
            post(public_portal::admin_reset_public_home_ai),
        )
        .route("/_admin/plugins", post(public_portal::admin_save_plugins))
        // Wave 2: Prompt-Driven Cron Engine (`_ai_crons`)
        .route("/_admin/crons/compile", post(crons::admin_compile_cron))
        .route("/_admin/crons", post(crons::admin_save_cron))
        .route("/_admin/crons/{id}/run", post(crons::admin_run_cron_now))
        .route("/_admin/crons/{id}/toggle", post(crons::admin_toggle_cron))
        .route("/_admin/crons/{id}/delete", post(crons::admin_delete_cron))
        // Wave 3: Per-User UI Policy + Admin Table Merge / CTAS
        .route(
            "/_admin/user-ui-policy",
            post(admin::admin_save_user_ui_policy),
        )
        .route("/_admin/browser/ctas", post(browser::browser_ctas_post))
        .route(
            "/_admin/browser/ctas/draft",
            post(browser::browser_ctas_draft_post),
        )
        // 100% Deterministic Offline Admin DB Browser (Plane A only, multi-DB aware)
        .route("/_admin/browser", get(browser::browser_home))
        .route(
            "/_admin/browser/databases",
            post(browser::browser_create_db_post),
        )
        .route(
            "/_admin/browser/table/{name}",
            get(browser::browser_table_get),
        )
        .route(
            "/_admin/browser/table/{name}/row",
            post(browser::browser_table_row_post),
        )
        .route(
            "/_admin/browser/table/{name}/column",
            post(browser::browser_table_add_column_post),
        )
        .route(
            "/_admin/browser/table/{name}/column/alter",
            post(browser::browser_table_alter_column_post),
        )
        .route(
            "/_admin/browser/table/{name}/drop",
            post(browser::browser_table_drop_post),
        )
        .route(
            "/_admin/browser/sql",
            get(browser::browser_sql_get).post(browser::browser_sql_post),
        )
        .route("/_admin/browser/dblets", get(browser::browser_dblets_get))
        .route(
            "/_admin/browser/dblets/{id}/pin",
            post(browser::browser_dblet_pin_post),
        )
        .route(
            "/_admin/browser/policies",
            get(browser::browser_policies_get),
        )
        .route("/_admin/browser/audit", get(browser::browser_audit_get))
        .route(
            "/_admin/browser/import",
            post(browser::browser_import_any_post)
                .layer(axum::extract::DefaultBodyLimit::max(16 * 1024 * 1024)),
        )
        .route(
            "/_admin/browser/import-sql",
            post(browser::browser_import_sql_post)
                .layer(axum::extract::DefaultBodyLimit::max(16 * 1024 * 1024)),
        )
        .route(
            "/_admin/browser/import-xlsx",
            post(browser::browser_import_xlsx_post)
                .layer(axum::extract::DefaultBodyLimit::max(32 * 1024 * 1024)),
        )
        .route(
            "/_admin/browser/table/{name}/report",
            post(browser::browser_table_report_post),
        )
        .route(
            "/_admin/browser/import/{table}",
            post(browser::browser_import_post)
                .layer(axum::extract::DefaultBodyLimit::max(16 * 1024 * 1024)),
        )
        .route(
            "/_admin/browser/export/{table}",
            get(browser::browser_export_table),
        )
        .route(
            "/_admin/browser/export-full",
            get(browser::browser_export_full),
        )
        // Wave 4 + ITEM-02: PostgREST-Grade External REST/JSON API (`/api/v1/*`) + Atomic Batch + Webhooks
        .route("/api/v1/auth/login", post(api_v1::api_auth_login))
        .route("/api/v1/auth/me", get(api_v1::api_auth_me))
        .route(
            "/api/v1/data/{table}",
            get(api_v1::api_data_list)
                .post(api_v1::api_data_insert)
                .patch(api_v1::api_data_patch_filtered)
                .delete(api_v1::api_data_delete_filtered)
                .layer(axum::extract::DefaultBodyLimit::max(4 * 1024 * 1024)),
        )
        .route(
            "/api/v1/data/{table}/{pk}",
            put(api_v1::api_data_update)
                .patch(api_v1::api_data_update)
                .delete(api_v1::api_data_delete),
        )
        .route(
            "/api/v1/batch",
            post(api_v1::api_batch).layer(axum::extract::DefaultBodyLimit::max(4 * 1024 * 1024)),
        )
        // ITEM-04: Native Plane A Realtime SSE Change Streams
        .route("/api/v1/realtime/token", post(realtime::api_realtime_token))
        .route("/api/v1/realtime", get(realtime::api_realtime_multi))
        .route(
            "/api/v1/realtime/{table}",
            get(realtime::api_realtime_table),
        )
        .route("/api/v1/dblets/{slug}", get(api_v1::api_dblet_json))
        .route("/api/v1/compile", post(api_v1::api_compile))
        .route("/api/v1/ask", post(api_v1::api_ask))
        .route(
            "/api/v1/webhooks/{trigger_id}",
            post(api_v1::api_webhook_receive),
        )
        // Admin API Key, Webhook & Network CIDR management
        .route("/_admin/api-keys", post(api_v1::admin_create_api_key))
        .route(
            "/_admin/api-keys/{id}/delete",
            post(api_v1::admin_delete_api_key),
        )
        .route("/_admin/webhooks", post(api_v1::admin_create_webhook))
        .route(
            "/_admin/webhooks/{id}/delete",
            post(api_v1::admin_delete_webhook),
        )
        .route(
            "/_admin/network-rules",
            post(api_v1::admin_save_network_rules),
        )
        .route(
            "/_admin/db-users",
            get(scram::admin_db_users_get).post(scram::admin_create_db_user),
        )
        .route(
            "/_admin/db-users/{id}/delete",
            post(scram::admin_delete_db_user),
        )
        // ITEM-05: Deterministic Reactive Database Triggers (`_ai_triggers`)
        .route(
            "/_admin/triggers",
            get(triggers::admin_triggers_get).post(triggers::admin_create_trigger),
        )
        .route(
            "/_admin/triggers/{id}/toggle",
            post(triggers::admin_toggle_trigger),
        )
        .route(
            "/_admin/triggers/{id}/delete",
            post(triggers::admin_delete_trigger),
        )
        .route(
            "/_admin/triggers/{id}/test",
            post(triggers::admin_test_trigger),
        )
        // ITEM-06: Safe Schema Evolution, Virtual Views & Versioned Migrations Ledger
        .route("/_admin/migrations", get(migrations::admin_migrations_get))
        .route(
            "/_admin/migrations/preview",
            post(migrations::admin_migrations_preview),
        )
        .route(
            "/_admin/migrations/apply",
            post(migrations::admin_migrations_apply),
        )
        // ITEM-07: Column-Level Security Masking & Pure-Rust Encrypted Vault (`_ai_vault`)
        .route("/_admin/security", get(security::admin_security_get))
        .route(
            "/_admin/column-policies",
            get(security::admin_security_get).post(security::admin_upsert_column_policy),
        )
        .route(
            "/_admin/column-policies/{id}/delete",
            post(security::admin_delete_column_policy),
        )
        .route(
            "/_admin/vault",
            get(security::admin_security_get).post(security::admin_put_vault_secret),
        )
        .route(
            "/_admin/vault/{name}/delete",
            post(security::admin_delete_vault_secret),
        )
        // ITEM-08: Per-DB Object & File Storage Buckets (`_ai_buckets`, `_ai_objects`, `_ai_blob_chunks`)
        .route(
            "/_admin/storage",
            get(storage::admin_storage_get).post(storage::admin_storage_upsert_bucket),
        )
        .route(
            "/_admin/storage/buckets",
            get(storage::admin_storage_get).post(storage::admin_storage_upsert_bucket),
        )
        .route(
            "/_admin/storage/buckets/{name}/toggle",
            post(storage::admin_storage_toggle_bucket),
        )
        .route(
            "/_admin/storage/buckets/{name}/delete",
            post(storage::admin_storage_delete_bucket),
        )
        .route("/api/v1/storage/{bucket}", get(storage::api_storage_list))
        .route(
            "/api/v1/storage/{bucket}/list",
            get(storage::api_storage_list),
        )
        .route(
            "/api/v1/storage/{bucket}/upload",
            post(storage::api_storage_upload_named).layer(axum::extract::DefaultBodyLimit::max(
                storage::MAX_STORAGE_HTTP_BODY_BYTES,
            )),
        )
        .route(
            "/api/v1/storage/{bucket}/sign",
            post(storage::api_storage_sign_body),
        )
        .route(
            "/api/v1/storage/{bucket}/sign/{*path}",
            post(storage::api_storage_sign_path),
        )
        .route(
            "/api/v1/storage/{bucket}/object/{*path}",
            get(storage::api_storage_download).delete(storage::api_storage_delete),
        )
        .route(
            "/api/v1/storage/{bucket}/{*path}",
            get(storage::api_storage_download)
                .post(storage::api_storage_upload_path)
                .delete(storage::api_storage_delete)
                .layer(axum::extract::DefaultBodyLimit::max(
                    storage::MAX_STORAGE_HTTP_BODY_BYTES,
                )),
        )
        .route(
            "/storage/v1/signed/{bucket}/{*path}",
            get(storage::public_storage_signed_download),
        )
        .route(
            "/storage/v1/public/{bucket}/{*path}",
            get(storage::public_storage_download),
        )
        // ITEM-09: Liveness/Readiness probes + Admin Health/VACUUM/Rotating Backups
        .route("/healthz", get(health::healthz))
        .route("/readyz", get(health::readyz))
        .route("/_admin/health", get(health::admin_health_get))
        .route("/_admin/health/vacuum", post(health::admin_vacuum_post))
        .route("/_admin/health/backup", post(health::admin_backup_now_post))
        .route(
            "/_admin/health/backup-schedule",
            post(health::admin_save_backup_schedule_post),
        )
        .route(
            "/_admin/service/{action}",
            post(health::admin_service_action_post),
        )
        // Opt-in MCP JSON-RPC bridge
        .route("/_mcp", post(handlers::mcp_rpc))
        .layer(middleware::from_fn(csrf_guard_middleware))
        .layer(middleware::from_fn(csp_middleware))
        .layer(middleware::from_fn_with_state(
            Arc::clone(&state),
            cors_middleware,
        ))
        .with_state(state)
}

/// Starts the embedded Axum server (and/or dedicated `--db-port` PostgreSQL Wire Protocol
/// listener in `--headless` or hybrid mode) with Gate 5.2 & Rule 10 security guardrails,
/// background Plane A cron scheduling, and cross-platform graceful shutdown.
pub async fn serve(state: Arc<AppState>) -> TesseraResult<()> {
    // 1. Optional dedicated `--db-port` (`pgwire`) listener with Rule 10 TLS + CIDR guardrails.
    let effective_db_port = state
        .config
        .db_port
        .or_else(|| state.config.headless.then_some(5433));

    let pgwire_handle = if let Some(db_port) = effective_db_port {
        let db_ip = network::validate_db_network_security(
            &state.config.db_bind,
            state.config.tls_cert.as_deref(),
            state.config.tls_key.as_deref(),
            state.config.unsafe_no_tls,
        )?;
        let allowlist = network::IpAllowlist::parse_list(&state.config.db_allow_ips)?;
        let (pg_addr, handle) =
            network::bind_pgwire_listener(Arc::clone(&state), db_ip, db_port, allowlist).await?;
        println!("Tessera DB wire listener (pgwire) on tcp://{pg_addr}");
        if !state.config.db_allow_ips.is_empty() {
            println!(
                "  DB CIDR Allowlist: {}",
                state.config.db_allow_ips.join(", ")
            );
        }
        Some(handle)
    } else {
        None
    };

    // Spawn per-DB background reactive trigger worker (`_ai_triggers`, 0 LLM tokens)
    let trigger_handle = triggers::spawn_trigger_worker(
        Arc::clone(&state.engine),
        triggers::TriggerWorkerConfig::default(),
    );

    // 2. Pure Headless DB-Only Mode (`--headless`): HTTP UI & Plane B completely disabled.
    if state.config.headless {
        println!("  Mode: --headless (pure Plane A database daemon; HTTP UI & Plane B disabled)");
        shutdown_signal().await;
        trigger_handle.abort();
        if let Some(h) = pgwire_handle {
            h.abort();
        }
        state.db_registry.flush_all()?;
        return Ok(());
    }

    let addr = validate_bind_address(&state.config)?;
    let listener = tokio::net::TcpListener::bind(addr).await.map_err(|e| {
        TesseraError::Internal(format!("Failed to bind TCP listener on {addr}: {e}"))
    })?;
    let local_addr = listener.local_addr().unwrap_or(addr);

    println!("Tessera server listening on http://{local_addr}");
    if state.config.debug {
        println!("  Mode: --debug (diagnostic drawer enabled)");
    }
    if state.config.enable_mcp {
        println!("  MCP Bridge: enabled at http://{local_addr}/_mcp");
    }
    if let Some(token) = state.current_setup_token() {
        println!();
        println!("FIRST-BOOT ADMIN SETUP (one-time cryptographic token):");
        println!("  http://{local_addr}/_admin/setup?token={token}");
        println!();
    }

    // Spawn background 60-second Plane A cron scheduler (0 LLM tokens per run)
    crons::spawn_cron_scheduler(Arc::clone(&state));

    let app = build_router(Arc::clone(&state));
    let serve_result = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await;

    trigger_handle.abort();
    if let Some(h) = pgwire_handle {
        h.abort();
    }

    // Gate 2.4: Always flush Plane A WALs cleanly across all mounted DBs before exit.
    state.db_registry.flush_all()?;

    serve_result.map_err(|e| TesseraError::Internal(format!("HTTP server error: {e}")))
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {
            tracing::info!("Received Ctrl+C; flushing Tessera storage engine...");
        }
        _ = terminate => {
            tracing::info!("Received SIGTERM; flushing Tessera storage engine...");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, HashMap};

    use axum::body::Body;
    use axum::http::Request;
    use chrono::Utc;
    use tower::ServiceExt;

    use crate::contracts::{
        Dblet, DbletOutputFormat, DiagnosticBundle, QueryResult, SanitizedErrorResponse,
        SessionClaims,
    };
    use crate::server::html::{render_sanitized_error_html, DbletTemplateCache};

    #[test]
    fn debug_mode_refuses_non_loopback_without_unsafe_override() {
        let cfg = ServerConfig {
            host: "0.0.0.0".to_string(),
            port: 8080,
            debug: true,
            unsafe_remote_debug: false,
            ..Default::default()
        };
        let err = validate_bind_address(&cfg).expect_err("0.0.0.0 must be rejected in --debug");
        assert!(matches!(err, TesseraError::Forbidden(_)));

        let ipv6_any = ServerConfig {
            host: "::".to_string(),
            port: 8080,
            debug: true,
            unsafe_remote_debug: false,
            ..Default::default()
        };
        assert!(matches!(
            validate_bind_address(&ipv6_any),
            Err(TesseraError::Forbidden(_))
        ));

        let lan = ServerConfig {
            host: "192.168.1.50".to_string(),
            port: 8080,
            debug: true,
            unsafe_remote_debug: false,
            ..Default::default()
        };
        assert!(matches!(
            validate_bind_address(&lan),
            Err(TesseraError::Forbidden(_))
        ));
    }

    #[test]
    fn debug_mode_allows_loopback_and_explicit_unsafe_override() {
        for host in ["127.0.0.1", "localhost", "::1"] {
            let cfg = ServerConfig {
                host: host.to_string(),
                port: 8080,
                debug: true,
                unsafe_remote_debug: false,
                ..Default::default()
            };
            assert!(
                validate_bind_address(&cfg).is_ok(),
                "loopback host '{host}' should be allowed in --debug"
            );
        }

        let overridden = ServerConfig {
            host: "0.0.0.0".to_string(),
            port: 8080,
            debug: true,
            unsafe_remote_debug: true,
            ..Default::default()
        };
        assert!(validate_bind_address(&overridden).is_ok());

        let prod_any = ServerConfig {
            host: "0.0.0.0".to_string(),
            port: 8080,
            debug: false,
            unsafe_remote_debug: false,
            ..Default::default()
        };
        assert!(validate_bind_address(&prod_any).is_ok());
    }

    #[test]
    fn minijinja_dblet_renderer_escapes_xss_payloads() {
        let cache = DbletTemplateCache::new();
        let dblet = Dblet {
            id: "dbl-1".into(),
            slug: "invoices".into(),
            role_id: "finance".into(),
            prompt_text: "Invoices".into(),
            bound_sql: "SELECT vendor FROM invoices".into(),
            html_template:
                "<table>{% for row in rows %}<tr><td>{{ row.vendor }}</td></tr>{% endfor %}</table>"
                    .into(),
            output_format: DbletOutputFormat::Html,
            is_pinned: true,
            hit_count: 0,
            schema_version: 1,
        };
        let mut row = BTreeMap::new();
        row.insert(
            "vendor".to_string(),
            serde_json::Value::String("<script>alert('xss')</script>".to_string()),
        );
        let result = QueryResult {
            columns: vec!["vendor".into()],
            rows: vec![row],
            total_rows: 1,
        };
        let claims = SessionClaims {
            user_id: "u1".into(),
            email: "fin@acme.test".into(),
            role_id: "finance".into(),
            is_admin: false,
            custom: HashMap::new(),
        };

        let html = cache.render_dblet(&dblet, &result, &claims).unwrap();
        assert!(
            !html.contains("<script>"),
            "Raw <script> tag leaked into rendered DBlet HTML: {html}"
        );
        assert!(html.contains("&lt;script&gt;"));
    }

    #[test]
    fn error_banner_hides_diagnostics_unless_debug_enabled() {
        let bundle = DiagnosticBundle {
            trace_id: "TSR-ABCD12".into(),
            user_id: Some("u1".into()),
            role_id: Some("finance".into()),
            error_code: "ERR_CHECK_VIOLATION".into(),
            raw_error: "CHECK (amount > 0) failed on secret_table".into(),
            failing_sql: Some("INSERT INTO secret_table VALUES (-5)".into()),
            rewritten_plan: Some("Filter: owner_id = 'u1'".into()),
            table_ddl: Some("CREATE TABLE secret_table (amount REAL)".into()),
            created_at: Utc::now(),
        };
        let resp = SanitizedErrorResponse {
            trace_id: "TSR-ABCD12".into(),
            error_code: "ERR_CHECK_VIOLATION".into(),
            title: "Invalid value".into(),
            explanation: "Amount must be greater than zero.".into(),
            suggested_fix: None,
            diagnostic: Some(bundle),
        };

        let prod_html = render_sanitized_error_html(&resp, false);
        assert!(prod_html.contains("Ref: TSR-ABCD12"));
        assert!(!prod_html.contains("<details>"));
        assert!(!prod_html.contains("secret_table"));

        let dbg_html = render_sanitized_error_html(&resp, true);
        assert!(dbg_html.contains("<details>"));
        assert!(dbg_html.contains("secret_table"));
    }

    #[tokio::test]
    async fn html_responses_carry_strict_csp_header() {
        let dir = tempfile::tempdir().unwrap();
        let engine = Arc::new(PlaneAEngine::open(dir.path().join("csp.tsr")).unwrap());
        let state = Arc::new(AppState::new(engine, ServerConfig::default(), None));
        let app = build_router(state);

        let response = app
            .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
            .await
            .unwrap();

        assert_eq!(response.status(), axum::http::StatusCode::OK);
        let csp = response
            .headers()
            .get("content-security-policy")
            .and_then(|v| v.to_str().ok())
            .expect("Every HTML response must carry a Content-Security-Policy header");
        assert_eq!(csp, CSP_HEADER_VALUE);
    }
}
