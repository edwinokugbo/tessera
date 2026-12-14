//! ITEM-05: Deterministic Reactive Database Triggers (`_ai_triggers`) & Signed Outbound Webhooks.
//!
//! Architecture & Security Guarantees:
//! - Subscribes to `PlaneAEngine::realtime` post-commit `ChangeEvent`s — fires strictly AFTER
//!   `storage.commit_tx(tx)` succeeds (rolled-back or failed mutations emit ZERO triggers).
//! - 100% deterministic with **ZERO LLM tokens** per execution.
//! - Non-blocking bounded queue (`512`) + concurrency semaphore (`8`) + 10s per-attempt HTTP
//!   timeout so slow or dead webhook endpoints never stall `<5ms` ACID commits.
//! - Strict SSRF defense: rejects non-`http(s)`, private/loopback/link-local/metadata IPs
//!   (both literal AND DNS-resolved IPv4/IPv6 + IPv4-mapped IPv6), disables redirects, unless
//!   explicitly enabled by `TriggerWorkerConfig::allow_private_webhook_targets` or
//!   `TESSERA_ALLOW_PRIVATE_WEBHOOKS=1`.
//! - RFC 2104 HMAC-SHA256 outbound signing (`X-Tessera-Timestamp`, `X-Tessera-Signature`,
//!   `X-Tessera-Trigger-Id`, `X-Tessera-Delivery-Id`, `X-Tessera-Event-Id`), exponential retry
//!   (max 3 attempts on `5xx`/transport errors, ZERO retries on `4xx`).
//! - Recursion guard (`MAX_TRIGGER_DEPTH = 4` + unconditional `_ai_*` system-table drop).
//! - Every execution writes an immutable `AuditEvent` (`AuditActionType::TriggerRun`) to `_ai_audit`.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::Arc;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::Json;
use axum_extra::extract::CookieJar;
use chrono::Utc;
use minijinja::{AutoEscape, Environment};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as JsonValue};
use tokio::sync::{mpsc, Semaphore};

use crate::contracts::{
    generate_trace_id, is_system_table, AuditActionType, AuditEvent, MutationOp, RowMap,
};
use crate::query::{compute_row_diff, eval_when_expr, parse_when_expr, ChangeEvent, PlaneAEngine};
use crate::server::admin_html::render_admin_nav;
use crate::server::api_v1::hmac_sha256;
use crate::server::handlers::require_admin;
use crate::server::html::escape_html;
use crate::server::public_portal::{
    dispatch_email_gateway, dispatch_messaging_gateway, resolve_web_plugins_with_vault,
};
use crate::server::AppState;
use crate::settings::{ReactiveTriggerConfig, TriggerActionKind, TriggerEventKind};

/// Bounded internal dispatch queue size per `.tsr` database (Rule 8).
pub const MAX_TRIGGER_QUEUE: usize = 512;

/// Maximum concurrent in-flight trigger deliveries per `.tsr` database (Rule 8).
pub const MAX_CONCURRENT_DELIVERIES: usize = 8;

/// Maximum trigger recursion depth guard.
pub const MAX_TRIGGER_DEPTH: usize = 4;

/// Maximum HTTP webhook attempts (initial attempt + 2 retries on `5xx`/network errors).
pub const MAX_WEBHOOK_ATTEMPTS: usize = 3;

/// Per-attempt HTTP request timeout for outbound webhooks.
pub const WEBHOOK_TIMEOUT_SECS: u64 = 10;

/// Runtime configuration for a per-database reactive trigger worker.
#[derive(Debug, Clone)]
pub struct TriggerWorkerConfig {
    /// Explicit opt-in for private/loopback webhook targets (e.g. local tests or VPC).
    /// Also enabled when env var `TESSERA_ALLOW_PRIVATE_WEBHOOKS=1` is set.
    pub allow_private_webhook_targets: bool,
    /// Base delay before retry #1 (default `1s`; exponential backoff `base`, `3*base`).
    pub retry_base_delay: Duration,
    /// Per-attempt HTTP timeout (default `10s`).
    pub http_timeout: Duration,
}

impl Default for TriggerWorkerConfig {
    fn default() -> Self {
        Self {
            allow_private_webhook_targets: false,
            retry_base_delay: Duration::from_secs(1),
            http_timeout: Duration::from_secs(WEBHOOK_TIMEOUT_SECS),
        }
    }
}

/// Structured outcome of executing a single reactive trigger against one committed event.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TriggerRunOutcome {
    pub trigger_id: String,
    pub trigger_name: String,
    pub table: String,
    pub op: String,
    pub primary_key: String,
    pub matched_when: bool,
    pub succeeded: bool,
    pub attempts: usize,
    pub http_status: Option<u16>,
    pub status_message: String,
    pub diff: serde_json::Map<String, JsonValue>,
}

// ============================================================================
// SSRF-Hardened URL & IP Validator
// ============================================================================

/// Returns `true` if `ip` is loopback, RFC 1918 private, link-local / cloud metadata
/// (`169.254.0.0/16`, `fe80::/10`), ULA (`fc00::/7`), CGNAT (`100.64.0.0/10`), unspecified,
/// multicast, or reserved.
pub fn is_forbidden_ssrf_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_forbidden_v4(v4),
        IpAddr::V6(v6) => is_forbidden_v6(v6),
    }
}

