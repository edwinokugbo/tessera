//! First-Boot Admin Claim (`/_admin/setup`) and Admin Manager (`/_admin/*`) handlers.

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::Json;
use axum_extra::extract::CookieJar;
use serde::Deserialize;

use crate::ai::HttpInferenceProvider;
use crate::contracts::{
    InferenceConfig, InferenceProvider, PolicyOp, RbacGuard, RlsPolicy, Role, SessionClaims,
};
use crate::schema::PackLoader;
use crate::server::admin_html::{render_admin_dashboard_ex, AdminDashboardExtras};
use crate::server::api_v1::{resolve_client_ip, PeerIp};
use crate::server::coerce::error_status_code;
use crate::server::handlers::require_admin;
use crate::server::html::{render_document, render_setup_page};
use crate::server::session::{
    build_session_cookie_with_secure, constant_time_token_eq, is_https_request,
};
use crate::server::AppState;
use crate::settings::find_theme_preset;

fn parse_form_multi(body: &[u8]) -> HashMap<String, Vec<String>> {
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    let Ok(text) = std::str::from_utf8(body) else {
        return map;
    };
    for pair in text.split('&') {
        if pair.is_empty() {
            continue;
        }
        let mut parts = pair.splitn(2, '=');
        let raw_k = parts.next().unwrap_or("");
        let raw_v = parts.next().unwrap_or("");
        if let (Ok(k), Ok(v)) = (
            urlencoding::decode(&raw_k.replace('+', " ")),
            urlencoding::decode(&raw_v.replace('+', " ")),
        ) {
            map.entry(k.into_owned()).or_default().push(v.into_owned());
        }
    }
    map
}

fn parse_form_map(body: &[u8]) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Ok(text) = std::str::from_utf8(body) else {
        return map;
    };
    for pair in text.split('&') {
        if pair.is_empty() {
            continue;
        }
        let mut parts = pair.splitn(2, '=');
        let raw_k = parts.next().unwrap_or("");
        let raw_v = parts.next().unwrap_or("");
        if let (Ok(k), Ok(v)) = (
            urlencoding::decode(&raw_k.replace('+', " ")),
            urlencoding::decode(&raw_v.replace('+', " ")),
        ) {
            map.insert(k.into_owned(), v.into_owned());
        }
    }
    map
}

fn is_json_body(headers: &HeaderMap, body: &[u8]) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|ct| ct.to_ascii_lowercase().contains("application/json"))
        .unwrap_or(false)
        || body
            .iter()
            .copied()
            .find(|b| !b.is_ascii_whitespace())
            .map(|b| b == b'{')
            .unwrap_or(false)
}

fn parse_bool_field(map: &HashMap<String, String>, key: &str) -> bool {
    map.get(key)
        .map(|v| {
            matches!(
                v.trim().to_ascii_lowercase().as_str(),
                "true" | "1" | "on" | "yes"
            )
        })
        .unwrap_or(false)
}

pub(crate) fn render_admin_page(
    state: &AppState,
    status: StatusCode,
    flash: Option<&str>,
    error: Option<&str>,
) -> Response {
    render_admin_page_with_draft(state, status, None, flash, error, "setup", None)
}

pub(crate) fn render_admin_page_tab(
    state: &AppState,
    status: StatusCode,
    tab: &str,
    flash: Option<&str>,
    error: Option<&str>,
    secret_banner: Option<(&str, &str)>,
) -> Response {
    render_admin_page_with_draft(state, status, None, flash, error, tab, secret_banner)
}

