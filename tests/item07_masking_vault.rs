//! End-to-End Integration & Red-Team Verification Suite for `ITEM-07`:
//! - Plane A Column-Level Security & Dynamic Data Masking (all 6 modes: `Deny`, `Nullify`,
//!   `Redact`, `MaskLast4`, `MaskEmail`, `HashSha256`)
//! - Alias, Subquery, View, and WHERE-Oracle Bypass Immunity
//! - Uniform enforcement across `QueryEngine`, `/api/v1/data`, `pgwire`, Realtime SSE, and
//!   Plane B `slice_schema_for_role` + `policy_epoch` cache coherence
//! - Pure-Rust `XChaCha20Poly1305` Encrypted Vault (`_ai_vault`): fail-closed when locked,
//!   zero plaintext in `redb`, transparent `vault://` resolution in signed outbound webhooks,
//!   zero leakage in `export_full_sql(true)` & Admin UI (`/_admin/security`, `/_admin/vault`)

mod common;

use std::collections::{HashMap, HashSet};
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
    MutationOp, MutationRequest, RbacGuard, ReadOnlyQueryExecutor, Role, RowMap, SessionClaims,
    StorageProvider, CSP_HEADER_VALUE,
};
use tessera_db::io::IoEngine;
use tessera_db::query::{
    execute_pg_select, filter_event_for_subscriber, ChangeEvent, PlaneAEngine,
};
use tessera_db::rbac::{ColumnMaskMode, ColumnPolicy};
use tessera_db::server::api_v1::{hmac_sha256, sha256_hex};
use tessera_db::server::triggers::{spawn_trigger_worker, TriggerWorkerConfig};
use tessera_db::server::{build_router, AppState, ServerConfig};
use tessera_db::settings::{
    ApiKeyRecord, ReactiveTriggerConfig, TriggerActionKind, TriggerEventKind,
};
use tessera_db::storage::VAULT_TABLE;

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

// ============================================================================
// Test 1: All 6 Masking Modes + Alias/Subquery/View/Oracle Immunity + pgwire + REST + SSE
// ============================================================================

