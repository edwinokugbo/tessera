//! Wave 2: Prompt-Driven Cron Engine (`_ai_crons`).
//!
//! Compile-once, run-deterministically:
//! - Admin prompts a schedule (e.g. "Send payment reminders to overdue invoices every Tuesday at 9 AM UTC").
//! - Plane B compiles the prompt ONCE into a 5-field UTC `cron_expr`, `EXPLAIN`-verified read-only
//!   `bound_sql`, and MiniJinja templates.
//! - Every subsequent scheduled or manual run executes 100% in Plane A with **ZERO LLM tokens**
//!   and writes an immutable `AuditEvent` to `_ai_audit`.
//! - Scoped strictly per `.tsr` database (Rule 9).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum_extra::extract::CookieJar;
use chrono::{DateTime, Datelike, Timelike, Utc};
use serde_json::json;

use crate::ai::HttpInferenceProvider;
use crate::contracts::{
    generate_trace_id, AuditActionType, AuditEvent, ReadOnlyQueryExecutor, SessionClaims,
};
use crate::query::PlaneAEngine;
use crate::server::admin::{render_admin_page, render_admin_page_tab};
use crate::server::handlers::require_admin;
use crate::server::public_portal::{
    dispatch_email_gateway, dispatch_messaging_gateway, resolve_web_plugins_with_vault,
};
use crate::server::AppState;
use crate::settings::{CronActionKind, CronJobConfig};

// ============================================================================
// Pure-Rust 5-Field UTC Cron Expression Parser & Matcher
// ============================================================================

/// Validates a standard 5-field UTC cron expression: `<min> <hour> <dom> <month> <dow>`.
pub fn validate_cron_expr(expr: &str) -> Result<(), String> {
    let fields: Vec<&str> = expr.split_whitespace().collect();
    if fields.len() != 5 {
        return Err(format!(
            "Cron expression must have exactly 5 fields (min hour dom month dow); got {}",
            fields.len()
        ));
    }
    let bounds = [
        ("minute", 0u32, 59u32),
        ("hour", 0, 23),
        ("day-of-month", 1, 31),
        ("month", 1, 12),
        ("day-of-week", 0, 7),
    ];
    for (idx, (label, min_v, max_v)) in bounds.iter().enumerate() {
        parse_cron_field(fields[idx], *min_v, *max_v)
            .map_err(|e| format!("Invalid {label} field '{}': {e}", fields[idx]))?;
    }
    Ok(())
}

fn parse_cron_field(field: &str, min_v: u32, max_v: u32) -> Result<Vec<u32>, String> {
    let mut values = Vec::new();
    for part in field.split(',') {
        let part = part.trim();
        if part.is_empty() {
            return Err("empty segment".into());
        }
        let (range_part, step) = if let Some((lhs, rhs)) = part.split_once('/') {
            let s = rhs
                .parse::<u32>()
                .map_err(|_| format!("invalid step '{rhs}'"))?;
            if s == 0 {
                return Err("step must be >= 1".into());
            }
            (lhs, s)
        } else {
            (part, 1u32)
        };

        let (start, end) = if range_part == "*" {
            (min_v, max_v)
        } else if let Some((a_s, b_s)) = range_part.split_once('-') {
            let a = a_s
                .parse::<u32>()
                .map_err(|_| format!("invalid number '{a_s}'"))?;
            let b = b_s
                .parse::<u32>()
                .map_err(|_| format!("invalid number '{b_s}'"))?;
            if a < min_v || b > max_v || a > b {
                return Err(format!("range {a}-{b} out of bounds {min_v}..={max_v}"));
            }
            (a, b)
        } else {
            let n = range_part
                .parse::<u32>()
                .map_err(|_| format!("invalid number '{range_part}'"))?;
            if n < min_v || n > max_v {
                return Err(format!("value {n} out of bounds {min_v}..={max_v}"));
            }
            if part.contains('/') {
                (n, max_v)
            } else {
                (n, n)
            }
        };

        let mut v = start;
        while v <= end {
            values.push(v);
            v = v.saturating_add(step);
            if step == 0 {
                break;
            }
        }
    }
    Ok(values)
}