fn render_admin_page_with_draft(
    state: &AppState,
    status: StatusCode,
    drafted_ddl: Option<&str>,
    flash: Option<&str>,
    error: Option<&str>,
    active_tab: &str,
    secret_banner: Option<(&str, &str)>,
) -> Response {
    let org = state.engine.settings.get().unwrap_or_default();
    let appearance = state.engine.settings.get_appearance().unwrap_or_default();
    let schema = state.engine.schema.get_schema().unwrap_or_default();
    let roles = state.engine.rbac.list_roles().unwrap_or_default();
    let users = state.engine.rbac.list_users().unwrap_or_default();
    let policies = state.engine.rbac.get_rls_policies(None).unwrap_or_default();
    let templates = PackLoader::list_schema_templates();
    let extras = AdminDashboardExtras {
        dblets: state.engine.list_all_dblets().unwrap_or_default(),
        public_home: state.engine.settings.get_public_home().unwrap_or_default(),
        public_views: state
            .engine
            .settings
            .list_public_views()
            .unwrap_or_default(),
        plugins: state.engine.settings.get_web_plugins().unwrap_or_default(),
        crons: state.engine.settings.list_cron_jobs().unwrap_or_default(),
        user_ui_policy: state
            .engine
            .settings
            .get_user_ui_policy()
            .unwrap_or_default(),
        api_keys: state.engine.settings.list_api_keys().unwrap_or_default(),
        webhooks: state
            .engine
            .settings
            .list_webhook_triggers()
            .unwrap_or_default(),
        network_rules: state
            .engine
            .settings
            .get_network_rules()
            .unwrap_or_default(),
    };
    (
        status,
        Html(render_admin_dashboard_ex(
            &org,
            &appearance,
            &schema,
            &roles,
            &users,
            &policies,
            &templates,
            &extras,
            drafted_ddl,
            flash,
            error,
            active_tab,
            secret_banner,
        )),
    )
        .into_response()
}

#[derive(Debug, Deserialize)]
pub struct SetupQuery {
    pub token: Option<String>,
}

fn render_setup_error(msg: &str) -> String {
    render_document(
        "Tessera — Setup",
        &format!(
            "<main id=\"tsr-stage\" data-tsr-auth><article class=\"tsr-card\">\
<div class=\"tsr-alert tsr-alert-error\" role=\"alert\">{msg}</div>\
<p><a href=\"/login\" data-tsr-btn>Go to Sign in</a></p></article></main>"
        ),
    )
}

/// `GET /_admin/setup?token=...` — First-boot Admin claim form (Gate 3.7).
pub async fn setup_get(
    State(state): State<Arc<AppState>>,
    Query(q): Query<SetupQuery>,
) -> Response {
    if state.engine.rbac.has_any_users().unwrap_or(false) {
        return (
            StatusCode::FORBIDDEN,
            Html(render_setup_error("Root Admin has already been claimed.")),
        )
            .into_response();
    }

    let expected = state.setup_token.read().await.clone();
    let Some(expected) = expected else {
        return (
            StatusCode::UNAUTHORIZED,
            Html(render_setup_error("No active setup token available.")),
        )
            .into_response();
    };

    let provided = q.token.unwrap_or_default();
    if !constant_time_token_eq(&expected, &provided) {
        return (
            StatusCode::UNAUTHORIZED,
            Html(render_setup_error(
                "Invalid or missing one-time setup token.",
            )),
        )
            .into_response();
    }

    (StatusCode::OK, Html(render_setup_page(&provided, None))).into_response()
}

#[derive(Debug, Deserialize)]
struct SetupPayload {
    token: String,
    email: String,
    password: String,
}

/// `POST /_admin/setup` — Validates one-time token, creates root Admin with Argon2id hash,
/// clears token permanently, and sets an `HttpOnly; SameSite=Lax` admin session cookie.
pub async fn setup_post(
    State(state): State<Arc<AppState>>,
    peer: PeerIp,
    headers: HeaderMap,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    let ip_key = resolve_client_ip(peer.0, &headers, state.config.trust_proxy_headers)
        .map(|ip| ip.to_string())
        .unwrap_or_else(|| "unknown".to_string());
    if !state
        .auth_rate_limiter
        .check(&format!("setup:ip:{ip_key}"), 10)
    {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Html(render_setup_page(
                "",
                Some("Too many setup attempts. Please wait a minute and try again."),
            )),
        )
            .into_response();
    }

    let payload: SetupPayload = if is_json_body(&headers, &body) {
        match serde_json::from_slice(&body) {
            Ok(p) => p,
            Err(e) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Html(render_setup_page("", Some(&format!("Invalid JSON: {e}")))),
                )
                    .into_response();
            }
        }
    } else {
        let form = parse_form_map(&body);
        SetupPayload {
            token: form.get("token").cloned().unwrap_or_default(),
            email: form.get("email").cloned().unwrap_or_default(),
            password: form.get("password").cloned().unwrap_or_default(),
        }
    };

    match state
        .engine
        .rbac
        .claim_admin(&payload.token, &payload.email, &payload.password)
    {
        Ok(user) => {
            // Permanently consume setup token on AppState as well.
            {
                let mut guard = state.setup_token.write().await;
                *guard = None;
            }
            let claims = SessionClaims {
                user_id: user.id,
                email: user.email,
                role_id: user.role_id,
                is_admin: user.is_admin,
                custom: user.claims,
            };
            let session_token = state.engine.rbac.create_session(claims);
            let secure = is_https_request(&state.config, &headers);
            let jar = jar.add(build_session_cookie_with_secure(session_token, secure));
            (jar, Redirect::to("/_admin")).into_response()
        }
        Err(err) => {
            let status = error_status_code(&err);
            (
                status,
                Html(render_setup_page(&payload.token, Some(&err.to_string()))),
            )
                .into_response()
        }
    }
}