fn is_forbidden_v4(ip: Ipv4Addr) -> bool {
    let oct = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip.is_documentation()
        // 0.0.0.0/8 ("this network")
        || oct[0] == 0
        // 100.64.0.0/10 (Carrier-Grade NAT / shared address space)
        || (oct[0] == 100 && (oct[1] & 0xc0) == 64)
        // 192.0.0.0/24 (IETF protocol assignments)
        || (oct[0] == 192 && oct[1] == 0 && oct[2] == 0)
        // 198.18.0.0/15 (benchmarking)
        || (oct[0] == 198 && (oct[1] == 18 || oct[1] == 19))
        // 240.0.0.0/4 (reserved / future use)
        || oct[0] >= 240
}

fn is_forbidden_v6(ip: Ipv6Addr) -> bool {
    if let Some(mapped) = ip.to_ipv4_mapped() {
        return is_forbidden_v4(mapped);
    }
    let seg0 = ip.segments()[0];
    ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        // fc00::/7 (Unique Local Addresses)
        || (seg0 & 0xfe00) == 0xfc00
        // fe80::/10 (Link-Local)
        || (seg0 & 0xffc0) == 0xfe80
        // fec0::/10 (Deprecated site-local)
        || (seg0 & 0xffc0) == 0xfec0
}

/// Validated outbound webhook target with pinned DNS-resolved socket addresses
/// to prevent DNS rebinding TOCTOU between SSRF validation and HTTP connection.
#[derive(Debug, Clone)]
pub struct ValidatedWebhookTarget {
    pub url: reqwest::Url,
    pub host: String,
    pub port: u16,
    pub addrs: Vec<std::net::SocketAddr>,
}

/// Validates an outbound webhook URL against SSRF rules (scheme check, hostname check, literal
/// IP check, AND live DNS resolution check of every resolved A/AAAA record), returning the
/// pinned `SocketAddr`s for `reqwest::ClientBuilder::resolve_to_addrs`.
pub async fn validate_outbound_webhook_url(
    raw_url: &str,
    allow_private_override: bool,
) -> Result<ValidatedWebhookTarget, String> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return Err("Outbound webhook URL is empty".into());
    }
    let parsed = reqwest::Url::parse(trimmed)
        .map_err(|e| format!("Invalid webhook URL '{trimmed}': {e}"))?;

    let scheme = parsed.scheme().to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return Err(format!(
            "SSRF blocked: unsupported URL scheme '{scheme}'; only http:// and https:// are permitted"
        ));
    }

    let Some(host_str) = parsed.host_str() else {
        return Err("SSRF blocked: webhook URL is missing a host".into());
    };
    let port = parsed.port_or_known_default().unwrap_or(443);
    let unbracketed = host_str
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(host_str);

    let host_owned = unbracketed.to_string();

    let env_allow = std::env::var("TESSERA_ALLOW_PRIVATE_WEBHOOKS")
        .map(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes"))
        .unwrap_or(false);
    if allow_private_override || env_allow {
        let addrs = if let Ok(ip) = unbracketed.parse::<IpAddr>() {
            vec![std::net::SocketAddr::new(ip, port)]
        } else {
            tokio::net::lookup_host((host_str, port))
                .await
                .map(|it| it.collect())
                .unwrap_or_default()
        };
        return Ok(ValidatedWebhookTarget {
            url: parsed,
            host: host_owned,
            port,
            addrs,
        });
    }

    let host_lower = host_str.trim_end_matches('.').to_ascii_lowercase();
    if host_lower == "localhost"
        || host_lower.ends_with(".localhost")
        || host_lower.ends_with(".local")
        || host_lower.ends_with(".internal")
    {
        return Err(format!(
            "SSRF blocked: private/local hostname '{host_str}' is prohibited (set TESSERA_ALLOW_PRIVATE_WEBHOOKS=1 to override)"
        ));
    }

    // Check literal IPv4 / bracketed IPv6 hosts immediately before DNS lookup
    if let Ok(ip) = unbracketed.parse::<IpAddr>() {
        if is_forbidden_ssrf_ip(ip) {
            return Err(format!(
                "SSRF blocked: target IP '{ip}' is in a private, loopback, link-local, or metadata range"
            ));
        }
        return Ok(ValidatedWebhookTarget {
            url: parsed,
            host: host_owned,
            port,
            addrs: vec![std::net::SocketAddr::new(ip, port)],
        });
    }

    // Resolve hostname via DNS and inspect EVERY returned IP address
    let addrs: Vec<std::net::SocketAddr> = tokio::net::lookup_host((host_str, port))
        .await
        .map_err(|e| format!("SSRF DNS resolution failed for '{host_str}': {e}"))?
        .collect();
    if addrs.is_empty() {
        return Err(format!(
            "SSRF blocked: DNS lookup for '{host_str}' returned zero addresses"
        ));
    }
    for addr in &addrs {
        if is_forbidden_ssrf_ip(addr.ip()) {
            return Err(format!(
                "SSRF blocked: host '{host_str}' resolved to forbidden private/metadata IP '{}'",
                addr.ip()
            ));
        }
    }

    Ok(ValidatedWebhookTarget {
        url: parsed,
        host: host_owned,
        port,
        addrs,
    })
}

