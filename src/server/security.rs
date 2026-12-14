//! ITEM-07: Admin UI & API Routes for Plane A Column-Level Security (`/_admin/column-policies`)
//! and Pure-Rust Encrypted Secrets Vault (`/_admin/vault`, `/_admin/security`).
//!
//! Security Guarantees:
//! - Strictly Admin-gated (`require_admin`) & Gate 3.6 CSP-compliant (zero inline script/style/on*).
//! - Vault pages & JSON APIs list ONLY secret metadata (`name`, `description`, timestamps) —
//!   NEVER echo decrypted plaintext secrets or ciphertexts back into HTTP responses!
//! - Column policy mutations bump `RbacManager::policy_epoch()` immediately for cache coherence.

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::Json;
use axum_extra::extract::CookieJar;
use chrono::Utc;
use serde_json::json;

use crate::contracts::{is_system_table, Role};
use crate::rbac::{ColumnMaskMode, ColumnPolicy};
use crate::server::admin_html::render_admin_nav;
use crate::server::coerce::error_status_code;
use crate::server::handlers::require_admin;
use crate::server::html::escape_html;
use crate::server::AppState;
use crate::storage::VaultSecretSummary;

fn wants_json(headers: &HeaderMap) -> bool {
    headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_ascii_lowercase().contains("application/json"))
        .unwrap_or(false)
}

fn parse_form(body: &[u8]) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Ok(text) = std::str::from_utf8(body) else {
        return map;
    };
    for pair in text.split('&') {
        if pair.is_empty() {
            continue;
        }
        let mut parts = pair.splitn(2, '=');
        let raw_k = parts.next().unwrap_or("").replace('+', " ");
        let raw_v = parts.next().unwrap_or("").replace('+', " ");
        if let (Ok(k), Ok(v)) = (urlencoding::decode(&raw_k), urlencoding::decode(&raw_v)) {
            map.insert(k.into_owned(), v.into_owned());
        }
    }
    map
}

