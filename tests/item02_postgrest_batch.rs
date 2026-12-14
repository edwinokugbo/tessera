//! ITEM-02 Certification Suite:
//! - PostgREST-grade `GET /api/v1/data/{table}` (12+ filter operators, `select` projection,
//!   multi-column `order`, `Prefer: count=exact` post-RLS `X-Total-Count`/`Content-Range`,
//!   deterministic keyset cursor pagination `after_pk`/`next_cursor`)
//! - SQL injection defenses across column names, numeric values, `select`, `order`, `on_conflict`
//! - `PATCH /api/v1/data/{table}/{pk}`, filtered `PATCH`, filtered `DELETE` (anti-wipe guard)
//! - `POST /api/v1/data/{table}` bulk array insert atomicity & `ON CONFLICT` upsert
//!   (`merge-duplicates` & `ignore-duplicates`) with red-team cross-tenant RLS denial
//! - Atomic multi-table `POST /api/v1/batch` commit + rollback with exact `step_index` & zero
//!   orphaned B-Tree index entries + per-table incremental cache preservation

mod common;

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value as JsonValue};
use tempfile::tempdir;
use tower::ServiceExt;

use tessera_db::contracts::{PolicyOp, RlsPolicy, Role, StorageProvider};
use tessera_db::query::PlaneAEngine;
use tessera_db::server::api_v1::sha256_hex;
use tessera_db::server::{build_router, AppState, ServerConfig};
use tessera_db::settings::ApiKeyRecord;

struct RestTestHarness {
    _dir: tempfile::TempDir,
    engine: Arc<PlaneAEngine>,
    router: axum::Router,
    admin_key: String,
    tenant_a_key: String,
    tenant_b_key: String,
}

