//! ITEM-09: Health/Readiness Probes (`/healthz`, `/readyz`), Online `VACUUM` Compaction,
//! Rotating Hot `.tsr` Backups with SHA-256 Verification, and Admin Telemetry Dashboard
//! (`/_admin/health`).
//!
//! Security invariants:
//! - `/healthz` and `/readyz` NEVER expose file paths, table names, user counts, or stack traces.
//! - `/_admin/health*` strictly requires an authenticated Admin session (`require_admin`) and
//!   enforces Gate 3.6 CSP (zero inline `<script>`, `<style>`, `style=`, or `on*` handlers).
//! - Backup destination directories reject `..` path traversal (`validate_backup_dir`).

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::Json;
use axum_extra::extract::CookieJar;
use chrono::Utc;
use serde::Deserialize;
use serde_json::json;

use crate::server::admin_html::render_admin_nav;
use crate::server::coerce::error_status_code;
use crate::server::crons::validate_cron_expr;
use crate::server::handlers::require_admin;
use crate::server::html::{escape_html, render_document_with_appearance};
use crate::server::AppState;
use crate::settings::BackupScheduleConfig;
use crate::storage::{validate_backup_dir_confined, BackupManager, CompactionReport};

#[derive(Debug, Deserialize, Default)]
pub struct HealthQuery {
    pub db: Option<String>,
    pub format: Option<String>,
}

fn wants_json(headers: &HeaderMap, format: Option<&str>) -> bool {
    if format
        .map(|f| f.trim().eq_ignore_ascii_case("json"))
        .unwrap_or(false)
    {
        return true;
    }
    headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.to_ascii_lowercase().contains("application/json"))
        .unwrap_or(false)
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
        let raw_k = parts.next().unwrap_or("").replace('+', " ");
        let raw_v = parts.next().unwrap_or("").replace('+', " ");
        if let (Ok(k), Ok(v)) = (urlencoding::decode(&raw_k), urlencoding::decode(&raw_v)) {
            map.insert(k.into_owned(), v.into_owned());
        }
    }
    map
}

fn format_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

/// `GET /healthz` — Unauthenticated liveness probe (zero sensitive info leaked).
pub async fn healthz() -> impl IntoResponse {
    (
        StatusCode::OK,
        Json(json!({
            "status": "ok",
            "version": env!("CARGO_PKG_VERSION"),
        })),
    )
}

/// `GET /readyz` — Unauthenticated readiness probe verifying `redb` read-tx health.
/// Never leaks file paths, table names, user counts, or internal error strings.
pub async fn readyz(State(state): State<Arc<AppState>>) -> Response {
    match state.engine.storage.check_readiness() {
        Ok(()) => (
            StatusCode::OK,
            Json(json!({
                "status": "ready",
                "version": env!("CARGO_PKG_VERSION"),
            })),
        )
            .into_response(),
        Err(_) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "status": "unavailable",
            })),
        )
            .into_response(),
    }
}

/// `GET /_admin/health` — Authenticated Admin storage, index, cache, and backup diagnostics.
pub async fn admin_health_get(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HealthQuery>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }

    let (active_db, engine, _) = match state.db_registry.resolve(q.db.as_deref()) {
        Ok(res) => res,
        Err(err) => {
            return (
                error_status_code(&err),
                Json(json!({ "error": err.to_string() })),
            )
                .into_response();
        }
    };

    let uptime_secs = state.started_at.elapsed().as_secs();
    let active_pg = state.active_pgwire_connections.load(Ordering::Relaxed);
    let diag = match engine.collect_diagnostics(active_pg, uptime_secs) {
        Ok(d) => d,
        Err(err) => {
            return (
                error_status_code(&err),
                Json(json!({ "error": err.to_string() })),
            )
                .into_response();
        }
    };

    if wants_json(&headers, q.format.as_deref()) {
        return (StatusCode::OK, Json(diag)).into_response();
    }

    let schedule = engine.settings.get_backup_schedule().unwrap_or_default();
    let html = render_admin_health_page(&state, &active_db, &diag, &schedule, None, None);
    (StatusCode::OK, Html(html)).into_response()
}