/// Validates an outbound webhook URL against SSRF rules (scheme check, hostname check, literal
/// IP check, AND live DNS resolution check of every resolved A/AAAA record).
pub async fn validate_webhook_url_ssrf(
    raw_url: &str,
    allow_private_override: bool,
) -> Result<reqwest::Url, String> {
    validate_outbound_webhook_url(raw_url, allow_private_override)
        .await
        .map(|t| t.url)
}

// ============================================================================
// Deterministic Trigger Executor (0 LLM Tokens)
// ============================================================================

fn op_label(op: MutationOp) -> &'static str {
    match op {
        MutationOp::Insert => "INSERT",
        MutationOp::Update => "UPDATE",
        MutationOp::Delete => "DELETE",
    }
}

fn render_plain_template(template: &str, ctx: &JsonValue) -> String {
    if template.trim().is_empty() {
        return String::new();
    }
    let mut env = Environment::new();
    env.set_auto_escape_callback(|_| AutoEscape::None);
    if env.add_template("tpl", template).is_err() {
        return template.to_string();
    }
    env.get_template("tpl")
        .and_then(|t| t.render(ctx))
        .unwrap_or_else(|_| template.to_string())
}

fn resolve_recipient(
    recipient_col: Option<&str>,
    new_row: Option<&RowMap>,
    old_row: Option<&RowMap>,
) -> Option<String> {
    let raw = recipient_col?.trim();
    if raw.is_empty() {
        return None;
    }
    let row = new_row.or(old_row);
    if let Some(r) = row {
        if let Some(val) = r.get(raw).or_else(|| {
            r.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(raw))
                .map(|(_, v)| v)
        }) {
            let s = match val {
                JsonValue::String(st) => st.trim().to_string(),
                other if !other.is_null() => other.to_string(),
                _ => String::new(),
            };
            if !s.is_empty() {
                return Some(s);
            }
        }
    }
    // Allow literal email/phone/channel target if not a column name
    Some(raw.to_string())
}

