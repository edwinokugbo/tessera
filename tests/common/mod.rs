//! Shared integration test harness helpers for Tessera Static-Fire Test Stand.
//!
//! Only used by integration tests under `tests/`.

#![allow(dead_code)]

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use axum::body::Body;
use axum::http::{header, Request, Response, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use tessera_db::contracts::{
    Dblet, DbletOutputFormat, InferenceProvider, MutationOp, MutationRequest, PolicyOp, RlsPolicy,
    Role, RowMap, SessionClaims,
};
use tessera_db::query::PlaneAEngine;
use tessera_db::server::{build_router, AppState, ServerConfig};

/// Canonical relational schema for vendors, invoices, and payments used across
/// Static-Fire red-team, latency, import/export, and 90-second demo tests.
pub const FINANCE_SCHEMA_DDL: &str = r#"
CREATE TABLE vendors (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    email TEXT UNIQUE,
    region TEXT NOT NULL
);

CREATE TABLE invoices (
    id TEXT PRIMARY KEY,
    vendor_id TEXT NOT NULL REFERENCES vendors(id),
    owner_id TEXT NOT NULL,
    amount REAL NOT NULL CHECK (amount > 0),
    status TEXT NOT NULL,
    due_date TEXT
);

CREATE TABLE payments (
    id TEXT PRIMARY KEY,
    invoice_id TEXT NOT NULL REFERENCES invoices(id),
    owner_id TEXT NOT NULL,
    amount REAL NOT NULL CHECK (amount > 0),
    paid_at TEXT
);
"#;

/// Admin `SessionClaims` helper for Plane A direct calls in tests.
pub fn admin_claims() -> SessionClaims {
    SessionClaims {
        user_id: "admin-root".to_string(),
        email: "admin@acme.test".to_string(),
        role_id: "admin".to_string(),
        is_admin: true,
        custom: HashMap::new(),
    }
}

/// Builds a `RowMap` from a JSON object literal.
pub fn row_from_json(val: Value) -> RowMap {
    match val {
        Value::Object(map) => map.into_iter().collect::<BTreeMap<String, Value>>(),
        other => panic!("row_from_json expects a JSON object, got {other:?}"),
    }
}

/// Inserts a row into `table` as `claims` via `PlaneAEngine::mutate`.
pub fn insert_row(engine: &PlaneAEngine, claims: &SessionClaims, table: &str, val: Value) {
    engine
        .mutate(
            claims,
            MutationRequest {
                table: table.to_string(),
                op: MutationOp::Insert,
                row: row_from_json(val),
                primary_key: None,
            },
        )
        .unwrap_or_else(|e| panic!("insert_row into '{table}' failed: {e}"));
}

/// Extracts a `tsr_session=...` cookie pair from a response's `Set-Cookie` headers.
pub fn extract_session_cookie(resp: &Response<Body>) -> Option<String> {
    for val in resp.headers().get_all(header::SET_COOKIE) {
        if let Ok(s) = val.to_str() {
            if let Some(pair) = s.split(';').next() {
                if pair.trim().starts_with("tsr_session=") {
                    return Some(pair.trim().to_string());
                }
            }
        }
    }
    None
}

/// Reads the full UTF-8 body string from an Axum response.
pub async fn response_text(resp: Response<Body>) -> String {
    let bytes = resp
        .into_body()
        .collect()
        .await
        .expect("collect response body")
        .to_bytes();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Reads the raw bytes from an Axum response.
pub async fn response_bytes(resp: Response<Body>) -> Vec<u8> {
    resp.into_body()
        .collect()
        .await
        .expect("collect response body")
        .to_bytes()
        .to_vec()
}

/// Sends a `GET` request through `router` with optional cookie and extra headers.
pub async fn send_get(
    router: &Router,
    uri: &str,
    cookie: Option<&str>,
    extra_headers: &[(&str, &str)],
) -> Response<Body> {
    let mut builder = Request::builder().method("GET").uri(uri);
    if let Some(c) = cookie {
        builder = builder.header(header::COOKIE, c);
    }
    for (k, v) in extra_headers {
        builder = builder.header(*k, *v);
    }
    let req = builder.body(Body::empty()).expect("build GET request");
    router
        .clone()
        .oneshot(req)
        .await
        .expect("router oneshot GET")
}

/// Sends a `POST` request with a JSON payload through `router`.
pub async fn send_post_json(
    router: &Router,
    uri: &str,
    cookie: Option<&str>,
    payload: &Value,
    extra_headers: &[(&str, &str)],
) -> Response<Body> {
    let mut builder = Request::builder()
        .method("POST")
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(c) = cookie {
        builder = builder.header(header::COOKIE, c);
    }
    for (k, v) in extra_headers {
        builder = builder.header(*k, *v);
    }
    let body = serde_json::to_vec(payload).expect("serialize JSON payload");
    let req = builder
        .body(Body::from(body))
        .expect("build POST JSON request");
    router
        .clone()
        .oneshot(req)
        .await
        .expect("router oneshot POST JSON")
}

/// Sends a `POST` request with an `application/x-www-form-urlencoded` payload through `router`.
pub async fn send_post_form(
    router: &Router,
    uri: &str,
    cookie: Option<&str>,
    fields: &[(&str, &str)],
    extra_headers: &[(&str, &str)],
) -> Response<Body> {
    let encoded: String = fields
        .iter()
        .map(|(k, v)| format!("{}={}", urlencoding::encode(k), urlencoding::encode(v)))
        .collect::<Vec<_>>()
        .join("&");

    let mut builder = Request::builder()
        .method("POST")
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    if let Some(c) = cookie {
        builder = builder.header(header::COOKIE, c);
    }
    for (k, v) in extra_headers {
        builder = builder.header(*k, *v);
    }
    let req = builder
        .body(Body::from(encoded))
        .expect("build POST form request");
    router
        .clone()
        .oneshot(req)
        .await
        .expect("router oneshot POST form")
}

/// Logs in via `POST /login` and returns the authenticated `tsr_session=...` cookie string.
pub async fn login_as(router: &Router, email: &str, password: &str) -> String {
    let resp = send_post_json(
        router,
        "/login",
        None,
        &json!({ "email": email, "password": password }),
        &[("accept", "application/json")],
    )
    .await;
    assert_eq!(
        resp.status(),
        StatusCode::OK,
        "login_as({email}) failed with status {}",
        resp.status()
    );
    extract_session_cookie(&resp).expect("login_as must return tsr_session Set-Cookie")
}

/// Extracts a `TSR-XXXXXX` trace ID from plain HTML/text (`Ref: TSR-XXXXXX`).
pub fn extract_trace_id(text: &str) -> Option<String> {
    let idx = text.find("TSR-")?;
    let candidate = &text[idx..];
    let id: String = candidate
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    if id.len() >= 10 {
        Some(id)
    } else {
        None
    }
}

/// Fixture holding a seeded multi-user finance `.tsr` database with active PostgreSQL-style
/// RLS policies (`owner_id = :auth_uid`) on `invoices` and `payments`, plus a cached
/// `unpaid-invoices` UI DBlet.
pub struct SeededFinanceFixture {
    pub _dir: tempfile::TempDir,
    pub db_path: std::path::PathBuf,
    pub engine: Arc<PlaneAEngine>,
    pub user_a_id: String,
    pub user_b_id: String,
    pub user_a_claims: SessionClaims,
    pub user_b_claims: SessionClaims,
    pub admin_claims: SessionClaims,
}

impl SeededFinanceFixture {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().expect("create tempdir");
        let db_path = dir.path().join("finance.tsr");
        let engine = Arc::new(PlaneAEngine::open(&db_path).expect("open PlaneAEngine"));

        // Claim root Admin
        let setup_token = engine.rbac.generate_setup_token();
        let admin_user = engine
            .rbac
            .claim_admin(&setup_token, "admin@acme.test", "SuperSecretAdmin123!")
            .expect("claim root admin");

        // Apply finance schema & lock it
        engine
            .schema
            .apply_ddl(FINANCE_SCHEMA_DDL)
            .expect("apply FINANCE_SCHEMA_DDL");
        engine.schema.lock_schema().expect("lock schema");

        // Create Finance Manager role (allowed on vendors, invoices, payments — NO _ai_* access)
        engine
            .rbac
            .create_role(Role {
                id: "finance_mgr".to_string(),
                name: "Finance Manager".to_string(),
                allowed_tables: vec![
                    "vendors".to_string(),
                    "invoices".to_string(),
                    "payments".to_string(),
                ],
                can_write: true,
                can_compile_dblets: true,
                can_use_mcp: true,
            })
            .expect("create finance_mgr role");

        // Create a restricted role without write / MCP permissions
        engine
            .rbac
            .create_role(Role {
                id: "viewer".to_string(),
                name: "Read-Only Viewer".to_string(),
                allowed_tables: vec!["vendors".to_string()],
                can_write: false,
                can_compile_dblets: false,
                can_use_mcp: false,
            })
            .expect("create viewer role");

        // Create two non-admin Finance Managers: user_A and user_B
        let user_a = engine
            .rbac
            .create_user(
                "alice@acme.test",
                "AlicePass123!",
                "finance_mgr",
                HashMap::from([("dept_id".into(), json!("finance"))]),
                false,
            )
            .expect("create user_A");

        let user_b = engine
            .rbac
            .create_user(
                "bob@acme.test",
                "BobPass123!",
                "finance_mgr",
                HashMap::from([("dept_id".into(), json!("finance"))]),
                false,
            )
            .expect("create user_B");

        // Attach PostgreSQL-style RLS policies for SELECT, INSERT, UPDATE, DELETE on invoices
        for (op, suffix) in [
            (PolicyOp::Select, "sel"),
            (PolicyOp::Insert, "ins"),
            (PolicyOp::Update, "upd"),
            (PolicyOp::Delete, "del"),
        ] {
            engine
                .rbac
                .upsert_policy(RlsPolicy {
                    id: format!("pol_invoices_{suffix}"),
                    table_name: "invoices".to_string(),
                    role_id: "*".to_string(),
                    operation: op,
                    using_expr: "owner_id = :auth_uid".to_string(),
                    check_expr: Some("owner_id = :auth_uid".to_string()),
                    description: Some("Users may only access their own invoices.".to_string()),
                })
                .expect("upsert invoice RLS policy");
        }

        // Attach RLS policies on payments
        for (op, suffix) in [
            (PolicyOp::Select, "sel"),
            (PolicyOp::Insert, "ins"),
            (PolicyOp::Update, "upd"),
            (PolicyOp::Delete, "del"),
        ] {
            engine
                .rbac
                .upsert_policy(RlsPolicy {
                    id: format!("pol_payments_{suffix}"),
                    table_name: "payments".to_string(),
                    role_id: "*".to_string(),
                    operation: op,
                    using_expr: "owner_id = :auth_uid".to_string(),
                    check_expr: Some("owner_id = :auth_uid".to_string()),
                    description: Some("Users may only access their own payments.".to_string()),
                })
                .expect("upsert payment RLS policy");
        }

        let admin_c = SessionClaims {
            user_id: admin_user.id.clone(),
            email: admin_user.email.clone(),
            role_id: admin_user.role_id.clone(),
            is_admin: true,
            custom: HashMap::new(),
        };
        let user_a_c = SessionClaims {
            user_id: user_a.id.clone(),
            email: user_a.email.clone(),
            role_id: user_a.role_id.clone(),
            is_admin: false,
            custom: user_a.claims.clone(),
        };
        let user_b_c = SessionClaims {
            user_id: user_b.id.clone(),
            email: user_b.email.clone(),
            role_id: user_b.role_id.clone(),
            is_admin: false,
            custom: user_b.claims.clone(),
        };

        // Seed 3 vendors:
        // - v1: has invoices for BOTH user_A and user_B
        // - v2: has invoices ONLY for user_B (critical for LEFT JOIN preservation test!)
        // - v3: has invoices ONLY for user_A
        insert_row(
            &engine,
            &admin_c,
            "vendors",
            json!({"id": "v1", "name": "Acme Supplies", "email": "billing@acme.test", "region": "accra"}),
        );
        insert_row(
            &engine,
            &admin_c,
            "vendors",
            json!({"id": "v2", "name": "Beta Logistics", "email": "ap@beta.test", "region": "lagos"}),
        );
        insert_row(
            &engine,
            &admin_c,
            "vendors",
            json!({"id": "v3", "name": "Cobalt Cloud", "email": "ar@cobalt.test", "region": "nairobi"}),
        );

        // Seed invoices for user_A (total = 1500 + 2500 = 4000, count = 2)
        insert_row(
            &engine,
            &admin_c,
            "invoices",
            json!({
                "id": "inv-a1",
                "vendor_id": "v1",
                "owner_id": user_a.id,
                "amount": 1500.0,
                "status": "overdue",
                "due_date": "2026-01-15"
            }),
        );
        insert_row(
            &engine,
            &admin_c,
            "invoices",
            json!({
                "id": "inv-a2",
                "vendor_id": "v3",
                "owner_id": user_a.id,
                "amount": 2500.0,
                "status": "pending",
                "due_date": "2026-02-01"
            }),
        );

        // Seed invoices for user_B (total = 9000 + 3000 = 12000, count = 2)
        insert_row(
            &engine,
            &admin_c,
            "invoices",
            json!({
                "id": "inv-b1",
                "vendor_id": "v1",
                "owner_id": user_b.id,
                "amount": 9000.0,
                "status": "overdue",
                "due_date": "2026-01-20"
            }),
        );
        insert_row(
            &engine,
            &admin_c,
            "invoices",
            json!({
                "id": "inv-b2",
                "vendor_id": "v2",
                "owner_id": user_b.id,
                "amount": 3000.0,
                "status": "pending",
                "due_date": "2026-02-10"
            }),
        );

        // Pre-cache a Theme Contract v1 UI DBlet (`unpaid-invoices`)
        engine
            .save_dblet(&Dblet {
                id: "dblet-unpaid-invoices".to_string(),
                slug: "unpaid-invoices".to_string(),
                role_id: "finance_mgr".to_string(),
                prompt_text: "Show unpaid invoices".to_string(),
                bound_sql: "SELECT i.id, v.name AS vendor_name, i.amount, i.status FROM invoices i JOIN vendors v ON i.vendor_id = v.id WHERE i.status != 'paid' ORDER BY i.id".to_string(),
                html_template: r#"<section class="tsr-card">
  <h2>Unpaid Invoices</h2>
  <div class="tsr-kpi"><strong>{{ total_rows }}</strong><span>open</span></div>
  {% if rows %}
  <table>
    <thead><tr><th>ID</th><th>Vendor</th><th>Amount</th><th>Status</th></tr></thead>
    <tbody>
    {% for row in rows %}
      <tr>
        <td>{{ row.id }}</td>
        <td>{{ row.vendor_name }}</td>
        <td>{{ row.amount }}</td>
        <td><span class="tsr-badge" data-status="{{ row.status }}">{{ row.status }}</span></td>
      </tr>
    {% endfor %}
    </tbody>
  </table>
  {% else %}
  <div class="tsr-empty">No unpaid invoices.</div>
  {% endif %}
</section>"#.to_string(),
                output_format: DbletOutputFormat::Html,
                is_pinned: true,
                hit_count: 0,
                schema_version: 1,
            })
            .expect("save cached unpaid-invoices dblet");

        // Activate frontend
        let mut settings = engine.settings.get().expect("load settings");
        settings.frontend_active = true;
        engine.settings.save(&settings).expect("save settings");

        Self {
            _dir: dir,
            db_path,
            engine,
            user_a_id: user_a.id,
            user_b_id: user_b.id,
            user_a_claims: user_a_c,
            user_b_claims: user_b_c,
            admin_claims: admin_c,
        }
    }

    pub fn build_app(
        &self,
        config: ServerConfig,
        inference: Option<Arc<dyn InferenceProvider>>,
    ) -> (Arc<AppState>, Router) {
        let state = Arc::new(AppState::new(Arc::clone(&self.engine), config, inference));
        let router = build_router(Arc::clone(&state));
        (state, router)
    }
}