#[allow(clippy::too_many_arguments)]
fn render_security_page(
    policies: &[ColumnPolicy],
    secrets: &[VaultSecretSummary],
    vault_unlocked: bool,
    tables: &[String],
    roles: &[Role],
    flash: Option<&str>,
    error: Option<&str>,
) -> String {
    let sidebar = render_admin_nav("admin");
    let vault_badge = if vault_unlocked {
        "<span class=\"tsr-badge\" data-status=\"active\">Vault Unlocked (XChaCha20-Poly1305)</span>"
    } else {
        "<span class=\"tsr-badge\" data-status=\"overdue\">Vault Locked (set TESSERA_VAULT_KEY or --vault-key-file)</span>"
    };

    let flash_html = flash
        .map(|m| format!("<div class=\"tsr-alert\">{}</div>\n", escape_html(m)))
        .unwrap_or_default();
    let err_html = error
        .map(|m| {
            format!(
                "<div class=\"tsr-alert tsr-alert-error\" role=\"alert\">{}</div>\n",
                escape_html(m)
            )
        })
        .unwrap_or_default();

    let mut table_opts = String::new();
    for t in tables {
        let safe = escape_html(t);
        table_opts.push_str(&format!("<option value=\"{safe}\">{safe}</option>\n"));
    }

    let mut role_opts = String::from("<option value=\"*\">* (all non-admin roles)</option>\n");
    for r in roles {
        let safe_id = escape_html(&r.id);
        let safe_name = escape_html(&r.name);
        role_opts.push_str(&format!(
            "<option value=\"{safe_id}\">{safe_id} ({safe_name})</option>\n"
        ));
    }

    let mut pol_rows = String::new();
    for p in policies {
        let safe_id = escape_html(&p.id);
        pol_rows.push_str(&format!(
            "<tr>\
<td><code>{}</code></td>\
<td><code>{}</code></td>\
<td><code>{}</code></td>\
<td><span class=\"tsr-badge\" data-status=\"pending\">{}</span></td>\
<td><form method=\"post\" action=\"/_admin/column-policies/{safe_id}/delete\"><button type=\"submit\">Delete</button></form></td>\
</tr>\n",
            escape_html(&p.table_name),
            escape_html(&p.column_name),
            escape_html(&p.role_id),
            escape_html(p.mode.as_str()),
        ));
    }
    if pol_rows.is_empty() {
        pol_rows.push_str("<tr><td colspan=\"5\" class=\"tsr-empty\">No column-level masking policies configured.</td></tr>\n");
    }

    let mut vault_rows = String::new();
    for s in secrets {
        let safe_name = escape_html(&s.name);
        vault_rows.push_str(&format!(
            "<tr>\
<td><code>vault://{safe_name}</code></td>\
<td>{}</td>\
<td><small>{}</small></td>\
<td><form method=\"post\" action=\"/_admin/vault/{safe_name}/delete\"><button type=\"submit\">Delete</button></form></td>\
</tr>\n",
            escape_html(&s.description),
            escape_html(&s.updated_at),
        ));
    }
    if vault_rows.is_empty() {
        vault_rows.push_str("<tr><td colspan=\"4\" class=\"tsr-empty\">No encrypted secrets stored in _ai_vault.</td></tr>\n");
    }

    format!(
        "<!doctype html>\n\
<html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\n\
<title>Column Security &amp; Encrypted Vault — Tessera Admin</title>\n\
<link rel=\"stylesheet\" href=\"/assets/tessera.css\">\n\
<link rel=\"stylesheet\" href=\"/assets/theme.css\">\n\
<script src=\"/assets/htmx.js\" defer></script></head>\n\
<body><div id=\"tsr-shell\">{sidebar}\n\
<main id=\"tsr-stage\">\n\
<h1>Column-Level Security &amp; Encrypted Vault</h1>\n\
<p>Enforce alias-proof dynamic data masking across SQL, REST, <code>pgwire</code>, and Realtime SSE, and encrypt third-party secrets at rest in <code>_ai_vault</code>. &nbsp; {vault_badge}</p>\n\
{flash_html}{err_html}\n\
<section class=\"tsr-card\"><h2>Add Column Masking Policy</h2>\n\
<form method=\"post\" action=\"/_admin/column-policies\">\n\
<label>Table <select name=\"table_name\" required>{table_opts}</select></label>\n\
<label>Column Name <input type=\"text\" name=\"column_name\" required placeholder=\"ssn\"></label>\n\
<label>Target Role <select name=\"role_id\">{role_opts}</select></label>\n\
<label>Masking Mode <select name=\"mode\">\
<option value=\"deny\">deny (hide &amp; reject explicit access)</option>\
<option value=\"nullify\">nullify (null)</option>\
<option value=\"redact\">redact ([REDACTED])</option>\
<option value=\"mask_last4\">mask_last4 (****1234)</option>\
<option value=\"mask_email\">mask_email (a***@domain.com)</option>\
<option value=\"hash_sha256\">hash_sha256 (16-char SHA-256)</option>\
</select></label>\n\
<div class=\"tsr-actions\"><button type=\"submit\">Save Column Policy</button></div>\n\
</form>\n\
<table><thead><tr><th>Table</th><th>Column</th><th>Role</th><th>Mode</th><th>Actions</th></tr></thead>\n\
<tbody>{pol_rows}</tbody></table></section>\n\
<section class=\"tsr-card\"><h2>Encrypted Secrets Vault (<code>_ai_vault</code>)</h2>\n\
<p>Secrets are encrypted with pure-Rust <code>XChaCha20-Poly1305</code> + per-DB AAD and never displayed again after creation. Reference them anywhere as <code>vault://&lt;name&gt;</code>.</p>\n\
<form method=\"post\" action=\"/_admin/vault\">\n\
<label>Secret Name <input type=\"text\" name=\"name\" required placeholder=\"stripe_live_key\"></label>\n\
<label>Secret Value (write-only, never echoed) <input type=\"password\" name=\"value\" required></label>\n\
<label>Description <input type=\"text\" name=\"description\" placeholder=\"Production Stripe webhook secret\"></label>\n\
<div class=\"tsr-actions\"><button type=\"submit\">Encrypt &amp; Store Secret</button></div>\n\
</form>\n\
<table><thead><tr><th>Reference URI</th><th>Description</th><th>Updated</th><th>Actions</th></tr></thead>\n\
<tbody>{vault_rows}</tbody></table></section>\n\
</main></div></body></html>"
    )
}

fn load_page_data(
    state: &AppState,
) -> (
    Vec<ColumnPolicy>,
    Vec<VaultSecretSummary>,
    Vec<String>,
    Vec<Role>,
) {
    let policies = state.engine.rbac.list_column_policies().unwrap_or_default();
    let secrets = state.engine.vault.list_secrets().unwrap_or_default();
    let tables = state
        .engine
        .schema
        .get_schema()
        .map(|s| {
            s.tables
                .into_iter()
                .filter(|t| !is_system_table(&t.name))
                .map(|t| t.name)
                .collect()
        })
        .unwrap_or_default();
    let roles = state.engine.rbac.list_roles().unwrap_or_default();
    (policies, secrets, tables, roles)
}