/// `POST /_admin/health/vacuum` — Runs online `VACUUM` compaction on the selected `.tsr` DB.
pub async fn admin_vacuum_post(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HealthQuery>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }

    let (active_db, engine, _) = match state.db_registry.resolve(q.db.as_deref()) {
        Ok(res) => res,
        Err(err) => {
            return (
                error_status_code(&err),
                Json(json!({ "error": err.to_string() })),
            )
                .into_response();
        }
    };

    let report: CompactionReport = match engine.storage.compact() {
        Ok(r) => r,
        Err(err) => {
            if wants_json(&headers, q.format.as_deref()) {
                return (
                    error_status_code(&err),
                    Json(json!({ "error": err.to_string() })),
                )
                    .into_response();
            }
            let diag = engine
                .collect_diagnostics(
                    state.active_pgwire_connections.load(Ordering::Relaxed),
                    state.started_at.elapsed().as_secs(),
                )
                .unwrap();
            let schedule = engine.settings.get_backup_schedule().unwrap_or_default();
            return (
                error_status_code(&err),
                Html(render_admin_health_page(
                    &state,
                    &active_db,
                    &diag,
                    &schedule,
                    None,
                    Some(&err.to_string()),
                )),
            )
                .into_response();
        }
    };

    if wants_json(&headers, q.format.as_deref()) {
        return (StatusCode::OK, Json(report)).into_response();
    }

    let diag = engine
        .collect_diagnostics(
            state.active_pgwire_connections.load(Ordering::Relaxed),
            state.started_at.elapsed().as_secs(),
        )
        .unwrap();
    let schedule = engine.settings.get_backup_schedule().unwrap_or_default();
    let msg = format!(
        "VACUUM complete on '{active_db}.tsr': {} -> {} (reclaimed {}).",
        format_bytes(report.before_bytes),
        format_bytes(report.after_bytes),
        format_bytes(report.reclaimed_bytes),
    );
    (
        StatusCode::OK,
        Html(render_admin_health_page(
            &state,
            &active_db,
            &diag,
            &schedule,
            Some(&msg),
            None,
        )),
    )
        .into_response()
}

/// `POST /_admin/health/backup` — Runs an immediate verified rotating hot `.tsr` backup.
pub async fn admin_backup_now_post(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HealthQuery>,
    headers: HeaderMap,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }

    let (active_db, engine, _) = match state.db_registry.resolve(q.db.as_deref()) {
        Ok(res) => res,
        Err(err) => {
            return (
                error_status_code(&err),
                Json(json!({ "error": err.to_string() })),
            )
                .into_response();
        }
    };

    let form = parse_form_map(&body);
    let mut schedule = engine.settings.get_backup_schedule().unwrap_or_default();
    let dest_raw = form
        .get("dest_dir")
        .map(String::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&schedule.dest_dir);
    let retain = form
        .get("retention_count")
        .and_then(|s| s.trim().parse::<usize>().ok())
        .unwrap_or(schedule.retention_count)
        .clamp(1, 365);

    let dest_path = match validate_backup_dir_confined(dest_raw, engine.storage.path()) {
        Ok(p) => p,
        Err(err) => {
            if wants_json(&headers, q.format.as_deref()) {
                return (
                    error_status_code(&err),
                    Json(json!({ "error": err.to_string() })),
                )
                    .into_response();
            }
            let diag = engine
                .collect_diagnostics(
                    state.active_pgwire_connections.load(Ordering::Relaxed),
                    state.started_at.elapsed().as_secs(),
                )
                .unwrap();
            return (
                error_status_code(&err),
                Html(render_admin_health_page(
                    &state,
                    &active_db,
                    &diag,
                    &schedule,
                    None,
                    Some(&err.to_string()),
                )),
            )
                .into_response();
        }
    };

    match BackupManager::run_rotating_backup(&engine.storage, &dest_path, retain) {
        Ok(res) => {
            schedule.last_backup_at = Some(Utc::now().to_rfc3339());
            schedule.last_backup_file = Some(res.filename.clone());
            schedule.last_backup_sha256 = Some(res.sha256_hex.clone());
            schedule.last_status = Some(format!(
                "Verified ({}, pruned {} old)",
                format_bytes(res.size_bytes),
                res.pruned_files.len()
            ));
            let _ = engine.settings.save_backup_schedule(&schedule);

            if wants_json(&headers, q.format.as_deref()) {
                return (StatusCode::OK, Json(res)).into_response();
            }
            let diag = engine
                .collect_diagnostics(
                    state.active_pgwire_connections.load(Ordering::Relaxed),
                    state.started_at.elapsed().as_secs(),
                )
                .unwrap();
            let msg = format!(
                "Verified backup '{}' created ({}, SHA-256 {}..., pruned {} old).",
                res.filename,
                format_bytes(res.size_bytes),
                &res.sha256_hex[..12],
                res.pruned_files.len()
            );
            (
                StatusCode::OK,
                Html(render_admin_health_page(
                    &state,
                    &active_db,
                    &diag,
                    &schedule,
                    Some(&msg),
                    None,
                )),
            )
                .into_response()
        }
        Err(err) => {
            if wants_json(&headers, q.format.as_deref()) {
                return (
                    error_status_code(&err),
                    Json(json!({ "error": err.to_string() })),
                )
                    .into_response();
            }
            let diag = engine
                .collect_diagnostics(
                    state.active_pgwire_connections.load(Ordering::Relaxed),
                    state.started_at.elapsed().as_secs(),
                )
                .unwrap();
            (
                error_status_code(&err),
                Html(render_admin_health_page(
                    &state,
                    &active_db,
                    &diag,
                    &schedule,
                    None,
                    Some(&err.to_string()),
                )),
            )
                .into_response()
        }
    }
}