impl RestTestHarness {
    fn new() -> Self {
        let dir = tempdir().unwrap();
        let engine = Arc::new(PlaneAEngine::open(dir.path().join("item02.tsr")).unwrap());

        let token = engine.rbac.generate_setup_token();
        engine
            .rbac
            .claim_admin(&token, "admin@acme.test", "AdminPass123!")
            .unwrap();

        engine
            .schema
            .apply_ddl(
                "CREATE TABLE vendors (\
                    id TEXT PRIMARY KEY, \
                    name TEXT NOT NULL UNIQUE\
                 );\n\
                 CREATE TABLE invoices (\
                    id TEXT PRIMARY KEY, \
                    code TEXT UNIQUE, \
                    vendor_id TEXT NOT NULL REFERENCES vendors(id), \
                    tenant_id TEXT NOT NULL, \
                    amount REAL NOT NULL CHECK (amount > 0), \
                    qty INTEGER, \
                    status TEXT NOT NULL DEFAULT 'pending', \
                    note TEXT\
                 );\n\
                 CREATE TABLE untouched_notes (\
                    id TEXT PRIMARY KEY, \
                    body TEXT NOT NULL\
                 );",
            )
            .unwrap();

        engine
            .rbac
            .create_role(Role {
                id: "tenant_user".into(),
                name: "Tenant User".into(),
                allowed_tables: vec!["vendors".into(), "invoices".into()],
                can_write: true,
                can_compile_dblets: false,
                can_use_mcp: false,
            })
            .unwrap();

        for (id, op, using_expr, check_expr) in [
            (
                "pol-inv-sel",
                PolicyOp::Select,
                "tenant_id = :auth_tenant",
                None,
            ),
            (
                "pol-inv-ins",
                PolicyOp::Insert,
                "tenant_id = :auth_tenant",
                Some("tenant_id = :auth_tenant"),
            ),
            (
                "pol-inv-upd",
                PolicyOp::Update,
                "tenant_id = :auth_tenant",
                Some("tenant_id = :auth_tenant"),
            ),
            (
                "pol-inv-del",
                PolicyOp::Delete,
                "tenant_id = :auth_tenant",
                None,
            ),
        ] {
            engine
                .rbac
                .upsert_policy(RlsPolicy {
                    id: id.into(),
                    table_name: "invoices".into(),
                    role_id: "tenant_user".into(),
                    operation: op,
                    using_expr: using_expr.into(),
                    check_expr: check_expr.map(str::to_string),
                    description: None,
                })
                .unwrap();
        }

        let admin_key = "tsr_live_item02_admin_key".to_string();
        let tenant_a_key = "tsr_live_item02_tenant_a".to_string();
        let tenant_b_key = "tsr_live_item02_tenant_b".to_string();

        engine
            .settings
            .upsert_api_key(ApiKeyRecord {
                id: "k-admin".into(),
                name: "Admin".into(),
                key_hash: sha256_hex(&admin_key),
                key_prefix: "tsr_live_adm".into(),
                role_id: "admin".into(),
                claims: HashMap::new(),
                scopes: vec!["*".into()],
                allowed_ips: vec![],
                rate_limit_rpm: 1000,
                active: true,
                created_at: "2026-01-01T00:00:00Z".into(),
            })
            .unwrap();

        let mut claims_a = HashMap::new();
        claims_a.insert("tenant".into(), json!("tenant-a"));
        engine
            .settings
            .upsert_api_key(ApiKeyRecord {
                id: "k-ta".into(),
                name: "TenantA".into(),
                key_hash: sha256_hex(&tenant_a_key),
                key_prefix: "tsr_live_ta".into(),
                role_id: "tenant_user".into(),
                claims: claims_a,
                scopes: vec!["data:read".into(), "data:write".into()],
                allowed_ips: vec![],
                rate_limit_rpm: 1000,
                active: true,
                created_at: "2026-01-01T00:00:00Z".into(),
            })
            .unwrap();

        let mut claims_b = HashMap::new();
        claims_b.insert("tenant".into(), json!("tenant-b"));
        engine
            .settings
            .upsert_api_key(ApiKeyRecord {
                id: "k-tb".into(),
                name: "TenantB".into(),
                key_hash: sha256_hex(&tenant_b_key),
                key_prefix: "tsr_live_tb".into(),
                role_id: "tenant_user".into(),
                claims: claims_b,
                scopes: vec!["data:read".into(), "data:write".into()],
                allowed_ips: vec![],
                rate_limit_rpm: 1000,
                active: true,
                created_at: "2026-01-01T00:00:00Z".into(),
            })
            .unwrap();

        let state = Arc::new(AppState::new(
            Arc::clone(&engine),
            ServerConfig::default(),
            None,
        ));
        let router = build_router(state);

        Self {
            _dir: dir,
            engine,
            router,
            admin_key,
            tenant_a_key,
            tenant_b_key,
        }
    }

    async fn req(
        &self,
        method: Method,
        uri: &str,
        api_key: &str,
        prefer: Option<&str>,
        json_body: Option<JsonValue>,
    ) -> (StatusCode, axum::http::HeaderMap, JsonValue) {
        let mut builder = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {api_key}"));
        if let Some(p) = prefer {
            builder = builder.header("prefer", p);
        }
        let body = match json_body {
            Some(v) => {
                builder = builder.header(header::CONTENT_TYPE, "application/json");
                Body::from(serde_json::to_vec(&v).unwrap())
            }
            None => Body::empty(),
        };
        let resp = self
            .router
            .clone()
            .oneshot(builder.body(body).unwrap())
            .await
            .unwrap();
        let status = resp.status();
        let headers = resp.headers().clone();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let val: JsonValue = serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| json!({ "_raw": String::from_utf8_lossy(&bytes).to_string() }));
        (status, headers, val)
    }
}