/// Returns `true` if `dt` (in UTC) satisfies the 5-field cron expression.
pub fn matches_cron_utc(expr: &str, dt: DateTime<Utc>) -> bool {
    let fields: Vec<&str> = expr.split_whitespace().collect();
    if fields.len() != 5 {
        return false;
    }
    let Ok(mins) = parse_cron_field(fields[0], 0, 59) else {
        return false;
    };
    let Ok(hours) = parse_cron_field(fields[1], 0, 23) else {
        return false;
    };
    let Ok(doms) = parse_cron_field(fields[2], 1, 31) else {
        return false;
    };
    let Ok(months) = parse_cron_field(fields[3], 1, 12) else {
        return false;
    };
    let Ok(dows) = parse_cron_field(fields[4], 0, 7) else {
        return false;
    };

    let dow_sun0 = dt.weekday().num_days_from_sunday(); // 0=Sun..6=Sat
    let dow_match = dows
        .iter()
        .any(|&d| d == dow_sun0 || (d == 7 && dow_sun0 == 0));

    mins.contains(&dt.minute())
        && hours.contains(&dt.hour())
        && doms.contains(&dt.day())
        && months.contains(&dt.month())
        && dow_match
}

// ============================================================================
// Deterministic Zero-Token Cron Job Executor
// ============================================================================

#[derive(Debug, Clone)]
pub struct CronRunSummary {
    pub matched_rows: usize,
    pub dispatched: usize,
    pub errors: usize,
    pub status_message: String,
}

fn render_cron_template(tpl: &str, row: &serde_json::Value, total: usize) -> String {
    if tpl.trim().is_empty() {
        return String::new();
    }
    let mut env = minijinja::Environment::new();
    env.set_auto_escape_callback(|_| minijinja::AutoEscape::None);
    if env.add_template("cron", tpl).is_err() {
        return tpl.to_string();
    }
    env.get_template("cron")
        .ok()
        .and_then(|t| {
            t.render(minijinja::context!(row => row, total_rows => total))
                .ok()
        })
        .unwrap_or_else(|| tpl.to_string())
}

/// Executes a single compiled cron job strictly in Plane A (**ZERO LLM tokens**),
/// dispatches outbound gateways if configured, updates `last_run_at`/`run_count`,
/// and records an immutable audit event in `_ai_audit`.
pub async fn execute_cron_job(
    engine: &PlaneAEngine,
    job: &CronJobConfig,
) -> Result<CronRunSummary, String> {
    let sys_claims = SessionClaims {
        user_id: format!("cron:{}", job.id),
        email: "cron@tessera.internal".to_string(),
        role_id: "admin".to_string(),
        is_admin: true,
        custom: HashMap::new(),
    };

    let result = engine
        .query
        .execute_readonly(&job.bound_sql, &sys_claims)
        .await
        .map_err(|e| format!("Cron SQL failed: {e}"))?;

    let matched_rows = result.rows.len();
    let raw_plugins = engine.settings.get_web_plugins().unwrap_or_default();
    let plugins = resolve_web_plugins_with_vault(engine, &raw_plugins).unwrap_or(raw_plugins);
    let mut dispatched = 0usize;
    let mut errors = 0usize;
    let mut last_err = String::new();

    match job.action_kind {
        CronActionKind::AuditSummary => {
            dispatched = matched_rows;
        }
        CronActionKind::Email => {
            for row in &result.rows {
                let row_val = serde_json::Value::Object(
                    row.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
                );
                let to = job
                    .recipient_column
                    .as_deref()
                    .and_then(|col| row.get(col))
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let Some(recipient) = to else {
                    continue;
                };
                let subject = render_cron_template(&job.subject_template, &row_val, matched_rows);
                let body = render_cron_template(&job.body_template, &row_val, matched_rows);
                match dispatch_email_gateway(&plugins, recipient, &subject, &body).await {
                    Ok(_) => dispatched += 1,
                    Err(err) => {
                        errors += 1;
                        last_err = err;
                    }
                }
            }
        }
        CronActionKind::MessagingWebhook => {
            for row in &result.rows {
                let row_val = serde_json::Value::Object(
                    row.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
                );
                let to = job
                    .recipient_column
                    .as_deref()
                    .and_then(|col| row.get(col))
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .unwrap_or("default");
                let body = render_cron_template(&job.body_template, &row_val, matched_rows);
                match dispatch_messaging_gateway(&plugins, to, &body).await {
                    Ok(_) => dispatched += 1,
                    Err(err) => {
                        errors += 1;
                        last_err = err;
                    }
                }
            }
        }
    }

    let status_message = if errors > 0 {
        format!(
            "Matched {matched_rows} row(s), dispatched {dispatched}, {errors} failed ({last_err})"
        )
    } else {
        format!("OK: matched {matched_rows} row(s), processed {dispatched} (0 LLM tokens)")
    };

    // Update cron run metadata in _ai_settings
    let mut updated = job.clone();
    updated.last_run_at = Some(Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string());
    updated.last_status = Some(status_message.clone());
    updated.run_count = updated.run_count.saturating_add(1);
    let _ = engine.settings.upsert_cron_job(updated);

    // Record tamper-evident audit entry in _ai_audit
    let audit = AuditEvent::new(
        generate_trace_id(),
        Some(format!("cron:{}", job.id)),
        AuditActionType::TriggerRun,
        json!({
            "cron_id": job.id,
            "cron_name": job.name,
            "cron_expr": job.cron_expr,
            "matched_rows": matched_rows,
            "dispatched": dispatched,
            "errors": errors,
            "status": status_message,
        }),
    );
    let _ = engine.storage.put_json("_ai_audit", &audit.id, &audit);

    Ok(CronRunSummary {
        matched_rows,
        dispatched,
        errors,
        status_message,
    })
}

