//! Wave 1: Instant Public Forms & Reports (`/public/{slug}`) + Per-DB Opt-In Web Plugins
//! (Bot Guards, OAuth/SSO, Email/Messaging/Payment Gateways).
//!
//! Security invariants:
//! - Public Forms are strictly anonymous `INSERT`-only (ZERO `SELECT` access to underlying rows).
//! - Public Reports are `<5ms` cached read-only DBlet renders scoped strictly to approved SQL.
//! - Built-in per-IP token-bucket rate limiter guards all anonymous submissions.
//! - Every plugin and public view is scoped strictly to its owning `.tsr` database (Rule 9).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum_extra::extract::cookie::{Cookie, SameSite};
use axum_extra::extract::CookieJar;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use chrono::Utc;
use rand::RngCore;
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::ai::{HttpInferenceProvider, ThemeContractLinter};
use crate::contracts::{
    generate_trace_id, normalize_slug, AuditActionType, AuditEvent, ColumnDef, DataType,
    QueryResult, ReadOnlyQueryExecutor, SessionClaims, StorageProvider, TableSchema, TesseraError,
    TesseraResult,
};
use crate::server::admin::{render_admin_page, render_admin_page_tab};
use crate::server::api_v1::{resolve_client_ip, PeerIp};
use crate::server::coerce::{error_status_code, parse_mutation_payload};
use crate::server::handlers::{extract_claims, require_admin};
use crate::server::html::{
    escape_html, humanize_table_name, render_document_with_appearance,
    render_login_page_with_appearance,
};
use crate::server::session::{
    build_session_cookie_with_secure, constant_time_token_eq, is_https_request,
};
use crate::server::AppState;
use crate::settings::{
    PublicHomeConfig, PublicHomeFeature, PublicViewConfig, PublicViewKind, WebPluginsConfig,
};

// ============================================================================
// Per-IP Sliding Window Rate Limiter (Plane A, Zero External Dependencies)
// ============================================================================

const MAX_RATE_LIMIT_KEYS: usize = 10_000;
const OAUTH_STATE_COOKIE_NAME: &str = "tsr_oauth_state";

struct RateBucket {
    timestamps: Vec<Instant>,
}

/// Bounded per-key sliding-window rate limiter (60-second window, max `max_entries` tracked keys).
pub struct RateLimiter {
    buckets: Mutex<HashMap<String, RateBucket>>,
    max_entries: usize,
}

impl RateLimiter {
    pub fn new(max_entries: usize) -> Self {
        Self {
            buckets: Mutex::new(HashMap::new()),
            max_entries: max_entries.max(1),
        }
    }

    pub fn check(&self, key: &str, max_per_minute: usize) -> bool {
        let Ok(mut map) = self.buckets.lock() else {
            return true;
        };
        let now = Instant::now();
        let cutoff = now - Duration::from_secs(60);
        if !map.contains_key(key) && map.len() >= self.max_entries {
            map.retain(|_, b| b.timestamps.last().is_some_and(|&t| t > cutoff));
            while map.len() >= self.max_entries {
                if let Some(oldest_key) = map
                    .iter()
                    .min_by_key(|(_, b)| b.timestamps.last().copied().unwrap_or(cutoff))
                    .map(|(k, _)| k.clone())
                {
                    map.remove(&oldest_key);
                } else {
                    break;
                }
            }
        }
        let bucket = map.entry(key.to_string()).or_insert_with(|| RateBucket {
            timestamps: Vec::new(),
        });
        bucket.timestamps.retain(|&t| t > cutoff);
        if bucket.timestamps.len() >= max_per_minute.max(1) {
            return false;
        }
        bucket.timestamps.push(now);
        true
    }

    pub fn len(&self) -> usize {
        self.buckets.lock().map(|m| m.len()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

fn public_rate_limiter() -> &'static RateLimiter {
    static LIMITER: OnceLock<RateLimiter> = OnceLock::new();
    LIMITER.get_or_init(|| RateLimiter::new(MAX_RATE_LIMIT_KEYS))
}

/// Enforces `max_per_minute` requests per key within a 60-second sliding window.
pub fn check_rate_limit(key: &str, max_per_minute: usize) -> bool {
    public_rate_limiter().check(key, max_per_minute)
}

#[derive(Clone)]
struct OAuthStateEntry {
    created_at: Instant,
    code_verifier: String,
}

fn oauth_states() -> &'static Mutex<HashMap<String, OAuthStateEntry>> {
    static STATES: OnceLock<Mutex<HashMap<String, OAuthStateEntry>>> = OnceLock::new();
    STATES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn issue_oauth_state() -> (String, String, String) {
    let mut buf = [0u8; 24];
    rand::rngs::OsRng.fill_bytes(&mut buf);
    let token = hex::encode(buf);

    let mut verifier_bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut verifier_bytes);
    let code_verifier = URL_SAFE_NO_PAD.encode(verifier_bytes);
    let challenge_digest = Sha256::digest(code_verifier.as_bytes());
    let code_challenge = URL_SAFE_NO_PAD.encode(challenge_digest);

    if let Ok(mut map) = oauth_states().lock() {
        let cutoff = Instant::now() - Duration::from_secs(600);
        map.retain(|_, e| e.created_at > cutoff);
        while map.len() >= MAX_RATE_LIMIT_KEYS {
            if let Some(oldest_key) = map
                .iter()
                .min_by_key(|(_, e)| e.created_at)
                .map(|(k, _)| k.clone())
            {
                map.remove(&oldest_key);
            } else {
                break;
            }
        }
        map.insert(
            token.clone(),
            OAuthStateEntry {
                created_at: Instant::now(),
                code_verifier: code_verifier.clone(),
            },
        );
    }
    (token, code_verifier, code_challenge)
}

fn consume_oauth_state(token: &str) -> Option<String> {
    if let Ok(mut map) = oauth_states().lock() {
        if let Some(entry) = map.remove(token) {
            if entry.created_at.elapsed() < Duration::from_secs(600) {
                return Some(entry.code_verifier);
            }
        }
    }
    None
}

/// Validates that an OAuth/OIDC userinfo payload contains a verified email address.
/// Requires `email_verified == true` for OIDC providers (and rejects explicit `false` for all providers).
pub fn extract_verified_oauth_email(v: &serde_json::Value, is_github: bool) -> Option<String> {
    match v.get("email_verified") {
        Some(flag) => {
            if flag.as_bool() != Some(true) {
                return None;
            }
        }
        None => {
            if !is_github {
                return None;
            }
        }
    }
    v.get("email")
        .and_then(|e| e.as_str())
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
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
        let k_raw = parts.next().unwrap_or("").replace('+', " ");
        let v_raw = parts.next().unwrap_or("").replace('+', " ");
        if let (Ok(k), Ok(v)) = (urlencoding::decode(&k_raw), urlencoding::decode(&v_raw)) {
            map.insert(k.into_owned(), v.into_owned());
        }
    }
    map
}

fn is_expired(expires_at: Option<&str>) -> bool {
    let Some(raw) = expires_at.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    let now_iso = Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
    if raw.len() == 10 {
        let today = Utc::now().format("%Y-%m-%d").to_string();
        raw < today.as_str()
    } else {
        raw < now_iso.as_str()
    }
}

fn extract_first_mutate_table(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let pos = lower.find("/mutate/")?;
    let after = &html[pos + "/mutate/".len()..];
    let tbl: String = after
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    if tbl.is_empty() {
        None
    } else {
        Some(tbl)
    }
}

fn render_public_page_shell(state: &AppState, title: &str, inner_html: &str) -> String {
    let org = state.engine.settings.get().unwrap_or_default();
    let appearance = state.engine.settings.get_appearance().unwrap_or_default();
    let org_name = escape_html(&org.org_name);
    let initials: String = org
        .org_name
        .split_whitespace()
        .filter_map(|w| w.chars().next())
        .take(2)
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let mark = if initials.is_empty() {
        "T".to_string()
    } else {
        escape_html(&initials)
    };
    let tagline = appearance
        .brand_tagline
        .as_deref()
        .map(|t| format!("<p data-tsr-tagline>{}</p>", escape_html(t)))
        .unwrap_or_default();

    let back_home = if org.frontend_active {
        "<a href=\"/\" data-tsr-btn>&larr; Back to Home</a>\n"
    } else {
        "<a href=\"/public\" data-tsr-btn>&larr; Back to Home</a>\n"
    };
    let body = format!(
        "<main id=\"tsr-stage\" data-tsr-public-stage>\n\
<header class=\"tsr-card\">\n\
<div class=\"tsr-actions\">\n\
<div data-tsr-brand><span data-tsr-brand-mark>{mark}</span><div><h2>{org_name}</h2>{tagline}</div></div>\n\
<div class=\"tsr-actions\">{back_home}<button type=\"button\" class=\"secondary\" data-tsr-theme=\"toggle\" aria-pressed=\"false\">Dark mode</button></div>\n\
</div>\n\
</header>\n\
{inner_html}\n\
</main>"
    );
    render_document_with_appearance(&format!("{title} — {}", org.org_name), &body, &appearance)
}

