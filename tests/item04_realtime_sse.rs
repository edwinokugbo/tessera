//! End-to-End Integration & Red-Team Verification Suite for `ITEM-04`:
//! - Native Plane A Realtime SSE (`GET /api/v1/realtime/{table}` & `GET /api/v1/realtime?tables=...`)
//! - Post-Commit Broadcast Guarantee (failed CHECK & rolled-back `/api/v1/batch` emit ZERO events)
//! - Typed Column Filters (`eq`, `neq`, `gt`, `gte`, `lt`, `lte`, `in`) & `?events=`
//! - `Last-Event-ID` Header & `?last_event_id=` Replay + `event: resync_required` on truncation
//! - Per-Subscriber Plane A RLS Visibility-Transition Safety (entering -> synthetic INSERT,
//!   exiting -> synthetic DELETE with ZERO cross-tenant field leakage!)
//! - Pre-Stream Auth & RBAC Guards (`401`, `403` on `_ai_*` & unauthorized tables, `429` cap)
//! - Multi-DB Per-`.tsr` Isolation (Rule 9)

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value as JsonValue};
use tempfile::tempdir;
use tokio::net::TcpListener;

use tessera_db::contracts::{
    MutationOp, MutationRequest, PolicyOp, RlsPolicy, Role, RowMap, SessionClaims,
};
use tessera_db::query::PlaneAEngine;
use tessera_db::server::api_v1::sha256_hex;
use tessera_db::server::{build_router, AppState, ServerConfig};
use tessera_db::settings::ApiKeyRecord;

// ============================================================================
// Lightweight Streaming SSE Test Reader (over real TCP HTTP/1.1)
// ============================================================================

#[derive(Debug, Clone)]
struct SseFrame {
    id: Option<String>,
    event: Option<String>,
    data: String,
}

struct LiveSseReader {
    resp: reqwest::Response,
    buf: String,
}

impl LiveSseReader {
    fn from_response(resp: reqwest::Response) -> Self {
        Self {
            resp,
            buf: String::new(),
        }
    }

    async fn next_event(&mut self, timeout_ms: u64) -> Option<SseFrame> {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(timeout_ms);
        loop {
            if let Some(frame) = self.try_pop_frame() {
                return Some(frame);
            }
            let now = tokio::time::Instant::now();
            if now >= deadline {
                return None;
            }
            let rem = deadline - now;
            match tokio::time::timeout(rem, self.resp.chunk()).await {
                Ok(Ok(Some(chunk))) => {
                    self.buf.push_str(&String::from_utf8_lossy(&chunk));
                }
                _ => return None,
            }
        }
    }

    fn try_pop_frame(&mut self) -> Option<SseFrame> {
        loop {
            // Normalize CRLF -> LF for delimiter matching
            if self.buf.contains("\r\n") {
                self.buf = self.buf.replace("\r\n", "\n");
            }
            let pos = self.buf.find("\n\n")?;
            let block: String = self.buf.drain(..pos + 2).collect();
            let mut id = None;
            let mut event = None;
            let mut data_lines = Vec::new();
            for line in block.lines() {
                if line.is_empty() || line.starts_with(':') {
                    continue;
                }
                if let Some(v) = line.strip_prefix("id:") {
                    id = Some(v.trim().to_string());
                } else if let Some(v) = line.strip_prefix("event:") {
                    event = Some(v.trim().to_string());
                } else if let Some(v) = line.strip_prefix("data:") {
                    data_lines.push(v.trim().to_string());
                }
            }
            if !data_lines.is_empty() {
                return Some(SseFrame {
                    id,
                    event,
                    data: data_lines.join("\n"),
                });
            }
            // Comment-only heartbeat frame -> continue waiting for real data frame
        }
    }
}

async fn spawn_http_server(state: Arc<AppState>) -> (String, tokio::task::JoinHandle<()>) {
    let router = build_router(state);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (format!("http://{addr}"), handle)
}

fn create_api_key(
    engine: &PlaneAEngine,
    id: &str,
    raw_secret: &str,
    role_id: &str,
    scopes: Vec<&str>,
    claims: HashMap<String, JsonValue>,
) {
    engine
        .settings
        .upsert_api_key(ApiKeyRecord {
            id: id.into(),
            name: id.into(),
            key_prefix: raw_secret.chars().take(8).collect(),
            key_hash: sha256_hex(raw_secret),
            role_id: role_id.into(),
            scopes: scopes.into_iter().map(String::from).collect(),
            claims,
            allowed_ips: vec![],
            rate_limit_rpm: 1_000,
            active: true,
            created_at: chrono::Utc::now().to_rfc3339(),
        })
        .unwrap();
}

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
// Test 1: Live SSE Stream (INSERT/UPDATE/DELETE) + Column Filters + Rollback Silence
// ============================================================================