/// Spawns the lightweight background Tokio scheduler that ticks every 60 seconds and executes
/// any matching enabled cron jobs across mounted `.tsr` databases with ZERO LLM tokens.
pub fn spawn_cron_scheduler(state: Arc<AppState>) {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(60));
        // Skip the immediate startup tick so boot stays instant.
        interval.tick().await;
        loop {
            interval.tick().await;
            let now = Utc::now();
            let jobs = state.engine.settings.list_cron_jobs().unwrap_or_default();
            for job in jobs {
                if !job.enabled {
                    continue;
                }
                if matches_cron_utc(&job.cron_expr, now) {
                    match execute_cron_job(&state.engine, &job).await {
                        Ok(summary) => {
                            tracing::info!(
                                cron_id = %job.id,
                                cron_name = %job.name,
                                status = %summary.status_message,
                                "Executed Plane A cron job"
                            );
                        }
                        Err(err) => {
                            tracing::warn!(
                                cron_id = %job.id,
                                cron_name = %job.name,
                                error = %err,
                                "Plane A cron job failed"
                            );
                        }
                    }
                }
            }

            // ITEM-09: Automated per-DB rotating hot `.tsr` backup schedule (0 LLM tokens)
            if let Ok(mut bcfg) = state.engine.settings.get_backup_schedule() {
                if bcfg.enabled && matches_cron_utc(&bcfg.cron_expr, now) {
                    if let Ok(dir) = crate::storage::validate_backup_dir_confined(
                        &bcfg.dest_dir,
                        state.engine.storage.path(),
                    ) {
                        match crate::storage::BackupManager::run_rotating_backup(
                            &state.engine.storage,
                            &dir,
                            bcfg.retention_count,
                        ) {
                            Ok(res) => {
                                bcfg.last_backup_at = Some(now.to_rfc3339());
                                bcfg.last_backup_file = Some(res.filename.clone());
                                bcfg.last_backup_sha256 = Some(res.sha256_hex.clone());
                                bcfg.last_status = Some(format!(
                                    "Verified ({} bytes, pruned {})",
                                    res.size_bytes,
                                    res.pruned_files.len()
                                ));
                                let _ = state.engine.settings.save_backup_schedule(&bcfg);
                            }
                            Err(err) => {
                                bcfg.last_status = Some(format!("Failed: {err}"));
                                let _ = state.engine.settings.save_backup_schedule(&bcfg);
                            }
                        }
                    }
                }
            }
        }
    });
}

