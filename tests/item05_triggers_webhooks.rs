//! End-to-End Integration & Red-Team Verification Suite for `ITEM-05`:
//! - Deterministic Reactive Triggers (`_ai_triggers`, 0 LLM tokens, post-commit only)
//! - `WHEN` Guard AST Evaluation (`NEW.*`, `OLD.*`, comparisons, `AND`/`OR`, `IS [NOT] NULL`)
//! - `AuditDiff` Exact Changed-Column Diff Logged to `_ai_audit` (`AuditActionType::TriggerRun`)
//! - Signed Outbound HTTP Webhooks (`HMAC-SHA256`, `X-Tessera-Signature`, `X-Tessera-Timestamp`,
//!   retry on `503 -> 200`, zero retries on `400`)
//! - SSRF Defense (`169.254.169.254`, `127.0.0.1` blocked by default & audited)
//! - System-Table Rejection (`_ai_audit`, `_ai_users`) & Admin `/_admin/triggers` Strict CSP

mod common;

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Bytes;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::Router;
use serde_json::{json, Value as JsonValue};
use tempfile::tempdir;
use tokio::net::TcpListener;

use tessera_db::contracts::{
    AuditActionType, AuditEvent, MutationOp, MutationRequest, RowMap, SessionClaims,
    StorageProvider, CSP_HEADER_VALUE,
};
use tessera_db::query::{BatchOp, BatchOpKind, PlaneAEngine};
use tessera_db::server::api_v1::hmac_sha256;
use tessera_db::server::triggers::{spawn_trigger_worker, TriggerWorkerConfig};
use tessera_db::server::{build_router, AppState, ServerConfig};
use tessera_db::settings::{ReactiveTriggerConfig, TriggerActionKind, TriggerEventKind};

fn admin_claims() -> SessionClaims {
    SessionClaims {
        user_id: "admin-1".into(),
        email: "admin@acme.test".into(),
        role_id: "admin".into(),
        is_admin: true,
        custom: HashMap::new(),
    }
}

fn row_map(pairs: &[(&str, JsonValue)]) -> RowMap {
    let mut m = RowMap::new();
    for (k, v) in pairs {
        m.insert((*k).to_string(), v.clone());
    }
    m
}

fn list_trigger_audits(engine: &PlaneAEngine) -> Vec<AuditEvent> {
    let raw = engine.storage.scan_prefix("_ai_audit", "").unwrap();
    let mut out = Vec::new();
    for (_k, bytes) in raw {
        if let Ok(ev) = serde_json::from_slice::<AuditEvent>(&bytes) {
            if ev.action_type == AuditActionType::TriggerRun {
                out.push(ev);
            }
        }
    }
    out
}