fn render_schema_public_form(
    slug: &str,
    title: &str,
    table: &TableSchema,
    bot_guard_hint: Option<(&str, &str)>,
) -> String {
    let safe_slug = escape_html(slug);
    let safe_title = escape_html(title);
    let mut fields = String::new();
    for col in &table.columns {
        if col.primary_key && col.name.eq_ignore_ascii_case("id") {
            continue;
        }
        let col_name = escape_html(&col.name);
        let label = escape_html(&humanize_table_name(&col.name));
        let req = if !col.nullable && col.default_expr.is_none() {
            " required"
        } else {
            ""
        };
        let input_html = render_input_for_column(col, table, &col_name, req);
        fields.push_str(&format!("<label>{label}{input_html}</label>\n"));
    }

    let bot_html = match bot_guard_hint {
        Some((provider, site_key)) => {
            let safe_prov = escape_html(provider);
            let safe_key = escape_html(site_key);
            format!(
                "<label>Bot Verification ({safe_prov} &mdash; Site Key <code>{safe_key}</code>)\
<input type=\"text\" name=\"bot_guard_token\" placeholder=\"Paste or provide verification token\" required></label>\n"
            )
        }
        None => String::new(),
    };

    format!(
        "<article class=\"tsr-card\">\n\
<h1>{safe_title}</h1>\n\
<form method=\"post\" action=\"/public/{safe_slug}/submit\">\n\
{fields}\
{bot_html}\
<div class=\"tsr-actions\"><button type=\"submit\">Submit</button></div>\n\
</form>\n\
</article>"
    )
}

fn render_input_for_column(
    col: &ColumnDef,
    table: &TableSchema,
    col_name: &str,
    req: &str,
) -> String {
    // Detect CHECK (col IN ('a', 'b', ...)) options dynamically
    for chk in &table.check_constraints {
        let lower = chk.expression.to_ascii_lowercase();
        let needle = format!("{} in (", col.name.to_ascii_lowercase());
        if let Some(pos) = lower.find(&needle) {
            let after = &chk.expression[pos + needle.len()..];
            if let Some(close) = after.find(')') {
                let items: Vec<String> = after[..close]
                    .split(',')
                    .map(|s| s.trim().trim_matches('\'').trim_matches('"').to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                if !items.is_empty() {
                    let mut opts = String::new();
                    for item in items {
                        let safe = escape_html(&item);
                        opts.push_str(&format!("<option value=\"{safe}\">{safe}</option>"));
                    }
                    return format!("<select name=\"{col_name}\"{req}>{opts}</select>");
                }
            }
        }
    }

    match col.data_type {
        DataType::Integer => format!("<input type=\"number\" step=\"1\" name=\"{col_name}\"{req}>"),
        DataType::Real => format!("<input type=\"number\" step=\"0.01\" name=\"{col_name}\"{req}>"),
        DataType::Boolean => format!(
            "<select name=\"{col_name}\"><option value=\"true\">Yes</option><option value=\"false\">No</option></select>"
        ),
        DataType::Timestamp => format!("<input type=\"date\" name=\"{col_name}\"{req}>"),
        _ => {
            if col.name.to_ascii_lowercase().contains("date") {
                format!("<input type=\"date\" name=\"{col_name}\"{req}>")
            } else if col.name.to_ascii_lowercase().contains("email") {
                format!("<input type=\"email\" name=\"{col_name}\"{req}>")
            } else if col.name.to_ascii_lowercase().contains("note")
                || col.name.to_ascii_lowercase().contains("description")
                || col.name.to_ascii_lowercase().contains("message")
            {
                format!("<textarea name=\"{col_name}\" rows=\"3\"{req}></textarea>")
            } else {
                format!("<input type=\"text\" name=\"{col_name}\"{req}>")
            }
        }
    }
}

// ============================================================================
// Public Routes: `GET /public/{slug}` & `POST /public/{slug}/submit`
// ============================================================================

/// `GET /public/{slug}` — Serves a published Public Form (anonymous `INSERT`-only, zero `SELECT`)
/// or a `<5ms` cached Public Report styled with the database's active Theme Studio template.
pub async fn public_view_get(
    State(state): State<Arc<AppState>>,
    Path(slug): Path<String>,
) -> Response {
    let norm = normalize_slug(&slug);
    let Some(pub_cfg) = state.engine.settings.get_public_view(&norm).ok().flatten() else {
        let html = render_public_page_shell(
            &state,
            "Not Found",
            "<article class=\"tsr-card\"><h1>Page Not Found</h1><p>This public link does not exist or has been unpublished.</p></article>",
        );
        return (StatusCode::NOT_FOUND, Html(html)).into_response();
    };

    if !pub_cfg.active || is_expired(pub_cfg.expires_at.as_deref()) {
        let html = render_public_page_shell(
            &state,
            &pub_cfg.title,
            "<article class=\"tsr-card\"><h1>Link Closed</h1><p>This public form or report is currently closed or expired.</p></article>",
        );
        return (StatusCode::GONE, Html(html)).into_response();
    }

    if pub_cfg.kind == PublicViewKind::Form {
        if let Some(max) = pub_cfg.max_submissions {
            if pub_cfg.submissions_count >= max {
                let html = render_public_page_shell(
                    &state,
                    &pub_cfg.title,
                    "<article class=\"tsr-card\"><h1>Submissions Closed</h1><p>This public form has reached its maximum number of responses.</p></article>",
                );
                return (StatusCode::GONE, Html(html)).into_response();
            }
        }

        let target_table = pub_cfg.target_table.clone().or_else(|| {
            state
                .engine
                .list_all_dblets()
                .ok()
                .and_then(|all| all.into_iter().find(|d| d.id == pub_cfg.dblet_id))
                .and_then(|d| extract_first_mutate_table(&d.html_template))
        });

        let Some(tbl_name) = target_table else {
            let html = render_public_page_shell(
                &state,
                &pub_cfg.title,
                "<article class=\"tsr-card\"><h1>Form Misconfigured</h1><p>No target table is bound to this public form.</p></article>",
            );
            return (StatusCode::UNPROCESSABLE_ENTITY, Html(html)).into_response();
        };

        let Ok(table_schema) = state.engine.schema.get_table(&tbl_name) else {
            let html = render_public_page_shell(
                &state,
                &pub_cfg.title,
                "<article class=\"tsr-card\"><h1>Table Unavailable</h1><p>The target table for this form no longer exists.</p></article>",
            );
            return (StatusCode::NOT_FOUND, Html(html)).into_response();
        };

        let plugins = state.engine.settings.get_web_plugins().unwrap_or_default();
        let bot_hint = if (pub_cfg.require_bot_guard || plugins.bot_guard.protect_public_forms)
            && plugins.bot_guard.enabled
            && !plugins.bot_guard.site_key.trim().is_empty()
        {
            Some((
                plugins.bot_guard.provider.as_str(),
                plugins.bot_guard.site_key.as_str(),
            ))
        } else {
            None
        };

        // Strictly ZERO SELECT queries executed for public forms!
        let form_html =
            render_schema_public_form(&pub_cfg.slug, &pub_cfg.title, &table_schema, bot_hint);
        return (
            StatusCode::OK,
            Html(render_public_page_shell(&state, &pub_cfg.title, &form_html)),
        )
            .into_response();
    }

    // Public Read-Only Report (`<5ms` cached DBlet hydration)
    let dblet = state
        .engine
        .list_all_dblets()
        .ok()
        .and_then(|all| all.into_iter().find(|d| d.id == pub_cfg.dblet_id));
    let Some(dblet) = dblet else {
        let html = render_public_page_shell(
            &state,
            "Report Unavailable",
            "<article class=\"tsr-card\"><h1>Report Unavailable</h1><p>The compiled report behind this public link was removed.</p></article>",
        );
        return (StatusCode::NOT_FOUND, Html(html)).into_response();
    };

    let public_claims = SessionClaims {
        user_id: "public-viewer".to_string(),
        email: "public@anonymous".to_string(),
        role_id: dblet.role_id.clone(),
        is_admin: dblet.role_id == "admin",
        custom: HashMap::new(),
    };

    let result: QueryResult = match state
        .engine
        .query
        .execute_readonly(&dblet.bound_sql, &public_claims)
        .await
    {
        Ok(r) => r,
        Err(err) => {
            let html = render_public_page_shell(
                &state,
                &pub_cfg.title,
                &format!(
                    "<article class=\"tsr-card\"><h1>Report Error</h1><div class=\"tsr-alert tsr-alert-error\">Could not load report ({}).</div></article>",
                    escape_html(err.error_code())
                ),
            );
            return (StatusCode::INTERNAL_SERVER_ERROR, Html(html)).into_response();
        }
    };

    let _ = state.engine.increment_dblet_hit(&dblet.id);
    let rendered = state
        .templates
        .render_dblet(&dblet, &result, &public_claims)
        .unwrap_or_else(|_| "<div class=\"tsr-alert tsr-alert-error\">Render error.</div>".into());

    (
        StatusCode::OK,
        Html(render_public_page_shell(&state, &pub_cfg.title, &rendered)),
    )
        .into_response()
}

/// `POST /public/{slug}/submit` — Strictly anonymous `INSERT`-only Plane A route with
/// per-IP rate limiting, optional Turnstile/hCaptcha verification, and ACID schema validation.
pub async fn public_form_submit(
    State(state): State<Arc<AppState>>,
    Path(slug): Path<String>,
    peer: PeerIp,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let norm = normalize_slug(&slug);
    let remote_ip = resolve_client_ip(peer.0, &headers, state.config.trust_proxy_headers)
        .map(|ip| ip.to_string())
        .unwrap_or_else(|| "unknown".to_string());
    if !check_rate_limit(&format!("pub:{norm}:{remote_ip}"), 20) {
        let html = render_public_page_shell(
            &state,
            "Rate Limited",
            "<article class=\"tsr-card\"><div class=\"tsr-alert tsr-alert-error\">Too many submissions from your IP. Please wait a minute and try again.</div></article>",
        );
        return (StatusCode::TOO_MANY_REQUESTS, Html(html)).into_response();
    }

    let Some(pub_cfg) = state.engine.settings.get_public_view(&norm).ok().flatten() else {
        return (StatusCode::NOT_FOUND, "Public form not found").into_response();
    };

    if !pub_cfg.active
        || pub_cfg.kind != PublicViewKind::Form
        || is_expired(pub_cfg.expires_at.as_deref())
    {
        return (
            StatusCode::GONE,
            Html(render_public_page_shell(
                &state,
                &pub_cfg.title,
                "<article class=\"tsr-card\"><div class=\"tsr-alert tsr-alert-error\">This public form is closed.</div></article>",
            )),
        )
            .into_response();
    }

    if let Some(max) = pub_cfg.max_submissions {
        if pub_cfg.submissions_count >= max {
            return (
                StatusCode::GONE,
                Html(render_public_page_shell(
                    &state,
                    &pub_cfg.title,
                    "<article class=\"tsr-card\"><div class=\"tsr-alert tsr-alert-error\">Maximum submission limit reached.</div></article>",
                )),
            )
                .into_response();
        }
    }

    let target_table = pub_cfg.target_table.clone().or_else(|| {
        state
            .engine
            .list_all_dblets()
            .ok()
            .and_then(|all| all.into_iter().find(|d| d.id == pub_cfg.dblet_id))
            .and_then(|d| extract_first_mutate_table(&d.html_template))
    });
    let Some(table_name) = target_table else {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            "Target table not configured",
        )
            .into_response();
    };

    let Ok(table_schema) = state.engine.schema.get_table(&table_name) else {
        return (StatusCode::NOT_FOUND, "Target table not found").into_response();
    };

    // Bot Guard verification (Cloudflare Turnstile / hCaptcha) when enabled for this DB
    let raw_plugins = state.engine.settings.get_web_plugins().unwrap_or_default();
    if (pub_cfg.require_bot_guard || raw_plugins.bot_guard.protect_public_forms)
        && raw_plugins.bot_guard.enabled
        && !raw_plugins.bot_guard.secret_key.trim().is_empty()
    {
        let mut plugins = raw_plugins;
        match state
            .engine
            .vault
            .resolve_secret(&plugins.bot_guard.secret_key)
        {
            Ok(secret) => plugins.bot_guard.secret_key = secret,
            Err(err) => {
                let html = render_public_page_shell(
                    &state,
                    &pub_cfg.title,
                    &format!(
                        "<article class=\"tsr-card\"><div class=\"tsr-alert tsr-alert-error\">Bot verification unavailable: {}</div></article>",
                        escape_html(&err.to_string())
                    ),
                );
                return (StatusCode::SERVICE_UNAVAILABLE, Html(html)).into_response();
            }
        }
        let raw_map = parse_form_map(&body);
        let token = raw_map
            .get("bot_guard_token")
            .or_else(|| raw_map.get("cf-turnstile-response"))
            .or_else(|| raw_map.get("h-captcha-response"))
            .map(String::as_str)
            .unwrap_or("");
        if let Err(reason) = verify_bot_guard_token(&plugins, token, &remote_ip).await {
            let html = render_public_page_shell(
                &state,
                &pub_cfg.title,
                &format!(
                    "<article class=\"tsr-card\"><div class=\"tsr-alert tsr-alert-error\">Bot verification failed: {}</div><a href=\"/public/{}\">Try again</a></article>",
                    escape_html(&reason),
                    escape_html(&pub_cfg.slug)
                ),
            );
            return (StatusCode::FORBIDDEN, Html(html)).into_response();
        }
    }

    // Parse payload strictly as INSERT (ignoring any spoofed op / primary_key)
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok());
    let mut parsed = match parse_mutation_payload(
        &table_schema.name,
        content_type,
        &body,
        Some(&table_schema),
    ) {
        Ok(p) => p,
        Err(err) => {
            let html = render_public_page_shell(
                &state,
                &pub_cfg.title,
                &format!(
                    "<article class=\"tsr-card\"><div class=\"tsr-alert tsr-alert-error\">Invalid submission: {}</div><a href=\"/public/{}\">Go back</a></article>",
                    escape_html(&err.to_string()),
                    escape_html(&pub_cfg.slug)
                ),
            );
            return (StatusCode::BAD_REQUEST, Html(html)).into_response();
        }
    };
    parsed.row.remove("bot_guard_token");
    parsed.row.remove("cf-turnstile-response");
    parsed.row.remove("h-captcha-response");

    // Atomic INSERT validation against Plane A fixed schema (zero SELECT leaked to caller)
    let pk = match state
        .engine
        .schema
        .validate_insert_fast(&table_schema.name, &mut parsed.row)
    {
        Ok(pk) => pk,
        Err(err) => {
            let html = render_public_page_shell(
                &state,
                &pub_cfg.title,
                &format!(
                    "<article class=\"tsr-card\"><h1>Please Review Your Entry</h1><div class=\"tsr-alert tsr-alert-error\">{}</div><a href=\"/public/{}\">Back to form</a></article>",
                    escape_html(&err.to_string()),
                    escape_html(&pub_cfg.slug)
                ),
            );
            return (StatusCode::UNPROCESSABLE_ENTITY, Html(html)).into_response();
        }
    };

    let commit_res = (|| -> TesseraResult<()> {
        let mut tx = state.engine.storage.begin_tx()?;
        let bytes = serde_json::to_vec(&parsed.row)
            .map_err(|e| TesseraError::Storage(format!("Serialize public submission: {e}")))?;
        tx.put(&table_schema.name, &pk, &bytes)?;
        state
            .engine
            .indexes
            .index_row_in_tx(tx.as_mut(), &table_schema, &pk, &parsed.row)?;
        let audit = AuditEvent::new(
            generate_trace_id(),
            None,
            AuditActionType::Mutation,
            json!({
                "source": "public_form",
                "slug": pub_cfg.slug,
                "table": table_schema.name,
                "pk": pk,
                "remote_ip": remote_ip,
            }),
        );
        let audit_bytes = serde_json::to_vec(&audit)
            .map_err(|e| TesseraError::Storage(format!("Serialize audit: {e}")))?;
        tx.put("_ai_audit", &audit.id, &audit_bytes)?;
        state.engine.storage.commit_tx(tx)
    })();

    if let Err(err) = commit_res {
        let html = render_public_page_shell(
            &state,
            &pub_cfg.title,
            &format!(
                "<article class=\"tsr-card\"><div class=\"tsr-alert tsr-alert-error\">Could not save submission ({}).</div></article>",
                escape_html(err.error_code())
            ),
        );
        return (StatusCode::INTERNAL_SERVER_ERROR, Html(html)).into_response();
    }

    state.engine.query.invalidate_table(&table_schema.name);
    state
        .engine
        .publish_change(crate::query::PendingChange::insert(
            &table_schema.name,
            &pk,
            parsed.row.clone(),
        ));
    let _ = state
        .engine
        .settings
        .increment_public_submission(&pub_cfg.slug);

    let thanks = pub_cfg
        .success_message
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("Thank you! Your submission has been recorded securely.");

    let html = render_public_page_shell(
        &state,
        &pub_cfg.title,
        &format!(
            "<article class=\"tsr-card\">\n\
<h1>Submission Received</h1>\n\
<div class=\"tsr-alert\" data-status=\"active\">{}</div>\n\
<a href=\"/public/{}\">Submit another response</a>\n\
</article>",
            escape_html(thanks),
            escape_html(&pub_cfg.slug)
        ),
    );
    (StatusCode::CREATED, Html(html)).into_response()
}