/// Evaluates and executes a single reactive trigger against `event` at recursion `depth`.
/// Writes an immutable `AuditEvent` (`AuditActionType::TriggerRun`) and updates trigger stats.
pub async fn execute_single_trigger(
    engine: &PlaneAEngine,
    trigger: &ReactiveTriggerConfig,
    event: &ChangeEvent,
    cfg: &TriggerWorkerConfig,
    depth: usize,
) -> TriggerRunOutcome {
    let op_str = op_label(event.op).to_string();
    let diff = compute_row_diff(event.op, event.old_row.as_ref(), event.new_row.as_ref());

    // Hard recursion & system-table safety guards
    if depth >= MAX_TRIGGER_DEPTH || is_system_table(&event.table) {
        return TriggerRunOutcome {
            trigger_id: trigger.id.clone(),
            trigger_name: trigger.name.clone(),
            table: event.table.clone(),
            op: op_str,
            primary_key: event.primary_key.clone(),
            matched_when: false,
            succeeded: false,
            attempts: 0,
            http_status: None,
            status_message: "Skipped by recursion/system-table safety guard".into(),
            diff,
        };
    }

    // Evaluate deterministic `WHEN` guard AST (zero LLM tokens)
    if let Some(ref expr_str) = trigger.when_expr {
        let trimmed = expr_str.trim();
        if !trimmed.is_empty() {
            match parse_when_expr(trimmed) {
                Ok(ast) => {
                    if !eval_when_expr(&ast, event.old_row.as_ref(), event.new_row.as_ref()) {
                        return TriggerRunOutcome {
                            trigger_id: trigger.id.clone(),
                            trigger_name: trigger.name.clone(),
                            table: event.table.clone(),
                            op: op_str,
                            primary_key: event.primary_key.clone(),
                            matched_when: false,
                            succeeded: true,
                            attempts: 0,
                            http_status: None,
                            status_message: "WHEN guard evaluated to false".into(),
                            diff,
                        };
                    }
                }
                Err(err) => {
                    let msg = format!("Invalid WHEN expression: {err}");
                    record_trigger_audit_and_stats(
                        engine, trigger, event, &op_str, &diff, false, 0, None, &msg,
                    );
                    return TriggerRunOutcome {
                        trigger_id: trigger.id.clone(),
                        trigger_name: trigger.name.clone(),
                        table: event.table.clone(),
                        op: op_str,
                        primary_key: event.primary_key.clone(),
                        matched_when: false,
                        succeeded: false,
                        attempts: 0,
                        http_status: None,
                        status_message: msg,
                        diff,
                    };
                }
            }
        }
    }

    let tpl_ctx = json!({
        "trigger_id": trigger.id,
        "trigger_name": trigger.name,
        "seq": event.seq,
        "timestamp": event.timestamp.to_rfc3339(),
        "table": event.table,
        "op": op_str,
        "primary_key": event.primary_key,
        "record": event.new_row,
        "old_record": event.old_row,
        "row": event.new_row.as_ref().or(event.old_row.as_ref()),
        "diff": diff,
    });

    let (succeeded, attempts, http_status, status_message) = match trigger.action_kind {
        TriggerActionKind::AuditDiff => (
            true,
            1,
            None,
            format!("AuditDiff logged ({} field(s) changed)", diff.len()),
        ),
        TriggerActionKind::OutboundWebhook => {
            dispatch_signed_webhook(engine, trigger, event, &op_str, &diff, cfg).await
        }
        TriggerActionKind::EmailGateway => {
            let raw_plugins = engine.settings.get_web_plugins().unwrap_or_default();
            let plugins = match resolve_web_plugins_with_vault(engine, &raw_plugins) {
                Ok(p) => p,
                Err(err) => {
                    let msg = format!("Vault resolution error for EmailGateway: {err}");
                    record_trigger_audit_and_stats(
                        engine, trigger, event, &op_str, &diff, false, 0, None, &msg,
                    );
                    return TriggerRunOutcome {
                        trigger_id: trigger.id.clone(),
                        trigger_name: trigger.name.clone(),
                        table: event.table.clone(),
                        op: op_str,
                        primary_key: event.primary_key.clone(),
                        matched_when: true,
                        succeeded: false,
                        attempts: 0,
                        http_status: None,
                        status_message: msg,
                        diff,
                    };
                }
            };
            match resolve_recipient(
                trigger.recipient_column.as_deref(),
                event.new_row.as_ref(),
                event.old_row.as_ref(),
            ) {
                Some(to) => {
                    let subject = if trigger.subject_template.trim().is_empty() {
                        format!("[Tessera] {} on {}", op_str, event.table)
                    } else {
                        render_plain_template(&trigger.subject_template, &tpl_ctx)
                    };
                    let body = if trigger.body_template.trim().is_empty() {
                        serde_json::to_string_pretty(&tpl_ctx).unwrap_or_default()
                    } else {
                        render_plain_template(&trigger.body_template, &tpl_ctx)
                    };
                    match dispatch_email_gateway(&plugins, &to, &subject, &body).await {
                        Ok(msg) => (true, 1, None, msg),
                        Err(err) => (false, 1, None, err),
                    }
                }
                None => (
                    false,
                    1,
                    None,
                    "Missing recipient_column value for EmailGateway trigger".into(),
                ),
            }
        }
        TriggerActionKind::MessagingGateway => {
            let raw_plugins = engine.settings.get_web_plugins().unwrap_or_default();
            let plugins = match resolve_web_plugins_with_vault(engine, &raw_plugins) {
                Ok(p) => p,
                Err(err) => {
                    let msg = format!("Vault resolution error for MessagingGateway: {err}");
                    record_trigger_audit_and_stats(
                        engine, trigger, event, &op_str, &diff, false, 0, None, &msg,
                    );
                    return TriggerRunOutcome {
                        trigger_id: trigger.id.clone(),
                        trigger_name: trigger.name.clone(),
                        table: event.table.clone(),
                        op: op_str,
                        primary_key: event.primary_key.clone(),
                        matched_when: true,
                        succeeded: false,
                        attempts: 0,
                        http_status: None,
                        status_message: msg,
                        diff,
                    };
                }
            };
            match resolve_recipient(
                trigger.recipient_column.as_deref(),
                event.new_row.as_ref(),
                event.old_row.as_ref(),
            ) {
                Some(to) => {
                    let body = if trigger.body_template.trim().is_empty() {
                        format!("{} on {} ({})", op_str, event.table, event.primary_key)
                    } else {
                        render_plain_template(&trigger.body_template, &tpl_ctx)
                    };
                    match dispatch_messaging_gateway(&plugins, &to, &body).await {
                        Ok(msg) => (true, 1, None, msg),
                        Err(err) => (false, 1, None, err),
                    }
                }
                None => (
                    false,
                    1,
                    None,
                    "Missing recipient_column value for MessagingGateway trigger".into(),
                ),
            }
        }
    };

    record_trigger_audit_and_stats(
        engine,
        trigger,
        event,
        &op_str,
        &diff,
        succeeded,
        attempts,
        http_status,
        &status_message,
    );

    TriggerRunOutcome {
        trigger_id: trigger.id.clone(),
        trigger_name: trigger.name.clone(),
        table: event.table.clone(),
        op: op_str,
        primary_key: event.primary_key.clone(),
        matched_when: true,
        succeeded,
        attempts,
        http_status,
        status_message,
        diff,
    }
}