// ============================================================================
// Admin HTTP Handlers (`/_admin/crons/*`)
// ============================================================================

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

fn parse_action_kind(raw: &str) -> CronActionKind {
    match raw.trim().to_ascii_lowercase().as_str() {
        "email" => CronActionKind::Email,
        "messaging_webhook" | "messaging" | "sms" | "whatsapp" | "webhook" => {
            CronActionKind::MessagingWebhook
        }
        _ => CronActionKind::AuditSummary,
    }
}

/// `POST /_admin/crons/compile` — Uses Plane B ONCE to compile a plain-English schedule into
/// a verified 5-field UTC cron job, checks `bound_sql` via Plane A `EXPLAIN`, and saves it per-DB.
pub async fn admin_compile_cron(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    let claims = match require_admin(&state, &jar) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    let form = parse_form_map(&body);
    let prompt = form.get("prompt").cloned().unwrap_or_default();
    if prompt.trim().is_empty() {
        return render_admin_page(
            &state,
            StatusCode::BAD_REQUEST,
            None,
            Some("Please enter a plain-English schedule prompt."),
        );
    }

    let org = state.engine.settings.get().unwrap_or_default();
    let Some(cfg) = org.inference else {
        return render_admin_page(
            &state,
            StatusCode::BAD_REQUEST,
            None,
            Some("Configure an Inference Engine in Section 1 to compile natural-language crons, or create a deterministic cron directly below."),
        );
    };

    let ddl = state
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
    let draft = match provider.compile_cron_job(&ddl, &prompt).await {
        Ok(d) => d,
        Err(err) => {
            return render_admin_page(
                &state,
                StatusCode::BAD_GATEWAY,
                None,
                Some(&format!("Cron compilation failed: {err}")),
            );
        }
    };

    if let Err(err) = validate_cron_expr(&draft.cron_expr) {
        return render_admin_page(
            &state,
            StatusCode::UNPROCESSABLE_ENTITY,
            None,
            Some(&format!("Compiled cron expression invalid: {err}")),
        );
    }

    if let Err(err) = state
        .engine
        .query
        .explain_readonly(&draft.bound_sql, &claims)
        .await
    {
        return render_admin_page(
            &state,
            StatusCode::UNPROCESSABLE_ENTITY,
            None,
            Some(&format!("Compiled cron SQL failed Plane A EXPLAIN: {err}")),
        );
    }

    let job = CronJobConfig {
        id: format!("cron-{}", uuid::Uuid::now_v7()),
        name: if draft.name.trim().is_empty() {
            prompt.chars().take(48).collect()
        } else {
            draft.name.trim().to_string()
        },
        prompt: prompt.trim().to_string(),
        cron_expr: draft.cron_expr.trim().to_string(),
        bound_sql: draft.bound_sql.trim().to_string(),
        action_kind: parse_action_kind(draft.action_kind.as_deref().unwrap_or("audit_summary")),
        recipient_column: draft.recipient_column.filter(|s| !s.trim().is_empty()),
        subject_template: draft.subject_template,
        body_template: draft.body_template,
        enabled: true,
        last_run_at: None,
        last_status: Some("Compiled & verified (ready)".into()),
        run_count: 0,
    };

    if let Err(err) = state.engine.settings.upsert_cron_job(job.clone()) {
        return render_admin_page(
            &state,
            StatusCode::INTERNAL_SERVER_ERROR,
            None,
            Some(&err.to_string()),
        );
    }

    render_admin_page_tab(
        &state,
        StatusCode::OK,
        "automation",
        Some(&format!(
            "Compiled deterministic cron '{}' ({}) — future runs use 0 LLM tokens.",
            job.name, job.cron_expr
        )),
        None,
        None,
    )
}