async fn wait_for_trigger_runs(engine: &PlaneAEngine, trigger_id: &str, expected: u64) {
    for _ in 0..80 {
        if let Ok(Some(t)) = engine.settings.get_reactive_trigger(trigger_id) {
            if t.run_count >= expected {
                return;
            }
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

// ============================================================================
// Test 1: AuditDiff + WHEN Guard + Zero Trigger Execution on Rollback
// ============================================================================

#[tokio::test]
async fn item05_audit_diff_when_guard_and_zero_fire_on_rollback() {
    let dir = tempdir().unwrap();
    let engine = Arc::new(PlaneAEngine::open(dir.path().join("trg_audit.tsr")).unwrap());
    engine
        .schema
        .apply_ddl(
            "CREATE TABLE invoices (
                id TEXT PRIMARY KEY,
                status TEXT NOT NULL,
                amount INTEGER NOT NULL CHECK (amount > 0)
            );",
        )
        .unwrap();

    // Trigger A: AFTER INSERT WHEN amount > 1000 -> AuditDiff
    engine
        .settings
        .upsert_reactive_trigger(ReactiveTriggerConfig {
            id: "trg-ins-high".into(),
            name: "High Value Insert".into(),
            target_table: "invoices".into(),
            event_type: TriggerEventKind::AfterInsert,
            when_expr: Some("amount > 1000".into()),
            action_kind: TriggerActionKind::AuditDiff,
            webhook_url: None,
            webhook_secret: None,
            recipient_column: None,
            subject_template: String::new(),
            body_template: String::new(),
            enabled: true,
            run_count: 0,
            failure_count: 0,
            last_run_at: None,
            last_status: None,
            created_at: chrono::Utc::now().to_rfc3339(),
        })
        .unwrap();

    // Trigger B: AFTER UPDATE WHEN OLD.status != NEW.status AND NEW.amount > 1000 -> AuditDiff
    engine
        .settings
        .upsert_reactive_trigger(ReactiveTriggerConfig {
            id: "trg-upd-status".into(),
            name: "Status Change Audit".into(),
            target_table: "invoices".into(),
            event_type: TriggerEventKind::AfterUpdate,
            when_expr: Some("OLD.status != NEW.status AND NEW.amount > 1000".into()),
            action_kind: TriggerActionKind::AuditDiff,
            webhook_url: None,
            webhook_secret: None,
            recipient_column: None,
            subject_template: String::new(),
            body_template: String::new(),
            enabled: true,
            run_count: 0,
            failure_count: 0,
            last_run_at: None,
            last_status: None,
            created_at: chrono::Utc::now().to_rfc3339(),
        })
        .unwrap();

    let worker = spawn_trigger_worker(Arc::clone(&engine), TriggerWorkerConfig::default());
    tokio::time::sleep(Duration::from_millis(40)).await;

    // 1. Insert amount = 500 -> fails WHEN (amount > 1000), MUST NOT fire
    engine
        .mutate(
            &admin_claims(),
            MutationRequest {
                table: "invoices".into(),
                op: MutationOp::Insert,
                row: row_map(&[
                    ("id", json!("inv-low")),
                    ("status", json!("pending")),
                    ("amount", json!(500)),
                ]),
                primary_key: None,
            },
        )
        .unwrap();

    // 2. Failed CHECK insert & rolled-back atomic batch -> MUST NOT fire any triggers
    assert!(engine
        .mutate(
            &admin_claims(),
            MutationRequest {
                table: "invoices".into(),
                op: MutationOp::Insert,
                row: row_map(&[
                    ("id", json!("inv-bad")),
                    ("status", json!("pending")),
                    ("amount", json!(-50)),
                ]),
                primary_key: None,
            },
        )
        .is_err());

    assert!(engine
        .mutate_batch_atomic(
            &admin_claims(),
            vec![
                BatchOp {
                    op: BatchOpKind::Insert,
                    table: "invoices".into(),
                    row: Some(row_map(&[
                        ("id", json!("inv-rb")),
                        ("status", json!("pending")),
                        ("amount", json!(2500)),
                    ])),
                    primary_key: None,
                    on_conflict: None,
                    resolution: None,
                },
                BatchOp {
                    op: BatchOpKind::Insert,
                    table: "invoices".into(),
                    row: Some(row_map(&[
                        ("id", json!("inv-boom")),
                        ("status", json!("pending")),
                        ("amount", json!(-5)),
                    ])),
                    primary_key: None,
                    on_conflict: None,
                    resolution: None,
                },
            ],
        )
        .is_err());

    tokio::time::sleep(Duration::from_millis(120)).await;
    assert!(list_trigger_audits(&engine).is_empty());

    // 3. Insert amount = 1500 -> Trigger A fires!
    engine
        .mutate(
            &admin_claims(),
            MutationRequest {
                table: "invoices".into(),
                op: MutationOp::Insert,
                row: row_map(&[
                    ("id", json!("inv-high")),
                    ("status", json!("pending")),
                    ("amount", json!(1500)),
                ]),
                primary_key: None,
            },
        )
        .unwrap();
    wait_for_trigger_runs(&engine, "trg-ins-high", 1).await;

    // 4. Update amount = 1600 without changing status -> Trigger B WHEN is false (OLD.status == NEW.status)
    engine
        .mutate(
            &admin_claims(),
            MutationRequest {
                table: "invoices".into(),
                op: MutationOp::Update,
                row: row_map(&[("amount", json!(1600))]),
                primary_key: Some(json!("inv-high")),
            },
        )
        .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(
        engine
            .settings
            .get_reactive_trigger("trg-upd-status")
            .unwrap()
            .unwrap()
            .run_count,
        0
    );

    // 5. Update status pending -> overdue -> Trigger B fires and logs exact changed-column diff!
    engine
        .mutate(
            &admin_claims(),
            MutationRequest {
                table: "invoices".into(),
                op: MutationOp::Update,
                row: row_map(&[("status", json!("overdue"))]),
                primary_key: Some(json!("inv-high")),
            },
        )
        .unwrap();
    wait_for_trigger_runs(&engine, "trg-upd-status", 1).await;

    let audits = list_trigger_audits(&engine);
    assert_eq!(audits.len(), 2);
    let upd_audit = audits
        .iter()
        .find(|a| a.payload["trigger_id"] == json!("trg-upd-status"))
        .expect("missing AuditDiff entry for trg-upd-status");
    assert_eq!(upd_audit.payload["status"], json!("ok"));
    assert_eq!(upd_audit.payload["primary_key"], json!("inv-high"));
    // Diff MUST contain ONLY the changed `status` column (not unchanged `amount` or `id`)
    let diff_obj = upd_audit.payload["diff"].as_object().unwrap();
    assert_eq!(diff_obj.len(), 1);
    assert_eq!(
        diff_obj["status"],
        json!({ "old": "pending", "new": "overdue" })
    );

    worker.abort();
}

// ============================================================================
// Test 2: Signed Outbound HMAC-SHA256 Webhook + Retry on 503->200 + No Retry on 400
// ============================================================================

#[derive(Debug, Clone)]
struct CapturedWebhook {
    ts: String,
    sig: String,
    trigger_id: String,
    delivery_id: String,
    event_id: String,
    body: String,
}

#[tokio::test]
async fn item05_signed_outbound_webhook_hmac_retry_503_and_no_retry_400() {
    let flaky_hits = Arc::new(AtomicUsize::new(0));
    let reject_hits = Arc::new(AtomicUsize::new(0));
    let captured: Arc<Mutex<Vec<CapturedWebhook>>> = Arc::new(Mutex::new(Vec::new()));

    let flaky_hits_c = Arc::clone(&flaky_hits);
    let captured_c = Arc::clone(&captured);
    let reject_hits_c = Arc::clone(&reject_hits);

    let mock_app = Router::new()
        .route(
            "/flaky",
            post(move |headers: HeaderMap, body: Bytes| {
                let hits = Arc::clone(&flaky_hits_c);
                let cap = Arc::clone(&captured_c);
                async move {
                    let n = hits.fetch_add(1, Ordering::SeqCst) + 1;
                    let hdr = |k: &str| {
                        headers
                            .get(k)
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("")
                            .to_string()
                    };
                    cap.lock().unwrap().push(CapturedWebhook {
                        ts: hdr("x-tessera-timestamp"),
                        sig: hdr("x-tessera-signature"),
                        trigger_id: hdr("x-tessera-trigger-id"),
                        delivery_id: hdr("x-tessera-delivery-id"),
                        event_id: hdr("x-tessera-event-id"),
                        body: String::from_utf8_lossy(&body).into_owned(),
                    });
                    if n == 1 {
                        StatusCode::SERVICE_UNAVAILABLE
                    } else {
                        StatusCode::OK
                    }
                }
            }),
        )
        .route(
            "/reject",
            post(move || {
                let hits = Arc::clone(&reject_hits_c);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    StatusCode::BAD_REQUEST
                }
            }),
        );

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mock_addr = listener.local_addr().unwrap();
    let mock_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, mock_app).await;
    });

    let dir = tempdir().unwrap();
    let engine = Arc::new(PlaneAEngine::open(dir.path().join("trg_hook.tsr")).unwrap());
    engine
        .schema
        .apply_ddl("CREATE TABLE orders (id TEXT PRIMARY KEY, total INTEGER NOT NULL);")
        .unwrap();

    let secret = "whsec_item05_super_secret_key";
    engine
        .settings
        .upsert_reactive_trigger(ReactiveTriggerConfig {
            id: "trg-flaky".into(),
            name: "Flaky Endpoint".into(),
            target_table: "orders".into(),
            event_type: TriggerEventKind::AfterInsert,
            when_expr: None,
            action_kind: TriggerActionKind::OutboundWebhook,
            webhook_url: Some(format!("http://{mock_addr}/flaky")),
            webhook_secret: Some(secret.into()),
            recipient_column: None,
            subject_template: String::new(),
            body_template: String::new(),
            enabled: true,
            run_count: 0,
            failure_count: 0,
            last_run_at: None,
            last_status: None,
            created_at: chrono::Utc::now().to_rfc3339(),
        })
        .unwrap();

    engine
        .settings
        .upsert_reactive_trigger(ReactiveTriggerConfig {
            id: "trg-reject".into(),
            name: "400 Reject Endpoint".into(),
            target_table: "orders".into(),
            event_type: TriggerEventKind::AfterInsert,
            when_expr: None,
            action_kind: TriggerActionKind::OutboundWebhook,
            webhook_url: Some(format!("http://{mock_addr}/reject")),
            webhook_secret: Some(secret.into()),
            recipient_column: None,
            subject_template: String::new(),
            body_template: String::new(),
            enabled: true,
            run_count: 0,
            failure_count: 0,
            last_run_at: None,
            last_status: None,
            created_at: chrono::Utc::now().to_rfc3339(),
        })
        .unwrap();

    let worker = spawn_trigger_worker(
        Arc::clone(&engine),
        TriggerWorkerConfig {
            allow_private_webhook_targets: true,
            retry_base_delay: Duration::from_millis(25),
            http_timeout: Duration::from_secs(5),
        },
    );
    tokio::time::sleep(Duration::from_millis(40)).await;

    engine
        .mutate(
            &admin_claims(),
            MutationRequest {
                table: "orders".into(),
                op: MutationOp::Insert,
                row: row_map(&[("id", json!("ord-1")), ("total", json!(420))]),
                primary_key: None,
            },
        )
        .unwrap();

    wait_for_trigger_runs(&engine, "trg-flaky", 1).await;
    wait_for_trigger_runs(&engine, "trg-reject", 1).await;

    // 1. Flaky endpoint retried 503 -> 200 in exactly 2 attempts with valid HMAC-SHA256!
    assert_eq!(flaky_hits.load(Ordering::SeqCst), 2);
    let flaky_cfg = engine
        .settings
        .get_reactive_trigger("trg-flaky")
        .unwrap()
        .unwrap();
    assert_eq!(flaky_cfg.run_count, 1);
    assert_eq!(flaky_cfg.failure_count, 0);

    let caps = captured.lock().unwrap().clone();
    assert_eq!(caps.len(), 2);
    let req = &caps[1];
    assert_eq!(req.trigger_id, "trg-flaky");
    assert!(!req.delivery_id.is_empty());
    assert_eq!(req.event_id, "1");
    let expected_sig = format!(
        "sha256={}",
        hex::encode(hmac_sha256(
            secret.as_bytes(),
            format!("{}.{}", req.ts, req.body).as_bytes()
        ))
    );
    assert_eq!(req.sig, expected_sig);
    let body_json: JsonValue = serde_json::from_str(&req.body).unwrap();
    assert_eq!(body_json["primary_key"], json!("ord-1"));
    assert_eq!(body_json["record"]["total"], json!(420));

    // 2. 400 endpoint MUST NOT retry (exactly 1 hit!)
    assert_eq!(reject_hits.load(Ordering::SeqCst), 1);
    let reject_cfg = engine
        .settings
        .get_reactive_trigger("trg-reject")
        .unwrap()
        .unwrap();
    assert_eq!(reject_cfg.run_count, 1);
    assert_eq!(reject_cfg.failure_count, 1);

    worker.abort();
    mock_handle.abort();
}