async fn dispatch_signed_webhook(
    engine: &PlaneAEngine,
    trigger: &ReactiveTriggerConfig,
    event: &ChangeEvent,
    op_str: &str,
    diff: &serde_json::Map<String, JsonValue>,
    cfg: &TriggerWorkerConfig,
) -> (bool, usize, Option<u16>, String) {
    let raw_url = trigger.webhook_url.as_deref().unwrap_or("").trim();
    let validated_target =
        match validate_outbound_webhook_url(raw_url, cfg.allow_private_webhook_targets).await {
            Ok(t) => t,
            Err(err) => return (false, 0, None, err),
        };
    let validated_url = validated_target.url.clone();

    let raw_secret = trigger.webhook_secret.as_deref().unwrap_or("");
    let secret = match engine.vault.resolve_secret(raw_secret) {
        Ok(s) => s,
        Err(err) => {
            return (
                false,
                0,
                None,
                format!("Vault resolution error for webhook secret: {err}"),
            )
        }
    };

    let delivery_id = uuid::Uuid::now_v7().to_string();
    let payload = json!({
        "event_id": event.seq,
        "delivery_id": delivery_id,
        "trigger_id": trigger.id,
        "trigger_name": trigger.name,
        "seq": event.seq,
        "timestamp": event.timestamp.to_rfc3339(),
        "table": event.table,
        "op": op_str,
        "primary_key": event.primary_key,
        "record": event.new_row,
        "old_record": event.old_row,
        "diff": diff,
    });
    let body = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".into());

    let ts = Utc::now().timestamp().to_string();
    let signed_input = format!("{ts}.{body}");
    let sig_hex = hex::encode(hmac_sha256(secret.as_bytes(), signed_input.as_bytes()));
    let sig_header = format!("sha256={sig_hex}");

    let mut client_builder = reqwest::Client::builder()
        .timeout(cfg.http_timeout)
        // Disable redirects so a public URL cannot 302-redirect into 169.254.169.254!
        .redirect(reqwest::redirect::Policy::none());
    // Pin the already-validated SocketAddr(s) so reqwest never performs a second DNS lookup (no TOCTOU).
    if !validated_target.addrs.is_empty() && validated_target.host.parse::<IpAddr>().is_err() {
        client_builder =
            client_builder.resolve_to_addrs(&validated_target.host, &validated_target.addrs);
    }
    let client = match client_builder.build() {
        Ok(c) => c,
        Err(e) => return (false, 0, None, format!("HTTP client build error: {e}")),
    };

    let mut last_status: Option<u16> = None;
    let mut last_err = String::new();

    for attempt in 1..=MAX_WEBHOOK_ATTEMPTS {
        let res = client
            .post(validated_url.clone())
            .header("Content-Type", "application/json")
            .header("X-Tessera-Timestamp", &ts)
            .header("X-Tessera-Trigger-Id", &trigger.id)
            .header("X-Tessera-Delivery-Id", &delivery_id)
            .header("X-Tessera-Event-Id", event.seq.to_string())
            .header("X-Tessera-Signature", &sig_header)
            .body(body.clone())
            .send()
            .await;

        match res {
            Ok(resp) => {
                let code = resp.status().as_u16();
                last_status = Some(code);
                if resp.status().is_success() {
                    return (
                        true,
                        attempt,
                        Some(code),
                        format!("Webhook delivered HTTP {code} in {attempt} attempt(s)"),
                    );
                }
                // NEVER retry 4xx client errors!
                if (400..500).contains(&code) {
                    return (
                        false,
                        attempt,
                        Some(code),
                        format!("Webhook rejected with HTTP {code} (no retry on 4xx)"),
                    );
                }
                last_err = format!("Webhook target returned HTTP {code}");
            }
            Err(err) => {
                last_err = format!("Webhook transport error: {err}");
            }
        }

        if attempt < MAX_WEBHOOK_ATTEMPTS {
            // Exponential backoff: base * 3^(attempt - 1) -> 1s, 3s (default)
            let factor = 3u32.pow((attempt - 1) as u32);
            tokio::time::sleep(cfg.retry_base_delay.saturating_mul(factor)).await;
        }
    }

    (
        false,
        MAX_WEBHOOK_ATTEMPTS,
        last_status,
        format!("{last_err} (exhausted {MAX_WEBHOOK_ATTEMPTS} attempts)"),
    )
}

#[allow(clippy::too_many_arguments)]
fn record_trigger_audit_and_stats(
    engine: &PlaneAEngine,
    trigger: &ReactiveTriggerConfig,
    event: &ChangeEvent,
    op_str: &str,
    diff: &serde_json::Map<String, JsonValue>,
    succeeded: bool,
    attempts: usize,
    http_status: Option<u16>,
    status_message: &str,
) {
    let audit = AuditEvent::new(
        generate_trace_id(),
        Some(format!("trigger:{}", trigger.id)),
        AuditActionType::TriggerRun,
        json!({
            "trigger_id": trigger.id,
            "trigger_name": trigger.name,
            "action_kind": trigger.action_kind.as_str(),
            "table": event.table,
            "op": op_str,
            "primary_key": event.primary_key,
            "seq": event.seq,
            "status": if succeeded { "ok" } else { "error" },
            "attempts": attempts,
            "http_status": http_status,
            "message": status_message,
            "diff": diff,
        }),
    );
    let _ = engine.storage.write_audit(&audit);
    let _ = engine
        .settings
        .record_reactive_trigger_run(&trigger.id, succeeded, status_message);
}

// ============================================================================
// Non-Blocking Background Trigger Worker (Per-DB Isolated — Rule 9)
// ============================================================================

