//! Unified Floating Command Bar routing for Admin (`POST /_admin/command`) and shared
//! `/command` + dropdown mode parsing for both Admin and User floating prompt boxes.
//!
//! Security & Two-Plane Invariants:
//! - Admin commands strictly require `claims.is_admin == true` (`require_admin`).
//! - Plane A commands (`/sql`, `/search`, `/template`, `/audit`, `/find`) are 100% deterministic
//!   and work completely offline even when Plane B inference is `None` (Gate 5.4).
//! - AI `/schema` drafts NEVER auto-apply DDL — they render an editable review box with an
//!   explicit Admin `Apply DDL` button (Fixed Truth governance).
//! - Zero inline `<script>` or `<style>` tags; all output HTML-escaped (Gate 3.5 & 3.6).

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum_extra::extract::CookieJar;

use crate::ai::{DbletCompiler, HttpInferenceProvider};
use crate::contracts::{RbacGuard, ReadOnlyQueryExecutor};
use crate::schema::PackLoader;
use crate::server::handlers::{render_intercepted_error, require_admin};
use crate::server::html::escape_html;
use crate::server::AppState;

/// Known slash-command prefixes accepted by Admin and User floating prompt bars.
const SLASH_COMMANDS: &[&str] = &[
    "schema", "template", "sql", "search", "audit", "view", "form", "ask", "find",
];

/// Parses an optional `/command` prefix from `raw_prompt`, overriding `dropdown_mode` when present.
/// Returns `(resolved_mode, cleaned_prompt)`.
pub fn parse_slash_command(dropdown_mode: Option<&str>, raw_prompt: &str) -> (String, String) {
    let trimmed = raw_prompt.trim();
    if let Some(rest) = trimmed.strip_prefix('/') {
        let mut parts = rest.splitn(2, char::is_whitespace);
        let cmd = parts.next().unwrap_or("").to_ascii_lowercase();
        let arg = parts.next().unwrap_or("").trim().to_string();
        if SLASH_COMMANDS.contains(&cmd.as_str()) {
            return (cmd, arg);
        }
    }

    let mode = dropdown_mode
        .map(|m| m.trim().to_ascii_lowercase())
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| "auto".to_string());
    (mode, trimmed.to_string())
}

fn extract_mode_and_prompt(headers: &HeaderMap, body: &[u8]) -> (Option<String>, String) {
    let is_json = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|ct| ct.to_ascii_lowercase().contains("application/json"))
        .unwrap_or(false)
        || body
            .iter()
            .copied()
            .find(|b| !b.is_ascii_whitespace())
            .map(|b| b == b'{')
            .unwrap_or(false);

    if is_json {
        if let Ok(val) = serde_json::from_slice::<serde_json::Value>(body) {
            let mode = val
                .get("mode")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let prompt = val
                .get("prompt")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            return (mode, prompt);
        }
    }

    let mut mode = None;
    let mut prompt = String::new();
    if let Ok(text) = std::str::from_utf8(body) {
        for pair in text.split('&') {
            if pair.is_empty() {
                continue;
            }
            let mut parts = pair.splitn(2, '=');
            let k_raw = parts.next().unwrap_or("").replace('+', " ");
            let v_raw = parts.next().unwrap_or("").replace('+', " ");
            if let (Ok(k), Ok(v)) = (urlencoding::decode(&k_raw), urlencoding::decode(&v_raw)) {
                match k.as_ref() {
                    "mode" => mode = Some(v.into_owned()),
                    "prompt" => prompt = v.into_owned(),
                    _ => {}
                }
            }
        }
    }
    (mode, prompt)
}

fn resolve_auto_admin_mode(arg: &str) -> &'static str {
    let lower = arg.trim().to_ascii_lowercase();
    if lower.starts_with("select ") || lower.starts_with("with ") {
        "sql"
    } else if lower.starts_with("tsr-") {
        "audit"
    } else if lower.contains("template") || lower.contains("starter pack") {
        "template"
    } else if lower.contains("create table")
        || lower.contains("new table")
        || lower.contains("add table")
        || lower.contains("draft schema")
        || lower.contains("draft table")
    {
        "schema"
    } else {
        "search"
    }
}