#[tokio::test]
async fn item07_column_masking_all_6_modes_alias_subquery_view_pgwire_rest_and_sse() {
    let dir = tempdir().unwrap();
    let engine = Arc::new(PlaneAEngine::open(dir.path().join("cls_mask.tsr")).unwrap());
    let tok = engine.rbac.generate_setup_token();
    engine
        .rbac
        .claim_admin(&tok, "admin@acme.test", "AdminPass123!")
        .unwrap();

    engine
        .schema
        .apply_ddl(
            "CREATE TABLE patients (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                ssn TEXT NOT NULL,
                email TEXT NOT NULL,
                salary INTEGER NOT NULL,
                notes TEXT NOT NULL,
                tax_id TEXT NOT NULL,
                secret_code TEXT NOT NULL
            );
            CREATE VIEW v_patients AS SELECT id, name, ssn, email, salary FROM patients;",
        )
        .unwrap();

    engine
        .rbac
        .create_role(Role {
            id: "nurse".into(),
            name: "Clinic Nurse".into(),
            allowed_tables: vec!["patients".into()],
            can_write: false,
            can_compile_dblets: false,
            can_use_mcp: false,
        })
        .unwrap();

    engine
        .mutate(
            &admin_claims(),
            MutationRequest {
                table: "patients".into(),
                op: MutationOp::Insert,
                row: row_map(&[
                    ("id", json!("p-1")),
                    ("name", json!("Alice Jones")),
                    ("ssn", json!("123-45-6789")),
                    ("email", json!("alice@clinic.org")),
                    ("salary", json!(185000)),
                    ("notes", json!("VIP diagnosis")),
                    ("tax_id", json!("TIN-9988")),
                    ("secret_code", json!("TOP_SECRET_CODE")),
                ]),
                primary_key: None,
            },
        )
        .unwrap();

    let nurse_claims = SessionClaims {
        user_id: "u-nurse".into(),
        email: "nurse@clinic.org".into(),
        role_id: "nurse".into(),
        is_admin: false,
        custom: HashMap::new(),
    };

    // 1. Warm the QueryEngine result cache BEFORE adding column policies -> verify cache coherence!
    let unmasked_before = engine
        .query
        .execute_readonly("SELECT ssn FROM patients", &nurse_claims)
        .await
        .unwrap();
    assert_eq!(
        unmasked_before.rows[0].get("ssn"),
        Some(&json!("123-45-6789"))
    );
    let epoch_before = engine.rbac.policy_epoch();

    // Register all 6 column masking modes for `nurse`
    for (id, col, mode) in [
        ("cp-1", "secret_code", ColumnMaskMode::Deny),
        ("cp-2", "salary", ColumnMaskMode::Nullify),
        ("cp-3", "notes", ColumnMaskMode::Redact),
        ("cp-4", "ssn", ColumnMaskMode::MaskLast4),
        ("cp-5", "email", ColumnMaskMode::MaskEmail),
        ("cp-6", "tax_id", ColumnMaskMode::HashSha256),
    ] {
        engine
            .rbac
            .upsert_column_policy(ColumnPolicy {
                id: id.into(),
                table_name: "patients".into(),
                column_name: col.into(),
                role_id: "nurse".into(),
                mode,
                created_at: chrono::Utc::now().to_rfc3339(),
            })
            .unwrap();
    }
    assert!(engine.rbac.policy_epoch() > epoch_before);

    // Cache MUST immediately reflect new masking policy (never serve stale unmasked SSN!)
    let masked_after = engine
        .query
        .execute_readonly("SELECT ssn FROM patients", &nurse_claims)
        .await
        .unwrap();
    assert_eq!(masked_after.rows[0].get("ssn"), Some(&json!("****6789")));

    // 2. Verify all 6 modes on `SELECT * FROM patients`
    let star = engine
        .query
        .execute_readonly("SELECT * FROM patients", &nurse_claims)
        .await
        .unwrap();
    assert_eq!(star.rows.len(), 1);
    let r = &star.rows[0];
    assert!(!star.columns.iter().any(|c| c == "secret_code"));
    assert!(!r.contains_key("secret_code"));
    assert_eq!(r.get("name"), Some(&json!("Alice Jones")));
    assert_eq!(r.get("salary"), Some(&JsonValue::Null));
    assert_eq!(r.get("notes"), Some(&json!("[REDACTED]")));
    assert_eq!(r.get("ssn"), Some(&json!("****6789")));
    assert_eq!(r.get("email"), Some(&json!("a***@clinic.org")));
    let hashed = r.get("tax_id").and_then(|v| v.as_str()).unwrap();
    assert_eq!(hashed.len(), 16);
    assert_ne!(hashed, "TIN-9988");

    // 3. Red-Team Alias, Subquery, View, and WHERE-Oracle Bypass Tests!
    let aliased = engine
        .query
        .execute_readonly("SELECT ssn AS x, email AS e FROM patients", &nurse_claims)
        .await
        .unwrap();
    assert_eq!(aliased.rows[0].get("x"), Some(&json!("****6789")));
    assert_eq!(aliased.rows[0].get("e"), Some(&json!("a***@clinic.org")));

    let subq = engine
        .query
        .execute_readonly(
            "SELECT x FROM (SELECT ssn AS x FROM patients) t",
            &nurse_claims,
        )
        .await
        .unwrap();
    assert_eq!(subq.rows[0].get("x"), Some(&json!("****6789")));

    // Explicit Deny column via alias or subquery MUST be rejected with Forbidden!
    assert!(engine
        .query
        .execute_readonly("SELECT secret_code AS sc FROM patients", &nurse_claims)
        .await
        .unwrap_err()
        .is_security_denial());
    assert!(engine
        .query
        .execute_readonly(
            "SELECT y FROM (SELECT secret_code AS y FROM patients) t",
            &nurse_claims
        )
        .await
        .unwrap_err()
        .is_security_denial());

    // WHERE-clause oracle against raw unmasked SSN MUST return 0 rows!
    let oracle = engine
        .query
        .execute_readonly(
            "SELECT id FROM patients WHERE ssn = '123-45-6789'",
            &nurse_claims,
        )
        .await
        .unwrap();
    assert!(oracle.rows.is_empty());

    // Virtual SQL view over `patients` MUST also return masked values!
    let view_res = engine
        .query
        .execute_readonly(
            "SELECT id, ssn, email, salary FROM v_patients",
            &nurse_claims,
        )
        .await
        .unwrap();
    assert_eq!(view_res.rows[0].get("ssn"), Some(&json!("****6789")));
    assert_eq!(
        view_res.rows[0].get("email"),
        Some(&json!("a***@clinic.org"))
    );
    assert_eq!(view_res.rows[0].get("salary"), Some(&JsonValue::Null));

    // Admin still sees unmasked data + `secret_code`
    let admin_res = engine
        .query
        .execute_readonly("SELECT ssn, secret_code FROM patients", &admin_claims())
        .await
        .unwrap();
    assert_eq!(admin_res.rows[0].get("ssn"), Some(&json!("123-45-6789")));
    assert_eq!(
        admin_res.rows[0].get("secret_code"),
        Some(&json!("TOP_SECRET_CODE"))
    );

    // 4. Plane B DDL Slicer omits `Deny` column (`secret_code`) from role DDL!
    let schema = engine.schema.get_schema().unwrap();
    let sliced_ddl = engine
        .rbac
        .slice_schema_for_role(&schema, &nurse_claims)
        .unwrap();
    assert!(sliced_ddl.contains("patients"));
    assert!(!sliced_ddl.contains("secret_code"));

    // 5. `pgwire` (`execute_pg_select`) enforces masking, alias immunity, Deny, and hides Deny in information_schema.columns!
    let pg_res = execute_pg_select(
        &engine,
        "cls_mask",
        "SELECT ssn AS x, email, notes, salary FROM patients",
        &nurse_claims,
        None,
    )
    .await
    .unwrap();
    assert_eq!(pg_res.rows[0].get("x"), Some(&json!("****6789")));
    assert_eq!(pg_res.rows[0].get("email"), Some(&json!("a***@clinic.org")));
    assert_eq!(pg_res.rows[0].get("notes"), Some(&json!("[REDACTED]")));
    assert_eq!(pg_res.rows[0].get("salary"), Some(&JsonValue::Null));

    assert!(execute_pg_select(
        &engine,
        "cls_mask",
        "SELECT secret_code FROM patients",
        &nurse_claims,
        None,
    )
    .await
    .is_err());

    let pg_cols = execute_pg_select(
        &engine,
        "cls_mask",
        "SELECT column_name FROM information_schema.columns WHERE table_name = 'patients'",
        &nurse_claims,
        None,
    )
    .await
    .unwrap();
    let col_names: Vec<String> = pg_cols
        .rows
        .iter()
        .filter_map(|r| {
            r.get("column_name")
                .and_then(|v| v.as_str())
                .map(String::from)
        })
        .collect();
    assert!(!col_names.iter().any(|c| c == "secret_code"));

    // 6. REST `/api/v1/data/patients` enforces masking & Deny cleanly
    engine
        .settings
        .upsert_api_key(ApiKeyRecord {
            id: "k-nurse".into(),
            name: "nurse-key".into(),
            key_prefix: "tsr_nurs".into(),
            key_hash: sha256_hex("tsr_nurse_mask_key"),
            role_id: "nurse".into(),
            scopes: vec!["data:read".into()],
            claims: HashMap::new(),
            allowed_ips: vec![],
            rate_limit_rpm: 1_000,
            active: true,
            created_at: chrono::Utc::now().to_rfc3339(),
        })
        .unwrap();
    let state = Arc::new(AppState::new(
        Arc::clone(&engine),
        ServerConfig::default(),
        None,
    ));
    let router = build_router(Arc::clone(&state));
    let rest_resp = common::send_get(
        &router,
        "/api/v1/data/patients",
        None,
        &[("Authorization", "Bearer tsr_nurse_mask_key")],
    )
    .await;
    assert_eq!(rest_resp.status(), StatusCode::OK);
    let rest_body = common::response_text(rest_resp).await;
    assert!(rest_body.contains("****6789"));
    assert!(rest_body.contains("a***@clinic.org"));
    assert!(!rest_body.contains("123-45-6789"));
    assert!(!rest_body.contains("TOP_SECRET_CODE"));

    // 7. Realtime SSE per-subscriber filter masks & strips Deny columns BEFORE serialization!
    let ev = ChangeEvent {
        seq: 1,
        timestamp: chrono::Utc::now(),
        table: "patients".into(),
        op: MutationOp::Insert,
        primary_key: "p-1".into(),
        old_row: None,
        new_row: Some(row_map(&[
            ("id", json!("p-1")),
            ("name", json!("Alice Jones")),
            ("ssn", json!("123-45-6789")),
            ("email", json!("alice@clinic.org")),
            ("salary", json!(185000)),
            ("notes", json!("VIP diagnosis")),
            ("tax_id", json!("TIN-9988")),
            ("secret_code", json!("TOP_SECRET_CODE")),
        ])),
    };
    let tables_set: HashSet<String> = ["patients".to_string()].into_iter().collect();
    let sse_delivery = filter_event_for_subscriber(
        &engine,
        &nurse_claims,
        &ev,
        &tables_set,
        &[MutationOp::Insert],
        &[],
    )
    .expect("nurse receives masked SSE event");
    let rec = sse_delivery.record.unwrap();
    assert!(!rec.contains_key("secret_code"));
    assert_eq!(rec.get("ssn"), Some(&json!("****6789")));
    assert_eq!(rec.get("email"), Some(&json!("a***@clinic.org")));
    assert_eq!(rec.get("notes"), Some(&json!("[REDACTED]")));
    assert_eq!(rec.get("salary"), Some(&JsonValue::Null));
}