/// `GET /_admin` — Admin Manager dashboard (strictly requires `claims.is_admin`).
pub async fn admin_dashboard(State(state): State<Arc<AppState>>, jar: CookieJar) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }
    render_admin_page(&state, StatusCode::OK, None, None)
}

/// `POST /_admin/inference` — Save and bind local Ollama or BYOK inference configuration.
pub async fn admin_save_inference(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }

    let mut clear_api_key = false;
    let mut cfg: InferenceConfig = if is_json_body(&headers, &body) {
        match serde_json::from_slice(&body) {
            Ok(c) => c,
            Err(e) => {
                return render_admin_page(
                    &state,
                    StatusCode::BAD_REQUEST,
                    None,
                    Some(&format!("Invalid inference JSON: {e}")),
                );
            }
        }
    } else {
        let form = parse_form_map(&body);
        clear_api_key = form
            .get("clear_api_key")
            .is_some_and(|v| v == "true" || v == "1" || v == "on");
        let provider = form
            .get("provider")
            .cloned()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "ollama".to_string());
        let base_url = form.get("base_url").cloned().unwrap_or_default();
        let model = form.get("model").cloned().unwrap_or_default();
        let api_key = form
            .get("api_key")
            .cloned()
            .filter(|s| !s.trim().is_empty());
        let timeout_secs = form
            .get("timeout_secs")
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(60)
            .clamp(1, 300);
        InferenceConfig {
            provider,
            base_url,
            model,
            api_key,
            timeout_secs,
        }
    };

    let mut org = state.engine.settings.get().unwrap_or_default();
    if cfg.api_key.is_none() && !clear_api_key && !cfg.provider.eq_ignore_ascii_case("ollama") {
        if let Some(existing_key) = org.inference.as_ref().and_then(|i| i.api_key.clone()) {
            cfg.api_key = Some(existing_key);
        }
    }

    if cfg.base_url.trim().is_empty() || cfg.model.trim().is_empty() {
        return render_admin_page(
            &state,
            StatusCode::BAD_REQUEST,
            None,
            Some("Base URL and model are required for inference configuration."),
        );
    }

    // Resolve `vault://` API key reference in memory ONLY (keep `vault://...` stored in `_ai_settings`!)
    let mut runtime_cfg = cfg.clone();
    if let Some(ref raw_key) = runtime_cfg.api_key {
        match state.engine.vault.resolve_secret(raw_key) {
            Ok(resolved) => runtime_cfg.api_key = Some(resolved),
            Err(err) => {
                return render_admin_page(
                    &state,
                    error_status_code(&err),
                    None,
                    Some(&format!("Failed to resolve Vault inference api_key: {err}")),
                );
            }
        }
    }

    org.inference = Some(cfg);
    if let Err(err) = state.engine.settings.save(&org) {
        return render_admin_page(
            &state,
            error_status_code(&err),
            None,
            Some(&err.to_string()),
        );
    }

    let provider = Arc::new(HttpInferenceProvider::new(runtime_cfg)) as Arc<dyn InferenceProvider>;
    {
        let mut guard = state.inference.write().await;
        *guard = Some(provider);
    }

    render_admin_page(
        &state,
        StatusCode::OK,
        Some("Inference configuration saved and bound."),
        None,
    )
}