/// `POST /_admin/command` — Admin Floating Command Bar handler supporting both dropdown selection
/// and `/schema`, `/template`, `/sql`, `/search`, `/audit`, `/view` slash commands.
pub async fn admin_command_post(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    let claims = match require_admin(&state, &jar) {
        Ok(c) => c,
        Err(resp) => return resp,
    };

    let (dropdown_mode, raw_prompt) = extract_mode_and_prompt(&headers, &body);
    let (parsed_mode, arg) = parse_slash_command(dropdown_mode.as_deref(), &raw_prompt);
    let effective_mode = if parsed_mode == "auto" {
        resolve_auto_admin_mode(&arg)
    } else {
        parsed_mode.as_str()
    };

    match effective_mode {
        "sql" => run_admin_sql_cmd(&state, &claims, &arg).await,
        "template" => run_admin_template_cmd(&state, &arg),
        "schema" => run_admin_schema_draft_cmd(&state, &arg).await,
        "audit" => run_admin_audit_cmd(&state, &arg),
        "view" => run_admin_view_cmd(&state, &claims, &headers, &arg).await,
        _ => run_admin_search_cmd(&state, &arg),
    }
}

fn wrap_cmd_card(badge: &str, heading: &str, inner_html: &str) -> String {
    format!(
        "<details open class=\"tsr-card\" data-tsr-cmd-result=\"1\">\n\
<summary><span><span class=\"tsr-badge\" data-status=\"active\">{}</span> <strong>{}</strong></span>\
<button type=\"button\" class=\"secondary\" data-tsr-dismiss=\"closest details\" data-tsr-mini aria-label=\"Dismiss result\">&times;</button></summary>\n\
<div>\n{inner_html}\n</div>\n\
</details>\n",
        escape_html(badge),
        escape_html(heading)
    )
}

async fn run_admin_sql_cmd(
    state: &AppState,
    claims: &crate::contracts::SessionClaims,
    sql: &str,
) -> Response {
    if sql.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Html(wrap_cmd_card(
                "/sql",
                "Missing SQL query",
                "<div class=\"tsr-alert tsr-alert-error\">Provide a read-only SELECT query, e.g. <code>/sql SELECT * FROM invoices</code>.</div>",
            )),
        )
            .into_response();
    }

    match state.engine.query.execute_admin_sql(sql, claims).await {
        Ok(res) => {
            let mut thead = String::new();
            for c in &res.columns {
                thead.push_str(&format!("<th>{}</th>", escape_html(c)));
            }
            let mut tbody = String::new();
            for row in res.rows.iter().take(50) {
                tbody.push_str("<tr>");
                for c in &res.columns {
                    let v = row
                        .get(c)
                        .map(|val| match val {
                            serde_json::Value::Null => "NULL".to_string(),
                            serde_json::Value::String(s) => s.clone(),
                            other => other.to_string(),
                        })
                        .unwrap_or_default();
                    tbody.push_str(&format!("<td>{}</td>", escape_html(&v)));
                }
                tbody.push_str("</tr>\n");
            }
            if tbody.is_empty() {
                let colspan = res.columns.len().max(1);
                tbody.push_str(&format!(
                    "<tr><td colspan=\"{colspan}\">Query returned 0 rows.</td></tr>"
                ));
            }
            let inner = format!(
                "<p><code>{}</code> — <strong>{}</strong> row(s)</p>\n\
<table><thead><tr>{thead}</tr></thead><tbody>{tbody}</tbody></table>",
                escape_html(sql),
                res.total_rows
            );
            (
                StatusCode::OK,
                Html(wrap_cmd_card("/sql", "Admin SQL Result (Plane A)", &inner)),
            )
                .into_response()
        }
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Html(wrap_cmd_card(
                "/sql",
                "SQL Execution Error",
                &format!(
                    "<div class=\"tsr-alert tsr-alert-error\">{}</div>",
                    escape_html(&err.to_string())
                ),
            )),
        )
            .into_response(),
    }
}

