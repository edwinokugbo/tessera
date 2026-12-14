//! End-to-End Automated Verification of the 90-Second "Industry Gravity" Demo Script.
//!
//! Exercises all 6 steps from a pure blank-slate `.tsr` file through the real Axum HTTP router:
//! 1. Blank `.tsr` init -> `GET /` locked before first-boot Admin claim.
//! 2. Claim root Admin via one-time cryptographic token -> apply & lock `vendors` / `invoices` /
//!    `payments` schema -> create `Finance Manager` role, users, and RLS policies -> activate frontend.
//! 3. Unauthenticated `GET /` renders a blank login page with strict CSP.
//! 4. Login as `Finance Manager` -> `POST /prompt` ("Show me all unpaid invoices over $1,000
//!    grouped by vendor, with a button to record a partial payment.") -> renders Theme Contract v1
//!    interactive HTML DBlet scoped by RLS.
//! 5. Swap Plane B to `MockInferenceProvider::panic_on_call()` -> reload `GET /view/{slug}` with
//!    ZERO AI inference -> exact RLS-scoped rows render cleanly.
//! 6. Submit negative payment (`amount: -50`) and attempt to delete a vendor with open invoices ->
//!    plain-English semantic error explanation + `Ref: TSR-...` Trace ID + one-click fix, zero raw
//!    SQL leaked, and full `DiagnosticBundle` persisted in `_ai_audit`.

mod common;

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{json, Value};
use tempfile::tempdir;

use tessera_db::ai::{MockInferenceProvider, ThemeContractLinter};
use tessera_db::contracts::{DiagnosticBundle, InferenceProvider, PolicyOp, CSP_HEADER_VALUE};
use tessera_db::query::PlaneAEngine;
use tessera_db::server::{build_router, AppState, ServerConfig};