/// `POST /_admin/health/backup-schedule` — Saves per-DB automated rotating backup schedule.
pub async fn admin_save_backup_schedule_post(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HealthQuery>,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }

    let (active_db, engine, _) = match state.db_registry.resolve(q.db.as_deref()) {
        Ok(res) => res,
        Err(err) => {
            return (error_status_code(&err), err.to_string()).into_response();
        }
    };

    let form = parse_form_map(&body);
    let mut cfg = engine.settings.get_backup_schedule().unwrap_or_default();
    cfg.enabled = form
        .get("enabled")
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "true" | "1" | "on"))
        .unwrap_or(false);
    let cron_expr = form
        .get("cron_expr")
        .map(String::as_str)
        .unwrap_or(&cfg.cron_expr)
        .trim()
        .to_string();
    let dest_dir = form
        .get("dest_dir")
        .map(String::as_str)
        .unwrap_or(&cfg.dest_dir)
        .trim()
        .to_string();
    let retain = form
        .get("retention_count")
        .and_then(|s| s.trim().parse::<usize>().ok())
        .unwrap_or(cfg.retention_count)
        .clamp(1, 365);

    if let Err(err) = validate_cron_expr(&cron_expr) {
        let diag = engine
            .collect_diagnostics(
                state.active_pgwire_connections.load(Ordering::Relaxed),
                state.started_at.elapsed().as_secs(),
            )
            .unwrap();
        return (
            StatusCode::BAD_REQUEST,
            Html(render_admin_health_page(
                &state,
                &active_db,
                &diag,
                &cfg,
                None,
                Some(&err),
            )),
        )
            .into_response();
    }
    if let Err(err) = validate_backup_dir_confined(&dest_dir, engine.storage.path()) {
        let diag = engine
            .collect_diagnostics(
                state.active_pgwire_connections.load(Ordering::Relaxed),
                state.started_at.elapsed().as_secs(),
            )
            .unwrap();
        return (
            error_status_code(&err),
            Html(render_admin_health_page(
                &state,
                &active_db,
                &diag,
                &cfg,
                None,
                Some(&err.to_string()),
            )),
        )
            .into_response();
    }

    cfg.cron_expr = cron_expr;
    cfg.dest_dir = dest_dir;
    cfg.retention_count = retain;
    let _ = engine.settings.save_backup_schedule(&cfg);

    let diag = engine
        .collect_diagnostics(
            state.active_pgwire_connections.load(Ordering::Relaxed),
            state.started_at.elapsed().as_secs(),
        )
        .unwrap();
    (
        StatusCode::OK,
        Html(render_admin_health_page(
            &state,
            &active_db,
            &diag,
            &cfg,
            Some("Automated rotating backup schedule saved."),
            None,
        )),
    )
        .into_response()
}