fn run_admin_template_cmd(state: &AppState, query: &str) -> Response {
    let q = query.trim().to_ascii_lowercase();
    let templates: Vec<_> = PackLoader::list_schema_templates()
        .into_iter()
        .filter(|t| {
            q.is_empty()
                || t.title.to_ascii_lowercase().contains(&q)
                || t.category.to_ascii_lowercase().contains(&q)
                || t.description.to_ascii_lowercase().contains(&q)
                || t.tables
                    .iter()
                    .any(|tbl| tbl.to_ascii_lowercase().contains(&q))
        })
        .collect();

    let roles = state.engine.rbac.list_roles().unwrap_or_default();
    let mut role_options = String::from("<option value=\"\">(Admin only)</option>");
    for r in &roles {
        if r.id != "admin" {
            role_options.push_str(&format!(
                "<option value=\"{}\">{} ({})</option>",
                escape_html(&r.id),
                escape_html(&r.name),
                escape_html(&r.id)
            ));
        }
    }

    let mut rows = String::new();
    for tpl in &templates {
        rows.push_str(&format!(
            "<tr>\n\
<td><span class=\"tsr-badge\">{}</span></td>\n\
<td><strong>{}</strong><br><small>{}</small></td>\n\
<td><code>{}</code></td>\n\
<td>\n\
<form method=\"post\" action=\"/_admin/schema/template\">\n\
<input type=\"hidden\" name=\"template_id\" value=\"{}\">\n\
<select name=\"grant_role\">{role_options}</select>\n\
<button type=\"submit\">Import</button>\n\
</form>\n\
</td>\n\
</tr>\n",
            escape_html(&tpl.category),
            escape_html(&tpl.title),
            escape_html(&tpl.description),
            escape_html(&tpl.tables.join(", ")),
            escape_html(&tpl.id),
        ));
    }
    if rows.is_empty() {
        rows.push_str(
            "<tr><td colspan=\"4\">No matching templates found. Try <code>/template</code> to list all ERP &amp; HMS templates, or use <code>/schema</code> to draft a custom table with AI.</td></tr>",
        );
    }

    let inner = format!(
        "<table><thead><tr><th>Domain</th><th>Template</th><th>Tables</th><th>Import &amp; Grant Role</th></tr></thead><tbody>{rows}</tbody></table>"
    );
    (
        StatusCode::OK,
        Html(wrap_cmd_card(
            "/template",
            &format!("ERP & HMS Table Templates ({} match)", templates.len()),
            &inner,
        )),
    )
        .into_response()
}

async fn run_admin_schema_draft_cmd(state: &AppState, request: &str) -> Response {
    if request.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Html(wrap_cmd_card(
                "/schema",
                "Describe Table(s) to Draft",
                "<div class=\"tsr-alert tsr-alert-error\">Describe the table you need, e.g. <code>/schema Create a supplier deliveries table linked to vendors</code>.</div>",
            )),
        )
            .into_response();
    }

    let org = state.engine.settings.get().unwrap_or_default();
    let Some(cfg) = org.inference else {
        return (
            StatusCode::BAD_REQUEST,
            Html(wrap_cmd_card(
                "/schema",
                "Inference Engine Not Configured",
                "<div class=\"tsr-alert tsr-alert-error\">Bind a local LLM or BYOK API key in Admin Manager Section 1 before drafting schemas with AI — or use <code>/template</code> offline.</div>",
            )),
        )
            .into_response();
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
    match provider.draft_schema_ddl(&existing_ddl, request).await {
        Ok(drafted) => {
            let inner = format!(
                "<p>Review the drafted DDL below, edit if needed, then click <strong>Apply DDL</strong> to commit to Plane A:</p>\n\
<form method=\"post\" action=\"/_admin/schema\">\n\
<textarea name=\"ddl\" rows=\"8\" required>{}</textarea>\n\
<div class=\"tsr-actions\"><button type=\"submit\">Apply DDL</button></div>\n\
</form>",
                escape_html(&drafted)
            );
            (
                StatusCode::OK,
                Html(wrap_cmd_card(
                    "/schema",
                    "AI Schema Draft (Review Before Applying)",
                    &inner,
                )),
            )
                .into_response()
        }
        Err(err) => (
            StatusCode::BAD_GATEWAY,
            Html(wrap_cmd_card(
                "/schema",
                "Schema Draft Failed",
                &format!(
                    "<div class=\"tsr-alert tsr-alert-error\">{}</div>",
                    escape_html(&err.to_string())
                ),
            )),
        )
            .into_response(),
    }
}

fn run_admin_audit_cmd(state: &AppState, query: &str) -> Response {
    let q = query.trim();
    let events = if q.to_ascii_uppercase().starts_with("TSR-") {
        state
            .engine
            .storage
            .find_audit_by_trace_id(&q.to_ascii_uppercase())
            .unwrap_or_default()
    } else {
        let lower = q.to_ascii_lowercase();
        state
            .engine
            .storage
            .list_audit(20)
            .unwrap_or_default()
            .into_iter()
            .filter(|e| {
                lower.is_empty()
                    || e.trace_id.to_ascii_lowercase().contains(&lower)
                    || format!("{:?}", e.action_type)
                        .to_ascii_lowercase()
                        .contains(&lower)
                    || e.payload.to_string().to_ascii_lowercase().contains(&lower)
            })
            .collect()
    };

    let mut rows = String::new();
    for ev in events.iter().take(15) {
        rows.push_str(&format!(
            "<tr><td><code>{}</code></td><td><span class=\"tsr-badge\">{:?}</span></td><td>{}</td><td><pre>{}</pre></td></tr>\n",
            escape_html(&ev.trace_id),
            ev.action_type,
            escape_html(&ev.created_at.to_rfc3339()),
            escape_html(&ev.payload.to_string()),
        ));
    }
    if rows.is_empty() {
        rows.push_str("<tr><td colspan=\"4\">No matching audit records found.</td></tr>");
    }

    let inner = format!(
        "<table><thead><tr><th>Trace ID</th><th>Action</th><th>Timestamp</th><th>Payload</th></tr></thead><tbody>{rows}</tbody></table>"
    );
    (
        StatusCode::OK,
        Html(wrap_cmd_card("/audit", "Audit & Trace ID Lookup", &inner)),
    )
        .into_response()
}

