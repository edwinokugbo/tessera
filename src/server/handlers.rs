//! Public & authenticated user routes: static/theme assets, login/logout, blank-slate shell,
//! `<5ms` fast-path DBlet hydration (`GET /view/{slug}`), prompt compilation (`POST /prompt`),
//! fast-path mutations (`POST /mutate/{table}`), and opt-in MCP (`POST /_mcp`).

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::Json;
use axum_extra::extract::CookieJar;
use serde::Deserialize;

use crate::ai::{DbletCompiler, HttpInferenceProvider, SemanticErrorInterceptor};
use crate::assets::{HTMX_JS, TESSERA_BASE_CSS};
use crate::contracts::{
    normalize_slug, ErrorSink, McpBridge, RbacGuard, ReadOnlyQueryExecutor, SessionClaims,
    StorageProvider, TesseraError,
};
use crate::mcp::McpServer;
use crate::server::api_v1::{resolve_client_ip, PeerIp};
use crate::server::coerce::{error_status_code, parse_mutation_payload};
use crate::server::command::parse_slash_command;
use crate::server::html::{
    escape_html, humanize_table_name, render_locked_setup_notice, render_login_page_with_plugins,
    render_sanitized_error_html, render_shell,
};
use crate::server::public_portal::verify_bot_guard_token;
use crate::server::session::{
    build_clear_session_cookie_with_secure, build_session_cookie_with_secure, is_https_request,
    SESSION_COOKIE_NAME,
};
use crate::server::AppState;

/// Extracts authenticated `SessionClaims` from the `tsr_session` cookie, if valid.
pub fn extract_claims(state: &AppState, jar: &CookieJar) -> Option<SessionClaims> {
    let token = jar.get(SESSION_COOKIE_NAME)?.value();
    state.engine.rbac.validate_session(token)
}

/// Requires an authenticated session, returning `401 Unauthorized` otherwise.
pub fn require_auth(state: &AppState, jar: &CookieJar) -> Result<SessionClaims, Response> {
    match extract_claims(state, jar) {
        Some(claims) => Ok(claims),
        None => Err((
            StatusCode::UNAUTHORIZED,
            Html(
                "<div class=\"tsr-alert tsr-alert-error\" role=\"alert\">Authentication required. Please <a href=\"/login\">sign in</a>.</div>"
                    .to_string(),
            ),
        )
            .into_response()),
    }
}

/// Requires an authenticated Admin session (`401` if unauthenticated, `403` if non-admin).
pub fn require_admin(state: &AppState, jar: &CookieJar) -> Result<SessionClaims, Response> {
    let claims = require_auth(state, jar)?;
    if !claims.is_admin {
        return Err((
            StatusCode::FORBIDDEN,
            Html(
                "<div class=\"tsr-alert tsr-alert-error\" role=\"alert\">Administrator privileges required.</div>"
                    .to_string(),
            ),
        )
            .into_response());
    }
    Ok(claims)
}

fn is_htmx_request(headers: &HeaderMap) -> bool {
    headers
        .get("hx-request")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.eq_ignore_ascii_case("true"))
        .unwrap_or(false)
}

fn wants_json(headers: &HeaderMap) -> bool {
    headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.to_ascii_lowercase().contains("application/json"))
        .unwrap_or(false)
}

/// `GET /assets/htmx.js` — offline embedded hypermedia runtime.
pub async fn asset_htmx_js() -> impl IntoResponse {
    (
        StatusCode::OK,
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/javascript; charset=utf-8"),
            ),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-cache")),
        ],
        HTMX_JS,
    )
}

/// `GET /assets/tessera.css` — embedded Theme Contract v1 base stylesheet.
pub async fn asset_tessera_css() -> impl IntoResponse {
    (
        StatusCode::OK,
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/css; charset=utf-8"),
            ),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-cache")),
        ],
        TESSERA_BASE_CSS,
    )
}

/// `GET /assets/theme.css` — dynamically rendered Theme Contract v1 CSS tokens + `custom_css`
/// from `_ai_settings` (Gate 6.2 instant global re-theming with zero DBlet recompilation).
pub async fn asset_theme_css(State(state): State<Arc<AppState>>) -> Response {
    match state.engine.settings.render_theme_css() {
        Ok(css) => (
            StatusCode::OK,
            [
                (
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("text/css; charset=utf-8"),
                ),
                (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
            ],
            css,
        )
            .into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("/* theme render error: {} */", err.error_code()),
        )
            .into_response(),
    }
}

fn render_db_login_html(state: &AppState, error_msg: Option<&str>) -> String {
    let org = state.engine.settings.get().unwrap_or_default();
    let appearance = state.engine.settings.get_appearance().unwrap_or_default();
    let plugins = state.engine.settings.get_web_plugins().unwrap_or_default();
    let oauth_provider = (plugins.oauth.enabled && !plugins.oauth.client_id.trim().is_empty())
        .then_some(plugins.oauth.provider.as_str());
    let bot_hint = (plugins.bot_guard.enabled
        && plugins.bot_guard.protect_login
        && !plugins.bot_guard.site_key.trim().is_empty())
    .then_some((
        plugins.bot_guard.provider.as_str(),
        plugins.bot_guard.site_key.as_str(),
    ));
    render_login_page_with_plugins(&org, &appearance, oauth_provider, bot_hint, error_msg)
}

/// `GET /` — Locked setup notice (if no users), Public Front Page (if `frontend_active` and
/// unauthenticated), blank login page (if private & unauthenticated), or Thin Frontend Shell.
pub async fn index(State(state): State<Arc<AppState>>, jar: CookieJar) -> Response {
    let org = state.engine.settings.get().unwrap_or_default();
    let appearance = state.engine.settings.get_appearance().unwrap_or_default();
    let has_users = state.engine.rbac.has_any_users().unwrap_or(false);
    if !has_users {
        return (StatusCode::OK, Html(render_locked_setup_notice(&org))).into_response();
    }

    let Some(claims) = extract_claims(&state, &jar) else {
        if org.frontend_active {
            return (
                StatusCode::OK,
                Html(crate::server::public_portal::render_public_home_page(&state, false).await),
            )
                .into_response();
        }
        return (StatusCode::OK, Html(render_db_login_html(&state, None))).into_response();
    };

    render_workspace_shell_response(&state, &org, &appearance, claims)
}