/// `POST /_admin/inference/health` — Runs structured-output connectivity check against Plane B.
pub async fn admin_inference_health(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }

    let inf = state.inference.read().await.clone();
    let Some(inf) = inf else {
        return render_admin_page(
            &state,
            StatusCode::BAD_REQUEST,
            None,
            Some("No inference provider configured yet."),
        );
    };

    match inf.health_check().await {
        Ok(msg) => render_admin_page(
            &state,
            StatusCode::OK,
            Some(&format!("Inference health check passed: {msg}")),
            None,
        ),
        Err(err) => render_admin_page(
            &state,
            StatusCode::BAD_GATEWAY,
            None,
            Some(&format!("Inference health check failed: {err}")),
        ),
    }
}

/// `POST /_admin/schema` — Applies `CREATE TABLE` DDL via Plane A `SchemaRegistry`.
pub async fn admin_apply_schema(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }

    let ddl = if is_json_body(&headers, &body) {
        serde_json::from_slice::<serde_json::Value>(&body)
            .ok()
            .and_then(|v| v.get("ddl").and_then(|s| s.as_str()).map(|s| s.to_string()))
            .unwrap_or_default()
    } else {
        parse_form_map(&body)
            .get("ddl")
            .cloned()
            .unwrap_or_default()
    };

    match state.engine.schema.apply_ddl(&ddl) {
        Ok(schema) => {
            state.engine.query.invalidate_cache();
            render_admin_page_tab(
                &state,
                StatusCode::OK,
                "schema",
                Some(&format!(
                    "Schema updated to v{} ({} tables).",
                    schema.schema_version,
                    schema.tables.len()
                )),
                None,
                None,
            )
        }
        Err(err) => render_admin_page(
            &state,
            error_status_code(&err),
            None,
            Some(&err.to_string()),
        ),
    }
}

/// `POST /_admin/schema/template` — Imports a ready-made ERP/HMS `.sql` schema template
/// from `packs/templates/` and optionally grants the imported tables to a chosen role.
pub async fn admin_import_schema_template(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }

    let (template_id, grant_role) = if is_json_body(&headers, &body) {
        let val = serde_json::from_slice::<serde_json::Value>(&body).unwrap_or_default();
        (
            val.get("template_id")
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .to_string(),
            val.get("grant_role")
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .to_string(),
        )
    } else {
        let form = parse_form_map(&body);
        (
            form.get("template_id").cloned().unwrap_or_default(),
            form.get("grant_role").cloned().unwrap_or_default(),
        )
    };

    let template = match PackLoader::load_schema_template(&template_id) {
        Ok(t) => t,
        Err(err) => {
            return render_admin_page(
                &state,
                error_status_code(&err),
                None,
                Some(&err.to_string()),
            );
        }
    };

    let schema = match state.engine.schema.apply_ddl(&template.ddl_sql) {
        Ok(s) => {
            state.engine.query.invalidate_cache();
            s
        }
        Err(err) => {
            return render_admin_page(
                &state,
                error_status_code(&err),
                None,
                Some(&err.to_string()),
            );
        }
    };

    let mut role_note = String::new();
    let role_id = grant_role.trim();
    if !role_id.is_empty() {
        if let Ok(Some(mut role)) = state.engine.rbac.get_role(role_id) {
            for tbl in &template.tables {
                if !role
                    .allowed_tables
                    .iter()
                    .any(|t| t.eq_ignore_ascii_case(tbl))
                {
                    role.allowed_tables.push(tbl.clone());
                }
            }
            if state.engine.rbac.create_role(role).is_ok() {
                role_note = format!(" Granted access to role '{role_id}'.");
            }
        }
    }

    render_admin_page_tab(
        &state,
        StatusCode::OK,
        "schema",
        Some(&format!(
            "Imported template '{}' (tables: {}; schema v{}).{}",
            template.title,
            template.tables.join(", "),
            schema.schema_version,
            role_note
        )),
        None,
        None,
    )
}