/// Spawns a non-blocking background reactive trigger worker attached strictly to `engine`'s
/// `RealtimeHub` (Rule 9). Uses a bounded `512`-slot queue and `8`-permit concurrency semaphore
/// so slow external webhooks NEVER impact `<5ms` Plane A commits.
pub fn spawn_trigger_worker(
    engine: Arc<PlaneAEngine>,
    cfg: TriggerWorkerConfig,
) -> tokio::task::JoinHandle<()> {
    let (q_tx, mut q_rx) = mpsc::channel::<Arc<ChangeEvent>>(MAX_TRIGGER_QUEUE);
    let sem = Arc::new(Semaphore::new(MAX_CONCURRENT_DELIVERIES));

    // Forwarder task: drains RealtimeHub broadcast into bounded mpsc queue without blocking commits
    let fwd_engine = Arc::clone(&engine);
    let forwarder = tokio::spawn(async move {
        let Ok(mut sub) = fwd_engine.realtime.subscribe_with_replay(None) else {
            tracing::warn!("Could not attach reactive trigger worker to RealtimeHub");
            return;
        };
        loop {
            match sub.receiver.recv().await {
                Ok(ev) => {
                    if is_system_table(&ev.table) {
                        continue;
                    }
                    if q_tx.try_send(ev).is_err() {
                        tracing::warn!(
                            "Reactive trigger queue full ({MAX_TRIGGER_QUEUE}); dropping event"
                        );
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                    tracing::warn!(skipped = n, "Reactive trigger worker lagged behind hub");
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });

    // Consumer task: matches enabled triggers and spawns bounded async deliveries
    tokio::spawn(async move {
        let _fwd_guard = forwarder;
        while let Some(ev) = q_rx.recv().await {
            let triggers = match engine.settings.list_reactive_triggers() {
                Ok(list) => list,
                Err(_) => continue,
            };
            for trig in triggers {
                if !trig.enabled {
                    continue;
                }
                if !trig.target_table.eq_ignore_ascii_case(&ev.table) {
                    continue;
                }
                if !trig.event_type.matches_op(ev.op) {
                    continue;
                }
                let Ok(permit) = Arc::clone(&sem).acquire_owned().await else {
                    break;
                };
                let eng = Arc::clone(&engine);
                let ev_clone = Arc::clone(&ev);
                let cfg_clone = cfg.clone();
                tokio::spawn(async move {
                    let _permit = permit;
                    let _ = execute_single_trigger(&eng, &trig, &ev_clone, &cfg_clone, 0).await;
                });
            }
        }
    })
}

// ============================================================================
// Admin Management Routes (`/_admin/triggers*`, Strictly Admin-Gated & CSP-Safe)
// ============================================================================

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

fn render_triggers_page(
    triggers: &[ReactiveTriggerConfig],
    tables: &[String],
    flash: Option<&str>,
    error: Option<&str>,
) -> String {
    let sidebar = render_admin_nav("admin");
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

    let mut rows_html = String::new();
    for t in triggers {
        let safe_id = escape_html(&t.id);
        let safe_name = escape_html(&t.name);
        let safe_tbl = escape_html(&t.target_table);
        let safe_ev = escape_html(t.event_type.as_str());
        let safe_act = escape_html(t.action_kind.as_str());
        let safe_when = escape_html(t.when_expr.as_deref().unwrap_or("(always)"));
        let status_badge = if t.enabled { "active" } else { "inactive" };
        let status_text = if t.enabled { "Enabled" } else { "Paused" };
        let last_status = escape_html(t.last_status.as_deref().unwrap_or("never run"));
        rows_html.push_str(&format!(
            "<tr>\
<td><strong>{safe_name}</strong><br><small><code>{safe_id}</code></small></td>\
<td><code>{safe_tbl}</code></td>\
<td><code>{safe_ev}</code></td>\
<td><code>{safe_when}</code></td>\
<td><code>{safe_act}</code></td>\
<td><span class=\"tsr-badge\" data-status=\"{status_badge}\">{status_text}</span><br><small>runs: {} / errs: {}</small><br><small>{last_status}</small></td>\
<td class=\"tsr-actions\">\
<form method=\"post\" action=\"/_admin/triggers/{safe_id}/toggle\"><button type=\"submit\">Toggle</button></form>\
<form method=\"post\" action=\"/_admin/triggers/{safe_id}/test\"><button type=\"submit\">Test</button></form>\
<form method=\"post\" action=\"/_admin/triggers/{safe_id}/delete\"><button type=\"submit\">Delete</button></form>\
</td>\
</tr>\n",
            t.run_count, t.failure_count
        ));
    }

    if rows_html.is_empty() {
        rows_html.push_str(
            "<tr><td colspan=\"7\" class=\"tsr-empty\">No reactive triggers configured yet.</td></tr>\n",
        );
    }

    format!(
        "<!doctype html>\n\
<html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\n\
<title>Reactive Triggers — Tessera Admin</title>\n\
<link rel=\"stylesheet\" href=\"/assets/tessera.css\">\n\
<link rel=\"stylesheet\" href=\"/assets/theme.css\">\n\
<script src=\"/assets/htmx.js\" defer></script></head>\n\
<body><div id=\"tsr-shell\">{sidebar}\n\
<main id=\"tsr-stage\">\n\
<h1>Reactive Database Triggers (<code>_ai_triggers</code>)</h1>\n\
<p>Deterministic Plane A post-commit triggers (0 LLM tokens). Supports <code>WHEN</code> guards, Audit Diffs, SSRF-hardened HMAC-SHA256 Outbound Webhooks, Email &amp; Messaging Gateways.</p>\n\
{flash_html}{err_html}\n\
<section class=\"tsr-card\"><h2>Create Reactive Trigger</h2>\n\
<form method=\"post\" action=\"/_admin/triggers\">\n\
<label>Trigger Name <input type=\"text\" name=\"name\" required placeholder=\"Invoice Overdue Alert\"></label>\n\
<label>Target Table <select name=\"target_table\" required>{table_opts}</select></label>\n\
<label>Event <select name=\"event_type\">\
<option value=\"AFTER INSERT\">AFTER INSERT</option>\
<option value=\"AFTER UPDATE\">AFTER UPDATE</option>\
<option value=\"AFTER DELETE\">AFTER DELETE</option>\
<option value=\"AFTER ANY\">AFTER ANY</option>\
</select></label>\n\
<label>WHEN Guard (optional) <input type=\"text\" name=\"when_expr\" placeholder=\"OLD.status != NEW.status AND NEW.amount &gt; 1000\"></label>\n\
<label>Action <select name=\"action_kind\">\
<option value=\"audit_diff\">Audit Diff (_ai_audit)</option>\
<option value=\"outbound_webhook\">Signed Outbound Webhook (HMAC-SHA256)</option>\
<option value=\"email_gateway\">Email Gateway</option>\
<option value=\"messaging_gateway\">Messaging Gateway</option>\
</select></label>\n\
<label>Webhook URL (for Outbound Webhook) <input type=\"url\" name=\"webhook_url\" placeholder=\"https://hooks.example.com/tessera\"></label>\n\
<label>Webhook Signing Secret (optional) <input type=\"password\" name=\"webhook_secret\" placeholder=\"whsec_...\"></label>\n\
<label>Recipient Column or Address (for Email/Messaging) <input type=\"text\" name=\"recipient_column\" placeholder=\"email\"></label>\n\
<label>Subject Template <input type=\"text\" name=\"subject_template\" placeholder=\"Alert: {{{{ table }}}} {{{{ primary_key }}}}\"></label>\n\
<label>Body Template <textarea name=\"body_template\" rows=\"2\" placeholder=\"Row {{{{ primary_key }}}} updated on {{{{ table }}}}\"></textarea></label>\n\
<div class=\"tsr-actions\"><button type=\"submit\">Save Trigger</button></div>\n\
</form></section>\n\
<section class=\"tsr-card\"><h2>Active Triggers</h2>\n\
<table><thead><tr><th>Name</th><th>Table</th><th>Event</th><th>WHEN</th><th>Action</th><th>Status</th><th>Controls</th></tr></thead>\n\
<tbody>{rows_html}</tbody></table></section>\n\
</main></div></body></html>"
    )
}

/// `GET /_admin/triggers` — Admin UI (or JSON list with `Accept: application/json`).
pub async fn admin_triggers_get(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }
    let triggers = state
        .engine
        .settings
        .list_reactive_triggers()
        .unwrap_or_default();
    if wants_json(&headers) {
        // Mask webhook secrets in JSON list responses
        let sanitized: Vec<JsonValue> = triggers
            .iter()
            .map(|t| {
                json!({
                    "id": t.id,
                    "name": t.name,
                    "target_table": t.target_table,
                    "event_type": t.event_type,
                    "when_expr": t.when_expr,
                    "action_kind": t.action_kind,
                    "webhook_url": t.webhook_url,
                    "has_secret": t.webhook_secret.as_deref().is_some_and(|s| !s.is_empty()),
                    "enabled": t.enabled,
                    "run_count": t.run_count,
                    "failure_count": t.failure_count,
                    "last_run_at": t.last_run_at,
                    "last_status": t.last_status,
                })
            })
            .collect();
        return (StatusCode::OK, Json(json!({ "triggers": sanitized }))).into_response();
    }

    let tables: Vec<String> = state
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
    Html(render_triggers_page(&triggers, &tables, None, None)).into_response()
}

/// `POST /_admin/triggers` — Creates a validated deterministic reactive trigger in `_ai_triggers`.
pub async fn admin_create_trigger(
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
    let target_table = form
        .get("target_table")
        .map(|s| s.trim())
        .unwrap_or("")
        .to_string();
    let event_type = form
        .get("event_type")
        .and_then(|s| TriggerEventKind::parse(s))
        .unwrap_or(TriggerEventKind::AfterAny);
    let action_kind = form
        .get("action_kind")
        .and_then(|s| TriggerActionKind::parse(s))
        .unwrap_or(TriggerActionKind::AuditDiff);
    let when_expr = form
        .get("when_expr")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let webhook_url = form
        .get("webhook_url")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let webhook_secret = form
        .get("webhook_secret")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let recipient_column = form
        .get("recipient_column")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let subject_template = form.get("subject_template").cloned().unwrap_or_default();
    let body_template = form.get("body_template").cloned().unwrap_or_default();

    let reject = |status: StatusCode, msg: String| -> Response {
        if wants_json(&headers) {
            return (status, Json(json!({ "error": msg }))).into_response();
        }
        let triggers = state
            .engine
            .settings
            .list_reactive_triggers()
            .unwrap_or_default();
        let tables: Vec<String> = state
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
        (
            status,
            Html(render_triggers_page(&triggers, &tables, None, Some(&msg))),
        )
            .into_response()
    };

    if name.is_empty() || target_table.is_empty() {
        return reject(
            StatusCode::BAD_REQUEST,
            "Trigger name and target_table are required.".into(),
        );
    }
    if is_system_table(&target_table) {
        return reject(
            StatusCode::FORBIDDEN,
            format!("Cannot create triggers on reserved system table '{target_table}'."),
        );
    }
    if state.engine.schema.get_table(&target_table).is_err() {
        return reject(
            StatusCode::BAD_REQUEST,
            format!("Target table '{target_table}' does not exist in schema."),
        );
    }
    if let Some(ref expr) = when_expr {
        if let Err(err) = parse_when_expr(expr) {
            return reject(
                StatusCode::BAD_REQUEST,
                format!("Invalid WHEN expression: {err}"),
            );
        }
    }
    if action_kind == TriggerActionKind::OutboundWebhook && webhook_url.is_none() {
        return reject(
            StatusCode::BAD_REQUEST,
            "webhook_url is required for OutboundWebhook triggers.".into(),
        );
    }

    let id = format!("trg-{}", uuid::Uuid::now_v7().simple());
    let cfg = ReactiveTriggerConfig {
        id: id.clone(),
        name,
        target_table,
        event_type,
        when_expr,
        action_kind,
        webhook_url,
        webhook_secret,
        recipient_column,
        subject_template,
        body_template,
        enabled: true,
        run_count: 0,
        failure_count: 0,
        last_run_at: None,
        last_status: None,
        created_at: Utc::now().to_rfc3339(),
    };

    if let Err(err) = state.engine.settings.upsert_reactive_trigger(cfg) {
        return reject(StatusCode::INTERNAL_SERVER_ERROR, err.to_string());
    }

    if wants_json(&headers) {
        return (StatusCode::CREATED, Json(json!({ "id": id }))).into_response();
    }
    Redirect::to("/_admin/triggers").into_response()
}

/// `POST /_admin/triggers/{id}/toggle` — Enables or pauses a reactive trigger.
pub async fn admin_toggle_trigger(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }
    match state.engine.settings.toggle_reactive_trigger(&id) {
        Ok(Some(enabled)) => {
            if wants_json(&headers) {
                (
                    StatusCode::OK,
                    Json(json!({ "id": id, "enabled": enabled })),
                )
                    .into_response()
            } else {
                Redirect::to("/_admin/triggers").into_response()
            }
        }
        Ok(None) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": format!("Trigger '{id}' not found") })),
        )
            .into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": err.to_string() })),
        )
            .into_response(),
    }
}