// ============================================================================
// Test 3: SSRF Defense + System-Table Guard + Admin `/_admin/triggers` CSP UI
// ============================================================================

#[tokio::test]
async fn item05_ssrf_defense_system_table_guard_and_admin_ui_csp() {
    let dir = tempdir().unwrap();
    let engine = Arc::new(PlaneAEngine::open(dir.path().join("trg_ssrf.tsr")).unwrap());
    let tok = engine.rbac.generate_setup_token();
    engine
        .rbac
        .claim_admin(&tok, "admin@acme.test", "AdminPass123!")
        .unwrap();
    engine
        .schema
        .apply_ddl("CREATE TABLE tickets (id TEXT PRIMARY KEY, title TEXT NOT NULL);")
        .unwrap();

    // 1. Plane A hard-rejects triggers on reserved `_ai_*` system tables
    for sys_tbl in ["_ai_audit", "_ai_users", "_ai_triggers"] {
        assert!(engine
            .settings
            .upsert_reactive_trigger(ReactiveTriggerConfig {
                id: format!("trg-{sys_tbl}"),
                name: "Illegal".into(),
                target_table: sys_tbl.into(),
                event_type: TriggerEventKind::AfterAny,
                when_expr: None,
                action_kind: TriggerActionKind::AuditDiff,
                webhook_url: None,
                webhook_secret: None,
                recipient_column: None,
                subject_template: String::new(),
                body_template: String::new(),
                enabled: true,
                run_count: 0,
                failure_count: 0,
                last_run_at: None,
                last_status: None,
                created_at: chrono::Utc::now().to_rfc3339(),
            })
            .is_err());
    }

    // 2. SSRF red-team: register webhooks targeting cloud metadata & localhost under default config
    for (id, url) in [
        ("trg-meta", "http://169.254.169.254/latest/meta-data"),
        ("trg-loop", "http://127.0.0.1:8080/_admin"),
    ] {
        engine
            .settings
            .upsert_reactive_trigger(ReactiveTriggerConfig {
                id: id.into(),
                name: id.into(),
                target_table: "tickets".into(),
                event_type: TriggerEventKind::AfterInsert,
                when_expr: None,
                action_kind: TriggerActionKind::OutboundWebhook,
                webhook_url: Some(url.into()),
                webhook_secret: None,
                recipient_column: None,
                subject_template: String::new(),
                body_template: String::new(),
                enabled: true,
                run_count: 0,
                failure_count: 0,
                last_run_at: None,
                last_status: None,
                created_at: chrono::Utc::now().to_rfc3339(),
            })
            .unwrap();
    }

    let worker = spawn_trigger_worker(Arc::clone(&engine), TriggerWorkerConfig::default());
    tokio::time::sleep(Duration::from_millis(40)).await;

    engine
        .mutate(
            &admin_claims(),
            MutationRequest {
                table: "tickets".into(),
                op: MutationOp::Insert,
                row: row_map(&[("id", json!("t-1")), ("title", json!("Help"))]),
                primary_key: None,
            },
        )
        .unwrap();

    wait_for_trigger_runs(&engine, "trg-meta", 1).await;
    wait_for_trigger_runs(&engine, "trg-loop", 1).await;

    let audits = list_trigger_audits(&engine);
    for id in ["trg-meta", "trg-loop"] {
        let a = audits
            .iter()
            .find(|ev| ev.payload["trigger_id"] == json!(id))
            .expect("SSRF block must be logged to _ai_audit");
        assert_eq!(a.payload["status"], json!("error"));
        assert_eq!(a.payload["attempts"], json!(0));
        assert!(a.payload["message"]
            .as_str()
            .unwrap_or("")
            .contains("SSRF blocked"));
    }

    worker.abort();

    // 3. Admin HTTP routes `/_admin/triggers*`: auth gate, strict CSP, system table 403, toggle/test/delete
    let state = Arc::new(AppState::new(
        Arc::clone(&engine),
        ServerConfig::default(),
        None,
    ));
    let router = build_router(Arc::clone(&state));

    // Unauthenticated rejected
    let unauth = common::send_get(&router, "/_admin/triggers", None, &[]).await;
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    let admin_cookie = common::login_as(&router, "admin@acme.test", "AdminPass123!").await;
    let page = common::send_get(&router, "/_admin/triggers", Some(&admin_cookie), &[]).await;
    assert_eq!(page.status(), StatusCode::OK);
    assert_eq!(
        page.headers()
            .get("content-security-policy")
            .and_then(|v| v.to_str().ok()),
        Some(CSP_HEADER_VALUE)
    );
    let page_body = common::response_text(page).await;
    assert!(!page_body.contains("<script>"));
    assert!(!page_body.contains("onclick="));

    // System table rejected with 403 over HTTP
    let bad_sys = common::send_post_form(
        &router,
        "/_admin/triggers",
        Some(&admin_cookie),
        &[
            ("name", "Evil"),
            ("target_table", "_ai_audit"),
            ("event_type", "AFTER INSERT"),
            ("action_kind", "audit_diff"),
        ],
        &[],
    )
    .await;
    assert_eq!(bad_sys.status(), StatusCode::FORBIDDEN);

    // Valid trigger create, toggle, test, delete
    let created = common::send_post_form(
        &router,
        "/_admin/triggers",
        Some(&admin_cookie),
        &[
            ("name", "Ticket Audit"),
            ("target_table", "tickets"),
            ("event_type", "AFTER UPDATE"),
            ("when_expr", "NEW.title != OLD.title"),
            ("action_kind", "audit_diff"),
        ],
        &[],
    )
    .await;
    assert_eq!(created.status(), StatusCode::SEE_OTHER);

    let created_id = engine
        .settings
        .list_reactive_triggers()
        .unwrap()
        .into_iter()
        .find(|t| t.name == "Ticket Audit")
        .unwrap()
        .id;

    let toggled = common::send_post_form(
        &router,
        &format!("/_admin/triggers/{created_id}/toggle"),
        Some(&admin_cookie),
        &[],
        &[],
    )
    .await;
    assert_eq!(toggled.status(), StatusCode::SEE_OTHER);
    assert!(
        !engine
            .settings
            .get_reactive_trigger(&created_id)
            .unwrap()
            .unwrap()
            .enabled
    );

    let tested = common::send_post_form(
        &router,
        &format!("/_admin/triggers/{created_id}/test"),
        Some(&admin_cookie),
        &[],
        &[],
    )
    .await;
    assert_eq!(tested.status(), StatusCode::OK);
    let tested_body = common::response_text(tested).await;
    assert!(tested_body.contains("Dry-run for"));

    let deleted = common::send_post_form(
        &router,
        &format!("/_admin/triggers/{created_id}/delete"),
        Some(&admin_cookie),
        &[],
        &[],
    )
    .await;
    assert_eq!(deleted.status(), StatusCode::SEE_OTHER);
    assert!(engine
        .settings
        .get_reactive_trigger(&created_id)
        .unwrap()
        .is_none());
}