#[tokio::test]
async fn test_90_second_industry_gravity_demo_e2e() {
    // ========================================================================
    // Step 1: Init blank `.tsr` -> verify `GET /` is locked before setup
    // ========================================================================
    let dir = tempdir().expect("create tempdir");
    let db_path = dir.path().join("acme_demo.tsr");
    let engine = Arc::new(PlaneAEngine::open(&db_path).expect("open blank acme_demo.tsr"));

    let config = ServerConfig {
        debug: false,
        ..Default::default()
    };
    let mock_ai: Arc<dyn InferenceProvider> = Arc::new(MockInferenceProvider::new());
    let state = Arc::new(AppState::new(Arc::clone(&engine), config, Some(mock_ai)));
    let router = build_router(Arc::clone(&state));

    let locked_resp = common::send_get(&router, "/", None, &[]).await;
    assert_eq!(locked_resp.status(), StatusCode::OK);
    assert_eq!(
        locked_resp
            .headers()
            .get("content-security-policy")
            .and_then(|v| v.to_str().ok()),
        Some(CSP_HEADER_VALUE)
    );
    let locked_html = common::response_text(locked_resp).await;
    assert!(
        locked_html.to_ascii_lowercase().contains("setup")
            || locked_html.to_ascii_lowercase().contains("locked"),
        "Blank database `GET /` must show locked first-boot setup notice: {locked_html}"
    );

    // ========================================================================
    // Step 2: Claim root Admin -> apply & lock schema -> roles, users, RLS -> activate frontend
    // ========================================================================
    let setup_token = state
        .current_setup_token()
        .expect("Blank DB must expose one-time cryptographic setup token");

    let claim_resp = common::send_post_json(
        &router,
        "/_admin/setup",
        None,
        &json!({
            "token": setup_token,
            "email": "admin@acme.test",
            "password": "AdminDemoPassword!2026"
        }),
        &[],
    )
    .await;
    assert!(
        claim_resp.status().is_redirection() || claim_resp.status() == StatusCode::OK,
        "Admin setup claim failed: {}",
        claim_resp.status()
    );
    let admin_cookie =
        common::extract_session_cookie(&claim_resp).expect("Admin claim must set session cookie");

    // Apply fixed schema (`vendors`, `invoices`, `payments` with FK & CHECK amount > 0)
    let schema_resp = common::send_post_json(
        &router,
        "/_admin/schema",
        Some(&admin_cookie),
        &json!({ "ddl": common::FINANCE_SCHEMA_DDL }),
        &[],
    )
    .await;
    assert_eq!(schema_resp.status(), StatusCode::OK);

    // Lock schema
    let lock_resp = common::send_post_json(
        &router,
        "/_admin/schema/lock",
        Some(&admin_cookie),
        &json!({ "locked": true }),
        &[],
    )
    .await;
    assert_eq!(lock_resp.status(), StatusCode::OK);
    assert!(engine.schema.get_schema().unwrap().locked);

    // Create `Finance Manager` role
    let role_resp = common::send_post_json(
        &router,
        "/_admin/roles",
        Some(&admin_cookie),
        &json!({
            "id": "finance_manager",
            "name": "Finance Manager",
            "allowed_tables": ["vendors", "invoices", "payments"],
            "can_write": true,
            "can_compile_dblets": true,
            "can_use_mcp": false
        }),
        &[],
    )
    .await;
    assert_eq!(role_resp.status(), StatusCode::OK);

    // Create two Finance Manager users so we also prove RLS isolation across the demo
    let u1_resp = common::send_post_json(
        &router,
        "/_admin/users",
        Some(&admin_cookie),
        &json!({
            "email": "finance@acme.test",
            "password": "FinancePassword!2026",
            "role_id": "finance_manager",
            "claims": { "dept_id": "finance" },
            "is_admin": false
        }),
        &[],
    )
    .await;
    assert_eq!(u1_resp.status(), StatusCode::OK);

    let u2_resp = common::send_post_json(
        &router,
        "/_admin/users",
        Some(&admin_cookie),
        &json!({
            "email": "other-finance@acme.test",
            "password": "OtherPassword!2026",
            "role_id": "finance_manager",
            "claims": { "dept_id": "finance" },
            "is_admin": false
        }),
        &[],
    )
    .await;
    assert_eq!(u2_resp.status(), StatusCode::OK);

    let users = engine.rbac.list_users().unwrap();
    let finance_user = users
        .iter()
        .find(|u| u.email == "finance@acme.test")
        .expect("finance user must exist");
    let other_user = users
        .iter()
        .find(|u| u.email == "other-finance@acme.test")
        .expect("other finance user must exist");

    // Configure PostgreSQL-style RLS policies via `/_admin/policies`
    for table in ["invoices", "payments"] {
        for (op, op_name) in [
            (PolicyOp::Select, "SELECT"),
            (PolicyOp::Insert, "INSERT"),
            (PolicyOp::Update, "UPDATE"),
            (PolicyOp::Delete, "DELETE"),
        ] {
            let pol_resp = common::send_post_json(
                &router,
                "/_admin/policies",
                Some(&admin_cookie),
                &json!({
                    "id": format!("demo_{table}_{op_name}"),
                    "table_name": table,
                    "role_id": "*",
                    "operation": op,
                    "using_expr": "owner_id = :auth_uid",
                    "check_expr": "owner_id = :auth_uid",
                    "description": "Finance managers only see and update their own records."
                }),
                &[],
            )
            .await;
            assert_eq!(pol_resp.status(), StatusCode::OK);
        }
    }

    // Seed vendors & invoices (including >$1,000 unpaid, <$1,000 unpaid, paid, and other-user rows)
    let admin_claims = common::admin_claims();
    common::insert_row(
        &engine,
        &admin_claims,
        "vendors",
        json!({"id": "v-acme", "name": "Acme Industrial", "email": "ap@acme-ind.test", "region": "accra"}),
    );
    common::insert_row(
        &engine,
        &admin_claims,
        "vendors",
        json!({"id": "v-nordic", "name": "Nordic Freight", "email": "billing@nordic.test", "region": "tema"}),
    );

    // finance@acme.test owns an unpaid $2,400 invoice (matches >$1,000 unpaid!)
    common::insert_row(
        &engine,
        &admin_claims,
        "invoices",
        json!({
            "id": "inv-demo-1",
            "vendor_id": "v-acme",
            "owner_id": finance_user.id,
            "amount": 2400.0,
            "status": "overdue",
            "due_date": "2026-01-15"
        }),
    );
    // finance@acme.test also owns a small $250 invoice (excluded by >$1,000 filter)
    common::insert_row(
        &engine,
        &admin_claims,
        "invoices",
        json!({
            "id": "inv-demo-small",
            "vendor_id": "v-acme",
            "owner_id": finance_user.id,
            "amount": 250.0,
            "status": "pending",
            "due_date": "2026-02-01"
        }),
    );
    // other-finance@acme.test owns an unpaid $8,900 invoice on Nordic Freight (MUST be hidden by RLS!)
    common::insert_row(
        &engine,
        &admin_claims,
        "invoices",
        json!({
            "id": "inv-other-secret",
            "vendor_id": "v-nordic",
            "owner_id": other_user.id,
            "amount": 8900.0,
            "status": "overdue",
            "due_date": "2026-01-10"
        }),
    );

    // Activate frontend
    let settings_resp = common::send_post_json(
        &router,
        "/_admin/settings",
        Some(&admin_cookie),
        &json!({
            "org_name": "Acme Finance",
            "frontend_active": true
        }),
        &[("accept", "application/json")],
    )
    .await;
    assert_eq!(settings_resp.status(), StatusCode::OK);

    // ========================================================================
    // Step 3: Verify `GET /` (Public Front Page when frontend_active=true) & `GET /login`
    //         carry strict CSP and NEVER leak database rows!
    // ========================================================================
    let anon_home = common::send_get(&router, "/", None, &[]).await;
    assert_eq!(anon_home.status(), StatusCode::OK);
    assert_eq!(
        anon_home
            .headers()
            .get("content-security-policy")
            .and_then(|v| v.to_str().ok()),
        Some(CSP_HEADER_VALUE)
    );
    let anon_html = common::response_text(anon_home).await;
    assert!(
        anon_html.contains("data-tsr-home") && anon_html.contains("href=\"/login\""),
        "Public front page must render branded portal with /login CTA when frontend_active=true"
    );
    assert!(
        !anon_html.contains("Acme Industrial") && !anon_html.contains("inv-demo-1"),
        "Unauthenticated home page leaked database rows!"
    );

    let login_page = common::send_get(&router, "/login", None, &[]).await;
    assert_eq!(login_page.status(), StatusCode::OK);
    let login_html = common::response_text(login_page).await;
    assert!(
        login_html.contains("action=\"/login\""),
        "/login must render login form"
    );

    // ========================================================================
    // Step 4: Login as Finance Manager & compile UI DBlet via `POST /prompt`
    // ========================================================================
    let finance_cookie =
        common::login_as(&router, "finance@acme.test", "FinancePassword!2026").await;

    let prompt_text = "Show me all unpaid invoices over $1,000 grouped by vendor, with a button to record a partial payment.";
    let prompt_resp = common::send_post_json(
        &router,
        "/prompt",
        Some(&finance_cookie),
        &json!({ "prompt": prompt_text }),
        &[("accept", "application/json")],
    )
    .await;
    assert_eq!(
        prompt_resp.status(),
        StatusCode::OK,
        "POST /prompt failed with status {}",
        prompt_resp.status()
    );
    let prompt_json: Value =
        serde_json::from_str(&common::response_text(prompt_resp).await).unwrap();
    let slug = prompt_json["slug"]
        .as_str()
        .expect("POST /prompt JSON response must include slug")
        .to_string();
    let compiled_html = prompt_json["html"]
        .as_str()
        .expect("POST /prompt JSON response must include rendered html");

    // Verify rendered DBlet uses Theme Contract v1 classes, displays Finance Manager's row,
    // and hides the other user's $8,900 Nordic Freight invoice via RLS!
    assert!(compiled_html.contains("tsr-card"));
    assert!(compiled_html.contains("Acme Industrial"));
    assert!(
        !compiled_html.contains("Nordic Freight") && !compiled_html.contains("8900"),
        "RLS leak during prompt compilation hydration!"
    );

    // Verify stored DBlet template passes ThemeContractLinter strictly
    let saved_dblet = engine
        .get_dblet_by_slug(&slug, "finance_manager")
        .unwrap()
        .expect("Compiled DBlet must be persisted in _ai_dblets");
    ThemeContractLinter::validate_template_html(&saved_dblet.html_template)
        .expect("Compiled DBlet template must satisfy Theme Contract v1");

    // ========================================================================
    // Step 5: Reload `GET /view/{slug}` with `MockInferenceProvider::panic_on_call()` (ZERO AI!)
    // ========================================================================
    {
        let mut inf_guard = state.inference.write().await;
        *inf_guard = Some(Arc::new(MockInferenceProvider::panic_on_call()));
    }

    let view_resp = common::send_get(
        &router,
        &format!("/view/{slug}"),
        Some(&finance_cookie),
        &[],
    )
    .await;
    assert_eq!(view_resp.status(), StatusCode::OK);
    assert_eq!(
        view_resp
            .headers()
            .get("content-security-policy")
            .and_then(|v| v.to_str().ok()),
        Some(CSP_HEADER_VALUE)
    );
    let view_html = common::response_text(view_resp).await;
    assert!(view_html.contains("Acme Industrial"));
    assert!(view_html.contains("2400"));
    assert!(
        !view_html.contains("Nordic Freight") && !view_html.contains("8900"),
        "Cached DBlet view leaked another user's RLS-protected invoice!"
    );

    // ========================================================================
    // Step 6: Negative payment (-50) & deleting vendor with open invoices ->
    //         Plain-English semantic error + Trace ID + suggested fix + `_ai_audit` bundle
    // ========================================================================
    // Restore offline mock provider so SemanticErrorInterceptor can enrich non-RLS errors
    {
        let mut inf_guard = state.inference.write().await;
        *inf_guard = Some(Arc::new(MockInferenceProvider::new()));
    }

    // 6a. Submit negative partial payment (`amount: -50`) -> CHECK (amount > 0) violation
    let neg_pay_resp = common::send_post_json(
        &router,
        "/mutate/payments",
        Some(&finance_cookie),
        &json!({
            "op": "INSERT",
            "row": {
                "id": "pay-neg-1",
                "invoice_id": "inv-demo-1",
                "owner_id": finance_user.id,
                "amount": -50.0,
                "paid_at": "2026-03-01"
            }
        }),
        &[],
    )
    .await;
    assert!(neg_pay_resp.status().is_client_error());
    assert_eq!(
        neg_pay_resp
            .headers()
            .get("content-security-policy")
            .and_then(|v| v.to_str().ok()),
        Some(CSP_HEADER_VALUE)
    );
    let neg_html = common::response_text(neg_pay_resp).await;
    assert!(
        neg_html.contains("Ref: TSR-"),
        "Missing Trace ID: {neg_html}"
    );
    assert!(
        !neg_html.contains("CREATE TABLE") && !neg_html.contains("<details>"),
        "Raw DDL/debug drawer leaked in production error: {neg_html}"
    );
    assert!(
        neg_html.to_ascii_lowercase().contains("greater than zero")
            || neg_html.to_ascii_lowercase().contains("validation rule")
            || neg_html.to_ascii_lowercase().contains("positive"),
        "Expected plain-English explanation / suggested fix: {neg_html}"
    );

    // Also confirm JSON error response exposes the suggested_fix guidance with diagnostic: null
    let neg_pay_json_resp = common::send_post_json(
        &router,
        "/mutate/payments",
        Some(&finance_cookie),
        &json!({
            "op": "INSERT",
            "row": {
                "id": "pay-neg-2",
                "invoice_id": "inv-demo-1",
                "owner_id": finance_user.id,
                "amount": -50.0,
                "paid_at": "2026-03-01"
            }
        }),
        &[("accept", "application/json")],
    )
    .await;
    assert!(neg_pay_json_resp.status().is_client_error());
    let neg_pay_json: Value =
        serde_json::from_str(&common::response_text(neg_pay_json_resp).await).unwrap();
    assert_eq!(neg_pay_json["error_code"], json!("ERR_CHECK_VIOLATION"));
    assert!(neg_pay_json["diagnostic"].is_null());
    assert!(neg_pay_json["suggested_fix"]["label"].is_string());

    let neg_trace = common::extract_trace_id(&neg_html).expect("extract payment Trace ID");
    let neg_audit = engine
        .storage
        .find_audit_by_trace_id(&neg_trace)
        .expect("find payment audit event");
    assert!(!neg_audit.is_empty());
    let neg_bundle: DiagnosticBundle =
        serde_json::from_value(neg_audit[0].payload.clone()).unwrap();
    assert_eq!(neg_bundle.error_code, "ERR_CHECK_VIOLATION");

    // 6b. Attempt to delete a vendor (`v-acme`) that still has open invoices -> FK violation
    let del_vendor_resp = common::send_post_json(
        &router,
        "/mutate/vendors",
        Some(&finance_cookie),
        &json!({
            "op": "DELETE",
            "primary_key": "v-acme",
            "row": {}
        }),
        &[],
    )
    .await;
    assert!(del_vendor_resp.status().is_client_error());
    let fk_html = common::response_text(del_vendor_resp).await;
    assert!(
        fk_html.contains("Ref: TSR-"),
        "Missing FK Trace ID: {fk_html}"
    );
    assert!(
        !fk_html.contains("CREATE TABLE") && !fk_html.contains("<details>"),
        "Raw DDL/debug drawer leaked in production FK error: {fk_html}"
    );
    assert!(
        fk_html.to_ascii_lowercase().contains("linked")
            || fk_html.to_ascii_lowercase().contains("dependent"),
        "Expected plain-English FK explanation: {fk_html}"
    );

    let fk_trace = common::extract_trace_id(&fk_html).expect("extract FK Trace ID");
    let fk_audit = engine
        .storage
        .find_audit_by_trace_id(&fk_trace)
        .expect("find FK audit event");
    assert!(!fk_audit.is_empty());
    let fk_bundle: DiagnosticBundle = serde_json::from_value(fk_audit[0].payload.clone()).unwrap();
    assert_eq!(fk_bundle.error_code, "ERR_FK_VIOLATION");
}