/// `POST /_admin/triggers/{id}/delete` — Deletes a reactive trigger from `_ai_triggers`.
pub async fn admin_delete_trigger(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }
    let _ = state.engine.settings.delete_reactive_trigger(&id);
    if wants_json(&headers) {
        (StatusCode::OK, Json(json!({ "deleted": id }))).into_response()
    } else {
        Redirect::to("/_admin/triggers").into_response()
    }
}

/// `POST /_admin/triggers/{id}/test` — Dry-run tests a trigger against the latest row in its
/// target table (evaluates `WHEN` guard, checks SSRF, renders templates, returns JSON or flash).
pub async fn admin_test_trigger(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }
    let Some(trigger) = state
        .engine
        .settings
        .get_reactive_trigger(&id)
        .ok()
        .flatten()
    else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": format!("Trigger '{id}' not found") })),
        )
            .into_response();
    };

    let sample = state
        .engine
        .storage
        .scan_rows(&trigger.target_table)
        .ok()
        .and_then(|mut rows| rows.pop());
    let (pk, sample_row) = sample.unwrap_or_else(|| ("sample-pk".to_string(), RowMap::new()));

    let when_matched = match trigger.when_expr.as_deref().map(str::trim) {
        Some(expr) if !expr.is_empty() => parse_when_expr(expr)
            .map(|ast| eval_when_expr(&ast, Some(&sample_row), Some(&sample_row)))
            .unwrap_or(false),
        _ => true,
    };

    let ssrf_check = if trigger.action_kind == TriggerActionKind::OutboundWebhook {
        match validate_webhook_url_ssrf(trigger.webhook_url.as_deref().unwrap_or(""), false).await {
            Ok(_) => "ok".to_string(),
            Err(e) => e,
        }
    } else {
        "n/a".to_string()
    };

    if wants_json(&headers) {
        return (
            StatusCode::OK,
            Json(json!({
                "trigger_id": trigger.id,
                "table": trigger.target_table,
                "sample_pk": pk,
                "when_matched": when_matched,
                "ssrf_check": ssrf_check,
            })),
        )
            .into_response();
    }

    let triggers = state
        .engine
        .settings
        .list_reactive_triggers()
        .unwrap_or_default();
    let tables: Vec<String> = state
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
    let msg = format!(
        "Dry-run for '{}' against pk='{}': WHEN={}, SSRF={}",
        trigger.name, pk, when_matched, ssrf_check
    );
    Html(render_triggers_page(&triggers, &tables, Some(&msg), None)).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn ssrf_validator_blocks_loopback_metadata_rfc1918_and_non_http_schemes() {
        for blocked in [
            "http://169.254.169.254/latest/meta-data/",
            "http://127.0.0.1:8080/_admin",
            "http://[::1]:8080/_admin",
            "http://10.0.0.1/internal",
            "http://172.16.0.5/internal",
            "http://192.168.1.1/router",
            "http://localhost:8080/secret",
            "http://metadata.google.internal/computeMetadata/v1/",
            "file:///etc/passwd",
            "ftp://example.com/file",
        ] {
            let res = validate_webhook_url_ssrf(blocked, false).await;
            assert!(
                res.is_err(),
                "SSRF validator MUST block '{blocked}', got {res:?}"
            );
        }

        // Public IP literal succeeds cleanly
        assert!(
            validate_webhook_url_ssrf("https://93.184.216.34/webhook", false)
                .await
                .is_ok()
        );

        // Explicit opt-in allows local test server
        assert!(
            validate_webhook_url_ssrf("http://127.0.0.1:9999/hook", true)
                .await
                .is_ok()
        );
    }
}