// ============================================================================
// Per-DB Web Plugin Runtime Helpers (Bot Guard, Outbound Gateways & OAuth)
// ============================================================================

/// Verifies a Cloudflare Turnstile or hCaptcha response token server-side.
pub async fn verify_bot_guard_token(
    plugins: &WebPluginsConfig,
    token: &str,
    remote_ip: &str,
) -> Result<(), String> {
    if token.trim().is_empty() {
        return Err("Missing bot verification token".into());
    }
    let endpoint = if plugins.bot_guard.provider.eq_ignore_ascii_case("hcaptcha") {
        "https://api.hcaptcha.com/siteverify"
    } else {
        "https://challenges.cloudflare.com/turnstile/v0/siteverify"
    };
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .post(endpoint)
        .form(&[
            ("secret", plugins.bot_guard.secret_key.as_str()),
            ("response", token.trim()),
            ("remoteip", remote_ip),
        ])
        .send()
        .await
        .map_err(|e| format!("Bot guard network error: {e}"))?;
    let json_val: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("Invalid bot guard JSON: {e}"))?;
    if json_val
        .get("success")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        Ok(())
    } else {
        Err("Challenge verification rejected".into())
    }
}

/// Dispatches an outbound email via the database's configured Email Gateway plugin
/// (`resend` API or custom webhook-SMTP HTTP relay).
/// Transparently resolves any `vault://<secret_name>` references inside `WebPluginsConfig`
/// using the owning database's Plane A `VaultManager` (Rule 9).
pub fn resolve_web_plugins_with_vault(
    engine: &crate::query::PlaneAEngine,
    plugins: &WebPluginsConfig,
) -> crate::contracts::TesseraResult<WebPluginsConfig> {
    let mut resolved = plugins.clone();
    resolved.email.api_key = engine.vault.resolve_secret(&plugins.email.api_key)?;
    resolved.messaging.api_key = engine.vault.resolve_secret(&plugins.messaging.api_key)?;
    resolved.oauth.client_secret = engine.vault.resolve_secret(&plugins.oauth.client_secret)?;
    resolved.bot_guard.secret_key = engine.vault.resolve_secret(&plugins.bot_guard.secret_key)?;
    resolved.payments.secret_key = engine.vault.resolve_secret(&plugins.payments.secret_key)?;
    resolved.payments.webhook_secret = engine
        .vault
        .resolve_secret(&plugins.payments.webhook_secret)?;
    Ok(resolved)
}