/// `POST /_admin/schema/draft` — Uses the bound Plane B LLM to draft `CREATE TABLE` DDL
/// from an Admin's plain-English request and pre-fills the DDL review box (never auto-applied).
pub async fn admin_draft_schema(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }

    let request = if is_json_body(&headers, &body) {
        serde_json::from_slice::<serde_json::Value>(&body)
            .ok()
            .and_then(|v| {
                v.get("request")
                    .and_then(|s| s.as_str())
                    .map(|s| s.to_string())
            })
            .unwrap_or_default()
    } else {
        parse_form_map(&body)
            .get("request")
            .cloned()
            .unwrap_or_default()
    };

    if request.trim().is_empty() {
        return render_admin_page(
            &state,
            StatusCode::BAD_REQUEST,
            None,
            Some("Please describe the table(s) you want to draft."),
        );
    }

    let org = state.engine.settings.get().unwrap_or_default();
    let Some(cfg) = org.inference else {
        return render_admin_page(
            &state,
            StatusCode::BAD_REQUEST,
            None,
            Some(
                "Configure and save an Inference Engine in Section 1 before drafting DDL with AI.",
            ),
        );
    };

    let existing_ddl = state
        .engine
        .schema
        .get_schema()
        .map(|s| {
            s.tables
                .iter()
                .map(|t| t.ddl.as_str())
                .collect::<Vec<_>>()
                .join("\n\n")
        })
        .unwrap_or_default();

    let provider = HttpInferenceProvider::new(cfg);
    match provider.draft_schema_ddl(&existing_ddl, &request).await {
        Ok(drafted) => render_admin_page_with_draft(
            &state,
            StatusCode::OK,
            Some(&drafted),
            Some("AI drafted CREATE TABLE DDL below — review it and click 'Apply DDL' to commit."),
            None,
            "schema",
            None,
        ),
        Err(err) => render_admin_page(
            &state,
            StatusCode::BAD_GATEWAY,
            None,
            Some(&format!("AI schema draft failed: {err}")),
        ),
    }
}

/// `POST /_admin/schema/lock` — Locks or unlocks the relational schema.
pub async fn admin_lock_schema(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }

    let lock = if is_json_body(&headers, &body) {
        serde_json::from_slice::<serde_json::Value>(&body)
            .ok()
            .and_then(|v| v.get("locked").and_then(|b| b.as_bool()))
            .unwrap_or(true)
    } else {
        let form = parse_form_map(&body);
        form.get("locked")
            .map(|v| !v.eq_ignore_ascii_case("false"))
            .unwrap_or(true)
    };

    let res = if lock {
        state.engine.schema.lock_schema()
    } else {
        state.engine.schema.unlock_schema()
    };

    match res {
        Ok(schema) => render_admin_page_tab(
            &state,
            StatusCode::OK,
            "schema",
            Some(&format!(
                "Schema is now {} (v{}).",
                if schema.locked { "locked" } else { "unlocked" },
                schema.schema_version
            )),
            None,
            None,
        ),
        Err(err) => render_admin_page(
            &state,
            error_status_code(&err),
            None,
            Some(&err.to_string()),
        ),
    }
}

/// `POST /_admin/roles` — Creates or updates an RBAC role in `_ai_roles`.
pub async fn admin_save_role(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }

    let role: Role = if is_json_body(&headers, &body) {
        match serde_json::from_slice(&body) {
            Ok(r) => r,
            Err(e) => {
                return render_admin_page(
                    &state,
                    StatusCode::BAD_REQUEST,
                    None,
                    Some(&format!("Invalid role JSON: {e}")),
                );
            }
        }
    } else {
        let form = parse_form_map(&body);
        let multi = parse_form_multi(&body);
        let mut allowed_tables: Vec<String> = Vec::new();
        if let Some(checked) = multi.get("allowed_table") {
            for t in checked {
                let clean = t.trim();
                if !clean.is_empty()
                    && !allowed_tables.iter().any(|x| x.eq_ignore_ascii_case(clean))
                {
                    allowed_tables.push(clean.to_string());
                }
            }
        }
        if let Some(extra) = form.get("allowed_tables") {
            for t in extra.split(',').map(str::trim).filter(|t| !t.is_empty()) {
                if !allowed_tables.iter().any(|x| x.eq_ignore_ascii_case(t)) {
                    allowed_tables.push(t.to_string());
                }
            }
        }
        Role {
            id: form.get("id").cloned().unwrap_or_default(),
            name: form.get("name").cloned().unwrap_or_default(),
            allowed_tables,
            can_write: parse_bool_field(&form, "can_write"),
            can_compile_dblets: parse_bool_field(&form, "can_compile_dblets"),
            can_use_mcp: parse_bool_field(&form, "can_use_mcp"),
        }
    };

    match state.engine.rbac.create_role(role) {
        Ok(()) => render_admin_page_tab(
            &state,
            StatusCode::OK,
            "access",
            Some("Role saved."),
            None,
            None,
        ),
        Err(err) => render_admin_page(
            &state,
            error_status_code(&err),
            None,
            Some(&err.to_string()),
        ),
    }
}