fn run_admin_search_cmd(state: &AppState, query: &str) -> Response {
    let q = query.trim().to_ascii_lowercase();
    let schema = state.engine.schema.get_schema().unwrap_or_default();
    let dblets = state.engine.list_all_dblets().unwrap_or_default();
    let policies = state.engine.rbac.get_rls_policies(None).unwrap_or_default();
    let templates = PackLoader::list_schema_templates();

    let matching_tables: Vec<_> = schema
        .tables
        .iter()
        .filter(|t| {
            q.is_empty()
                || t.name.to_ascii_lowercase().contains(&q)
                || t.columns
                    .iter()
                    .any(|c| c.name.to_ascii_lowercase().contains(&q))
        })
        .collect();

    let matching_dblets: Vec<_> = dblets
        .iter()
        .filter(|d| {
            q.is_empty()
                || d.slug.to_ascii_lowercase().contains(&q)
                || d.prompt_text.to_ascii_lowercase().contains(&q)
                || d.role_id.to_ascii_lowercase().contains(&q)
        })
        .collect();

    let matching_templates: Vec<_> = templates
        .iter()
        .filter(|t| {
            !q.is_empty()
                && (t.title.to_ascii_lowercase().contains(&q)
                    || t.description.to_ascii_lowercase().contains(&q)
                    || t.tables
                        .iter()
                        .any(|tbl| tbl.to_ascii_lowercase().contains(&q)))
        })
        .collect();

    let matching_policies: Vec<_> = policies
        .iter()
        .filter(|p| {
            q.is_empty()
                || p.table_name.to_ascii_lowercase().contains(&q)
                || p.role_id.to_ascii_lowercase().contains(&q)
                || p.using_expr.to_ascii_lowercase().contains(&q)
        })
        .collect();

    let mut html = String::new();
    if !matching_tables.is_empty() {
        html.push_str("<p><strong>Tables:</strong> ");
        let links: Vec<String> = matching_tables
            .iter()
            .map(|t| {
                let n = escape_html(&t.name);
                format!("<a href=\"/_admin/browser/table/{n}\"><code>{n}</code></a>")
            })
            .collect();
        html.push_str(&links.join(" &middot; "));
        html.push_str("</p>\n");
    }
    if !matching_dblets.is_empty() {
        html.push_str("<p><strong>Compiled DBlets:</strong> ");
        let links: Vec<String> = matching_dblets
            .iter()
            .map(|d| {
                let s = escape_html(&d.slug);
                let r = escape_html(&d.role_id);
                format!("<a href=\"/view/{s}\">{s}</a> <small>({r})</small>")
            })
            .collect();
        html.push_str(&links.join(" &middot; "));
        html.push_str("</p>\n");
    }
    if !matching_templates.is_empty() {
        html.push_str(
            "<p><strong>Matching ERP/HMS Templates:</strong></p><div class=\"tsr-actions\">",
        );
        for tpl in &matching_templates {
            html.push_str(&format!(
                "<form method=\"post\" action=\"/_admin/schema/template\">\
<input type=\"hidden\" name=\"template_id\" value=\"{}\">\
<button type=\"submit\" class=\"secondary\">Import {}</button>\
</form>",
                escape_html(&tpl.id),
                escape_html(&tpl.title)
            ));
        }
        html.push_str("</div>\n");
    }
    if !matching_policies.is_empty() {
        html.push_str(&format!(
            "<p><strong>RLS Policies:</strong> {} matching (<a href=\"/_admin/browser/policies\">view all</a>)</p>\n",
            matching_policies.len()
        ));
    }

    if html.is_empty() {
        html.push_str(
            "<p>No tables, DBlets, templates, or policies matched that search. Use <code>/schema</code> to draft a new table with AI, <code>/template</code> to browse ERP/HMS templates, or <code>/sql</code> to query.</p>",
        );
    }

    (
        StatusCode::OK,
        Html(wrap_cmd_card(
            "/search",
            &format!(
                "Search Results{}",
                if query.trim().is_empty() {
                    String::new()
                } else {
                    format!(" for '{}'", query.trim())
                }
            ),
            &html,
        )),
    )
        .into_response()
}