#[tokio::test]
async fn item04_live_sse_stream_insert_update_delete_filters_and_rollback_silence() {
    let dir = tempdir().unwrap();
    let engine = Arc::new(PlaneAEngine::open(dir.path().join("rt_live.tsr")).unwrap());
    let tok = engine.rbac.generate_setup_token();
    engine
        .rbac
        .claim_admin(&tok, "admin@acme.test", "AdminPass123!")
        .unwrap();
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

    create_api_key(
        &engine,
        "k-rt",
        "tsr_live_realtime_key_1",
        "admin",
        vec!["realtime:read", "data:write"],
        HashMap::new(),
    );

    let state = Arc::new(AppState::new(
        Arc::clone(&engine),
        ServerConfig::default(),
        None,
    ));
    let (base_url, handle) = spawn_http_server(Arc::clone(&state)).await;
    let client = reqwest::Client::new();

    // Open Subscriber 1 (all events on invoices) & Subscriber 2 (filtered: status=paid & amount>=500)
    let resp_all = client
        .get(format!("{base_url}/api/v1/realtime/invoices"))
        .header("Authorization", "Bearer tsr_live_realtime_key_1")
        .send()
        .await
        .unwrap();
    assert_eq!(resp_all.status(), reqwest::StatusCode::OK);
    assert!(resp_all
        .headers()
        .get("content-type")
        .unwrap()
        .to_str()
        .unwrap()
        .contains("text/event-stream"));
    let mut sub_all = LiveSseReader::from_response(resp_all);

    let resp_flt = client
        .get(format!(
            "{base_url}/api/v1/realtime/invoices?filter=status=eq.paid&amount=gte.500"
        ))
        .header("Authorization", "Bearer tsr_live_realtime_key_1")
        .send()
        .await
        .unwrap();
    assert_eq!(resp_flt.status(), reqwest::StatusCode::OK);
    let mut sub_flt = LiveSseReader::from_response(resp_flt);

    // Ensure both subscriptions are registered on the hub
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(engine.realtime.active_subscriber_count(), 2);

    // 1. Valid INSERT (draft, 100) -> Sub 1 receives INSERT; Sub 2 ignores
    engine
        .mutate(
            &admin_claims(),
            MutationRequest {
                table: "invoices".into(),
                op: MutationOp::Insert,
                row: row_map(&[
                    ("id", json!("inv-1")),
                    ("status", json!("draft")),
                    ("amount", json!(100)),
                ]),
                primary_key: None,
            },
        )
        .unwrap();

    let ev1 = sub_all.next_event(2_000).await.expect("expected INSERT");
    assert_eq!(ev1.id.as_deref(), Some("1"));
    assert_eq!(ev1.event.as_deref(), Some("INSERT"));
    let p1: JsonValue = serde_json::from_str(&ev1.data).unwrap();
    assert_eq!(p1["seq"], json!(1));
    assert_eq!(p1["table"], json!("invoices"));
    assert_eq!(p1["op"], json!("INSERT"));
    assert_eq!(p1["primary_key"], json!("inv-1"));
    assert_eq!(p1["record"]["amount"], json!(100));
    assert!(p1["old_record"].is_null());

    // 2. Failed CHECK mutation MUST emit ZERO events!
    assert!(engine
        .mutate(
            &admin_claims(),
            MutationRequest {
                table: "invoices".into(),
                op: MutationOp::Insert,
                row: row_map(&[
                    ("id", json!("inv-bad")),
                    ("status", json!("paid")),
                    ("amount", json!(-50)),
                ]),
                primary_key: None,
            },
        )
        .is_err());

    // 3. Rolled-back /api/v1/batch MUST emit ZERO events (even for step 0 that passed before step 1 failed)!
    let batch_resp = client
        .post(format!("{base_url}/api/v1/batch"))
        .header("Authorization", "Bearer tsr_live_realtime_key_1")
        .json(&json!({
            "operations": [
                { "op": "insert", "table": "invoices", "row": { "id": "inv-ghost", "status": "paid", "amount": 900 } },
                { "op": "insert", "table": "invoices", "row": { "id": "inv-boom", "status": "paid", "amount": -10 } }
            ]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(
        batch_resp.status(),
        reqwest::StatusCode::UNPROCESSABLE_ENTITY
    );
    let batch_body: JsonValue = batch_resp.json().await.unwrap();
    assert_eq!(batch_body["step_index"], json!(1));
    assert!(engine
        .storage
        .get_json::<RowMap>("invoices", "inv-ghost")
        .unwrap()
        .is_none());

    // 4. Valid UPDATE via HTTP PATCH -> transitions inv-1 to paid & 750 -> BOTH Sub 1 and Sub 2 receive UPDATE!
    let patch_resp = client
        .patch(format!("{base_url}/api/v1/data/invoices/inv-1"))
        .header("Authorization", "Bearer tsr_live_realtime_key_1")
        .json(&json!({ "status": "paid", "amount": 750 }))
        .send()
        .await
        .unwrap();
    assert_eq!(patch_resp.status(), reqwest::StatusCode::OK);

    // Seq MUST be 2 (proving failed CHECK & rolled-back batch emitted zero events!)
    let ev2 = sub_all.next_event(2_000).await.expect("expected UPDATE");
    assert_eq!(ev2.id.as_deref(), Some("2"));
    assert_eq!(ev2.event.as_deref(), Some("UPDATE"));
    let p2: JsonValue = serde_json::from_str(&ev2.data).unwrap();
    assert_eq!(p2["old_record"]["amount"], json!(100));
    assert_eq!(p2["record"]["amount"], json!(750));
    assert_eq!(p2["record"]["status"], json!("paid"));

    // Filtered subscriber's VERY FIRST event MUST be seq=2 (inv-1 draft was filtered out!)
    let flt_ev = sub_flt
        .next_event(2_000)
        .await
        .expect("filtered subscriber must receive paid/750 UPDATE");
    assert_eq!(flt_ev.id.as_deref(), Some("2"));
    assert_eq!(flt_ev.event.as_deref(), Some("UPDATE"));

    // 5. Valid DELETE -> Sub 1 receives DELETE with old_record and record=null
    engine
        .mutate(
            &admin_claims(),
            MutationRequest {
                table: "invoices".into(),
                op: MutationOp::Delete,
                row: RowMap::new(),
                primary_key: Some(json!("inv-1")),
            },
        )
        .unwrap();

    let ev3 = sub_all.next_event(2_000).await.expect("expected DELETE");
    assert_eq!(ev3.id.as_deref(), Some("3"));
    assert_eq!(ev3.event.as_deref(), Some("DELETE"));
    let p3: JsonValue = serde_json::from_str(&ev3.data).unwrap();
    assert!(p3["record"].is_null());
    assert_eq!(p3["old_record"]["id"], json!("inv-1"));

    handle.abort();
}

// ============================================================================
// Test 2: Last-Event-ID Replay (Header & Query Param) + Truncated Resync Hint
// ============================================================================

#[tokio::test]
async fn item04_last_event_id_reconnect_replay_and_lagged_resync() {
    let dir = tempdir().unwrap();
    let engine = Arc::new(PlaneAEngine::open(dir.path().join("rt_replay.tsr")).unwrap());
    let tok = engine.rbac.generate_setup_token();
    engine
        .rbac
        .claim_admin(&tok, "admin@acme.test", "AdminPass123!")
        .unwrap();
    engine
        .schema
        .apply_ddl("CREATE TABLE events (id TEXT PRIMARY KEY, seq_num INTEGER NOT NULL);")
        .unwrap();
    create_api_key(
        &engine,
        "k-rep",
        "tsr_replay_key_1",
        "admin",
        vec!["realtime:read"],
        HashMap::new(),
    );

    let state = Arc::new(AppState::new(
        Arc::clone(&engine),
        ServerConfig::default(),
        None,
    ));
    let (base_url, handle) = spawn_http_server(Arc::clone(&state)).await;
    let client = reqwest::Client::new();

    // Insert 4 rows while disconnected (seq 1..=4)
    for i in 1..=4 {
        engine
            .mutate(
                &admin_claims(),
                MutationRequest {
                    table: "events".into(),
                    op: MutationOp::Insert,
                    row: row_map(&[("id", json!(format!("e-{i}"))), ("seq_num", json!(i))]),
                    primary_key: None,
                },
            )
            .unwrap();
    }

    // 1. Reconnect with HTTP `Last-Event-ID: 1` -> replays 2, 3, 4 in exact order
    let resp = client
        .get(format!("{base_url}/api/v1/realtime/events"))
        .header("Authorization", "Bearer tsr_replay_key_1")
        .header("Last-Event-ID", "1")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::OK);
    let mut reader = LiveSseReader::from_response(resp);

    for expected in 2..=4 {
        let f = reader
            .next_event(2_000)
            .await
            .expect("expected replayed event");
        assert_eq!(f.id.as_deref(), Some(expected.to_string().as_str()));
        let p: JsonValue = serde_json::from_str(&f.data).unwrap();
        assert_eq!(p["primary_key"], json!(format!("e-{expected}")));
    }

    // Also verify seamless live delivery right after replay (seq 5)
    engine
        .mutate(
            &admin_claims(),
            MutationRequest {
                table: "events".into(),
                op: MutationOp::Insert,
                row: row_map(&[("id", json!("e-5")), ("seq_num", json!(5))]),
                primary_key: None,
            },
        )
        .unwrap();
    let f5 = reader.next_event(2_000).await.expect("expected live e-5");
    assert_eq!(f5.id.as_deref(), Some("5"));
    drop(reader);

    // 2. Reconnect with `?last_event_id=3` -> replays 4, 5
    let resp_q = client
        .get(format!("{base_url}/api/v1/realtime/events?last_event_id=3"))
        .header("Authorization", "Bearer tsr_replay_key_1")
        .send()
        .await
        .unwrap();
    let mut reader_q = LiveSseReader::from_response(resp_q);
    assert_eq!(
        reader_q.next_event(2_000).await.unwrap().id.as_deref(),
        Some("4")
    );
    assert_eq!(
        reader_q.next_event(2_000).await.unwrap().id.as_deref(),
        Some("5")
    );
    drop(reader_q);

    // 3. Overflow the 512-event replay ring buffer -> Last-Event-ID=1 emits `event: resync_required`
    let mut bulk_rows = Vec::with_capacity(520);
    for i in 6..=525 {
        bulk_rows.push(row_map(&[
            ("id", json!(format!("e-{i}"))),
            ("seq_num", json!(i)),
        ]));
    }
    engine
        .upsert_rows_atomic(
            &admin_claims(),
            "events",
            bulk_rows,
            &[],
            tessera_db::query::ConflictResolution::Error,
        )
        .unwrap();

    let resp_trunc = client
        .get(format!("{base_url}/api/v1/realtime/events"))
        .header("Authorization", "Bearer tsr_replay_key_1")
        .header("Last-Event-ID", "1")
        .send()
        .await
        .unwrap();
    let mut reader_trunc = LiveSseReader::from_response(resp_trunc);
    let resync = reader_trunc
        .next_event(2_000)
        .await
        .expect("expected resync_required event");
    assert_eq!(resync.event.as_deref(), Some("resync_required"));
    let resync_json: JsonValue = serde_json::from_str(&resync.data).unwrap();
    assert_eq!(resync_json["reason"], json!("replay_truncated"));

    handle.abort();
}

// ============================================================================
// Test 3: Red-Team RLS Visibility Transitions + Auth Guards + Subscriber Cap
// ============================================================================

#[tokio::test]
async fn item04_redteam_rls_visibility_transitions_auth_and_subscriber_cap() {
    let dir = tempdir().unwrap();
    let engine = Arc::new(PlaneAEngine::open(dir.path().join("rt_rls_redteam.tsr")).unwrap());
    let tok = engine.rbac.generate_setup_token();
    engine
        .rbac
        .claim_admin(&tok, "admin@acme.test", "AdminPass123!")
        .unwrap();
    engine
        .schema
        .apply_ddl(
            "CREATE TABLE vendors (id TEXT PRIMARY KEY, name TEXT NOT NULL);
             CREATE TABLE invoices (
                 id TEXT PRIMARY KEY,
                 owner_id TEXT NOT NULL,
                 secret_note TEXT NOT NULL,
                 amount INTEGER NOT NULL
             );",
        )
        .unwrap();

    // Roles: `rep` can read/write invoices (subject to RLS); `vendor_only` cannot touch invoices
    engine
        .rbac
        .create_role(Role {
            id: "rep".into(),
            name: "Sales Rep".into(),
            allowed_tables: vec!["invoices".into()],
            can_write: true,
            can_compile_dblets: false,
            can_use_mcp: false,
        })
        .unwrap();
    engine
        .rbac
        .create_role(Role {
            id: "vendor_only".into(),
            name: "Vendor Only".into(),
            allowed_tables: vec!["vendors".into()],
            can_write: false,
            can_compile_dblets: false,
            can_use_mcp: false,
        })
        .unwrap();

    // RLS: reps see ONLY rows where owner_id = :auth_tenant
    engine
        .rbac
        .upsert_policy(RlsPolicy {
            id: "pol-inv-sel".into(),
            table_name: "invoices".into(),
            role_id: "rep".into(),
            operation: PolicyOp::Select,
            using_expr: "owner_id = :auth_tenant".into(),
            check_expr: None,
            description: None,
        })
        .unwrap();

    // User A (authenticates via session cookie!)
    let mut claims_a_map = HashMap::new();
    claims_a_map.insert("tenant".into(), json!("tenant_a"));
    engine
        .rbac
        .create_user("user_a@acme.test", "PassA123!", "rep", claims_a_map, false)
        .unwrap();

    // User B (authenticates via Bearer API key with `data:read` scope!)
    let mut claims_b_map = HashMap::new();
    claims_b_map.insert("tenant".into(), json!("tenant_b"));
    create_api_key(
        &engine,
        "key-user-b",
        "tsr_tenant_b_key",
        "rep",
        vec!["data:read"],
        claims_b_map,
    );

    // Restricted keys for red-team pre-stream checks
    create_api_key(
        &engine,
        "key-vendor-only",
        "tsr_vendor_only_key",
        "vendor_only",
        vec!["realtime:read"],
        HashMap::new(),
    );
    create_api_key(
        &engine,
        "key-bad-scope",
        "tsr_bad_scope_key",
        "admin",
        vec!["dblets:read"],
        HashMap::new(),
    );
    create_api_key(
        &engine,
        "key-admin",
        "tsr_admin_rt_key",
        "admin",
        vec!["realtime:read"],
        HashMap::new(),
    );

    let state = Arc::new(AppState::new(
        Arc::clone(&engine),
        ServerConfig::default(),
        None,
    ));
    let (base_url, handle) = spawn_http_server(Arc::clone(&state)).await;
    let client = reqwest::Client::new();

    // --- Pre-stream security guards ---
    // 1. Unauthenticated -> 401
    let r_unauth = client
        .get(format!("{base_url}/api/v1/realtime/invoices"))
        .send()
        .await
        .unwrap();
    assert_eq!(r_unauth.status(), reqwest::StatusCode::UNAUTHORIZED);

    // 2. Wrong scope -> 403
    let r_scope = client
        .get(format!("{base_url}/api/v1/realtime/invoices"))
        .header("Authorization", "Bearer tsr_bad_scope_key")
        .send()
        .await
        .unwrap();
    assert_eq!(r_scope.status(), reqwest::StatusCode::FORBIDDEN);

    // 3. System table `_ai_users` rejected with 403 BEFORE opening SSE stream (even for admin!)
    let r_sys = client
        .get(format!("{base_url}/api/v1/realtime/_ai_users"))
        .header("Authorization", "Bearer tsr_admin_rt_key")
        .send()
        .await
        .unwrap();
    assert_eq!(r_sys.status(), reqwest::StatusCode::FORBIDDEN);

    // 4. Unauthorized user table rejected with 403 BEFORE opening SSE stream
    let r_unauth_tbl = client
        .get(format!("{base_url}/api/v1/realtime/invoices"))
        .header("Authorization", "Bearer tsr_vendor_only_key")
        .send()
        .await
        .unwrap();
    assert_eq!(r_unauth_tbl.status(), reqwest::StatusCode::FORBIDDEN);

    // 5. Invalid filter column rejected with 400 BEFORE opening SSE stream
    let r_bad_flt = client
        .get(format!(
            "{base_url}/api/v1/realtime/invoices?nonexistent=eq.1"
        ))
        .header("Authorization", "Bearer tsr_admin_rt_key")
        .send()
        .await
        .unwrap();
    assert_eq!(r_bad_flt.status(), reqwest::StatusCode::BAD_REQUEST);

    // --- Live Cross-Tenant RLS Isolation & Ownership-Transfer Visibility Transitions ---
    // Log User A in via `/login` to obtain real `tsr_session` cookie
    let login_client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let login_resp = login_client
        .post(format!("{base_url}/login"))
        .form(&[("email", "user_a@acme.test"), ("password", "PassA123!")])
        .send()
        .await
        .unwrap();
    let set_cookie = login_resp
        .headers()
        .get("set-cookie")
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();

    // Cap concurrent subscribers at 2 so we also verify 429 cap while User A & User B are connected!
    engine.realtime.set_max_subscribers(2);

    let resp_a = client
        .get(format!("{base_url}/api/v1/realtime/invoices"))
        .header("Cookie", &set_cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(resp_a.status(), reqwest::StatusCode::OK);
    let mut sub_a = LiveSseReader::from_response(resp_a);

    let resp_b = client
        .get(format!("{base_url}/api/v1/realtime/invoices"))
        .header("Authorization", "Bearer tsr_tenant_b_key")
        .send()
        .await
        .unwrap();
    assert_eq!(resp_b.status(), reqwest::StatusCode::OK);
    let mut sub_b = LiveSseReader::from_response(resp_b);

    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(engine.realtime.active_subscriber_count(), 2);

    // 3rd subscriber MUST hit 429 Too Many Requests
    let r_cap = client
        .get(format!("{base_url}/api/v1/realtime/invoices"))
        .header("Authorization", "Bearer tsr_admin_rt_key")
        .send()
        .await
        .unwrap();
    assert_eq!(r_cap.status(), reqwest::StatusCode::TOO_MANY_REQUESTS);

    // Insert Tenant B private row -> User B receives INSERT, User A MUST NOT!
    engine
        .mutate(
            &admin_claims(),
            MutationRequest {
                table: "invoices".into(),
                op: MutationOp::Insert,
                row: row_map(&[
                    ("id", json!("inv-b-only")),
                    ("owner_id", json!("tenant_b")),
                    ("secret_note", json!("TOP_SECRET_B")),
                    ("amount", json!(500)),
                ]),
                primary_key: None,
            },
        )
        .unwrap();

    // Insert Tenant A row right after
    engine
        .mutate(
            &admin_claims(),
            MutationRequest {
                table: "invoices".into(),
                op: MutationOp::Insert,
                row: row_map(&[
                    ("id", json!("inv-transfer")),
                    ("owner_id", json!("tenant_a")),
                    ("secret_note", json!("ALPHA_ORIG_SECRET")),
                    ("amount", json!(250)),
                ]),
                primary_key: None,
            },
        )
        .unwrap();

    // User A's VERY FIRST event MUST be `inv-transfer` (proving `inv-b-only` was dropped silently!)
    let a_first = sub_a.next_event(2_000).await.expect("User A inv-transfer");
    let a_first_json: JsonValue = serde_json::from_str(&a_first.data).unwrap();
    assert_eq!(a_first_json["primary_key"], json!("inv-transfer"));
    assert_eq!(a_first_json["op"], json!("INSERT"));

    // User B's VERY FIRST event MUST be `inv-b-only`
    let b_first = sub_b.next_event(2_000).await.expect("User B inv-b-only");
    let b_first_json: JsonValue = serde_json::from_str(&b_first.data).unwrap();
    assert_eq!(b_first_json["primary_key"], json!("inv-b-only"));
    assert_eq!(b_first_json["op"], json!("INSERT"));

    // Ownership Transfer UPDATE: `inv-transfer` moves from `tenant_a` -> `tenant_b` with new private fields!
    engine
        .mutate(
            &admin_claims(),
            MutationRequest {
                table: "invoices".into(),
                op: MutationOp::Update,
                row: row_map(&[
                    ("owner_id", json!("tenant_b")),
                    ("secret_note", json!("BETA_PRIVATE_AFTER_TRANSFER")),
                    ("amount", json!(9999)),
                ]),
                primary_key: Some(json!("inv-transfer")),
            },
        )
        .unwrap();

    // User A (visibility EXIT) receives synthetic DELETE with record=null (ZERO Beta private fields!)
    let a_exit = sub_a
        .next_event(2_000)
        .await
        .expect("User A synthetic DELETE");
    assert_eq!(a_exit.event.as_deref(), Some("DELETE"));
    let a_exit_json: JsonValue = serde_json::from_str(&a_exit.data).unwrap();
    assert_eq!(a_exit_json["op"], json!("DELETE"));
    assert!(a_exit_json["record"].is_null());
    assert_eq!(
        a_exit_json["old_record"]["secret_note"],
        json!("ALPHA_ORIG_SECRET")
    );
    assert!(!a_exit.data.contains("BETA_PRIVATE_AFTER_TRANSFER"));
    assert!(!a_exit.data.contains("9999"));

    // User B (visibility ENTRY) receives synthetic INSERT with old_record=null (ZERO Alpha old fields!)
    let b_enter = sub_b
        .next_event(2_000)
        .await
        .expect("User B synthetic INSERT");
    assert_eq!(b_enter.event.as_deref(), Some("INSERT"));
    let b_enter_json: JsonValue = serde_json::from_str(&b_enter.data).unwrap();
    assert_eq!(b_enter_json["op"], json!("INSERT"));
    assert!(b_enter_json["old_record"].is_null());
    assert_eq!(
        b_enter_json["record"]["secret_note"],
        json!("BETA_PRIVATE_AFTER_TRANSFER")
    );
    assert!(!b_enter.data.contains("ALPHA_ORIG_SECRET"));

    handle.abort();
}

// ============================================================================
// Test 4: Multi-DB Isolation (Rule 9) + Multi-Table SSE Subscription
// ============================================================================

#[tokio::test]
async fn item04_multi_db_isolation_and_multi_table_stream() {
    let dir = tempdir().unwrap();
    let alpha_path = dir.path().join("alpha.tsr");
    let beta_path = dir.path().join("beta.tsr");

    // Initialize alpha.tsr (primary)
    let alpha = Arc::new(PlaneAEngine::open(&alpha_path).unwrap());
    let tok_a = alpha.rbac.generate_setup_token();
    alpha
        .rbac
        .claim_admin(&tok_a, "admin@alpha.test", "AdminPass123!")
        .unwrap();
    alpha
        .schema
        .apply_ddl(
            "CREATE TABLE vendors (id TEXT PRIMARY KEY, name TEXT NOT NULL);
             CREATE TABLE invoices (id TEXT PRIMARY KEY, amount INTEGER NOT NULL);",
        )
        .unwrap();
    create_api_key(
        &alpha,
        "k-alpha",
        "tsr_alpha_key",
        "admin",
        vec!["realtime:read"],
        HashMap::new(),
    );

    // Initialize sibling beta.tsr (Rule 9 isolated)
    {
        let beta_init = PlaneAEngine::open(&beta_path).unwrap();
        let tok_b = beta_init.rbac.generate_setup_token();
        beta_init
            .rbac
            .claim_admin(&tok_b, "admin@beta.test", "AdminPass123!")
            .unwrap();
        beta_init
            .schema
            .apply_ddl("CREATE TABLE invoices (id TEXT PRIMARY KEY, amount INTEGER NOT NULL);")
            .unwrap();
        create_api_key(
            &beta_init,
            "k-beta",
            "tsr_beta_key",
            "admin",
            vec!["realtime:read"],
            HashMap::new(),
        );
    }

    let state = Arc::new(AppState::new(
        Arc::clone(&alpha),
        ServerConfig::default(),
        None,
    ));
    let (_, beta_engine, _) = state.db_registry.resolve(Some("beta")).unwrap();
    let (base_url, handle) = spawn_http_server(Arc::clone(&state)).await;
    let client = reqwest::Client::new();

    // Multi-table stream on alpha (`vendors,invoices`) + single-table stream on sibling `beta`
    let resp_alpha = client
        .get(format!(
            "{base_url}/api/v1/realtime?tables=vendors,invoices"
        ))
        .header("Authorization", "Bearer tsr_alpha_key")
        .send()
        .await
        .unwrap();
    assert_eq!(resp_alpha.status(), reqwest::StatusCode::OK);
    let mut sub_alpha = LiveSseReader::from_response(resp_alpha);

    let resp_beta = client
        .get(format!("{base_url}/api/v1/realtime/invoices?db=beta"))
        .header("Authorization", "Bearer tsr_beta_key")
        .send()
        .await
        .unwrap();
    assert_eq!(resp_beta.status(), reqwest::StatusCode::OK);
    let mut sub_beta = LiveSseReader::from_response(resp_beta);

    tokio::time::sleep(Duration::from_millis(50)).await;

    // 1. Mutate `beta` -> ONLY `sub_beta` receives it; `sub_alpha` stays silent
    beta_engine
        .mutate(
            &admin_claims(),
            MutationRequest {
                table: "invoices".into(),
                op: MutationOp::Insert,
                row: row_map(&[("id", json!("beta-inv-1")), ("amount", json!(42))]),
                primary_key: None,
            },
        )
        .unwrap();

    let b_ev = sub_beta.next_event(2_000).await.expect("beta event");
    let b_json: JsonValue = serde_json::from_str(&b_ev.data).unwrap();
    assert_eq!(b_json["primary_key"], json!("beta-inv-1"));

    // 2. Mutate BOTH `vendors` and `invoices` in `alpha` -> `sub_alpha` receives both in order
    alpha
        .mutate(
            &admin_claims(),
            MutationRequest {
                table: "vendors".into(),
                op: MutationOp::Insert,
                row: row_map(&[("id", json!("v-1")), ("name", json!("Acme"))]),
                primary_key: None,
            },
        )
        .unwrap();
    alpha
        .mutate(
            &admin_claims(),
            MutationRequest {
                table: "invoices".into(),
                op: MutationOp::Insert,
                row: row_map(&[("id", json!("alpha-inv-1")), ("amount", json!(100))]),
                primary_key: None,
            },
        )
        .unwrap();

    let a_ev1 = sub_alpha.next_event(2_000).await.expect("alpha vendor");
    let a_json1: JsonValue = serde_json::from_str(&a_ev1.data).unwrap();
    assert_eq!(a_json1["table"], json!("vendors"));
    assert_eq!(a_json1["primary_key"], json!("v-1"));

    let a_ev2 = sub_alpha.next_event(2_000).await.expect("alpha invoice");
    let a_json2: JsonValue = serde_json::from_str(&a_ev2.data).unwrap();
    assert_eq!(a_json2["table"], json!("invoices"));
    assert_eq!(a_json2["primary_key"], json!("alpha-inv-1"));

    // Confirm `sub_beta` received zero alpha events
    assert!(sub_beta.next_event(150).await.is_none());

    handle.abort();
}

#[tokio::test]
async fn realtime_sse_token_eventsource_flow_and_rejection() {
    let dir = tempdir().unwrap();
    let engine = Arc::new(PlaneAEngine::open(dir.path().join("sse_token.tsr")).unwrap());
    engine
        .schema
        .apply_ddl("CREATE TABLE invoices (id TEXT PRIMARY KEY, amount INT NOT NULL);")
        .unwrap();
    engine
        .rbac
        .create_role(Role {
            id: "viewer".into(),
            name: "Viewer".into(),
            allowed_tables: vec!["invoices".into()],
            can_write: false,
            can_compile_dblets: false,
            can_use_mcp: false,
        })
        .unwrap();
    create_api_key(
        &engine,
        "k-sse",
        "tsr_live_sse_token_test",
        "viewer",
        vec!["realtime:read"],
        HashMap::new(),
    );

    let state = Arc::new(AppState::new(
        Arc::clone(&engine),
        ServerConfig::default(),
        None,
    ));
    let (base, handle) = spawn_http_server(state).await;
    let client = reqwest::Client::new();

    // 1. Exchange Bearer API key for short-lived ?sse_token=
    let tok_resp = client
        .post(format!("{base}/api/v1/realtime/token"))
        .header("authorization", "Bearer tsr_live_sse_token_test")
        .send()
        .await
        .unwrap();
    assert_eq!(tok_resp.status(), reqwest::StatusCode::OK);
    let tok_json: JsonValue = tok_resp.json().await.unwrap();
    let sse_token = tok_json["sse_token"].as_str().unwrap().to_string();
    assert!(sse_token.starts_with("tsr_sse_"));
    assert_eq!(tok_json["expires_in"], json!(60));

    // 2. Tampered sse_token is rejected with 401
    let bad_resp = client
        .get(format!(
            "{base}/api/v1/realtime/invoices?sse_token={sse_token}tamper"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(bad_resp.status(), reqwest::StatusCode::UNAUTHORIZED);

    // 3. Valid ?sse_token= opens live SSE stream without Authorization header
    let sse_resp = client
        .get(format!(
            "{base}/api/v1/realtime/invoices?sse_token={sse_token}"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(sse_resp.status(), reqwest::StatusCode::OK);
    let mut reader = LiveSseReader::from_response(sse_resp);

    // Trigger a live mutation
    engine
        .mutate(
            &admin_claims(),
            MutationRequest {
                table: "invoices".into(),
                op: MutationOp::Insert,
                row: row_map(&[("id", json!("inv-sse-1")), ("amount", json!(42))]),
                primary_key: None,
            },
        )
        .unwrap();

    let ev = reader
        .next_event(2_000)
        .await
        .expect("expected live SSE event via ?sse_token=");
    let ev_json: JsonValue = serde_json::from_str(&ev.data).unwrap();
    assert_eq!(ev_json["table"], json!("invoices"));
    assert_eq!(ev_json["primary_key"], json!("inv-sse-1"));

    handle.abort();
}