/// `POST /_admin/service/{action}` (`install` | `start` | `stop` | `uninstall`).
pub async fn admin_service_action_post(
    State(state): State<Arc<AppState>>,
    axum::extract::Path(action): axum::extract::Path<String>,
    Query(q): Query<HealthQuery>,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }
    let (active_db, engine, _) = match state.db_registry.resolve(q.db.as_deref()) {
        Ok(res) => res,
        Err(err) => {
            return (
                error_status_code(&err),
                Json(json!({ "error": err.to_string() })),
            )
                .into_response();
        }
    };
    let form = parse_form_map(&body);
    let name = form
        .get("name")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "tessera".to_string());
    let system_wide = form
        .get("system_wide")
        .map(|v| matches!(v.trim(), "1" | "true" | "on" | "yes"))
        .unwrap_or(false);
    let headless = form
        .get("headless")
        .map(|v| matches!(v.trim(), "1" | "true" | "on" | "yes"))
        .unwrap_or(state.config.headless);
    let exe_path = std::env::current_exe().unwrap_or_else(|_| std::path::PathBuf::from("tessera"));
    let spec = crate::service::ServiceSpec {
        name: name.clone(),
        exe_path,
        db_path: engine.storage.path().to_path_buf(),
        host: state.config.host.clone(),
        port: state.config.port,
        db_port: state.config.db_port,
        headless,
        system_wide,
    };

    let outcome = match action.as_str() {
        "install" => crate::service::install_service(&spec, true),
        "start" => crate::service::start_service(&name, system_wide),
        "stop" => crate::service::stop_service(&name, system_wide),
        "uninstall" => crate::service::uninstall_service(&name, system_wide),
        other => Err(crate::contracts::TesseraError::InvalidInput(format!(
            "Unknown service action '{other}'"
        ))),
    };

    let (notice, err_msg) = match outcome {
        Ok(msg) => (Some(msg), None),
        Err(e) => (None, Some(e.to_string())),
    };

    let diag = engine
        .collect_diagnostics(
            state.active_pgwire_connections.load(Ordering::Relaxed),
            state.started_at.elapsed().as_secs(),
        )
        .unwrap();
    let cfg = engine.settings.get_backup_schedule().unwrap_or_default();
    (
        if err_msg.is_some() {
            StatusCode::BAD_REQUEST
        } else {
            StatusCode::OK
        },
        Html(render_admin_health_page(
            &state,
            &active_db,
            &diag,
            &cfg,
            notice.as_deref(),
            err_msg.as_deref(),
        )),
    )
        .into_response()
}