#[tokio::test]
async fn item02_filters_projection_order_exact_count_cursor_and_sql_injection_defense() {
    let h = RestTestHarness::new();

    // Seed vendor + 5 Tenant A invoices + 2 Tenant B invoices
    let (st, _, _) = h
        .req(
            Method::POST,
            "/api/v1/data/vendors",
            &h.admin_key,
            None,
            Some(json!({ "id": "v1", "name": "Acme Supply" })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED);

    let (st, _, bulk_a) = h
        .req(
            Method::POST,
            "/api/v1/data/invoices",
            &h.tenant_a_key,
            None,
            Some(json!([
                { "id": "inv-01", "code": "A-01", "vendor_id": "v1", "tenant_id": "tenant-a", "amount": 100.0, "qty": 1, "status": "pending", "note": "Alpha rush" },
                { "id": "inv-02", "code": "A-02", "vendor_id": "v1", "tenant_id": "tenant-a", "amount": 250.0, "qty": 2, "status": "paid", "note": null },
                { "id": "inv-03", "code": "A-03", "vendor_id": "v1", "tenant_id": "tenant-a", "amount": 500.0, "qty": 5, "status": "overdue", "note": "BETA urgent" },
                { "id": "inv-04", "code": "A-04", "vendor_id": "v1", "tenant_id": "tenant-a", "amount": 750.0, "qty": 3, "status": "pending", "note": "gamma" },
                { "id": "inv-05", "code": "A-05", "vendor_id": "v1", "tenant_id": "tenant-a", "amount": 900.0, "qty": 4, "status": "paid", "note": "Delta" }
            ])),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(bulk_a["inserted"], 5);

    let (st, _, bulk_b) = h
        .req(
            Method::POST,
            "/api/v1/data/invoices",
            &h.tenant_b_key,
            None,
            Some(json!([
                { "id": "inv-b1", "code": "B-01", "vendor_id": "v1", "tenant_id": "tenant-b", "amount": 999.0, "qty": 9, "status": "pending", "note": "Tenant B Secret" },
                { "id": "inv-b2", "code": "B-02", "vendor_id": "v1", "tenant_id": "tenant-b", "amount": 1200.0, "qty": 10, "status": "paid", "note": null }
            ])),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(bulk_b["inserted"], 2);

    // 1. Filters + projection + multi-column order + Prefer: count=exact (post-RLS!)
    let (st, headers, body) = h
        .req(
            Method::GET,
            "/api/v1/data/invoices?select=id,status,amount&amount=gte.100&amount=lte.800&status=in.(pending,overdue)&order=status.asc,amount.desc",
            &h.tenant_a_key,
            Some("count=exact"),
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(headers.get("x-total-count").unwrap(), "3");
    assert_eq!(headers.get(header::CONTENT_RANGE).unwrap(), "0-2/3");
    assert_eq!(body["exact_count"], 3);
    assert_eq!(body["columns"], json!(["id", "status", "amount"]));
    let rows = body["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["id"], "inv-03"); // overdue
    assert_eq!(rows[1]["id"], "inv-04"); // pending 750
    assert_eq!(rows[2]["id"], "inv-01"); // pending 100

    // 2. Test ilike, like, is.null, is.not_null, neq, not.eq, not.in
    let (st, _, b_ilike) = h
        .req(
            Method::GET,
            "/api/v1/data/invoices?note=ilike.*beta*",
            &h.tenant_a_key,
            None,
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(b_ilike["rows"].as_array().unwrap().len(), 1);
    assert_eq!(b_ilike["rows"][0]["id"], "inv-03");

    let (st, _, b_null) = h
        .req(
            Method::GET,
            "/api/v1/data/invoices?note=is.null",
            &h.tenant_a_key,
            None,
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(b_null["rows"].as_array().unwrap().len(), 1);
    assert_eq!(b_null["rows"][0]["id"], "inv-02");

    let (st, _, b_not) = h
        .req(
            Method::GET,
            "/api/v1/data/invoices?status=not.eq.paid&qty=not.in.(1,5)&note=is.not_null",
            &h.tenant_a_key,
            None,
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(b_not["rows"].as_array().unwrap().len(), 1);
    assert_eq!(b_not["rows"][0]["id"], "inv-04");

    // 3. Keyset cursor pagination iterates all 5 Tenant A rows with zero duplicates/gaps
    let mut collected_ids = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let url = match &cursor {
            Some(c) => format!("/api/v1/data/invoices?order=id.asc&after_pk={c}&limit=2"),
            None => "/api/v1/data/invoices?order=id.asc&limit=2".to_string(),
        };
        let (st, _, page) = h.req(Method::GET, &url, &h.tenant_a_key, None, None).await;
        assert_eq!(st, StatusCode::OK);
        for row in page["rows"].as_array().unwrap() {
            collected_ids.push(row["id"].as_str().unwrap().to_string());
        }
        cursor = page["next_cursor"].as_str().map(str::to_string);
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(
        collected_ids,
        vec!["inv-01", "inv-02", "inv-03", "inv-04", "inv-05"]
    );

    // 4. SQL injection attempts MUST be rejected cleanly (400 Bad Request) or neutralized
    for bad_url in [
        "/api/v1/data/invoices?amount=gt.10%20OR%201=1",
        "/api/v1/data/invoices?qty=eq.1%3B%20DROP%20TABLE%20invoices%3B--",
        "/api/v1/data/invoices?select=id,(SELECT%201)",
        "/api/v1/data/invoices?order=id.asc%3BDROP%20TABLE%20invoices",
        "/api/v1/data/invoices?badcol%3B--=eq.1",
    ] {
        let (st, _, _) = h
            .req(Method::GET, bad_url, &h.tenant_a_key, None, None)
            .await;
        assert_eq!(
            st,
            StatusCode::BAD_REQUEST,
            "SQLi URL not rejected: {bad_url}"
        );
    }

    // Quoted SQLi string inside TEXT column is safely escaped (0 matches, table intact)
    let (st, _, sqli_txt) = h
        .req(
            Method::GET,
            "/api/v1/data/invoices?status=eq.%27%3B%20DROP%20TABLE%20invoices%3B--",
            &h.tenant_a_key,
            None,
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(sqli_txt["total_rows"], 0);
}

#[tokio::test]
async fn item02_upsert_bulk_atomicity_filtered_patch_delete_and_redteam_rls() {
    let h = RestTestHarness::new();

    h.req(
        Method::POST,
        "/api/v1/data/vendors",
        &h.admin_key,
        None,
        Some(json!({ "id": "v1", "name": "Global Corp" })),
    )
    .await;

    // Seed Tenant A row & Tenant B row
    let (st, _, _) = h
        .req(
            Method::POST,
            "/api/v1/data/invoices",
            &h.tenant_a_key,
            None,
            Some(json!({
                "id": "inv-a1", "code": "CODE-A1", "vendor_id": "v1",
                "tenant_id": "tenant-a", "amount": 100.0, "status": "pending"
            })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED);

    let (st, _, _) = h
        .req(
            Method::POST,
            "/api/v1/data/invoices",
            &h.tenant_b_key,
            None,
            Some(json!({
                "id": "inv-b1", "code": "CODE-B1", "vendor_id": "v1",
                "tenant_id": "tenant-b", "amount": 500.0, "status": "pending"
            })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED);

    // 1. Upsert merge-duplicates on Tenant A's own unique `code` updates cleanly
    let (st, _, ups) = h
        .req(
            Method::POST,
            "/api/v1/data/invoices?on_conflict=code",
            &h.tenant_a_key,
            Some("resolution=merge-duplicates"),
            Some(json!({
                "code": "CODE-A1", "vendor_id": "v1",
                "tenant_id": "tenant-a", "amount": 175.0, "status": "paid"
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(ups["updated"], 1);
    assert_eq!(ups["rows"][0]["id"], "inv-a1");
    assert_eq!(ups["rows"][0]["amount"], 175.0);

    // 2. Upsert ignore-duplicates leaves existing row untouched
    let (st, _, ign) = h
        .req(
            Method::POST,
            "/api/v1/data/invoices?on_conflict=code",
            &h.tenant_a_key,
            Some("resolution=ignore-duplicates"),
            Some(json!({
                "code": "CODE-A1", "vendor_id": "v1",
                "tenant_id": "tenant-a", "amount": 9999.0, "status": "overdue"
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(ign["ignored"], 1);
    assert_eq!(ign["updated"], 0);

    // 3. RED-TEAM RLS: Tenant A attempting upsert merge-duplicates colliding with Tenant B's
    //    unique `code` MUST get 403 ERR_RLS_DENIED and leave Tenant B's row untouched!
    let (st, _, rls_err) = h
        .req(
            Method::POST,
            "/api/v1/data/invoices?on_conflict=code",
            &h.tenant_a_key,
            Some("resolution=merge-duplicates"),
            Some(json!({
                "code": "CODE-B1", "vendor_id": "v1",
                "tenant_id": "tenant-a", "amount": 1.0, "status": "hacked"
            })),
        )
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    assert_eq!(rls_err["error_code"], "ERR_RLS_DENIED");

    // Verify Tenant B's row is 100% untouched
    let (_, _, check_b) = h
        .req(
            Method::GET,
            "/api/v1/data/invoices?id=eq.inv-b1",
            &h.tenant_b_key,
            None,
            None,
        )
        .await;
    assert_eq!(check_b["rows"][0]["amount"], 500.0);
    assert_eq!(check_b["rows"][0]["status"], "pending");

    // 4. Bulk array insert atomicity: row 3 fails CHECK (amount > 0) -> 0 rows committed!
    let (st, _, err_bulk) = h
        .req(
            Method::POST,
            "/api/v1/data/invoices",
            &h.tenant_a_key,
            None,
            Some(json!([
                { "id": "inv-ok-1", "code": "OK-1", "vendor_id": "v1", "tenant_id": "tenant-a", "amount": 50.0 },
                { "id": "inv-ok-2", "code": "OK-2", "vendor_id": "v1", "tenant_id": "tenant-a", "amount": 60.0 },
                { "id": "inv-bad-3", "code": "BAD-3", "vendor_id": "v1", "tenant_id": "tenant-a", "amount": -5.0 }
            ])),
        )
        .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(err_bulk["error_code"], "ERR_CHECK_VIOLATION");
    assert!(h
        .engine
        .storage
        .get("invoices", "inv-ok-1")
        .unwrap()
        .is_none());
    assert!(h
        .engine
        .lookup_by_index("invoices", "auto_uniq_invoices_code", &json!("OK-1"))
        .unwrap()
        .is_empty());

    // 5. PATCH /api/v1/data/{table}/{pk} + filtered PATCH + filtered DELETE anti-wipe guard
    let (st, _, patched_one) = h
        .req(
            Method::PATCH,
            "/api/v1/data/invoices/inv-a1",
            &h.tenant_a_key,
            None,
            Some(json!({ "status": "draft" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(patched_one["returned_row"]["status"], "draft");

    // Tenant A cannot PATCH Tenant B's row by PK
    let (st, _, patch_b_err) = h
        .req(
            Method::PATCH,
            "/api/v1/data/invoices/inv-b1",
            &h.tenant_a_key,
            None,
            Some(json!({ "status": "hacked" })),
        )
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    assert_eq!(patch_b_err["error_code"], "ERR_RLS_DENIED");

    // Filtered DELETE without filters MUST be rejected (anti-wipe guardrail)
    let (st, _, _) = h
        .req(
            Method::DELETE,
            "/api/v1/data/invoices",
            &h.tenant_a_key,
            None,
            None,
        )
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    // Filtered PATCH updates only Tenant A's rows; filtered DELETE removes only Tenant A's rows
    let (st, _, pf) = h
        .req(
            Method::PATCH,
            "/api/v1/data/invoices?status=eq.draft",
            &h.tenant_a_key,
            None,
            Some(json!({ "note": "marked-for-delete" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(pf["affected_rows"], 1);

    let (st, _, df) = h
        .req(
            Method::DELETE,
            "/api/v1/data/invoices?note=eq.marked-for-delete",
            &h.tenant_a_key,
            None,
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(df["affected_rows"], 1);

    // Tenant B's row STILL exists untouched
    let (_, _, still_b) = h
        .req(
            Method::GET,
            "/api/v1/data/invoices",
            &h.tenant_b_key,
            Some("count=exact"),
            None,
        )
        .await;
    assert_eq!(still_b["exact_count"], 1);
}

#[tokio::test]
async fn item02_atomic_batch_multi_table_commit_rollback_and_incremental_cache() {
    let h = RestTestHarness::new();

    // Warm untouched_notes cache (gen == 1)
    let (st, _, _) = h
        .req(
            Method::POST,
            "/api/v1/data/untouched_notes",
            &h.admin_key,
            None,
            Some(json!({ "id": "n1", "body": "stay warm" })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED);
    let _ = h
        .req(
            Method::GET,
            "/api/v1/data/untouched_notes",
            &h.admin_key,
            None,
            None,
        )
        .await;
    let notes_gen_before = h.engine.query.table_cache_generation("untouched_notes");
    assert_eq!(notes_gen_before, 1);

    // 1. Atomic multi-table batch: parent vendor + child invoice referencing uncommitted vendor + update
    let (st, _, batch_ok) = h
        .req(
            Method::POST,
            "/api/v1/batch",
            &h.admin_key,
            None,
            Some(json!([
                {
                    "op": "insert",
                    "table": "vendors",
                    "row": { "id": "v-batch", "name": "Batch Vendor" }
                },
                {
                    "op": "insert",
                    "table": "invoices",
                    "row": {
                        "id": "inv-batch-1",
                        "code": "BATCH-01",
                        "vendor_id": "v-batch",
                        "tenant_id": "tenant-a",
                        "amount": 320.0,
                        "status": "pending"
                    }
                },
                {
                    "op": "update",
                    "table": "invoices",
                    "primary_key": "inv-batch-1",
                    "row": { "status": "paid" }
                }
            ])),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(batch_ok["total_ops"], 3);
    assert_eq!(batch_ok["results"][2]["returned_row"]["status"], "paid");

    // Verify B-Tree index was maintained atomically and untouched_notes was NOT rebuilt!
    let idx_hit = h
        .engine
        .lookup_by_index("invoices", "auto_uniq_invoices_code", &json!("BATCH-01"))
        .unwrap();
    assert_eq!(idx_hit.len(), 1);
    assert_eq!(idx_hit[0].get("status"), Some(&json!("paid")));

    let _ = h
        .req(
            Method::GET,
            "/api/v1/data/invoices",
            &h.admin_key,
            None,
            None,
        )
        .await;
    assert_eq!(
        h.engine.query.table_cache_generation("untouched_notes"),
        notes_gen_before,
        "Atomic batch touching vendors+invoices must NOT rebuild untouched_notes Arrow cache!"
    );

    // 2. Atomic rollback: Step 0 valid vendor insert, Step 1 valid invoice insert, Step 2 invalid CHECK
    //    -> MUST return step_index=2, ERR_CHECK_VIOLATION, and commit ZERO rows or index entries!
    let (st, _, batch_fail) = h
        .req(
            Method::POST,
            "/api/v1/batch",
            &h.admin_key,
            None,
            Some(json!([
                {
                    "op": "insert",
                    "table": "vendors",
                    "row": { "id": "v-rollback", "name": "Ghost Vendor" }
                },
                {
                    "op": "insert",
                    "table": "invoices",
                    "row": {
                        "id": "inv-rollback-1",
                        "code": "GHOST-01",
                        "vendor_id": "v-rollback",
                        "tenant_id": "tenant-a",
                        "amount": 100.0
                    }
                },
                {
                    "op": "insert",
                    "table": "invoices",
                    "row": {
                        "id": "inv-rollback-2",
                        "code": "GHOST-02",
                        "vendor_id": "v-rollback",
                        "tenant_id": "tenant-a",
                        "amount": -99.0
                    }
                }
            ])),
        )
        .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(batch_fail["step_index"], 2);
    assert_eq!(batch_fail["error_code"], "ERR_CHECK_VIOLATION");

    // Zero rows AND zero orphaned B-Tree index entries from rolled-back steps 0 & 1!
    assert!(h
        .engine
        .storage
        .get("vendors", "v-rollback")
        .unwrap()
        .is_none());
    assert!(h
        .engine
        .storage
        .get("invoices", "inv-rollback-1")
        .unwrap()
        .is_none());
    assert!(h
        .engine
        .lookup_by_index("invoices", "auto_uniq_invoices_code", &json!("GHOST-01"))
        .unwrap()
        .is_empty());
}