pub async fn dispatch_email_gateway(
    plugins: &WebPluginsConfig,
    to: &str,
    subject: &str,
    text_body: &str,
) -> Result<String, String> {
    if !plugins.email.enabled {
        return Err("Email gateway plugin is disabled for this database".into());
    }
    let url = if !plugins.email.endpoint_url.trim().is_empty() {
        plugins.email.endpoint_url.trim().to_string()
    } else if plugins.email.provider.eq_ignore_ascii_case("resend") {
        "https://api.resend.com/emails".to_string()
    } else {
        return Err("No email gateway endpoint_url configured".into());
    };
    let from = if plugins.email.from_email.trim().is_empty() {
        "noreply@tessera.local"
    } else {
        plugins.email.from_email.trim()
    };

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(12))
        .build()
        .map_err(|e| e.to_string())?;
    let mut req = client.post(&url).json(&json!({
        "from": from,
        "to": [to],
        "subject": subject,
        "text": text_body,
    }));
    if !plugins.email.api_key.trim().is_empty() {
        req = req.bearer_auth(plugins.email.api_key.trim());
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("Email gateway request failed: {e}"))?;
    if resp.status().is_success() {
        Ok(format!("Sent to {to} (HTTP {})", resp.status().as_u16()))
    } else {
        let code = resp.status();
        let body = resp.text().await.unwrap_or_default();
        Err(format!(
            "Email gateway HTTP {code}: {}",
            body.chars().take(160).collect::<String>()
        ))
    }
}

/// Dispatches an outbound notification via the database's Messaging Gateway plugin
/// (Webhook / Twilio / WhatsApp HTTP relay).
pub async fn dispatch_messaging_gateway(
    plugins: &WebPluginsConfig,
    to: &str,
    message: &str,
) -> Result<String, String> {
    if !plugins.messaging.enabled || plugins.messaging.endpoint_url.trim().is_empty() {
        return Err("Messaging gateway plugin is disabled or missing endpoint_url".into());
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(12))
        .build()
        .map_err(|e| e.to_string())?;
    let mut req = client
        .post(plugins.messaging.endpoint_url.trim())
        .json(&json!({
            "provider": plugins.messaging.provider,
            "from": plugins.messaging.sender_id,
            "to": to,
            "message": message,
        }));
    if !plugins.messaging.api_key.trim().is_empty() {
        req = req.bearer_auth(plugins.messaging.api_key.trim());
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("Messaging gateway failed: {e}"))?;
    if resp.status().is_success() {
        Ok(format!(
            "Delivered to {to} (HTTP {})",
            resp.status().as_u16()
        ))
    } else {
        Err(format!("Messaging gateway HTTP {}", resp.status()))
    }
}

/// `GET /auth/oauth/start` — Redirects to the database's configured OAuth/OIDC provider.
pub async fn oauth_start(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    let plugins = state.engine.settings.get_web_plugins().unwrap_or_default();
    if !plugins.oauth.enabled || plugins.oauth.client_id.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            "OAuth/SSO plugin is not enabled on this database.",
        )
            .into_response();
    }
    let auth_url = if !plugins.oauth.auth_url.trim().is_empty() {
        plugins.oauth.auth_url.trim()
    } else if plugins.oauth.provider.eq_ignore_ascii_case("github") {
        "https://github.com/login/oauth/authorize"
    } else {
        "https://accounts.google.com/o/oauth2/v2/auth"
    };
    let scope = if plugins.oauth.provider.eq_ignore_ascii_case("github") {
        "read:user user:email"
    } else {
        "openid email profile"
    };
    let (st, _code_verifier, code_challenge) = issue_oauth_state();
    let redirect = if plugins.oauth.redirect_uri.trim().is_empty() {
        "http://127.0.0.1:8090/auth/oauth/callback"
    } else {
        plugins.oauth.redirect_uri.trim()
    };
    let target = format!(
        "{auth_url}?response_type=code&client_id={}&redirect_uri={}&scope={}&state={st}&code_challenge={}&code_challenge_method=S256",
        urlencoding::encode(plugins.oauth.client_id.trim()),
        urlencoding::encode(redirect),
        urlencoding::encode(scope),
        urlencoding::encode(&code_challenge),
    );
    let secure = is_https_request(&state.config, &headers);
    let mut state_cookie = Cookie::build((OAUTH_STATE_COOKIE_NAME, st))
        .path("/auth/oauth")
        .http_only(true)
        .same_site(SameSite::Lax);
    if secure {
        state_cookie = state_cookie.secure(true);
    }
    let jar = jar.add(state_cookie.build());
    (jar, Redirect::temporary(&target)).into_response()
}

#[derive(Debug, Deserialize)]
pub struct OAuthCallbackQuery {
    code: Option<String>,
    state: Option<String>,
}

/// `GET /auth/oauth/callback` — Completes OAuth code exchange and issues a Plane A session cookie.
pub async fn oauth_callback(
    State(state): State<Arc<AppState>>,
    Query(q): Query<OAuthCallbackQuery>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    let org = state.engine.settings.get().unwrap_or_default();
    let appearance = state.engine.settings.get_appearance().unwrap_or_default();
    let mut plugins = state.engine.settings.get_web_plugins().unwrap_or_default();
    if !plugins.oauth.client_secret.trim().is_empty() {
        match state
            .engine
            .vault
            .resolve_secret(&plugins.oauth.client_secret)
        {
            Ok(secret) => plugins.oauth.client_secret = secret,
            Err(err) => {
                return (
                    StatusCode::SERVICE_UNAVAILABLE,
                    Html(render_login_page_with_appearance(
                        &org,
                        &appearance,
                        Some(&format!("OAuth client secret unavailable: {err}")),
                    )),
                )
                    .into_response();
            }
        }
    }

    let (Some(code), Some(st)) = (q.code, q.state) else {
        return (
            StatusCode::BAD_REQUEST,
            Html(render_login_page_with_appearance(
                &org,
                &appearance,
                Some("OAuth login cancelled or missing code."),
            )),
        )
            .into_response();
    };
    let cookie_state = jar
        .get(OAUTH_STATE_COOKIE_NAME)
        .map(|c| c.value().to_string())
        .unwrap_or_default();
    let mut clear_oauth_cookie = Cookie::build((OAUTH_STATE_COOKIE_NAME, ""))
        .path("/auth/oauth")
        .http_only(true)
        .same_site(SameSite::Lax)
        .build();
    clear_oauth_cookie.make_removal();
    let jar = jar.add(clear_oauth_cookie);

    if cookie_state.is_empty() || !constant_time_token_eq(&cookie_state, &st) {
        return (
            StatusCode::FORBIDDEN,
            jar,
            Html(render_login_page_with_appearance(
                &org,
                &appearance,
                Some("Invalid or missing OAuth state binding cookie."),
            )),
        )
            .into_response();
    }
    let Some(code_verifier) = consume_oauth_state(&st) else {
        return (
            StatusCode::FORBIDDEN,
            jar,
            Html(render_login_page_with_appearance(
                &org,
                &appearance,
                Some("Invalid or expired OAuth state token."),
            )),
        )
            .into_response();
    };

    let token_url = if !plugins.oauth.token_url.trim().is_empty() {
        plugins.oauth.token_url.trim()
    } else if plugins.oauth.provider.eq_ignore_ascii_case("github") {
        "https://github.com/login/oauth/access_token"
    } else {
        "https://oauth2.googleapis.com/token"
    };
    let userinfo_url = if !plugins.oauth.userinfo_url.trim().is_empty() {
        plugins.oauth.userinfo_url.trim()
    } else if plugins.oauth.provider.eq_ignore_ascii_case("github") {
        "https://api.github.com/user"
    } else {
        "https://openidconnect.googleapis.com/v1/userinfo"
    };
    let redirect = if plugins.oauth.redirect_uri.trim().is_empty() {
        "http://127.0.0.1:8090/auth/oauth/callback"
    } else {
        plugins.oauth.redirect_uri.trim()
    };

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(12))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());

    let token_resp = client
        .post(token_url)
        .header(header::ACCEPT, "application/json")
        .form(&[
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("client_id", plugins.oauth.client_id.trim()),
            ("client_secret", plugins.oauth.client_secret.trim()),
            ("redirect_uri", redirect),
            ("code_verifier", code_verifier.as_str()),
        ])
        .send()
        .await;
    let access_token = match token_resp {
        Ok(r) if r.status().is_success() => {
            r.json::<serde_json::Value>().await.ok().and_then(|v| {
                v.get("access_token")
                    .and_then(|t| t.as_str())
                    .map(String::from)
            })
        }
        _ => None,
    };
    let Some(access_token) = access_token else {
        return (
            StatusCode::BAD_GATEWAY,
            Html(render_login_page_with_appearance(
                &org,
                &appearance,
                Some("OAuth token exchange failed."),
            )),
        )
            .into_response();
    };

    let is_github = plugins.oauth.provider.eq_ignore_ascii_case("github");
    let email = match client
        .get(userinfo_url)
        .header(header::USER_AGENT, "Tessera-OAuth")
        .bearer_auth(&access_token)
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r
            .json::<serde_json::Value>()
            .await
            .ok()
            .and_then(|v| extract_verified_oauth_email(&v, is_github)),
        _ => None,
    };
    let Some(email) = email
        .map(|e| e.trim().to_ascii_lowercase())
        .filter(|e| !e.is_empty())
    else {
        return (
            StatusCode::UNAUTHORIZED,
            Html(render_login_page_with_appearance(
                &org,
                &appearance,
                Some("OAuth provider did not return a verified email address."),
            )),
        )
            .into_response();
    };

    // Match existing active user, or provision under default_role_id if configured
    let users = state.engine.rbac.list_users().unwrap_or_default();
    let user = if let Some(existing) = users
        .into_iter()
        .find(|u| u.email.eq_ignore_ascii_case(&email) && u.active)
    {
        existing
    } else if !plugins.oauth.default_role_id.trim().is_empty() {
        let mut rnd = [0u8; 24];
        rand::rngs::OsRng.fill_bytes(&mut rnd);
        let random_pw = hex::encode(rnd);
        match state.engine.rbac.create_user(
            &email,
            &random_pw,
            plugins.oauth.default_role_id.trim(),
            HashMap::new(),
            false,
        ) {
            Ok(created) => created,
            Err(_) => {
                return (
                    StatusCode::FORBIDDEN,
                    Html(render_login_page_with_appearance(
                        &org,
                        &appearance,
                        Some("Could not provision OAuth account under configured default role."),
                    )),
                )
                    .into_response();
            }
        }
    } else {
        return (
            StatusCode::FORBIDDEN,
            Html(render_login_page_with_appearance(
                &org,
                &appearance,
                Some("No Tessera account matches this email. Ask an Admin to invite you or set a default OAuth role."),
            )),
        )
            .into_response();
    };

    let claims = SessionClaims {
        user_id: user.id,
        email: user.email,
        role_id: user.role_id,
        is_admin: user.is_admin,
        custom: user.claims,
    };
    let token = state.engine.rbac.create_session(claims);
    let secure = is_https_request(&state.config, &headers);
    let jar = jar.add(build_session_cookie_with_secure(token, secure));
    (jar, Redirect::to("/")).into_response()
}