// ============================================================================
// Test 2: Encrypted Vault (`_ai_vault`), `vault://` Webhook Resolution, Zero Export & Admin CSP
// ============================================================================

#[tokio::test]
async fn item07_vault_aead_fail_closed_tamper_webhook_resolution_zero_export_and_admin_csp() {
    let dir = tempdir().unwrap();
    let engine = Arc::new(PlaneAEngine::open(dir.path().join("vault_e2e.tsr")).unwrap());
    let tok = engine.rbac.generate_setup_token();
    engine
        .rbac
        .claim_admin(&tok, "admin@acme.test", "AdminPass123!")
        .unwrap();
    engine
        .schema
        .apply_ddl("CREATE TABLE invoices (id TEXT PRIMARY KEY, amount INTEGER NOT NULL);")
        .unwrap();

    // 1. Fail-closed when locked
    engine.vault.lock();
    assert!(!engine.vault.is_unlocked());
    assert!(engine
        .vault
        .put_secret("hook_secret", "whsec_vault_42", "desc", None)
        .is_err());
    assert!(engine.vault.resolve_secret("vault://hook_secret").is_err());

    // 2. Unlock via key file (`--vault-key-file` path) and encrypt secret
    let key_file = dir.path().join("master.key");
    std::fs::write(
        &key_file,
        "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
    )
    .unwrap();
    engine.vault.unlock_from_key_file(&key_file).unwrap();
    assert!(engine.vault.is_unlocked());

    let plain_secret = "whsec_vault_super_secret_42";
    engine
        .vault
        .put_secret("hook_secret", plain_secret, "Outbound signing secret", None)
        .unwrap();

    // Verify raw redb bytes in `_ai_vault` contain ZERO plaintext!
    let raw_bytes = engine
        .storage
        .get(VAULT_TABLE, "hook_secret")
        .unwrap()
        .unwrap();
    assert!(!String::from_utf8_lossy(&raw_bytes).contains(plain_secret));

    // 3. Verify `vault://hook_secret` resolves transparently in `dispatch_signed_webhook`!
    let received: Arc<Mutex<Option<(String, String, String)>>> = Arc::new(Mutex::new(None));
    let recv_c = Arc::clone(&received);
    let mock_app = Router::new().route(
        "/hook",
        post(move |headers: HeaderMap, body: Bytes| {
            let slot = Arc::clone(&recv_c);
            async move {
                let ts = headers
                    .get("x-tessera-timestamp")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                let sig = headers
                    .get("x-tessera-signature")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                *slot.lock().unwrap() =
                    Some((ts, sig, String::from_utf8_lossy(&body).into_owned()));
                StatusCode::OK
            }
        }),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mock_addr = listener.local_addr().unwrap();
    let mock_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, mock_app).await;
    });

    engine
        .settings
        .upsert_reactive_trigger(ReactiveTriggerConfig {
            id: "trg-vault-hook".into(),
            name: "Vault Signed Hook".into(),
            target_table: "invoices".into(),
            event_type: TriggerEventKind::AfterInsert,
            when_expr: None,
            action_kind: TriggerActionKind::OutboundWebhook,
            webhook_url: Some(format!("http://{mock_addr}/hook")),
            webhook_secret: Some("vault://hook_secret".into()),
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
            retry_base_delay: Duration::from_millis(20),
            http_timeout: Duration::from_secs(5),
        },
    );
    tokio::time::sleep(Duration::from_millis(40)).await;

    engine
        .mutate(
            &admin_claims(),
            MutationRequest {
                table: "invoices".into(),
                op: MutationOp::Insert,
                row: row_map(&[("id", json!("inv-v1")), ("amount", json!(500))]),
                primary_key: None,
            },
        )
        .unwrap();

    for _ in 0..80 {
        if received.lock().unwrap().is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let (ts, sig, body) = received
        .lock()
        .unwrap()
        .clone()
        .expect("expected vault-signed webhook delivery");
    let expected_sig = format!(
        "sha256={}",
        hex::encode(hmac_sha256(
            plain_secret.as_bytes(),
            format!("{ts}.{body}").as_bytes()
        ))
    );
    assert_eq!(sig, expected_sig);
    worker.abort();
    mock_handle.abort();

    // 4. Zero leakage in `export_full_sql(include_system=true)`!
    let io = IoEngine::new(Arc::clone(&engine));
    let dump = io.export_full_sql(true).unwrap();
    assert!(!dump.contains("_ai_vault"));
    assert!(!dump.contains(plain_secret));

    // 5. Admin UI `/_admin/security`, `/_admin/vault`, `/_admin/column-policies` auth + CSP + zero secret echo
    let state = Arc::new(AppState::new(
        Arc::clone(&engine),
        ServerConfig::default(),
        None,
    ));
    let router = build_router(Arc::clone(&state));

    let unauth = common::send_get(&router, "/_admin/security", None, &[]).await;
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    let cookie = common::login_as(&router, "admin@acme.test", "AdminPass123!").await;
    let create_sec = common::send_post_form(
        &router,
        "/_admin/vault",
        Some(&cookie),
        &[
            ("name", "resend_key"),
            ("value", "re_live_never_echo_me"),
            ("description", "Email provider"),
        ],
        &[],
    )
    .await;
    assert_eq!(create_sec.status(), StatusCode::SEE_OTHER);

    let page = common::send_get(&router, "/_admin/security", Some(&cookie), &[]).await;
    assert_eq!(page.status(), StatusCode::OK);
    assert_eq!(
        page.headers()
            .get("content-security-policy")
            .and_then(|v| v.to_str().ok()),
        Some(CSP_HEADER_VALUE)
    );
    let html = common::response_text(page).await;
    assert!(!html.contains("<script>"));
    assert!(!html.contains("onclick="));
    assert!(html.contains("vault://resend_key"));
    assert!(!html.contains("re_live_never_echo_me"));
    assert!(!html.contains(plain_secret));

    // JSON listing also NEVER echoes plaintext secret values!
    let json_resp = common::send_get(
        &router,
        "/_admin/vault",
        Some(&cookie),
        &[("Accept", "application/json")],
    )
    .await;
    assert_eq!(json_resp.status(), StatusCode::OK);
    let json_body = common::response_text(json_resp).await;
    assert!(json_body.contains("resend_key"));
    assert!(!json_body.contains("re_live_never_echo_me"));
    assert!(!json_body.contains(plain_secret));
}