/// `GET /app` — Direct authenticated workspace entry (redirects to `/login` when signed out).
pub async fn app_workspace(State(state): State<Arc<AppState>>, jar: CookieJar) -> Response {
    let org = state.engine.settings.get().unwrap_or_default();
    let appearance = state.engine.settings.get_appearance().unwrap_or_default();
    if !state.engine.rbac.has_any_users().unwrap_or(false) {
        return (StatusCode::OK, Html(render_locked_setup_notice(&org))).into_response();
    }
    let Some(claims) = extract_claims(&state, &jar) else {
        return Redirect::to("/login").into_response();
    };
    render_workspace_shell_response(&state, &org, &appearance, claims)
}

fn render_workspace_shell_response(
    state: &AppState,
    org: &crate::contracts::OrgSettings,
    appearance: &crate::settings::ThemeAppearance,
    claims: SessionClaims,
) -> Response {
    let dblets = state
        .engine
        .list_dblets_for_role(&claims.role_id)
        .unwrap_or_default();
    let pinned: Vec<_> = dblets.into_iter().filter(|d| d.is_pinned).collect();
    let can_compile = claims.is_admin
        || state
            .engine
            .rbac
            .get_role(&claims.role_id)
            .ok()
            .flatten()
            .map(|r| r.can_compile_dblets)
            .unwrap_or(false);

    let areas = available_areas_for_user(state, &claims);
    let sidebar_groups = state
        .engine
        .settings
        .get_sidebar_groups()
        .unwrap_or_default();

    (
        StatusCode::OK,
        Html(render_shell(
            org,
            appearance,
            &claims,
            &pinned,
            &sidebar_groups,
            can_compile,
            &areas,
            "",
            None,
        )),
    )
        .into_response()
}

/// Returns human-readable labels for the business tables this user's role is permitted to access
/// (strictly RBAC-filtered; never includes `_ai_*` system tables or raw DDL).
fn available_areas_for_user(state: &AppState, claims: &SessionClaims) -> Vec<String> {
    let schema = state.engine.schema.get_schema().unwrap_or_default();
    let allowed = state
        .engine
        .rbac
        .resolve_allowed_tables(claims)
        .ok()
        .flatten();
    let mut table_names: Vec<String> = match allowed {
        None => schema.tables.into_iter().map(|t| t.name).collect(),
        Some(list) => schema
            .tables
            .into_iter()
            .filter(|t| {
                list.iter()
                    .any(|a| a == "*" || a.eq_ignore_ascii_case(&t.name))
            })
            .map(|t| t.name)
            .collect(),
    };
    table_names.sort();
    table_names
        .into_iter()
        .map(|t| humanize_table_name(&t))
        .collect()
}

/// `GET /login` — Blank-slate login form.
pub async fn login_get(State(state): State<Arc<AppState>>, jar: CookieJar) -> Response {
    let org = state.engine.settings.get().unwrap_or_default();
    let has_users = state.engine.rbac.has_any_users().unwrap_or(false);
    if !has_users {
        return (StatusCode::OK, Html(render_locked_setup_notice(&org))).into_response();
    }
    if extract_claims(&state, &jar).is_some() {
        return Redirect::to("/").into_response();
    }
    (StatusCode::OK, Html(render_db_login_html(&state, None))).into_response()
}

#[derive(Debug, Deserialize)]
pub struct LoginForm {
    pub email: String,
    pub password: String,
    #[serde(default)]
    pub bot_guard_token: Option<String>,
}

/// `POST /login` — Argon2id authentication setting an `HttpOnly; SameSite=Lax` cookie (Gate 3.7).
pub async fn login_post(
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
        .check(&format!("login:ip:{ip_key}"), 10)
    {
        if wants_json(&headers) {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                Json(serde_json::json!({ "error": "Too many login attempts. Please wait a minute and try again." })),
            )
                .into_response();
        }
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Html(render_db_login_html(
                &state,
                Some("Too many login attempts. Please wait a minute and try again."),
            )),
        )
            .into_response();
    }

    let form: LoginForm = if headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|ct| ct.to_ascii_lowercase().contains("application/json"))
        .unwrap_or(false)
    {
        match serde_json::from_slice(&body) {
            Ok(f) => f,
            Err(_) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Html(render_db_login_html(&state, Some("Invalid login request."))),
                )
                    .into_response();
            }
        }
    } else {
        match serde_urlencoded_login(&body) {
            Some(f) => f,
            None => {
                return (
                    StatusCode::BAD_REQUEST,
                    Html(render_db_login_html(
                        &state,
                        Some("Email and password are required."),
                    )),
                )
                    .into_response();
            }
        }
    };

    let email_norm = form.email.trim().to_ascii_lowercase();
    if !email_norm.is_empty()
        && !state
            .auth_rate_limiter
            .check(&format!("login:email:{email_norm}"), 10)
    {
        if wants_json(&headers) {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                Json(serde_json::json!({ "error": "Too many login attempts for this account. Please wait a minute and try again." })),
            )
                .into_response();
        }
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Html(render_db_login_html(
                &state,
                Some(
                    "Too many login attempts for this account. Please wait a minute and try again.",
                ),
            )),
        )
            .into_response();
    }

    // Enforce per-DB Bot Guard on login when enabled
    let raw_plugins = state.engine.settings.get_web_plugins().unwrap_or_default();
    if raw_plugins.bot_guard.enabled
        && raw_plugins.bot_guard.protect_login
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
                return (
                    StatusCode::SERVICE_UNAVAILABLE,
                    Html(render_db_login_html(
                        &state,
                        Some(&format!("Bot Guard vault secret unavailable: {err}")),
                    )),
                )
                    .into_response();
            }
        }
        let token = form.bot_guard_token.as_deref().unwrap_or("");
        if let Err(reason) = verify_bot_guard_token(&plugins, token, &ip_key).await {
            return (
                StatusCode::FORBIDDEN,
                Html(render_db_login_html(
                    &state,
                    Some(&format!("Bot verification failed: {reason}")),
                )),
            )
                .into_response();
        }
    }

    match state.engine.rbac.authenticate(&form.email, &form.password) {
        Ok(claims) => {
            let token = state.engine.rbac.create_session(claims);
            let secure = is_https_request(&state.config, &headers);
            let jar = jar.add(build_session_cookie_with_secure(token, secure));
            if wants_json(&headers) {
                (
                    StatusCode::OK,
                    jar,
                    Json(serde_json::json!({ "status": "ok" })),
                )
                    .into_response()
            } else {
                (jar, Redirect::to("/")).into_response()
            }
        }
        Err(_) => {
            if wants_json(&headers) {
                (
                    StatusCode::UNAUTHORIZED,
                    Json(serde_json::json!({ "error": "Invalid email or password" })),
                )
                    .into_response()
            } else {
                (
                    StatusCode::UNAUTHORIZED,
                    Html(render_db_login_html(
                        &state,
                        Some("Invalid email or password."),
                    )),
                )
                    .into_response()
            }
        }
    }
}