fn render_admin_health_page(
    state: &AppState,
    active_db: &str,
    diag: &crate::storage::StorageDiagnostics,
    schedule: &BackupScheduleConfig,
    flash: Option<&str>,
    error: Option<&str>,
) -> String {
    let org = state.engine.settings.get().unwrap_or_default();
    let appearance = state.engine.settings.get_appearance().unwrap_or_default();
    let sidebar = render_admin_nav("admin");
    let q_db = urlencoding::encode(active_db);
    let safe_db = escape_html(active_db);

    let flash_html = flash
        .map(|m| format!("<div class=\"tsr-alert\">{}</div>\n", escape_html(m)))
        .unwrap_or_default();
    let error_html = error
        .map(|m| {
            format!(
                "<div class=\"tsr-alert tsr-alert-error\" role=\"alert\">{}</div>\n",
                escape_html(m)
            )
        })
        .unwrap_or_default();

    let total_cache = diag.arrow_cache_hits + diag.arrow_cache_misses;
    let hit_rate = if total_cache == 0 {
        "N/A".to_string()
    } else {
        format!(
            "{:.1}%",
            (diag.arrow_cache_hits as f64 / total_cache as f64) * 100.0
        )
    };

    let mut tbl_rows = String::new();
    for t in &diag.tables {
        tbl_rows.push_str(&format!(
            "<tr><td><strong>{}</strong></td><td>{}</td><td>{}</td><td>{}</td></tr>\n",
            escape_html(&t.name),
            t.row_count,
            format_bytes(t.approx_bytes),
            t.index_count
        ));
    }
    if tbl_rows.is_empty() {
        tbl_rows.push_str("<tr><td colspan=\"4\">No user tables yet.</td></tr>\n");
    }

    let mut idx_rows = String::new();
    for idx in &diag.indexes {
        let kind = if idx.unique { "UNIQUE" } else { "INDEX" };
        idx_rows.push_str(&format!(
            "<tr><td><code>{}</code></td><td>{}</td><td><span class=\"tsr-badge\">{kind}</span></td><td><code>{}</code></td><td>{}</td><td>{}</td></tr>\n",
            escape_html(&idx.index_name),
            escape_html(&idx.table_name),
            escape_html(&idx.columns.join(", ")),
            idx.entry_count,
            format_bytes(idx.approx_bytes)
        ));
    }
    if idx_rows.is_empty() {
        idx_rows.push_str("<tr><td colspan=\"6\">No secondary indexes defined yet.</td></tr>\n");
    }

    let enabled_chk = if schedule.enabled { " checked" } else { "" };
    let last_backup = escape_html(schedule.last_backup_at.as_deref().unwrap_or("Never"));
    let last_status = escape_html(schedule.last_status.as_deref().unwrap_or("-"));

    let body = format!(
        "<div id=\"tsr-shell\">\n\
{sidebar}\n\
<main id=\"tsr-stage\">\n\
<h1>Storage Health, VACUUM &amp; Backups &mdash; <code>{safe_db}.tsr</code></h1>\n\
{flash_html}{error_html}\
<div class=\"tsr-grid\">\n\
<div class=\"tsr-kpi\"><span>Disk Size</span><strong>{}</strong></div>\n\
<div class=\"tsr-kpi\"><span>Total User Rows</span><strong>{}</strong></div>\n\
<div class=\"tsr-kpi\"><span>Arrow Cache Hit Rate</span><strong>{hit_rate}</strong></div>\n\
<div class=\"tsr-kpi\"><span>DBlet Hydrations</span><strong>{}</strong></div>\n\
<div class=\"tsr-kpi\"><span>Blob Objects ({} buckets)</span><strong>{} ({})</strong></div>\n\
<div class=\"tsr-kpi\"><span>Active Streams (SSE / pgwire)</span><strong>{} / {}</strong></div>\n\
</div>\n\
<article>\n\
<h2>Online Storage Compaction (VACUUM)</h2>\n\
<p><small>Reclaims freed B-Tree pages from deleted rows and garbage-collected blob chunks inside <code>{safe_db}.tsr</code> without taking the server offline. Schema v{} &middot; Policy epoch {} &middot; Uptime {}s.</small></p>\n\
<form method=\"post\" action=\"/_admin/health/vacuum?db={q_db}\">\n\
<button type=\"submit\">Run VACUUM Compaction Now</button>\n\
</form>\n\
</article>\n\
<article>\n\
<h2>Rotating Verified Hot Backups</h2>\n\
<p><small>Last run: <strong>{last_backup}</strong> &middot; Status: {last_status}</small></p>\n\
<form method=\"post\" action=\"/_admin/health/backup?db={q_db}\">\n\
<div class=\"tsr-grid\">\n\
<label>Backup Directory<input type=\"text\" name=\"dest_dir\" value=\"{}\" required></label>\n\
<label>Retain Latest N Snapshots<input type=\"number\" name=\"retention_count\" value=\"{}\" min=\"1\" max=\"365\"></label>\n\
</div>\n\
<div class=\"tsr-actions\"><button type=\"submit\">Run Verified Backup Now</button></div>\n\
</form>\n\
<hr>\n\
<form method=\"post\" action=\"/_admin/health/backup-schedule?db={q_db}\">\n\
<div class=\"tsr-grid\">\n\
<label><input type=\"checkbox\" name=\"enabled\" value=\"true\"{enabled_chk}> Enable Automated Backup Schedule</label>\n\
<label>5-Field UTC Cron<input type=\"text\" name=\"cron_expr\" value=\"{}\" required></label>\n\
<label>Backup Directory<input type=\"text\" name=\"dest_dir\" value=\"{}\" required></label>\n\
<label>Retention Count<input type=\"number\" name=\"retention_count\" value=\"{}\" min=\"1\" max=\"365\"></label>\n\
</div>\n\
<div class=\"tsr-actions\"><button type=\"submit\" class=\"secondary\">Save Backup Schedule</button></div>\n\
</form>\n\
</article>\n\
<article>\n\
<h2>Table Storage Breakdown</h2>\n\
<table><thead><tr><th>Table</th><th>Rows</th><th>Approx Data Bytes</th><th>Indexes</th></tr></thead><tbody>\n\
{tbl_rows}\
</tbody></table>\n\
</article>\n\
<article>\n\
<h2>B-Tree Secondary Indexes</h2>\n\
<table><thead><tr><th>Index</th><th>Table</th><th>Type</th><th>Columns</th><th>Entries</th><th>Approx Bytes</th></tr></thead><tbody>\n\
{idx_rows}\
</tbody></table>\n\
</article>\n\
</main>\n\
</div>",
        format_bytes(diag.file_size_bytes),
        diag.total_rows,
        diag.dblet_cache_hits,
        diag.bucket_count,
        diag.blob_object_count,
        format_bytes(diag.total_blob_bytes),
        diag.active_sse_subscribers,
        diag.active_pgwire_connections,
        diag.schema_version,
        diag.policy_epoch,
        diag.uptime_secs,
        escape_html(&schedule.dest_dir),
        schedule.retention_count,
        escape_html(&schedule.cron_expr),
        escape_html(&schedule.dest_dir),
        schedule.retention_count,
    );

    render_document_with_appearance(
        &format!("{} — Storage Health & Backups", org.org_name),
        &body,
        &appearance,
    )
}