// ============================================================================
// Admin Management Handlers: Public Publishing & Per-DB Web Plugins
// ============================================================================

/// `POST /_admin/public` — Publishes or updates a Public Form or Public Report for this DB.
pub async fn admin_save_public_view(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }
    let form = parse_form_map(&body);
    let dblet_id = form.get("dblet_id").cloned().unwrap_or_default();
    let kind = if form
        .get("kind")
        .map(|k| k.eq_ignore_ascii_case("form"))
        .unwrap_or(false)
    {
        PublicViewKind::Form
    } else {
        PublicViewKind::Report
    };
    let target_table = form
        .get("target_table")
        .cloned()
        .filter(|s| !s.trim().is_empty());

    let raw_slug = form
        .get("slug")
        .filter(|s| !s.trim().is_empty())
        .cloned()
        .or_else(|| target_table.clone())
        .unwrap_or_else(|| "public-view".to_string());
    let slug = normalize_slug(&raw_slug);
    let title = form
        .get("title")
        .filter(|s| !s.trim().is_empty())
        .cloned()
        .unwrap_or_else(|| humanize_table_name(&slug));

    let max_submissions = form
        .get("max_submissions")
        .and_then(|s| s.trim().parse::<u64>().ok())
        .filter(|&n| n > 0);
    let expires_at = form
        .get("expires_at")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let success_message = form
        .get("success_message")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let require_bot_guard = form
        .get("require_bot_guard")
        .map(|v| matches!(v.to_ascii_lowercase().as_str(), "true" | "1" | "on" | "yes"))
        .unwrap_or(false);

    let cfg = PublicViewConfig {
        slug: slug.clone(),
        dblet_id,
        title,
        kind,
        target_table,
        active: true,
        expires_at,
        max_submissions,
        submissions_count: 0,
        require_bot_guard,
        success_message,
    };

    let _ = state.engine.settings.upsert_public_view(cfg);
    render_admin_page_tab(
        &state,
        StatusCode::OK,
        "appearance",
        Some("Public view published."),
        None,
        None,
    )
}

/// `POST /_admin/public/{slug}/delete` — Unpublishes a Public Form or Report.
pub async fn admin_delete_public_view(
    State(state): State<Arc<AppState>>,
    Path(slug): Path<String>,
    jar: CookieJar,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }
    let _ = state.engine.settings.delete_public_view(&slug);
    render_admin_page_tab(
        &state,
        StatusCode::OK,
        "appearance",
        Some(&format!("Unpublished /public/{slug}.")),
        None,
        None,
    )
}

/// `POST /_admin/plugins` — Saves per-DB Opt-In Web Plugins (`_ai_plugins`), preserving
/// existing secret keys when left blank in the Admin form.
pub async fn admin_save_plugins(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }
    let form = parse_form_map(&body);
    let mut cfg = state.engine.settings.get_web_plugins().unwrap_or_default();
    let flag = |k: &str| {
        form.get(k)
            .map(|v| {
                matches!(
                    v.trim().to_ascii_lowercase().as_str(),
                    "true" | "1" | "on" | "yes"
                )
            })
            .unwrap_or(false)
    };
    let set_nonempty = |dst: &mut String, k: &str| {
        if let Some(v) = form.get(k) {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                *dst = trimmed.to_string();
            }
        }
    };

    // Bot Guard
    cfg.bot_guard.enabled = flag("bot_enabled");
    set_nonempty(&mut cfg.bot_guard.provider, "bot_provider");
    set_nonempty(&mut cfg.bot_guard.site_key, "bot_site_key");
    set_nonempty(&mut cfg.bot_guard.secret_key, "bot_secret_key");
    cfg.bot_guard.protect_public_forms = flag("bot_protect_public_forms");
    cfg.bot_guard.protect_login = flag("bot_protect_login");

    // OAuth / SSO
    cfg.oauth.enabled = flag("oauth_enabled");
    set_nonempty(&mut cfg.oauth.provider, "oauth_provider");
    set_nonempty(&mut cfg.oauth.client_id, "oauth_client_id");
    set_nonempty(&mut cfg.oauth.client_secret, "oauth_client_secret");
    set_nonempty(&mut cfg.oauth.redirect_uri, "oauth_redirect_uri");
    if let Some(r) = form.get("oauth_default_role_id") {
        cfg.oauth.default_role_id = r.trim().to_string();
    }

    // Email Gateway
    cfg.email.enabled = flag("email_enabled");
    set_nonempty(&mut cfg.email.provider, "email_provider");
    set_nonempty(&mut cfg.email.endpoint_url, "email_endpoint_url");
    set_nonempty(&mut cfg.email.api_key, "email_api_key");
    set_nonempty(&mut cfg.email.from_email, "email_from_email");

    // Messaging Gateway
    cfg.messaging.enabled = flag("msg_enabled");
    set_nonempty(&mut cfg.messaging.provider, "msg_provider");
    set_nonempty(&mut cfg.messaging.endpoint_url, "msg_endpoint_url");
    set_nonempty(&mut cfg.messaging.api_key, "msg_api_key");
    set_nonempty(&mut cfg.messaging.sender_id, "msg_sender_id");

    // Payment Gateway
    cfg.payments.enabled = flag("pay_enabled");
    set_nonempty(&mut cfg.payments.provider, "pay_provider");
    set_nonempty(&mut cfg.payments.public_key, "pay_public_key");
    set_nonempty(&mut cfg.payments.secret_key, "pay_secret_key");
    set_nonempty(&mut cfg.payments.webhook_secret, "pay_webhook_secret");

    let _ = state.engine.settings.save_web_plugins(&cfg);
    render_admin_page_tab(
        &state,
        StatusCode::OK,
        "appearance",
        Some("Per-DB web plugins saved."),
        None,
        None,
    )
}

// ============================================================================
// Public Front Page Studio (`GET /public`, `GET /` when `frontend_active=true`)
// ============================================================================

fn parse_form_multi_public(body: &[u8]) -> HashMap<String, Vec<String>> {
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    let Ok(text) = std::str::from_utf8(body) else {
        return map;
    };
    for pair in text.split('&') {
        if pair.is_empty() {
            continue;
        }
        let mut parts = pair.splitn(2, '=');
        let k_raw = parts.next().unwrap_or("").replace('+', " ");
        let v_raw = parts.next().unwrap_or("").replace('+', " ");
        if let (Ok(k), Ok(v)) = (urlencoding::decode(&k_raw), urlencoding::decode(&v_raw)) {
            map.entry(k.into_owned()).or_default().push(v.into_owned());
        }
    }
    map
}

fn sanitize_public_href(raw: &str) -> String {
    let t = raw.trim();
    let lower = t.to_ascii_lowercase();
    if t.is_empty() || lower.starts_with("javascript:") || lower.starts_with("data:") {
        "#".to_string()
    } else {
        t.to_string()
    }
}