fn serde_urlencoded_login(body: &[u8]) -> Option<LoginForm> {
    let text = std::str::from_utf8(body).ok()?;
    let mut email = None;
    let mut password = None;
    let mut bot_guard_token = None;
    for pair in text.split('&') {
        let mut parts = pair.splitn(2, '=');
        let k_raw = parts.next().unwrap_or("").replace('+', " ");
        let v_raw = parts.next().unwrap_or("").replace('+', " ");
        let k = urlencoding::decode(&k_raw).ok()?.into_owned();
        let v = urlencoding::decode(&v_raw).ok()?.into_owned();
        match k.as_str() {
            "email" => email = Some(v),
            "password" => password = Some(v),
            "bot_guard_token" | "cf-turnstile-response" | "h-captcha-response" => {
                bot_guard_token = Some(v)
            }
            _ => {}
        }
    }
    Some(LoginForm {
        email: email?,
        password: password?,
        bot_guard_token,
    })
}

/// `POST /logout` — Revokes session and clears `tsr_session` cookie.
pub async fn logout_post(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    if let Some(cookie) = jar.get(SESSION_COOKIE_NAME) {
        state.engine.rbac.revoke_session(cookie.value());
    }
    let secure = is_https_request(&state.config, &headers);
    let jar = jar.add(build_clear_session_cookie_with_secure(secure));
    (jar, Redirect::to("/login")).into_response()
}

#[derive(Debug, Deserialize, Default)]
pub struct ViewDbletQuery {
    #[serde(default)]
    pub default: Option<String>,
}