#[derive(Debug, Deserialize)]
struct CreateUserJson {
    email: String,
    password: String,
    role_id: String,
    #[serde(default)]
    claims: HashMap<String, serde_json::Value>,
    #[serde(default)]
    is_admin: bool,
}

/// `POST /_admin/users` — Creates a user with Argon2id hash in `_ai_users`.
pub async fn admin_create_user(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }

    let parsed = if is_json_body(&headers, &body) {
        serde_json::from_slice::<CreateUserJson>(&body)
            .map_err(|e| format!("Invalid user JSON: {e}"))
    } else {
        let form = parse_form_map(&body);
        let claims_raw = form.get("claims_json").map(String::as_str).unwrap_or("{}");
        let claims: HashMap<String, serde_json::Value> = if claims_raw.trim().is_empty() {
            HashMap::new()
        } else {
            match serde_json::from_str(claims_raw) {
                Ok(c) => c,
                Err(e) => {
                    return render_admin_page(
                        &state,
                        StatusCode::BAD_REQUEST,
                        None,
                        Some(&format!("Invalid claims JSON: {e}")),
                    );
                }
            }
        };
        Ok(CreateUserJson {
            email: form.get("email").cloned().unwrap_or_default(),
            password: form.get("password").cloned().unwrap_or_default(),
            role_id: form.get("role_id").cloned().unwrap_or_default(),
            claims,
            is_admin: parse_bool_field(&form, "is_admin"),
        })
    };

    let req = match parsed {
        Ok(r) => r,
        Err(msg) => return render_admin_page(&state, StatusCode::BAD_REQUEST, None, Some(&msg)),
    };

    match state.engine.rbac.create_user(
        &req.email,
        &req.password,
        &req.role_id,
        req.claims,
        req.is_admin,
    ) {
        Ok(user) => render_admin_page_tab(
            &state,
            StatusCode::OK,
            "access",
            Some(&format!("User '{}' created.", user.email)),
            None,
            None,
        ),
        Err(err) => render_admin_page(
            &state,
            error_status_code(&err),
            None,
            Some(&err.to_string()),
        ),
    }
}

/// `POST /_admin/policies` — Upserts an RLS policy in `_ai_policies`.
pub async fn admin_save_policy(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }

    let policy: RlsPolicy = if is_json_body(&headers, &body) {
        match serde_json::from_slice(&body) {
            Ok(p) => p,
            Err(e) => {
                return render_admin_page(
                    &state,
                    StatusCode::BAD_REQUEST,
                    None,
                    Some(&format!("Invalid policy JSON: {e}")),
                );
            }
        }
    } else {
        let form = parse_form_map(&body);
        let op = match form
            .get("operation")
            .map(|s| s.trim().to_ascii_uppercase())
            .as_deref()
        {
            Some("INSERT") => PolicyOp::Insert,
            Some("UPDATE") => PolicyOp::Update,
            Some("DELETE") => PolicyOp::Delete,
            _ => PolicyOp::Select,
        };
        RlsPolicy {
            id: form.get("id").cloned().unwrap_or_default(),
            table_name: form.get("table_name").cloned().unwrap_or_default(),
            role_id: form
                .get("role_id")
                .cloned()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "*".to_string()),
            operation: op,
            using_expr: form.get("using_expr").cloned().unwrap_or_default(),
            check_expr: form
                .get("check_expr")
                .cloned()
                .filter(|s| !s.trim().is_empty()),
            description: form
                .get("description")
                .cloned()
                .filter(|s| !s.trim().is_empty()),
        }
    };

    match state.engine.rbac.upsert_policy(policy) {
        Ok(()) => render_admin_page_tab(
            &state,
            StatusCode::OK,
            "access",
            Some("RLS policy saved."),
            None,
            None,
        ),
        Err(err) => render_admin_page(
            &state,
            error_status_code(&err),
            None,
            Some(&err.to_string()),
        ),
    }
}