async fn run_admin_view_cmd(
    state: &AppState,
    claims: &crate::contracts::SessionClaims,
    headers: &HeaderMap,
    prompt: &str,
) -> Response {
    if prompt.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Html(wrap_cmd_card(
                "/view",
                "Missing View Description",
                "<div class=\"tsr-alert tsr-alert-error\">Describe the view to compile, e.g. <code>/view Show all unpaid invoices grouped by vendor</code>.</div>",
            )),
        )
            .into_response();
    }

    let inference = state.inference.read().await.clone();
    let Some(inference) = inference else {
        return (
            StatusCode::BAD_REQUEST,
            Html(wrap_cmd_card(
                "/view",
                "Inference Engine Not Configured",
                "<div class=\"tsr-alert tsr-alert-error\">Configure an Inference Engine in Section 1 before compiling views.</div>",
            )),
        )
            .into_response();
    };

    let schema = match state.engine.schema.get_schema() {
        Ok(s) => s,
        Err(err) => {
            return render_intercepted_error(state, &err, Some(claims), None, None, None, headers)
                .await;
        }
    };

    let compiler = DbletCompiler::new(
        inference,
        Arc::clone(&state.engine.query) as Arc<dyn ReadOnlyQueryExecutor>,
        Arc::clone(&state.engine.rbac) as Arc<dyn RbacGuard>,
    );

    let dblet = match compiler.compile(&schema, claims, prompt).await {
        Ok(d) => d,
        Err(err) => {
            return render_intercepted_error(state, &err, Some(claims), None, None, None, headers)
                .await;
        }
    };

    let result = match state
        .engine
        .query
        .execute_readonly(&dblet.bound_sql, claims)
        .await
    {
        Ok(r) => r,
        Err(err) => {
            return render_intercepted_error(
                state,
                &err,
                Some(claims),
                Some(dblet.bound_sql.clone()),
                None,
                None,
                headers,
            )
            .await;
        }
    };

    let rendered = match state.templates.render_dblet(&dblet, &result, claims) {
        Ok(h) => h,
        Err(err) => {
            return render_intercepted_error(
                state,
                &err,
                Some(claims),
                Some(dblet.bound_sql.clone()),
                None,
                None,
                headers,
            )
            .await;
        }
    };

    if let Err(err) = state.engine.save_dblet(&dblet) {
        return render_intercepted_error(state, &err, Some(claims), None, None, None, headers)
            .await;
    }

    let safe_slug = escape_html(&dblet.slug);
    let inner = format!(
        "<div class=\"tsr-actions\">\
<a href=\"/view/{safe_slug}\">Open /view/{safe_slug}</a>\
<form method=\"post\" action=\"/view/{safe_slug}/pin\">\
<input type=\"hidden\" name=\"pinned\" value=\"true\">\
<button type=\"submit\">Pin to Sidebar</button>\
</form>\
</div>\n{rendered}"
    );
    (
        StatusCode::OK,
        Html(wrap_cmd_card(
            "/view",
            &format!("Compiled View: {}", dblet.slug),
            &inner,
        )),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slash_command_overrides_dropdown_mode() {
        let (mode, arg) = parse_slash_command(Some("search"), "/sql SELECT * FROM invoices");
        assert_eq!(mode, "sql");
        assert_eq!(arg, "SELECT * FROM invoices");

        let (mode2, arg2) = parse_slash_command(Some("form"), "Record cash received");
        assert_eq!(mode2, "form");
        assert_eq!(arg2, "Record cash received");

        let (mode3, arg3) = parse_slash_command(None, "/template cash");
        assert_eq!(mode3, "template");
        assert_eq!(arg3, "cash");
    }

    #[test]
    fn auto_admin_mode_routes_intelligently() {
        assert_eq!(resolve_auto_admin_mode("SELECT * FROM invoices"), "sql");
        assert_eq!(resolve_auto_admin_mode("TSR-A8D5ED"), "audit");
        assert_eq!(
            resolve_auto_admin_mode("Create table for warranty claims"),
            "schema"
        );
        assert_eq!(
            resolve_auto_admin_mode("ERP template for inventory"),
            "template"
        );
        assert_eq!(resolve_auto_admin_mode("invoices"), "search");
    }
}