/// `POST /_admin/crons` — Manually creates a deterministic zero-token cron job (works offline).
pub async fn admin_save_cron(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    let claims = match require_admin(&state, &jar) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    let form = parse_form_map(&body);
    let name = form.get("name").cloned().unwrap_or_default();
    let cron_expr = form.get("cron_expr").cloned().unwrap_or_default();
    let bound_sql = form.get("bound_sql").cloned().unwrap_or_default();

    if name.trim().is_empty() || cron_expr.trim().is_empty() || bound_sql.trim().is_empty() {
        return render_admin_page(
            &state,
            StatusCode::BAD_REQUEST,
            None,
            Some("Cron name, 5-field schedule, and read-only SQL are required."),
        );
    }

    if let Err(err) = validate_cron_expr(&cron_expr) {
        return render_admin_page(&state, StatusCode::BAD_REQUEST, None, Some(&err));
    }

    if let Err(err) = state
        .engine
        .query
        .explain_readonly(&bound_sql, &claims)
        .await
    {
        return render_admin_page(
            &state,
            StatusCode::UNPROCESSABLE_ENTITY,
            None,
            Some(&format!("Cron SQL failed Plane A validation: {err}")),
        );
    }

    let job = CronJobConfig {
        id: format!("cron-{}", uuid::Uuid::now_v7()),
        name: name.trim().to_string(),
        prompt: form.get("prompt").cloned().unwrap_or_else(|| name.clone()),
        cron_expr: cron_expr.trim().to_string(),
        bound_sql: bound_sql.trim().to_string(),
        action_kind: parse_action_kind(
            form.get("action_kind")
                .map(String::as_str)
                .unwrap_or("audit_summary"),
        ),
        recipient_column: form
            .get("recipient_column")
            .cloned()
            .filter(|s| !s.trim().is_empty()),
        subject_template: form.get("subject_template").cloned().unwrap_or_default(),
        body_template: form.get("body_template").cloned().unwrap_or_default(),
        enabled: true,
        last_run_at: None,
        last_status: Some("Created (ready)".into()),
        run_count: 0,
    };

    let _ = state.engine.settings.upsert_cron_job(job);
    render_admin_page_tab(
        &state,
        StatusCode::OK,
        "automation",
        Some("Cron job saved."),
        None,
        None,
    )
}

/// `POST /_admin/crons/{id}/run` — Immediately runs a cron job in Plane A (0 LLM tokens).
pub async fn admin_run_cron_now(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    jar: CookieJar,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }
    let job = state
        .engine
        .settings
        .list_cron_jobs()
        .unwrap_or_default()
        .into_iter()
        .find(|j| j.id == id);
    let Some(job) = job else {
        return render_admin_page(
            &state,
            StatusCode::NOT_FOUND,
            None,
            Some("Cron job not found."),
        );
    };

    match execute_cron_job(&state.engine, &job).await {
        Ok(summary) => render_admin_page_tab(
            &state,
            StatusCode::OK,
            "automation",
            Some(&format!("Cron '{}': {}", job.name, summary.status_message)),
            None,
            None,
        ),
        Err(err) => render_admin_page_tab(
            &state,
            StatusCode::INTERNAL_SERVER_ERROR,
            "automation",
            None,
            Some(&format!("Cron '{}' failed: {err}", job.name)),
            None,
        ),
    }
}

/// `POST /_admin/crons/{id}/toggle` — Enables or pauses a cron job.
pub async fn admin_toggle_cron(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    jar: CookieJar,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }
    if let Some(mut job) = state
        .engine
        .settings
        .list_cron_jobs()
        .unwrap_or_default()
        .into_iter()
        .find(|j| j.id == id)
    {
        job.enabled = !job.enabled;
        let _ = state.engine.settings.upsert_cron_job(job);
    }
    render_admin_page_tab(
        &state,
        StatusCode::OK,
        "automation",
        Some("Cron job status updated."),
        None,
        None,
    )
}