/// `GET /view/{slug}` — `<5ms` fast-path DBlet hydration with **ZERO LLM calls** (Gate 4.1)
/// and forced MiniJinja HTML auto-escaping (Gate 3.5).
/// Supports per-user customized view overrides (`user_dblets`) with schema-version staleness
/// checks and an instant `?default=1` ("Switch to Default View") escape hatch.
pub async fn view_dblet(
    State(state): State<Arc<AppState>>,
    Path(slug): Path<String>,
    Query(q): Query<ViewDbletQuery>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    let claims = match require_auth(&state, &jar) {
        Ok(c) => c,
        Err(resp) => return resp,
    };

    let norm_slug = normalize_slug(&slug);
    let force_default = q
        .default
        .as_deref()
        .map(|v| matches!(v, "1" | "true" | "yes"))
        .unwrap_or(false);
    let ui_policy = state
        .engine
        .settings
        .get_user_ui_policy()
        .unwrap_or_default();
    let current_schema_ver = state
        .engine
        .schema
        .get_schema()
        .map(|s| s.schema_version)
        .unwrap_or(0);

    // Check if the user has a personal DBlet override for this slug (unless ?default=1)
    let mut using_personal = false;
    let mut stale_personal_notice = false;
    let personal_candidate = if ui_policy.enabled && !force_default {
        state
            .engine
            .settings
            .get_user_dblet(&claims.user_id, &norm_slug)
            .ok()
            .flatten()
    } else {
        None
    };

    let dblet = if let Some(ov) = personal_candidate {
        if ov.dblet.schema_version == current_schema_ver {
            using_personal = true;
            ov.dblet
        } else {
            stale_personal_notice = true;
            match state.engine.get_dblet_by_slug(&norm_slug, &claims.role_id) {
                Ok(Some(d)) => d,
                _ => {
                    using_personal = true;
                    ov.dblet
                }
            }
        }
    } else {
        // Look up shared role DBlet (or any role if admin).
        match state.engine.get_dblet_by_slug(&norm_slug, &claims.role_id) {
            Ok(Some(d)) => d,
            Ok(None) if claims.is_admin => match state.engine.list_all_dblets() {
                Ok(all) => match all.into_iter().find(|d| d.slug == norm_slug) {
                    Some(d) => d,
                    None => {
                        return (
                            StatusCode::NOT_FOUND,
                            Html(format!(
                                "<div class=\"tsr-alert tsr-alert-error\">View '{}' not found.</div>",
                                escape_html(&norm_slug)
                            )),
                        )
                            .into_response();
                    }
                },
                Err(err) => {
                    return (
                        error_status_code(&err),
                        Html(format!(
                            "<div class=\"tsr-alert tsr-alert-error\">Failed to load view ({}).</div>",
                            err.error_code()
                        )),
                    )
                        .into_response();
                }
            },
            Ok(None) => {
                return (
                    StatusCode::NOT_FOUND,
                    Html(format!(
                        "<div class=\"tsr-alert tsr-alert-error\">View '{}' not found.</div>",
                        escape_html(&norm_slug)
                    )),
                )
                    .into_response();
            }
            Err(err) => {
                return (
                    error_status_code(&err),
                    Html(format!(
                        "<div class=\"tsr-alert tsr-alert-error\">Failed to load view ({}).</div>",
                        err.error_code()
                    )),
                )
                    .into_response();
            }
        }
    };

    // Execute bound_sql strictly on Plane A read-only handle with RLS enforced.
    let result = match state
        .engine
        .query
        .execute_readonly(&dblet.bound_sql, &claims)
        .await
    {
        Ok(res) => res,
        Err(err) => {
            return render_intercepted_error(
                &state,
                &err,
                Some(&claims),
                Some(dblet.bound_sql.clone()),
                None,
                None,
                &headers,
            )
            .await;
        }
    };

    // Render MiniJinja template with AutoEscape::Html forced ON (cached compiled template).
    let rendered = match state.templates.render_dblet(&dblet, &result, &claims) {
        Ok(html) => html,
        Err(err) => {
            return render_intercepted_error(
                &state,
                &err,
                Some(&claims),
                Some(dblet.bound_sql.clone()),
                None,
                None,
                &headers,
            )
            .await;
        }
    };

    // Lock-free atomic hit counter (zero disk I/O on the <5ms hot path).
    let _ = state.engine.increment_dblet_hit(&dblet.id);

    let can_compile = claims.is_admin
        || state
            .engine
            .rbac
            .get_role(&claims.role_id)
            .ok()
            .flatten()
            .map(|r| r.can_compile_dblets)
            .unwrap_or(false);
    let sidebar_groups = state
        .engine
        .settings
        .get_sidebar_groups()
        .unwrap_or_default();
    let current_group = sidebar_groups.get(&dblet.id).cloned().unwrap_or_default();
    let safe_group = escape_html(&current_group);
    let safe_slug = escape_html(&dblet.slug);
    let next_pin = !dblet.is_pinned;
    let personal_controls = if !ui_policy.enabled {
        String::new()
    } else if using_personal {
        format!(
            "<span class=\"tsr-badge\" data-status=\"active\">Personal View</span>\
<a href=\"/view/{safe_slug}?default=1\" data-tsr-btn>Switch to Default</a>\
<form method=\"post\" action=\"/view/{safe_slug}/personal/reset\" data-tsr-confirm=\"Reset your personal customization and restore the shared default view?\">\
<button type=\"submit\" class=\"secondary\" data-tsr-danger>Reset</button>\
</form>"
        )
    } else {
        let back_personal = if force_default {
            format!("<a href=\"/view/{safe_slug}\" data-tsr-btn>My Personal View</a>")
        } else {
            String::new()
        };
        format!(
            "{back_personal}\
<details><summary>Customize</summary>\
<form method=\"post\" action=\"/view/{safe_slug}/personal\">\
<label>Personalize layout<input type=\"text\" name=\"prompt\" placeholder=\"e.g. KPI cards grouped by status\" required></label>\
<div class=\"tsr-actions\"><button type=\"submit\">Save Personal View</button></div>\
</form>\
</details>"
        )
    };
    let stale_banner = if stale_personal_notice {
        "<div class=\"tsr-alert\">Schema version changed since you customized this view &mdash; showing the updated shared default. Re-customize anytime.</div>\n"
    } else {
        ""
    };

    let view_bar = if can_compile || ui_policy.enabled || claims.is_admin {
        let pin_ctrl = if can_compile {
            if dblet.is_pinned {
                format!(
                    "<form method=\"post\" action=\"/view/{safe_slug}/pin\">\
<input type=\"hidden\" name=\"pinned\" value=\"false\">\
<button type=\"submit\" class=\"secondary\">Unpin</button>\
</form>"
                )
            } else {
                format!(
                    "<details><summary>Pin to Sidebar</summary>\
<form method=\"post\" action=\"/view/{safe_slug}/pin\">\
<input type=\"hidden\" name=\"pinned\" value=\"true\">\
<label>Sidebar group (optional)<input type=\"text\" name=\"group\" value=\"{safe_group}\" placeholder=\"Sidebar group (auto)\"></label>\
<div class=\"tsr-actions\"><button type=\"submit\">Pin View</button></div>\
</form>\
</details>"
                )
            }
        } else {
            String::new()
        };
        let share_link = if claims.is_admin {
            "<a href=\"/_admin#public-plugins\" data-tsr-btn>Share Publicly</a>"
        } else {
            ""
        };
        let mut title_short: String = dblet.prompt_text.chars().take(60).collect();
        if dblet.prompt_text.chars().count() > 60 {
            title_short.push_str("...");
        }
        let safe_title = escape_html(&title_short);
        format!(
            "{stale_banner}<header data-tsr-view-bar>\n\
<div class=\"tsr-actions\">\n\
<h2>{safe_title}</h2>\n\
<span class=\"tsr-badge\">/view/{safe_slug}</span>\n\
<button type=\"button\" class=\"secondary\" data-tsr-copy=\"/view/{safe_slug}\" data-tsr-copy-origin=\"1\" data-tsr-mini>Copy URL</button>\n\
</div>\n\
<div class=\"tsr-actions\">\n\
{pin_ctrl}{personal_controls}{share_link}\n\
</div>\n\
</header>\n"
        )
    } else {
        stale_banner.to_string()
    };
    let _ = next_pin;
    let page_stage = format!("{view_bar}{rendered}");

    if is_htmx_request(&headers) {
        (StatusCode::OK, Html(page_stage)).into_response()
    } else {
        let org = state.engine.settings.get().unwrap_or_default();
        let appearance = state.engine.settings.get_appearance().unwrap_or_default();
        let dblets = state
            .engine
            .list_dblets_for_role(&claims.role_id)
            .unwrap_or_default();
        let pinned: Vec<_> = dblets.into_iter().filter(|d| d.is_pinned).collect();
        let areas = available_areas_for_user(&state, &claims);
        (
            StatusCode::OK,
            Html(render_shell(
                &org,
                &appearance,
                &claims,
                &pinned,
                &sidebar_groups,
                can_compile,
                &areas,
                &page_stage,
                Some(&dblet.slug),
            )),
        )
            .into_response()
    }
}