/// `POST /_admin/settings` — Updates org particulars, Theme Contract v1 `--tsr-*` tokens,
/// `custom_css`, error sink targets, and `frontend_active` (Gate 6.2 instant re-theming).
pub async fn admin_save_settings(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }

    let mut org = state.engine.settings.get().unwrap_or_default();
    let mut appearance = state.engine.settings.get_appearance().unwrap_or_default();
    let mut applied_preset_name: Option<&'static str> = None;

    if is_json_body(&headers, &body) {
        let val: serde_json::Value = match serde_json::from_slice(&body) {
            Ok(v) => v,
            Err(e) => {
                return render_admin_page(
                    &state,
                    StatusCode::BAD_REQUEST,
                    None,
                    Some(&format!("Invalid settings JSON: {e}")),
                );
            }
        };
        if let Some(s) = val.get("preset").and_then(|v| v.as_str()) {
            let p = find_theme_preset(s);
            appearance.preset = p.id.to_string();
            org.theme.primary = p.primary.to_string();
            org.theme.surface = p.surface.to_string();
            org.theme.text = p.text.to_string();
            org.theme.border = p.border.to_string();
            org.theme.radius = p.radius.to_string();
            applied_preset_name = Some(p.name);
        }
        if let Some(s) = val.get("color_mode").and_then(|v| v.as_str()) {
            appearance.color_mode = s.to_string();
        }
        if let Some(s) = val.get("layout_mode").and_then(|v| v.as_str()) {
            appearance.layout_mode = s.to_string();
        }
        if let Some(s) = val.get("brand_tagline").and_then(|v| v.as_str()) {
            appearance.brand_tagline = (!s.trim().is_empty()).then(|| s.to_string());
        }
        if let Some(s) = val.get("org_name").and_then(|v| v.as_str()) {
            org.org_name = s.to_string();
        }
        if let Some(s) = val.get("currency").and_then(|v| v.as_str()) {
            org.currency = s.to_string();
        }
        if let Some(s) = val.get("admin_alert_email").and_then(|v| v.as_str()) {
            org.admin_alert_email = (!s.trim().is_empty()).then(|| s.to_string());
        }
        if let Some(s) = val.get("error_webhook_url").and_then(|v| v.as_str()) {
            org.error_webhook_url = (!s.trim().is_empty()).then(|| s.to_string());
        }
        if let Some(s) = val.get("custom_css").and_then(|v| v.as_str()) {
            org.custom_css = (!s.trim().is_empty()).then(|| s.to_string());
        }
        if let Some(b) = val.get("frontend_active").and_then(|v| v.as_bool()) {
            org.frontend_active = b;
        }
        // Support flat theme fields or nested `theme` object.
        let theme_obj = val.get("theme").unwrap_or(&val);
        if let Some(s) = theme_obj.get("primary").and_then(|v| v.as_str()) {
            org.theme.primary = s.to_string();
        }
        if let Some(s) = theme_obj.get("surface").and_then(|v| v.as_str()) {
            org.theme.surface = s.to_string();
        }
        if let Some(s) = theme_obj.get("text").and_then(|v| v.as_str()) {
            org.theme.text = s.to_string();
        }
        if let Some(s) = theme_obj.get("border").and_then(|v| v.as_str()) {
            org.theme.border = s.to_string();
        }
        if let Some(s) = theme_obj.get("radius").and_then(|v| v.as_str()) {
            org.theme.radius = s.to_string();
        }
        if let Some(s) = theme_obj.get("font").and_then(|v| v.as_str()) {
            org.theme.font = s.to_string();
        }
    } else {
        let form = parse_form_map(&body);
        if let Some(preset_id) = form.get("apply_preset").filter(|s| !s.trim().is_empty()) {
            // One-click CSS Theme Template apply card
            let p = find_theme_preset(preset_id);
            appearance.preset = p.id.to_string();
            appearance.color_mode = form
                .get("color_mode")
                .cloned()
                .unwrap_or_else(|| p.default_mode.to_string());
            org.theme.primary = p.primary.to_string();
            org.theme.surface = p.surface.to_string();
            org.theme.text = p.text.to_string();
            org.theme.border = p.border.to_string();
            org.theme.radius = p.radius.to_string();
            applied_preset_name = Some(p.name);
        } else {
            let prev_preset = appearance.preset.clone();
            if let Some(s) = form.get("preset").filter(|s| !s.trim().is_empty()) {
                let p = find_theme_preset(s);
                appearance.preset = p.id.to_string();
                if !prev_preset.eq_ignore_ascii_case(p.id) {
                    org.theme.primary = p.primary.to_string();
                    org.theme.surface = p.surface.to_string();
                    org.theme.text = p.text.to_string();
                    org.theme.border = p.border.to_string();
                    org.theme.radius = p.radius.to_string();
                    applied_preset_name = Some(p.name);
                }
            }
            if let Some(s) = form.get("color_mode").filter(|s| !s.trim().is_empty()) {
                appearance.color_mode = s.clone();
            }
            if let Some(s) = form.get("layout_mode").filter(|s| !s.trim().is_empty()) {
                appearance.layout_mode = s.clone();
            }
            if let Some(s) = form.get("brand_tagline") {
                appearance.brand_tagline = (!s.trim().is_empty()).then(|| s.clone());
            }
            if let Some(s) = form.get("org_name").filter(|s| !s.trim().is_empty()) {
                org.org_name = s.clone();
            }
            if let Some(s) = form.get("currency").filter(|s| !s.trim().is_empty()) {
                org.currency = s.clone();
            }
            if applied_preset_name.is_none() {
                if let Some(s) = form.get("primary").filter(|s| !s.trim().is_empty()) {
                    org.theme.primary = s.clone();
                }
                if let Some(s) = form.get("surface").filter(|s| !s.trim().is_empty()) {
                    org.theme.surface = s.clone();
                }
                if let Some(s) = form.get("text").filter(|s| !s.trim().is_empty()) {
                    org.theme.text = s.clone();
                }
                if let Some(s) = form.get("border").filter(|s| !s.trim().is_empty()) {
                    org.theme.border = s.clone();
                }
                if let Some(s) = form.get("radius").filter(|s| !s.trim().is_empty()) {
                    org.theme.radius = s.clone();
                }
                if let Some(s) = form.get("font").filter(|s| !s.trim().is_empty()) {
                    org.theme.font = s.clone();
                }
            }
            if let Some(s) = form.get("custom_css") {
                org.custom_css = (!s.trim().is_empty()).then(|| s.clone());
            }
            if let Some(s) = form.get("admin_alert_email") {
                org.admin_alert_email = (!s.trim().is_empty()).then(|| s.clone());
            }
            if let Some(s) = form.get("error_webhook_url") {
                org.error_webhook_url = (!s.trim().is_empty()).then(|| s.clone());
            }
            org.frontend_active = parse_bool_field(&form, "frontend_active");
        }
    }

    if let Err(err) = state.engine.settings.save(&org) {
        return render_admin_page(
            &state,
            error_status_code(&err),
            None,
            Some(&err.to_string()),
        );
    }
    if let Err(err) = state.engine.settings.save_appearance(&appearance) {
        return render_admin_page(
            &state,
            error_status_code(&err),
            None,
            Some(&err.to_string()),
        );
    }

    let wants_json = headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.to_ascii_lowercase().contains("application/json"))
        .unwrap_or(false);

    if wants_json {
        (StatusCode::OK, Json(org)).into_response()
    } else {
        let flash_msg = match applied_preset_name {
            Some(name) => {
                format!("Applied CSS Theme Template '{name}' globally across this database!")
            }
            None => "Theme, layout & organization settings saved.".to_string(),
        };
        render_admin_page_tab(
            &state,
            StatusCode::OK,
            "appearance",
            Some(&flash_msg),
            None,
            None,
        )
    }
}

/// `POST /_admin/user-ui-policy` — Controls whether users in this DB may save personal
/// DBlet overrides (`user_dblets`) and sets the per-user LRU cap.
pub async fn admin_save_user_ui_policy(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }
    let form = parse_form_map(&body);
    let enabled = parse_bool_field(&form, "enabled");
    let max_personal_views_per_user = form
        .get("max_personal_views_per_user")
        .and_then(|s| s.trim().parse::<usize>().ok())
        .unwrap_or(15)
        .clamp(1, 100);
    let policy = crate::settings::UserUiCustomizationPolicy {
        enabled,
        max_personal_views_per_user,
    };
    if let Err(err) = state.engine.settings.save_user_ui_policy(&policy) {
        return render_admin_page(
            &state,
            error_status_code(&err),
            None,
            Some(&err.to_string()),
        );
    }
    render_admin_page(
        &state,
        StatusCode::OK,
        Some("Per-user UI customization policy saved for this database."),
        None,
    )
}