/// `POST /_admin/crons/{id}/delete` — Deletes a cron job from this database.
pub async fn admin_delete_cron(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    jar: CookieJar,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }
    let _ = state.engine.settings.delete_cron_job(&id);
    render_admin_page_tab(
        &state,
        StatusCode::OK,
        "automation",
        Some("Cron job deleted."),
        None,
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    use crate::contracts::{RowMap, StorageProvider};

    #[test]
    fn cron_parser_validates_and_matches_utc_schedules() {
        assert!(validate_cron_expr("0 9 * * 2").is_ok());
        assert!(validate_cron_expr("*/5 * * * *").is_ok());
        assert!(validate_cron_expr("30 8 1-15 * 1,3,5").is_ok());
        assert!(validate_cron_expr("0 9 * *").is_err());
        assert!(validate_cron_expr("60 9 * * *").is_err());
        assert!(validate_cron_expr("0 25 * * *").is_err());

        // 2026-01-06 is a Tuesday (dow=2)
        let tue_9am = Utc.with_ymd_and_hms(2026, 1, 6, 9, 0, 0).unwrap();
        let wed_9am = Utc.with_ymd_and_hms(2026, 1, 7, 9, 0, 0).unwrap();
        assert!(matches_cron_utc("0 9 * * 2", tue_9am));
        assert!(!matches_cron_utc("0 9 * * 2", wed_9am));
        assert!(matches_cron_utc("*/5 * * * *", tue_9am));
    }

    #[tokio::test]
    async fn cron_job_executes_deterministically_with_zero_llm_tokens_and_audits() {
        let dir = tempfile::tempdir().unwrap();
        let engine = PlaneAEngine::open(dir.path().join("cron.tsr")).unwrap();
        engine
            .schema
            .apply_ddl(
                "CREATE TABLE invoices (id TEXT PRIMARY KEY, customer_email TEXT NOT NULL, status TEXT NOT NULL, amount REAL NOT NULL);",
            )
            .unwrap();

        let mut tx = engine.storage.begin_tx().unwrap();
        let mut r1 = RowMap::new();
        r1.insert("id".into(), json!("inv-1"));
        r1.insert("customer_email".into(), json!("a@example.com"));
        r1.insert("status".into(), json!("overdue"));
        r1.insert("amount".into(), json!(450.0));
        tx.put("invoices", "inv-1", &serde_json::to_vec(&r1).unwrap())
            .unwrap();

        let mut r2 = RowMap::new();
        r2.insert("id".into(), json!("inv-2"));
        r2.insert("customer_email".into(), json!("b@example.com"));
        r2.insert("status".into(), json!("paid"));
        r2.insert("amount".into(), json!(120.0));
        tx.put("invoices", "inv-2", &serde_json::to_vec(&r2).unwrap())
            .unwrap();
        engine.storage.commit_tx(tx).unwrap();

        let job = CronJobConfig {
            id: "cron-overdue-check".into(),
            name: "Weekly Overdue Digest".into(),
            prompt: "Summarize overdue invoices every Tuesday at 9 AM".into(),
            cron_expr: "0 9 * * 2".into(),
            bound_sql: "SELECT id, customer_email, amount FROM invoices WHERE status = 'overdue'"
                .into(),
            action_kind: CronActionKind::AuditSummary,
            recipient_column: Some("customer_email".into()),
            subject_template: "Overdue invoice {{ row.id }}".into(),
            body_template: "Amount due: {{ row.amount }}".into(),
            enabled: true,
            last_run_at: None,
            last_status: None,
            run_count: 0,
        };
        engine.settings.upsert_cron_job(job.clone()).unwrap();

        let summary = execute_cron_job(&engine, &job).await.unwrap();
        assert_eq!(summary.matched_rows, 1);
        assert_eq!(summary.dispatched, 1);
        assert_eq!(summary.errors, 0);

        let saved = engine.settings.list_cron_jobs().unwrap();
        assert_eq!(saved[0].run_count, 1);
        assert!(saved[0].last_run_at.is_some());

        let audits = engine.storage.scan_prefix("_ai_audit", "").unwrap();
        assert!(
            !audits.is_empty(),
            "Cron execution must record an immutable _ai_audit entry"
        );
    }
}