/// `POST /prompt` — Compiles a new UI DBlet via Plane B `DbletCompiler` (DDL-only, zero live rows),
/// saves to `_ai_dblets`, and immediately hydrates it via Plane A + MiniJinja.
pub async fn compile_prompt(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    let claims = match require_auth(&state, &jar) {
        Ok(c) => c,
        Err(resp) => return resp,
    };

    let can_compile = claims.is_admin
        || state
            .engine
            .rbac
            .get_role(&claims.role_id)
            .ok()
            .flatten()
            .map(|r| r.can_compile_dblets)
            .unwrap_or(false);

    if !can_compile {
        let err = TesseraError::Forbidden(format!(
            "Role '{}' is not permitted to compile new DBlets",
            claims.role_id
        ));
        return render_intercepted_error(&state, &err, Some(&claims), None, None, None, &headers)
            .await;
    }

    let (dropdown_mode, raw_prompt) = extract_prompt_and_mode(&headers, &body);
    let Some(raw_prompt) = raw_prompt.filter(|p| !p.trim().is_empty()) else {
        let err = TesseraError::InvalidInput("Prompt text is required".into());
        return render_intercepted_error(&state, &err, Some(&claims), None, None, None, &headers)
            .await;
    };

    let (mode, prompt_body) = parse_slash_command(dropdown_mode.as_deref(), &raw_prompt);

    // `/find` — 100% deterministic <1ms Plane A search across this role's compiled DBlets (zero AI).
    if mode == "find" {
        let q = prompt_body.to_ascii_lowercase();
        let dblets: Vec<_> = state
            .engine
            .list_dblets_for_role(&claims.role_id)
            .unwrap_or_default()
            .into_iter()
            .filter(|d| {
                q.is_empty()
                    || d.slug.to_ascii_lowercase().contains(&q)
                    || d.prompt_text.to_ascii_lowercase().contains(&q)
            })
            .collect();
        let mut items = String::new();
        for d in &dblets {
            let slug = escape_html(&d.slug);
            let desc = escape_html(&d.prompt_text);
            let badge = if d.is_pinned { "Pinned" } else { "Saved" };
            items.push_str(&format!(
                "<article class=\"tsr-card\">\n\
<h3><a href=\"/view/{slug}\" hx-get=\"/view/{slug}\" hx-target=\"#tsr-stage\">{slug}</a> <span class=\"tsr-badge\" data-status=\"active\">{badge}</span></h3>\n\
<p>{desc}</p>\n\
</article>\n"
            ));
        }
        let html = if items.is_empty() {
            "<div class=\"tsr-empty\">No saved views matched your search. Switch mode to <strong>Auto</strong> or <strong>/view</strong> to compile a new one.</div>".to_string()
        } else {
            format!("<div class=\"tsr-grid\">{items}</div>")
        };
        if is_htmx_request(&headers) {
            return (StatusCode::OK, Html(html)).into_response();
        }
        let org = state.engine.settings.get().unwrap_or_default();
        let appearance = state.engine.settings.get_appearance().unwrap_or_default();
        let all = state
            .engine
            .list_dblets_for_role(&claims.role_id)
            .unwrap_or_default();
        let pinned: Vec<_> = all.into_iter().filter(|d| d.is_pinned).collect();
        let areas = available_areas_for_user(&state, &claims);
        let sidebar_groups = state
            .engine
            .settings
            .get_sidebar_groups()
            .unwrap_or_default();
        return (
            StatusCode::OK,
            Html(render_shell(
                &org,
                &appearance,
                &claims,
                &pinned,
                &sidebar_groups,
                can_compile,
                &areas,
                &html,
                None,
            )),
        )
            .into_response();
    }

    let effective_prompt = match mode.as_str() {
        "form" => format!(
            "Build a clean, user-friendly data-entry HTMX form (with auto-hidden IDs, user attribution, and dropdowns) plus a compact recent-records table for: {prompt_body}"
        ),
        "view" => format!(
            "Build a clean read-only table/dashboard with summary cards and status badges for: {prompt_body}"
        ),
        "ask" => format!(
            "Answer this business question concisely with a clean summary card and supporting table (read-only): {prompt_body}"
        ),
        _ => prompt_body.clone(),
    };
    let persist_dblet = mode != "ask";

    let inference = state.inference.read().await.clone();
    let Some(inference) = inference else {
        let err = TesseraError::InferenceError(
            "Plane B inference provider is not configured. Bind an inference endpoint in /_admin."
                .into(),
        );
        return render_intercepted_error(&state, &err, Some(&claims), None, None, None, &headers)
            .await;
    };

    let schema = match state.engine.schema.get_schema() {
        Ok(s) => s,
        Err(err) => {
            return render_intercepted_error(
                &state,
                &err,
                Some(&claims),
                None,
                None,
                None,
                &headers,
            )
            .await;
        }
    };

    let compiler = DbletCompiler::new(
        inference,
        Arc::clone(&state.engine.query) as Arc<dyn ReadOnlyQueryExecutor>,
        Arc::clone(&state.engine.rbac) as Arc<dyn RbacGuard>,
    );

    let mut dblet = match compiler.compile(&schema, &claims, &effective_prompt).await {
        Ok(d) => d,
        Err(err) => {
            return render_intercepted_error(
                &state,
                &err,
                Some(&claims),
                None,
                None,
                None,
                &headers,
            )
            .await;
        }
    };

    // Preserve the user's clean prompt text (not the internal mode-hint wrapper) for sidebar labels.
    dblet.prompt_text = prompt_body.clone();

    // Hydrate & render BEFORE persisting to `_ai_dblets` so broken views are NEVER saved!
    let result = match state
        .engine
        .query
        .execute_readonly(&dblet.bound_sql, &claims)
        .await
    {
        Ok(r) => r,
        Err(err) => {
            return render_intercepted_error(
                &state,
                &err,
                Some(&claims),
                Some(dblet.bound_sql.clone()),
                None,
                None,
                &headers,
            )
            .await;
        }
    };

    let rendered = match state.templates.render_dblet(&dblet, &result, &claims) {
        Ok(h) => h,
        Err(err) => {
            return render_intercepted_error(
                &state,
                &err,
                Some(&claims),
                Some(dblet.bound_sql.clone()),
                None,
                None,
                &headers,
            )
            .await;
        }
    };

    if persist_dblet {
        if let Err(err) = state.engine.save_dblet(&dblet) {
            return render_intercepted_error(
                &state,
                &err,
                Some(&claims),
                None,
                None,
                None,
                &headers,
            )
            .await;
        }
    }

    if wants_json(&headers) {
        return (
            StatusCode::OK,
            Json(serde_json::json!({
                "slug": dblet.slug,
                "id": dblet.id,
                "html": rendered,
            })),
        )
            .into_response();
    }

    let safe_slug = escape_html(&dblet.slug);
    let action_bar = if persist_dblet {
        format!(
            "<div class=\"tsr-actions\">\
<span class=\"tsr-badge\" data-status=\"active\">Compiled: <a href=\"/view/{safe_slug}\">/view/{safe_slug}</a></span>\
<form method=\"post\" action=\"/view/{safe_slug}/pin\">\
<div class=\"tsr-actions\">\
<input type=\"hidden\" name=\"pinned\" value=\"true\">\
<input type=\"text\" name=\"group\" placeholder=\"Sidebar group (auto)\" aria-label=\"Sidebar menu group\">\
<button type=\"submit\">Pin to Sidebar</button>\
</div>\
</form>\
</div>\n"
        )
    } else {
        "<div class=\"tsr-actions\"><span class=\"tsr-badge\" data-status=\"pending\">Quick Answer (ephemeral — use /view or /form to save &amp; pin)</span></div>\n".to_string()
    };
    let combined = format!("{action_bar}{rendered}");

    if is_htmx_request(&headers) {
        (StatusCode::OK, Html(combined)).into_response()
    } else {
        let org = state.engine.settings.get().unwrap_or_default();
        let appearance = state.engine.settings.get_appearance().unwrap_or_default();
        let dblets = state
            .engine
            .list_dblets_for_role(&claims.role_id)
            .unwrap_or_default();
        let pinned: Vec<_> = dblets.into_iter().filter(|d| d.is_pinned).collect();
        let areas = available_areas_for_user(&state, &claims);
        let sidebar_groups = state
            .engine
            .settings
            .get_sidebar_groups()
            .unwrap_or_default();
        (
            StatusCode::OK,
            Html(render_shell(
                &org,
                &appearance,
                &claims,
                &pinned,
                &sidebar_groups,
                can_compile,
                &areas,
                &combined,
                Some(&dblet.slug),
            )),
        )
            .into_response()
    }
}