/// Renders an embedded featured public form (`INSERT`-only, zero `SELECT`) or `<5ms` public report
/// directly inside the Public Front Page.
async fn render_embedded_public_view(state: &AppState, pv: &PublicViewConfig) -> Option<String> {
    if !pv.active || is_expired(pv.expires_at.as_deref()) {
        return None;
    }
    if pv.kind == PublicViewKind::Form {
        if let Some(max) = pv.max_submissions {
            if pv.submissions_count >= max {
                return None;
            }
        }
        let tbl_name = pv.target_table.clone().or_else(|| {
            state
                .engine
                .list_all_dblets()
                .ok()
                .and_then(|all| all.into_iter().find(|d| d.id == pv.dblet_id))
                .and_then(|d| extract_first_mutate_table(&d.html_template))
        })?;
        let table_schema = state.engine.schema.get_table(&tbl_name).ok()?;
        let plugins = state.engine.settings.get_web_plugins().unwrap_or_default();
        let bot_hint = if (pv.require_bot_guard || plugins.bot_guard.protect_public_forms)
            && plugins.bot_guard.enabled
            && !plugins.bot_guard.site_key.trim().is_empty()
        {
            Some((
                plugins.bot_guard.provider.as_str(),
                plugins.bot_guard.site_key.as_str(),
            ))
        } else {
            None
        };
        return Some(render_schema_public_form(
            &pv.slug,
            &pv.title,
            &table_schema,
            bot_hint,
        ));
    }

    // Embedded `<5ms` read-only Public Report
    let dblet = state
        .engine
        .list_all_dblets()
        .ok()
        .and_then(|all| all.into_iter().find(|d| d.id == pv.dblet_id))?;
    let public_claims = SessionClaims {
        user_id: "public-viewer".to_string(),
        email: "public@anonymous".to_string(),
        role_id: dblet.role_id.clone(),
        is_admin: dblet.role_id == "admin",
        custom: HashMap::new(),
    };
    let result = state
        .engine
        .query
        .execute_readonly(&dblet.bound_sql, &public_claims)
        .await
        .ok()?;
    let _ = state.engine.increment_dblet_hit(&dblet.id);
    let rendered = state
        .templates
        .render_dblet(&dblet, &result, &public_claims)
        .ok()?;
    Some(format!(
        "<section>\n<h2>{}</h2>\n{rendered}\n</section>",
        escape_html(&pv.title)
    ))
}

/// Renders the database's branded Public Front Page (styled by Theme Studio + Dark Mode,
/// supporting all 4 layout templates, embedded public forms/reports, and optional compile-once AI HTML).
pub async fn render_public_home_page(state: &AppState, is_logged_in: bool) -> String {
    let org = state.engine.settings.get().unwrap_or_default();
    let appearance = state.engine.settings.get_appearance().unwrap_or_default();
    let home = state.engine.settings.get_public_home().unwrap_or_default();
    let all_public = state
        .engine
        .settings
        .list_public_views()
        .unwrap_or_default();
    let active_public: Vec<PublicViewConfig> = all_public
        .into_iter()
        .filter(|v| v.active && !is_expired(v.expires_at.as_deref()))
        .collect();

    let org_name = escape_html(&org.org_name);
    let initials: String = org
        .org_name
        .split_whitespace()
        .filter_map(|w| w.chars().next())
        .take(2)
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let mark = if initials.is_empty() {
        "T".to_string()
    } else {
        escape_html(&initials)
    };
    let tagline = appearance
        .brand_tagline
        .as_deref()
        .map(|t| format!("<p data-tsr-tagline>{}</p>", escape_html(t)))
        .unwrap_or_default();

    // Top Navigation Bar links (up to 4 published public forms/reports + Dark Mode + Sign in / Workspace)
    let mut nav_links = String::new();
    for pv in active_public.iter().take(4) {
        nav_links.push_str(&format!(
            "<a href=\"/public/{}\">{}</a>",
            escape_html(&pv.slug),
            escape_html(&pv.title)
        ));
    }
    let auth_btn = if is_logged_in {
        "<a href=\"/app\" data-tsr-home-cta>Open Workspace</a>"
    } else {
        "<a href=\"/login\" data-tsr-home-cta>Sign in</a>"
    };

    let nav_html = format!(
        "<header data-tsr-home-nav>\n\
<div data-tsr-brand><span data-tsr-brand-mark>{mark}</span><div><strong>{org_name}</strong>{tagline}</div></div>\n\
<nav data-tsr-home-links aria-label=\"Public site navigation\">\n\
{nav_links}\
<button type=\"button\" class=\"secondary\" data-tsr-theme=\"toggle\" aria-pressed=\"false\">Dark mode</button>\n\
{auth_btn}\n\
</nav>\n\
</header>\n"
    );

    // Embedded Featured Public Forms & Reports (strictly zero SELECT on forms, <5ms on reports)
    let mut embedded_html = String::new();
    for slug in &home.featured_public_slugs {
        let norm = normalize_slug(slug);
        if let Some(pv) = active_public.iter().find(|v| v.slug == norm) {
            if let Some(frag) = render_embedded_public_view(state, pv).await {
                embedded_html.push_str(&frag);
                embedded_html.push('\n');
            }
        }
    }

    // Optional Public Directory of all active `/public/{slug}` links
    let directory_html = if home.show_public_directory && !active_public.is_empty() {
        let mut cards = String::new();
        for pv in &active_public {
            let pslug = escape_html(&pv.slug);
            let ptitle = escape_html(&pv.title);
            let badge = if pv.kind == PublicViewKind::Form {
                "Public Form"
            } else {
                "Live Report"
            };
            let btn_lbl = if pv.kind == PublicViewKind::Form {
                "Open Form &rarr;"
            } else {
                "View Report &rarr;"
            };
            cards.push_str(&format!(
                "<article class=\"tsr-card\">\n\
<span class=\"tsr-badge\" data-status=\"active\">{badge}</span>\n\
<h3>{ptitle}</h3>\n\
<div class=\"tsr-actions\"><a href=\"/public/{pslug}\">{btn_lbl}</a></div>\n\
</article>\n"
            ));
        }
        format!(
            "<section>\n<h2>Public Services &amp; Live Reports</h2>\n<div class=\"tsr-grid\">\n{cards}</div>\n</section>\n"
        )
    } else {
        String::new()
    };

    // Main content: optional compile-once AI-enhanced HTML OR structured layout template
    let main_content = if let Some(ai_html) = home
        .ai_enhanced_html
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        format!("{ai_html}\n{embedded_html}{directory_html}")
    } else {
        let hero_title = if home.hero_title.trim().is_empty() {
            org.org_name.clone()
        } else {
            home.hero_title.clone()
        };
        let eyebrow_html = if home.eyebrow.trim().is_empty() {
            String::new()
        } else {
            format!(
                "<div><span class=\"tsr-badge\" data-status=\"active\">{}</span></div>",
                escape_html(&home.eyebrow)
            )
        };
        let subtitle_html = if home.hero_subtitle.trim().is_empty() {
            String::new()
        } else {
            format!("<p>{}</p>", escape_html(&home.hero_subtitle))
        };
        let mut cta_html = String::new();
        if !home.primary_cta_label.trim().is_empty() {
            cta_html.push_str(&format!(
                "<a href=\"{}\" data-tsr-home-cta>{}</a>",
                escape_html(&sanitize_public_href(&home.primary_cta_url)),
                escape_html(&home.primary_cta_label)
            ));
        }
        if !home.secondary_cta_label.trim().is_empty() {
            cta_html.push_str(&format!(
                "<a href=\"{}\" data-tsr-home-cta-alt>{}</a>",
                escape_html(&sanitize_public_href(&home.secondary_cta_url)),
                escape_html(&home.secondary_cta_label)
            ));
        }
        let cta_row = if cta_html.is_empty() {
            String::new()
        } else {
            format!("<div class=\"tsr-actions\">{cta_html}</div>")
        };

        let hero_html = format!(
            "<section data-tsr-hero>\n{eyebrow_html}\n<h1>{}</h1>\n{subtitle_html}\n{cta_row}\n</section>\n",
            escape_html(&hero_title)
        );

        let mut features_cards = String::new();
        for f in &home.features {
            if f.title.trim().is_empty() && f.description.trim().is_empty() {
                continue;
            }
            let link_part = match (
                f.link_label.as_deref().filter(|s| !s.trim().is_empty()),
                f.link_url.as_deref().filter(|s| !s.trim().is_empty()),
            ) {
                (Some(lbl), Some(url)) => format!(
                    "<div class=\"tsr-actions\"><a href=\"{}\">{} &rarr;</a></div>",
                    escape_html(&sanitize_public_href(url)),
                    escape_html(lbl)
                ),
                _ => String::new(),
            };
            features_cards.push_str(&format!(
                "<article class=\"tsr-card\">\n<h3>{}</h3>\n<p>{}</p>\n{link_part}\n</article>\n",
                escape_html(&f.title),
                escape_html(&f.description),
            ));
        }
        let features_section = if features_cards.is_empty() {
            String::new()
        } else {
            format!("<section class=\"tsr-grid\">\n{features_cards}</section>\n")
        };

        match home.template.as_str() {
            "service-portal" => {
                format!("{hero_html}{directory_html}{embedded_html}{features_section}")
            }
            "live-dashboard" => {
                format!("{hero_html}{embedded_html}{directory_html}{features_section}")
            }
            "minimal-editorial" => {
                format!("{hero_html}{embedded_html}{directory_html}")
            }
            _ => {
                // Default: "saas-landing"
                format!("{hero_html}{features_section}{embedded_html}{directory_html}")
            }
        }
    };

    let footer_copy = if home.footer_text.trim().is_empty() {
        format!("Powered by {} — Built on Tessera", org.org_name)
    } else {
        home.footer_text.clone()
    };
    let footer_html = format!(
        "<footer data-tsr-home-footer>\n<span>{}</span>\n<div class=\"tsr-actions\"><a href=\"/login\">Team Sign in</a> <a href=\"/help\">User Guide</a></div>\n</footer>",
        escape_html(&footer_copy)
    );

    let safe_tpl = escape_html(&home.template);
    let body = format!(
        "<div data-tsr-home data-home-tpl=\"{safe_tpl}\">\n{nav_html}{main_content}{footer_html}\n</div>"
    );

    render_document_with_appearance(&org.org_name, &body, &appearance)
}

/// `GET /public` — Always serves/previews the database's Public Front Page.
pub async fn public_home_get(State(state): State<Arc<AppState>>, jar: CookieJar) -> Response {
    let is_logged_in = extract_claims(&state, &jar).is_some();
    (
        StatusCode::OK,
        Html(render_public_home_page(&state, is_logged_in).await),
    )
        .into_response()
}