/// `GET /_admin/security` (also aliased at `/_admin/column-policies` & `/_admin/vault`).
pub async fn admin_security_get(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }
    let (policies, secrets, tables, roles) = load_page_data(&state);
    if wants_json(&headers) {
        return (
            StatusCode::OK,
            Json(json!({
                "vault_unlocked": state.engine.vault.is_unlocked(),
                "column_policies": policies,
                "vault_secrets": secrets,
            })),
        )
            .into_response();
    }
    Html(render_security_page(
        &policies,
        &secrets,
        state.engine.vault.is_unlocked(),
        &tables,
        &roles,
        None,
        None,
    ))
    .into_response()
}

/// `POST /_admin/column-policies` — Creates or updates a per-DB `ColumnPolicy`.
pub async fn admin_upsert_column_policy(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }
    let form = parse_form(&body);
    let table_name = form.get("table_name").cloned().unwrap_or_default();
    let column_name = form.get("column_name").cloned().unwrap_or_default();
    let role_id = form
        .get("role_id")
        .filter(|s| !s.trim().is_empty())
        .cloned()
        .unwrap_or_else(|| "*".to_string());
    let mode = form
        .get("mode")
        .and_then(|m| ColumnMaskMode::parse(m))
        .unwrap_or(ColumnMaskMode::Redact);

    let id = format!("cpol-{}", uuid::Uuid::now_v7().simple());
    let policy = ColumnPolicy {
        id: id.clone(),
        table_name,
        column_name,
        role_id,
        mode,
        created_at: Utc::now().to_rfc3339(),
    };

    match state.engine.rbac.upsert_column_policy(policy) {
        Ok(()) => {
            if wants_json(&headers) {
                (StatusCode::CREATED, Json(json!({ "id": id }))).into_response()
            } else {
                Redirect::to("/_admin/security").into_response()
            }
        }
        Err(err) => {
            let status = error_status_code(&err);
            if wants_json(&headers) {
                return (
                    status,
                    Json(json!({ "error": err.to_string(), "code": err.error_code() })),
                )
                    .into_response();
            }
            let (policies, secrets, tables, roles) = load_page_data(&state);
            (
                status,
                Html(render_security_page(
                    &policies,
                    &secrets,
                    state.engine.vault.is_unlocked(),
                    &tables,
                    &roles,
                    None,
                    Some(&err.to_string()),
                )),
            )
                .into_response()
        }
    }
}

/// `POST /_admin/column-policies/{id}/delete` — Deletes a `ColumnPolicy` & bumps `policy_epoch`.
pub async fn admin_delete_column_policy(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }
    let _ = state.engine.rbac.delete_column_policy(&id);
    if wants_json(&headers) {
        (StatusCode::OK, Json(json!({ "deleted": id }))).into_response()
    } else {
        Redirect::to("/_admin/security").into_response()
    }
}

/// `POST /_admin/vault` — Encrypts and stores a secret in `_ai_vault` (never echoes value!).
pub async fn admin_put_vault_secret(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    let claims = match require_admin(&state, &jar) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    let form = parse_form(&body);
    let name = form.get("name").cloned().unwrap_or_default();
    let value = form.get("value").cloned().unwrap_or_default();
    let description = form.get("description").cloned().unwrap_or_default();

    match state
        .engine
        .vault
        .put_secret(&name, &value, &description, Some(claims.user_id))
    {
        Ok(summary) => {
            if wants_json(&headers) {
                (StatusCode::CREATED, Json(summary)).into_response()
            } else {
                Redirect::to("/_admin/security").into_response()
            }
        }
        Err(err) => {
            let status = error_status_code(&err);
            if wants_json(&headers) {
                return (
                    status,
                    Json(json!({ "error": err.to_string(), "code": err.error_code() })),
                )
                    .into_response();
            }
            let (policies, secrets, tables, roles) = load_page_data(&state);
            (
                status,
                Html(render_security_page(
                    &policies,
                    &secrets,
                    state.engine.vault.is_unlocked(),
                    &tables,
                    &roles,
                    None,
                    Some(&err.to_string()),
                )),
            )
                .into_response()
        }
    }
}

/// `POST /_admin/vault/{name}/delete` — Deletes an encrypted secret from `_ai_vault`.
pub async fn admin_delete_vault_secret(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    let claims = match require_admin(&state, &jar) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    let _ = state
        .engine
        .vault
        .delete_secret(&name, Some(claims.user_id));
    if wants_json(&headers) {
        (StatusCode::OK, Json(json!({ "deleted": name }))).into_response()
    } else {
        Redirect::to("/_admin/security").into_response()
    }
}