/// `POST /view/{slug}/pin` — Lets an authenticated user pin/unpin a compiled DBlet
/// (with optional custom sidebar menu group) belonging to their own role.
pub async fn pin_dblet_self(
    State(state): State<Arc<AppState>>,
    Path(slug): Path<String>,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    let claims = match require_auth(&state, &jar) {
        Ok(c) => c,
        Err(resp) => return resp,
    };

    let can_compile = claims.is_admin
        || state
            .engine
            .rbac
            .get_role(&claims.role_id)
            .ok()
            .flatten()
            .map(|r| r.can_compile_dblets)
            .unwrap_or(false);
    if !can_compile {
        return (
            StatusCode::FORBIDDEN,
            Html(
                "<div class=\"tsr-alert tsr-alert-error\">Forbidden: role cannot pin views.</div>",
            ),
        )
            .into_response();
    }

    let norm_slug = normalize_slug(&slug);
    let dblet = match state.engine.get_dblet_by_slug(&norm_slug, &claims.role_id) {
        Ok(Some(d)) => d,
        Ok(None) if claims.is_admin => match state
            .engine
            .list_all_dblets()
            .ok()
            .and_then(|all| all.into_iter().find(|d| d.slug == norm_slug))
        {
            Some(d) => d,
            None => {
                return (
                    StatusCode::NOT_FOUND,
                    Html("<div class=\"tsr-alert tsr-alert-error\">View not found.</div>"),
                )
                    .into_response();
            }
        },
        _ => {
            return (
                StatusCode::NOT_FOUND,
                Html("<div class=\"tsr-alert tsr-alert-error\">View not found.</div>"),
            )
                .into_response();
        }
    };

    let mut pinned = true;
    let mut group_override: Option<String> = None;
    let mut redirect_home = false;
    if let Ok(text) = std::str::from_utf8(&body) {
        for pair in text.split('&') {
            let mut parts = pair.splitn(2, '=');
            let k_raw = parts.next().unwrap_or("").replace('+', " ");
            let v_raw = parts.next().unwrap_or("").replace('+', " ");
            if let (Ok(k), Ok(v)) = (urlencoding::decode(&k_raw), urlencoding::decode(&v_raw)) {
                match k.as_ref() {
                    "pinned" => pinned = v.as_ref() != "false",
                    "group" => {
                        let g = v.trim();
                        if !g.is_empty() {
                            group_override = Some(g.to_string());
                        }
                    }
                    "redirect" => redirect_home = v.as_ref() == "home",
                    _ => {}
                }
            }
        }
    }

    let _ = state.engine.set_dblet_pinned(&dblet.id, pinned);
    if pinned && group_override.is_some() {
        let _ = state
            .engine
            .settings
            .set_dblet_group(&dblet.id, group_override.as_deref());
    }
    if redirect_home {
        Redirect::to("/").into_response()
    } else {
        Redirect::to(&format!("/view/{norm_slug}")).into_response()
    }
}

#[derive(Debug, Deserialize)]
pub struct VoiceTranscribePayload {
    audio_base64: String,
    #[serde(default = "default_audio_format")]
    format: String,
}

fn default_audio_format() -> String {
    "wav".to_string()
}

/// `POST /voice/transcribe` — Authenticated server-side voice command transcription
/// using the active Plane B multimodal inference provider (automatic fallback for browsers
/// whose native Web Speech API cannot reach cloud speech servers).
pub async fn voice_transcribe(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    Json(payload): Json<VoiceTranscribePayload>,
) -> Response {
    let claims = match require_auth(&state, &jar) {
        Ok(c) => c,
        Err(_) => {
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({ "error": "Sign in to use voice commands." })),
            )
                .into_response();
        }
    };

    let can_compile = claims.is_admin
        || state
            .engine
            .rbac
            .get_role(&claims.role_id)
            .ok()
            .flatten()
            .map(|r| r.can_compile_dblets)
            .unwrap_or(false);
    if !can_compile {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "Your role does not have prompt access." })),
        )
            .into_response();
    }

    let inf_cfg = match state.engine.settings.get().ok().and_then(|s| s.inference) {
        Some(cfg) => cfg,
        None => {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(serde_json::json!({
                    "error": "Configure an inference provider (e.g. Google AI Studio Gemini Flash) in Admin Manager to transcribe voice audio."
                })),
            )
                .into_response();
        }
    };

    let provider = HttpInferenceProvider::new(inf_cfg);
    match provider
        .transcribe_audio(&payload.audio_base64, &payload.format)
        .await
    {
        Ok(transcript) => (
            StatusCode::OK,
            Json(serde_json::json!({ "transcript": transcript })),
        )
            .into_response(),
        Err(err) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(serde_json::json!({ "error": err.to_string() })),
        )
            .into_response(),
    }
}