/// `POST /_admin/public-home` — Saves the Public Front Page layout template, content fields,
/// featured embedded `/public/{slug}` views, and `frontend_active` toggle.
pub async fn admin_save_public_home(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }
    let multi = parse_form_multi_public(&body);
    let get_one = |k: &str| {
        multi
            .get(k)
            .and_then(|v| v.first())
            .cloned()
            .unwrap_or_default()
    };
    let flag = |k: &str| {
        matches!(
            get_one(k).trim().to_ascii_lowercase().as_str(),
            "true" | "1" | "on" | "yes"
        )
    };

    let mut cfg = state.engine.settings.get_public_home().unwrap_or_default();
    let tpl = get_one("template");
    if !tpl.trim().is_empty() {
        cfg.template = tpl.trim().to_string();
    }
    cfg.eyebrow = get_one("eyebrow").trim().to_string();
    cfg.hero_title = get_one("hero_title").trim().to_string();
    cfg.hero_subtitle = get_one("hero_subtitle").trim().to_string();
    cfg.primary_cta_label = get_one("primary_cta_label").trim().to_string();
    cfg.primary_cta_url = get_one("primary_cta_url").trim().to_string();
    cfg.secondary_cta_label = get_one("secondary_cta_label").trim().to_string();
    cfg.secondary_cta_url = get_one("secondary_cta_url").trim().to_string();
    cfg.footer_text = get_one("footer_text").trim().to_string();
    cfg.show_public_directory = flag("show_public_directory");

    // 3 structured feature cards
    let mut features = Vec::new();
    for idx in 1..=3 {
        let title = get_one(&format!("f{idx}_title")).trim().to_string();
        let desc = get_one(&format!("f{idx}_desc")).trim().to_string();
        let link_label = get_one(&format!("f{idx}_link_label")).trim().to_string();
        let link_url = get_one(&format!("f{idx}_link_url")).trim().to_string();
        if !title.is_empty() || !desc.is_empty() {
            features.push(PublicHomeFeature {
                title,
                description: desc,
                link_label: (!link_label.is_empty()).then_some(link_label),
                link_url: (!link_url.is_empty()).then_some(link_url),
            });
        }
    }
    cfg.features = features;

    // Featured `/public/{slug}` forms/reports embedded directly on the homepage
    cfg.featured_public_slugs = multi
        .get("featured_slug")
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|s| normalize_slug(&s))
        .filter(|s| !s.is_empty())
        .collect();

    if let Err(err) = state.engine.settings.save_public_home(&cfg) {
        return render_admin_page(
            &state,
            error_status_code(&err),
            None,
            Some(&err.to_string()),
        );
    }

    // Also sync `frontend_active` so Admins can publish/unpublish `/` in one click!
    let mut org = state.engine.settings.get().unwrap_or_default();
    org.frontend_active = flag("frontend_active");
    let _ = state.engine.settings.save(&org);

    let msg = if org.frontend_active {
        "Public Front Page saved and LIVE on `/` (preview anytime at `/public`)."
    } else {
        "Public Front Page template saved (preview at `/public`; check 'Enable Public Front Page on /' when ready to go live)."
    };
    render_admin_page_tab(&state, StatusCode::OK, "appearance", Some(msg), None, None)
}

/// `POST /_admin/public-home/enhance` — Uses Plane B ONCE to compile a custom Theme-Contract-v1
/// front-page layout from a plain-English prompt, validates it with `ThemeContractLinter` (strict
/// zero-script/zero-inline-style AST lint), and caches it in `_ai_settings` for `<5ms` serving.
pub async fn admin_enhance_public_home(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }
    let form = parse_form_map(&body);
    let prompt = form.get("prompt").cloned().unwrap_or_default();
    if prompt.trim().is_empty() {
        return render_admin_page(
            &state,
            StatusCode::BAD_REQUEST,
            None,
            Some("Enter a plain-English prompt describing how to enhance your Public Front Page."),
        );
    }
    let org = state.engine.settings.get().unwrap_or_default();
    let Some(inf_cfg) = org.inference else {
        return render_admin_page(
            &state,
            StatusCode::BAD_REQUEST,
            None,
            Some("Configure an Inference Engine in Section 1 before enhancing the front page with AI, or use the zero-code templates directly."),
        );
    };

    let mut cfg: PublicHomeConfig = state.engine.settings.get_public_home().unwrap_or_default();
    let current_summary = format!(
        "Template: {}, Hero: '{}', Subtitle: '{}'",
        cfg.template, cfg.hero_title, cfg.hero_subtitle
    );
    let public_links: String = state
        .engine
        .settings
        .list_public_views()
        .unwrap_or_default()
        .into_iter()
        .filter(|v| v.active)
        .map(|v| format!("- /public/{} ({:?}: {})", v.slug, v.kind, v.title))
        .collect::<Vec<_>>()
        .join("\n");

    let provider = HttpInferenceProvider::new(inf_cfg);
    let html = match provider
        .compile_public_home(&org.org_name, &current_summary, &public_links, &prompt)
        .await
    {
        Ok(h) => h,
        Err(err) => {
            return render_admin_page(
                &state,
                StatusCode::BAD_GATEWAY,
                None,
                Some(&format!("AI front-page enhancement failed: {err}")),
            );
        }
    };

    // Enforce strict Theme Contract v1 AST linter (blocks <script>, <style>, on*, invented classes)
    if let Err(err) = ThemeContractLinter::validate_template_html(&html) {
        return render_admin_page(
            &state,
            StatusCode::UNPROCESSABLE_ENTITY,
            None,
            Some(&format!(
                "AI front-page HTML failed Theme Contract v1 safety check: {err}"
            )),
        );
    }

    cfg.ai_enhanced_html = Some(html);
    cfg.ai_prompt_used = Some(prompt.trim().to_string());
    let _ = state.engine.settings.save_public_home(&cfg);

    render_admin_page_tab(
        &state,
        StatusCode::OK,
        "appearance",
        Some("AI-enhanced Public Front Page compiled, AST-validated, and cached for <5ms serving! Preview at /public."),
        None,
        None,
    )
}

