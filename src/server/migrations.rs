//! ITEM-06: Admin UI & API Endpoints for Safe Schema Evolution, Dry-Run Diff Preview,
//! Virtual SQL Views, and Versioned Migrations Ledger (`/_admin/migrations*`).
//!
//! Strictly Admin-gated (`require_admin`) and CSP-compliant (zero inline `<script>`,
//! `<style>`, `style=`, or `on*=` attributes — Gate 3.6).

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::Json;
use axum_extra::extract::CookieJar;
use serde_json::json;

use crate::schema::{MigrationRecord, SchemaDiffPreview, ViewDef};
use crate::server::admin_html::render_admin_nav;
use crate::server::coerce::error_status_code;
use crate::server::handlers::require_admin;
use crate::server::html::escape_html;
use crate::server::AppState;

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
fn render_migrations_page(
    locked: bool,
    schema_version: u64,
    ledger: &[MigrationRecord],
    views: &[ViewDef],
    draft_name: &str,
    draft_sql: &str,
    preview: Option<&SchemaDiffPreview>,
    flash: Option<&str>,
    error: Option<&str>,
) -> String {
    let sidebar = render_admin_nav("admin");
    let lock_badge = if locked {
        "<span class=\"tsr-badge\" data-status=\"overdue\">Schema Locked (unlock in /_admin before applying)</span>"
    } else {
        "<span class=\"tsr-badge\" data-status=\"active\">Schema Unlocked (ready for migrations)</span>"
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

    let preview_html = if let Some(diff) = preview {
        let mut items = String::new();
        if diff.already_applied {
            items.push_str("<p><strong>Idempotent no-op:</strong> this exact migration checksum was already applied.</p>");
        } else {
            items.push_str(&format!(
                "<p><strong>Summary:</strong> <code>{}</code></p><p><small>SHA-256: <code>{}</code></small></p>",
                escape_html(&diff.summary_line()),
                escape_html(&diff.sql_sha256)
            ));
        }
        if !diff.destructive_warnings.is_empty() {
            items.push_str("<div class=\"tsr-alert tsr-alert-error\" role=\"alert\"><strong>Destructive Warnings:</strong><ul>");
            for w in &diff.destructive_warnings {
                items.push_str(&format!("<li>{}</li>", escape_html(w)));
            }
            items.push_str("</ul></div>");
        }
        format!(
            "<section class=\"tsr-card\"><h2>Dry-Run Schema Diff Preview</h2>{items}</section>\n"
        )
    } else {
        String::new()
    };

    let mut view_rows = String::new();
    for v in views {
        view_rows.push_str(&format!(
            "<tr><td><code>{}</code></td><td><code>{}</code></td><td><code>{}</code></td></tr>\n",
            escape_html(&v.name),
            escape_html(&v.base_tables.join(", ")),
            escape_html(&v.sql)
        ));
    }
    if view_rows.is_empty() {
        view_rows.push_str("<tr><td colspan=\"3\" class=\"tsr-empty\">No virtual SQL views defined yet.</td></tr>\n");
    }

    let mut mig_rows = String::new();
    for m in ledger.iter().rev() {
        let short_sha: String = m.sql_sha256.chars().take(12).collect();
        mig_rows.push_str(&format!(
            "<tr><td>v{}</td><td><strong>{}</strong></td><td><code>{}</code></td><td><code>{}</code></td><td><small>{}</small></td></tr>\n",
            m.version,
            escape_html(&m.name),
            escape_html(&short_sha),
            escape_html(&m.summary),
            escape_html(&m.applied_at)
        ));
    }
    if mig_rows.is_empty() {
        mig_rows.push_str("<tr><td colspan=\"5\" class=\"tsr-empty\">No versioned migrations applied yet.</td></tr>\n");
    }

    format!(
        "<!doctype html>\n\
<html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\n\
<title>Schema Migrations &amp; Views — Tessera Admin</title>\n\
<link rel=\"stylesheet\" href=\"/assets/tessera.css\">\n\
<link rel=\"stylesheet\" href=\"/assets/theme.css\">\n\
<script src=\"/assets/htmx.js\" defer></script></head>\n\
<body><div id=\"tsr-shell\">{sidebar}\n\
<main id=\"tsr-stage\">\n\
<h1>Schema Evolution, Virtual Views &amp; Migration Ledger</h1>\n\
<p>Schema version: <strong>v{schema_version}</strong> &nbsp; {lock_badge}</p>\n\
{flash_html}{err_html}{preview_html}\n\
<section class=\"tsr-card\"><h2>Draft &amp; Preview SQL Migration</h2>\n\
<form method=\"post\" action=\"/_admin/migrations/preview\">\n\
<label>Migration Name <input type=\"text\" name=\"name\" required value=\"{}\" placeholder=\"001_add_discount_and_views\"></label>\n\
<label>Migration SQL (ALTER TABLE, DROP TABLE, CREATE VIEW, CREATE INDEX, CREATE TABLE)\
<textarea name=\"sql\" rows=\"7\" required placeholder=\"ALTER TABLE invoices ADD COLUMN discount INTEGER NOT NULL DEFAULT 0;\">{}</textarea></label>\n\
<div class=\"tsr-actions\">\
<button type=\"submit\">Preview Diff (Dry-Run)</button>\
<button type=\"submit\" formaction=\"/_admin/migrations/apply\">Apply Migration (ACID)</button>\
</div>\n\
</form></section>\n\
<section class=\"tsr-card\"><h2>RLS-Enforced Virtual SQL Views (<code>security_invoker = true</code>)</h2>\n\
<table><thead><tr><th>View Name</th><th>Base Tables</th><th>Definition</th></tr></thead>\n\
<tbody>{view_rows}</tbody></table></section>\n\
<section class=\"tsr-card\"><h2>Applied Migration Ledger (<code>_ai_meta[&quot;migrations&quot;]</code>)</h2>\n\
<table><thead><tr><th>Ver</th><th>Name</th><th>SHA-256</th><th>Summary</th><th>Applied At</th></tr></thead>\n\
<tbody>{mig_rows}</tbody></table></section>\n\
</main></div></body></html>",
        escape_html(draft_name),
        escape_html(draft_sql)
    )
}

/// `GET /_admin/migrations` — Admin UI (or JSON ledger/views with `Accept: application/json`).
pub async fn admin_migrations_get(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }
    let schema = state.engine.schema.get_schema().unwrap_or_default();
    let ledger = state.engine.schema.list_migrations().unwrap_or_default();
    let views = state.engine.schema.list_views().unwrap_or_default();

    if wants_json(&headers) {
        return (
            StatusCode::OK,
            Json(json!({
                "schema_version": schema.schema_version,
                "locked": schema.locked,
                "migrations": ledger,
                "views": views,
            })),
        )
            .into_response();
    }

    Html(render_migrations_page(
        schema.locked,
        schema.schema_version,
        &ledger,
        &views,
        "",
        "",
        None,
        None,
        None,
    ))
    .into_response()
}