fn extract_prompt_and_mode(headers: &HeaderMap, body: &[u8]) -> (Option<String>, Option<String>) {
    let is_json = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|ct| ct.to_ascii_lowercase().contains("application/json"))
        .unwrap_or(false);
    if is_json {
        let Ok(val) = serde_json::from_slice::<serde_json::Value>(body) else {
            return (None, None);
        };
        let mode = val
            .get("mode")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let prompt = val
            .get("prompt")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        return (mode, prompt);
    }
    let Ok(text) = std::str::from_utf8(body) else {
        return (None, None);
    };
    let mut mode = None;
    let mut prompt = None;
    for pair in text.split('&') {
        let mut parts = pair.splitn(2, '=');
        let k_raw = parts.next().unwrap_or("").replace('+', " ");
        let v_raw = parts.next().unwrap_or("").replace('+', " ");
        if let (Ok(k), Ok(v)) = (urlencoding::decode(&k_raw), urlencoding::decode(&v_raw)) {
            match k.as_ref() {
                "mode" => mode = Some(v.into_owned()),
                "prompt" => prompt = Some(v.into_owned()),
                _ => {}
            }
        }
    }
    (mode, prompt)
}

/// `POST /mutate/{table}` — Fast-path ACID mutation (**ZERO LLM calls on valid writes — Gate 4.2**).
///
/// Errors are routed through `SemanticErrorInterceptor` (Gate 5.1 & 5.3).
pub async fn mutate_table(
    State(state): State<Arc<AppState>>,
    Path(table): Path<String>,
    headers: HeaderMap,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    let claims = match require_auth(&state, &jar) {
        Ok(c) => c,
        Err(resp) => return resp,
    };

    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok());
    let table_schema = state.engine.schema.get_table(&table).ok();

    let req = match parse_mutation_payload(&table, content_type, &body, table_schema.as_ref()) {
        Ok(r) => r,
        Err(err) => {
            return render_intercepted_error(
                &state,
                &err,
                Some(&claims),
                Some(format!("MUTATE {table}")),
                None,
                table_schema.map(|t| t.ddl),
                &headers,
            )
            .await;
        }
    };

    let op_desc = format!("{:?} ON {}", req.op, table);

    // Pure Plane A deterministic execution: zero Plane B / LLM calls on happy path!
    match state.engine.mutate(&claims, req) {
        Ok(result) => {
            if wants_json(&headers) {
                (StatusCode::OK, Json(result)).into_response()
            } else {
                let html = format!(
                    "<div class=\"tsr-alert\" role=\"status\"><strong>Success:</strong> {:?} on <code>{}</code> ({} row(s) affected).</div>",
                    result.op,
                    escape_html(&result.table),
                    result.affected_rows
                );
                (StatusCode::OK, Html(html)).into_response()
            }
        }
        Err(err) => {
            render_intercepted_error(
                &state,
                &err,
                Some(&claims),
                Some(op_desc),
                None,
                table_schema.map(|t| t.ddl),
                &headers,
            )
            .await
        }
    }
}

/// Routes a Plane A / compilation error through `SemanticErrorInterceptor` (recording full
/// diagnostics to `_ai_audit` + async sinks and returning ONLY a sanitized response + Trace ID
/// unless `--debug` is enabled).
pub async fn render_intercepted_error(
    state: &AppState,
    err: &TesseraError,
    claims: Option<&SessionClaims>,
    failing_sql: Option<String>,
    rewritten_plan: Option<String>,
    table_ddl: Option<String>,
    headers: &HeaderMap,
) -> Response {
    let inference = state.inference.read().await.clone();
    let interceptor = SemanticErrorInterceptor::new(
        inference,
        Arc::clone(&state.error_sink) as Arc<dyn ErrorSink>,
        state.config.debug,
    );
    let sanitized = interceptor
        .intercept(err, claims, failing_sql, rewritten_plan, table_ddl)
        .await;
    let status = error_status_code(err);

    if wants_json(headers) {
        (status, Json(sanitized)).into_response()
    } else {
        (
            status,
            Html(render_sanitized_error_html(&sanitized, state.config.debug)),
        )
            .into_response()
    }
}

/// `POST /_mcp` — Opt-in Model Context Protocol JSON-RPC 2.0 endpoint (`--mcp`).
pub async fn mcp_rpc(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    Json(payload): Json<serde_json::Value>,
) -> Response {
    if !state.config.enable_mcp {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "MCP bridge is disabled (start with --mcp)" })),
        )
            .into_response();
    }

    let claims = match extract_claims(&state, &jar) {
        Some(c) => c,
        None => {
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({ "error": "Authentication required for /_mcp" })),
            )
                .into_response();
        }
    };

    let inference = state.inference.read().await.clone();
    let compiler = inference.map(|inf| {
        Arc::new(DbletCompiler::new(
            inf,
            Arc::clone(&state.engine.query) as Arc<dyn ReadOnlyQueryExecutor>,
            Arc::clone(&state.engine.rbac) as Arc<dyn RbacGuard>,
        ))
    });

    let engine_for_mutate = Arc::clone(&state.engine);
    let mutate_cb = Arc::new(move |c: &SessionClaims, req| engine_for_mutate.mutate(c, req));

    let mcp = McpServer::new(
        Arc::clone(&state.engine.storage) as Arc<dyn StorageProvider>,
        Arc::clone(&state.engine.rbac) as Arc<dyn RbacGuard>,
        Arc::clone(&state.engine.query) as Arc<dyn ReadOnlyQueryExecutor>,
        compiler,
        mutate_cb,
    );

    match mcp.handle_rpc(&claims, payload).await {
        Ok(resp) => (StatusCode::OK, Json(resp)).into_response(),
        Err(err) => (
            error_status_code(&err),
            Json(serde_json::json!({
                "error": {
                    "code": err.error_code(),
                    "message": err.to_string()
                }
            })),
        )
            .into_response(),
    }
}