/// `POST /_admin/public-home/reset-ai` — Clears any AI-enhanced HTML override and restores
/// the structured layout template instantly.
pub async fn admin_reset_public_home_ai(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }
    let mut cfg = state.engine.settings.get_public_home().unwrap_or_default();
    cfg.ai_enhanced_html = None;
    cfg.ai_prompt_used = None;
    let _ = state.engine.settings.save_public_home(&cfg);
    render_admin_page_tab(
        &state,
        StatusCode::OK,
        "appearance",
        Some("Reset Public Front Page to your structured layout template."),
        None,
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    use crate::contracts::{Dblet, DbletOutputFormat, RowMap};
    use crate::query::PlaneAEngine;
    use crate::server::{build_router, ServerConfig};

    #[test]
    fn rate_limiter_blocks_above_cap_and_allows_fresh_keys() {
        let k = format!("test-rate-{}", generate_trace_id());
        assert!(check_rate_limit(&k, 2));
        assert!(check_rate_limit(&k, 2));
        assert!(!check_rate_limit(&k, 2));
    }

    #[tokio::test]
    async fn public_form_inserts_anonymously_enforces_checks_and_never_leaks_rows() {
        let dir = tempfile::tempdir().unwrap();
        let engine = Arc::new(PlaneAEngine::open(dir.path().join("pub.tsr")).unwrap());
        engine
            .schema
            .apply_ddl(
                "CREATE TABLE leads (\
                 id TEXT PRIMARY KEY,\
                 name TEXT NOT NULL,\
                 email TEXT NOT NULL,\
                 budget REAL NOT NULL CHECK (budget > 0)\
                 );",
            )
            .unwrap();
        // Seed a private existing lead that must NEVER leak into the public form HTML.
        let mut seed = RowMap::new();
        seed.insert("id".into(), json!("lead-secret-1"));
        seed.insert("name".into(), json!("TOP_SECRET_VIP_CLIENT"));
        seed.insert("email".into(), json!("vip@secret.example"));
        seed.insert("budget".into(), json!(99999.0));
        let mut tx = engine.storage.begin_tx().unwrap();
        tx.put(
            "leads",
            "lead-secret-1",
            &serde_json::to_vec(&seed).unwrap(),
        )
        .unwrap();
        engine.storage.commit_tx(tx).unwrap();

        engine
            .settings
            .upsert_public_view(PublicViewConfig {
                slug: "lead-intake".into(),
                dblet_id: String::new(),
                title: "Contact Sales".into(),
                kind: PublicViewKind::Form,
                target_table: Some("leads".into()),
                active: true,
                expires_at: None,
                max_submissions: Some(1),
                submissions_count: 0,
                require_bot_guard: false,
                success_message: Some("Thanks for reaching out!".into()),
            })
            .unwrap();

        let state = Arc::new(AppState::new(
            Arc::clone(&engine),
            ServerConfig::default(),
            None,
        ));
        let app = build_router(state);

        // 1. Anonymous GET returns 200 with form inputs and ZERO leaked rows
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/public/lead-intake")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = String::from_utf8(
            resp.into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes()
                .to_vec(),
        )
        .unwrap();
        assert!(body.contains("Contact Sales"));
        assert!(body.contains("action=\"/public/lead-intake/submit\""));
        assert!(!body.contains("TOP_SECRET_VIP_CLIENT"));

        // 2. Invalid CHECK constraint (budget = -10) is rejected with 422
        let bad = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/public/lead-intake/submit")
                    .header("content-type", "application/x-www-form-urlencoded")
                    .body(Body::from("name=Alice&email=a@b.co&budget=-10"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(bad.status(), StatusCode::UNPROCESSABLE_ENTITY);

        // 3. Valid anonymous submission succeeds (201) and persists atomically
        let ok = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/public/lead-intake/submit")
                    .header("content-type", "application/x-www-form-urlencoded")
                    .body(Body::from("name=Alice&email=alice@example.com&budget=500"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(ok.status(), StatusCode::CREATED);
        let ok_html =
            String::from_utf8(ok.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
        assert!(ok_html.contains("Thanks for reaching out!"));
        assert_eq!(engine.storage.scan_rows("leads").unwrap().len(), 2);

        // 4. Second submission hits max_submissions=1 cap and returns 410 GONE
        let capped = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/public/lead-intake/submit")
                    .header("content-type", "application/x-www-form-urlencoded")
                    .body(Body::from("name=Bob&email=bob@example.com&budget=250"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(capped.status(), StatusCode::GONE);
    }

    #[tokio::test]
    async fn public_report_hydrates_anonymously_and_respects_expiration() {
        let dir = tempfile::tempdir().unwrap();
        let engine = Arc::new(PlaneAEngine::open(dir.path().join("rep.tsr")).unwrap());
        engine
            .schema
            .apply_ddl("CREATE TABLE stats (id TEXT PRIMARY KEY, metric TEXT NOT NULL, val INTEGER NOT NULL);")
            .unwrap();
        let mut row = RowMap::new();
        row.insert("id".into(), json!("s1"));
        row.insert("metric".into(), json!("Uptime"));
        row.insert("val".into(), json!(99));
        let mut tx = engine.storage.begin_tx().unwrap();
        tx.put("stats", "s1", &serde_json::to_vec(&row).unwrap())
            .unwrap();
        engine.storage.commit_tx(tx).unwrap();

        let dblet = Dblet {
            id: "dbl-pub-stats".into(),
            slug: "public-stats".into(),
            role_id: "admin".into(),
            prompt_text: "Public Stats".into(),
            bound_sql: "SELECT metric, val FROM stats".into(),
            html_template: "<article class=\"tsr-card\"><table>{% for r in rows %}<tr><td>{{ r.metric }}</td><td>{{ r.val }}</td></tr>{% endfor %}</table></article>".into(),
            output_format: DbletOutputFormat::Html,
            is_pinned: false,
            hit_count: 0,
            schema_version: 1,
        };
        engine.save_dblet(&dblet).unwrap();

        engine
            .settings
            .upsert_public_view(PublicViewConfig {
                slug: "status-board".into(),
                dblet_id: dblet.id.clone(),
                title: "Live Status".into(),
                kind: PublicViewKind::Report,
                target_table: None,
                active: true,
                expires_at: None,
                max_submissions: None,
                submissions_count: 0,
                require_bot_guard: false,
                success_message: None,
            })
            .unwrap();

        let state = Arc::new(AppState::new(
            Arc::clone(&engine),
            ServerConfig::default(),
            None,
        ));
        let app = build_router(state);

        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/public/status-board")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let html = String::from_utf8(
            resp.into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes()
                .to_vec(),
        )
        .unwrap();
        assert!(html.contains("Uptime"));
        assert!(html.contains("99"));

        // Mark expired -> 410 GONE
        engine
            .settings
            .upsert_public_view(PublicViewConfig {
                slug: "status-board".into(),
                dblet_id: dblet.id,
                title: "Live Status".into(),
                kind: PublicViewKind::Report,
                target_table: None,
                active: true,
                expires_at: Some("2020-01-01".into()),
                max_submissions: None,
                submissions_count: 0,
                require_bot_guard: false,
                success_message: None,
            })
            .unwrap();

        let expired = app
            .oneshot(
                Request::builder()
                    .uri("/public/status-board")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(expired.status(), StatusCode::GONE);
    }

    #[tokio::test]
    async fn public_front_page_respects_frontend_active_and_embeds_featured_form_and_report() {
        let dir = tempfile::tempdir().unwrap();
        let engine = Arc::new(PlaneAEngine::open(dir.path().join("home.tsr")).unwrap());
        // Create at least one user so `/` moves past first-boot setup lock
        engine
            .rbac
            .create_user(
                "admin@idlelo.test",
                "password1234",
                "admin",
                HashMap::new(),
                true,
            )
            .unwrap();
        engine
            .schema
            .apply_ddl(
                "CREATE TABLE inquiries (id TEXT PRIMARY KEY, name TEXT NOT NULL);\n\
                 CREATE TABLE metrics (id TEXT PRIMARY KEY, kpi TEXT NOT NULL, val INTEGER NOT NULL);",
            )
            .unwrap();
        // Seed private inquiry that MUST NOT leak, plus public metric
        let mut tx = engine.storage.begin_tx().unwrap();
        let mut secret_inq = RowMap::new();
        secret_inq.insert("id".into(), json!("inq-1"));
        secret_inq.insert("name".into(), json!("PRIVATE_INQUIRY_NEVER_LEAK"));
        tx.put(
            "inquiries",
            "inq-1",
            &serde_json::to_vec(&secret_inq).unwrap(),
        )
        .unwrap();
        let mut met = RowMap::new();
        met.insert("id".into(), json!("m1"));
        met.insert("kpi".into(), json!("Orders Shipped"));
        met.insert("val".into(), json!(420));
        tx.put("metrics", "m1", &serde_json::to_vec(&met).unwrap())
            .unwrap();
        engine.storage.commit_tx(tx).unwrap();

        engine
            .save_dblet(&Dblet {
                id: "dbl-home-metrics".into(),
                slug: "home-metrics".into(),
                role_id: "admin".into(),
                prompt_text: "Home Metrics".into(),
                bound_sql: "SELECT kpi, val FROM metrics".into(),
                html_template: "<div class=\"tsr-grid\">{% for r in rows %}<div class=\"tsr-kpi\"><span>{{ r.kpi }}</span><strong>{{ r.val }}</strong></div>{% endfor %}</div>".into(),
                output_format: DbletOutputFormat::Html,
                is_pinned: false,
                hit_count: 0,
                schema_version: 1,
            })
            .unwrap();

        engine
            .settings
            .upsert_public_view(PublicViewConfig {
                slug: "contact-us".into(),
                dblet_id: String::new(),
                title: "Contact Us".into(),
                kind: PublicViewKind::Form,
                target_table: Some("inquiries".into()),
                active: true,
                expires_at: None,
                max_submissions: None,
                submissions_count: 0,
                require_bot_guard: false,
                success_message: None,
            })
            .unwrap();
        engine
            .settings
            .upsert_public_view(PublicViewConfig {
                slug: "live-kpis".into(),
                dblet_id: "dbl-home-metrics".into(),
                title: "Live KPIs".into(),
                kind: PublicViewKind::Report,
                target_table: None,
                active: true,
                expires_at: None,
                max_submissions: None,
                submissions_count: 0,
                require_bot_guard: false,
                success_message: None,
            })
            .unwrap();

        engine
            .settings
            .save_public_home(&PublicHomeConfig {
                template: "saas-landing".into(),
                eyebrow: "Welcome".into(),
                hero_title: "Idlelo Public Portal".into(),
                hero_subtitle: "Fast transparent operations.".into(),
                primary_cta_label: "Contact Us".into(),
                primary_cta_url: "/public/contact-us".into(),
                secondary_cta_label: "Team Login".into(),
                secondary_cta_url: "/login".into(),
                features: vec![PublicHomeFeature {
                    title: "24/7 Intake".into(),
                    description: "Submit requests anytime.".into(),
                    link_label: None,
                    link_url: None,
                }],
                featured_public_slugs: vec!["live-kpis".into(), "contact-us".into()],
                show_public_directory: true,
                footer_text: "© 2026 Idlelo Ltd".into(),
                ai_enhanced_html: None,
                ai_prompt_used: None,
            })
            .unwrap();

        let state = Arc::new(AppState::new(
            Arc::clone(&engine),
            ServerConfig::default(),
            None,
        ));
        let app = build_router(state);

        // 1. Default frontend_active=false -> GET / serves Sign in page, NOT public landing
        let private_root = app
            .clone()
            .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(private_root.status(), StatusCode::OK);
        let priv_html = String::from_utf8(
            private_root
                .into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes()
                .to_vec(),
        )
        .unwrap();
        assert!(priv_html.contains("action=\"/login\""));
        assert!(!priv_html.contains("Idlelo Public Portal"));

        // 2. Preview at GET /public always works even before flipping frontend_active=true!
        let preview = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/public")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(preview.status(), StatusCode::OK);
        let prev_html = String::from_utf8(
            preview
                .into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes()
                .to_vec(),
        )
        .unwrap();
        assert!(prev_html.contains("Idlelo Public Portal"));
        assert!(prev_html.contains("Orders Shipped"));
        assert!(prev_html.contains("420"));
        assert!(prev_html.contains("action=\"/public/contact-us/submit\""));
        assert!(!prev_html.contains("PRIVATE_INQUIRY_NEVER_LEAK"));

        // 3. Flip frontend_active=true -> unauthenticated GET / serves the Public Front Page!
        let mut org = engine.settings.get().unwrap();
        org.frontend_active = true;
        engine.settings.save(&org).unwrap();

        let live_root = app
            .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(live_root.status(), StatusCode::OK);
        let live_html = String::from_utf8(
            live_root
                .into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes()
                .to_vec(),
        )
        .unwrap();
        assert!(live_html.contains("Idlelo Public Portal"));
        assert!(live_html.contains("data-home-tpl=\"saas-landing\""));
        assert!(live_html.contains("Orders Shipped"));
        assert!(!live_html.contains("PRIVATE_INQUIRY_NEVER_LEAK"));
    }
}