/// `POST /_admin/migrations/preview` — Dry-run structural diff preview (ZERO disk mutation).
pub async fn admin_migrations_preview(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }
    let form = parse_form(&body);
    let name = form
        .get("name")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("preview")
        .to_string();
    let sql = form.get("sql").cloned().unwrap_or_default();

    let schema = state.engine.schema.get_schema().unwrap_or_default();
    let ledger = state.engine.schema.list_migrations().unwrap_or_default();
    let views = state.engine.schema.list_views().unwrap_or_default();

    match state.engine.schema.preview_migration(&name, &sql) {
        Ok(diff) => {
            if wants_json(&headers) {
                return (StatusCode::OK, Json(diff)).into_response();
            }
            Html(render_migrations_page(
                schema.locked,
                schema.schema_version,
                &ledger,
                &views,
                &name,
                &sql,
                Some(&diff),
                Some("Dry-run diff preview succeeded (no database changes written)."),
                None,
            ))
            .into_response()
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
            (
                status,
                Html(render_migrations_page(
                    schema.locked,
                    schema.schema_version,
                    &ledger,
                    &views,
                    &name,
                    &sql,
                    None,
                    None,
                    Some(&err.to_string()),
                )),
            )
                .into_response()
        }
    }
}

/// `POST /_admin/migrations/apply` — Applies a named SQL migration atomically inside a single
/// `redb` ACID transaction (strictly enforcing `schema.locked == false`).
pub async fn admin_migrations_apply(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }
    let form = parse_form(&body);
    let name = form.get("name").map(|s| s.trim()).unwrap_or("").to_string();
    let sql = form.get("sql").cloned().unwrap_or_default();

    match state.engine.schema.apply_migration(&name, &sql, false) {
        Ok(outcome) => {
            if !outcome.already_applied {
                state.engine.query.invalidate_cache();
            }
            if wants_json(&headers) {
                return (StatusCode::OK, Json(outcome)).into_response();
            }
            let schema = state.engine.schema.get_schema().unwrap_or_default();
            let ledger = state.engine.schema.list_migrations().unwrap_or_default();
            let views = state.engine.schema.list_views().unwrap_or_default();
            let msg = if outcome.already_applied {
                format!(
                    "Migration '{}' (v{}) was already applied (idempotent no-op).",
                    outcome.record.name, outcome.record.version
                )
            } else {
                format!(
                    "Applied migration '{}' (v{}): {}",
                    outcome.record.name, outcome.record.version, outcome.record.summary
                )
            };
            Html(render_migrations_page(
                schema.locked,
                schema.schema_version,
                &ledger,
                &views,
                "",
                "",
                Some(&outcome.diff),
                Some(&msg),
                None,
            ))
            .into_response()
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
            let schema = state.engine.schema.get_schema().unwrap_or_default();
            let ledger = state.engine.schema.list_migrations().unwrap_or_default();
            let views = state.engine.schema.list_views().unwrap_or_default();
            (
                status,
                Html(render_migrations_page(
                    schema.locked,
                    schema.schema_version,
                    &ledger,
                    &views,
                    &name,
                    &sql,
                    None,
                    None,
                    Some(&err.to_string()),
                )),
            )
                .into_response()
        }
    }
}