/// `POST /view/{slug}/personal` — Compiles a personal per-user DBlet override for `slug`
/// under `claims.user_id` (enforcing Plane A RBAC & RLS identically to shared views,
/// stamped with current `schema_version`, and subject to per-user LRU eviction).
pub async fn save_personal_view(
    State(state): State<Arc<AppState>>,
    Path(slug): Path<String>,
    headers: HeaderMap,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    let claims = match require_auth(&state, &jar) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    let policy = state
        .engine
        .settings
        .get_user_ui_policy()
        .unwrap_or_default();
    if !policy.enabled {
        return (
            StatusCode::FORBIDDEN,
            Html("<div class=\"tsr-alert tsr-alert-error\">Per-user view customization is disabled by your Administrator.</div>".to_string()),
        )
            .into_response();
    }

    let norm_slug = normalize_slug(&slug);
    let (_, raw_prompt) = extract_prompt_and_mode(&headers, &body);
    let Some(custom_prompt) = raw_prompt.filter(|p| !p.trim().is_empty()) else {
        return Redirect::to(&format!("/view/{norm_slug}")).into_response();
    };

    let inference = state.inference.read().await.clone();
    let Some(inference) = inference else {
        return (
            StatusCode::BAD_REQUEST,
            Html("<div class=\"tsr-alert tsr-alert-error\">Configure Plane B inference in /_admin to compile personal views.</div>".to_string()),
        )
            .into_response();
    };

    let schema = match state.engine.schema.get_schema() {
        Ok(s) => s,
        Err(err) => {
            return render_intercepted_error(
                &state,
                &err,
                Some(&claims),
                None,
                None,
                None,
                &headers,
            )
            .await;
        }
    };

    let base_hint = state
        .engine
        .get_dblet_by_slug(&norm_slug, &claims.role_id)
        .ok()
        .flatten()
        .map(|d| format!("Base view '{}': {}. ", d.prompt_text, d.bound_sql))
        .unwrap_or_default();

    let compiler = DbletCompiler::new(
        inference,
        Arc::clone(&state.engine.query) as Arc<dyn ReadOnlyQueryExecutor>,
        Arc::clone(&state.engine.rbac) as Arc<dyn RbacGuard>,
    );
    let full_prompt = format!("{base_hint}User layout customization: {custom_prompt}");
    let mut compiled = match compiler.compile(&schema, &claims, &full_prompt).await {
        Ok(d) => d,
        Err(err) => {
            return render_intercepted_error(
                &state,
                &err,
                Some(&claims),
                None,
                None,
                None,
                &headers,
            )
            .await;
        }
    };
    compiled.slug = norm_slug.clone();
    compiled.schema_version = schema.schema_version;

    let ov = crate::settings::UserDbletOverride {
        user_id: claims.user_id.clone(),
        slug: norm_slug.clone(),
        dblet: compiled,
        updated_at: chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string(),
    };
    let _ = state.engine.settings.save_user_dblet(ov);
    Redirect::to(&format!("/view/{norm_slug}")).into_response()
}

/// `POST /view/{slug}/personal/reset` — Deletes the user's personal DBlet override for `slug`,
/// instantly restoring the shared organization/role default view.
pub async fn reset_personal_view(
    State(state): State<Arc<AppState>>,
    Path(slug): Path<String>,
    jar: CookieJar,
) -> Response {
    let claims = match require_auth(&state, &jar) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    let norm_slug = normalize_slug(&slug);
    let _ = state
        .engine
        .settings
        .delete_user_dblet(&claims.user_id, &norm_slug);
    Redirect::to(&format!("/view/{norm_slug}")).into_response()
}

#[cfg(test)]
mod personal_view_tests {
    use crate::contracts::{Dblet, DbletOutputFormat};
    use crate::query::PlaneAEngine;
    use crate::settings::{UserDbletOverride, UserUiCustomizationPolicy};

    #[test]
    fn user_personal_views_enforce_lru_cap_and_reset_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let engine = PlaneAEngine::open(dir.path().join("uview.tsr")).unwrap();
        engine
            .settings
            .save_user_ui_policy(&UserUiCustomizationPolicy {
                enabled: true,
                max_personal_views_per_user: 2,
            })
            .unwrap();

        let mk = |slug: &str| UserDbletOverride {
            user_id: "u1".into(),
            slug: slug.into(),
            dblet: Dblet {
                id: format!("id-{slug}"),
                slug: slug.into(),
                role_id: "finance".into(),
                prompt_text: slug.into(),
                bound_sql: "SELECT 1".into(),
                html_template: "<article class=\"tsr-card\">ok</article>".into(),
                output_format: DbletOutputFormat::Html,
                is_pinned: false,
                hit_count: 0,
                schema_version: 1,
            },
            updated_at: "2026-01-01T00:00:00Z".into(),
        };

        engine.settings.save_user_dblet(mk("view-a")).unwrap();
        engine.settings.save_user_dblet(mk("view-b")).unwrap();
        engine.settings.save_user_dblet(mk("view-c")).unwrap();

        // LRU cap of 2 evicted view-a
        assert!(engine
            .settings
            .get_user_dblet("u1", "view-a")
            .unwrap()
            .is_none());
        assert!(engine
            .settings
            .get_user_dblet("u1", "view-b")
            .unwrap()
            .is_some());
        assert!(engine
            .settings
            .get_user_dblet("u1", "view-c")
            .unwrap()
            .is_some());

        assert!(engine.settings.delete_user_dblet("u1", "view-b").unwrap());
        assert!(engine
            .settings
            .get_user_dblet("u1", "view-b")
            .unwrap()
            .is_none());
    }
}
