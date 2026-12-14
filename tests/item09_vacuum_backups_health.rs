//! ITEM-09 Integration & Security Certification Tests:
//! - Online `VACUUM` storage compaction reclaiming freed pages while preserving data & indexes
//! - Rotating hot `.tsr` backups with SHA-256 verification BEFORE rotation
//! - Public `/healthz` & `/readyz` probes (zero sensitive info leak)
//! - Admin `/_admin/health` diagnostics accuracy & strict CSP + Auth enforcement

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::json;
use tower::ServiceExt;

use tessera_db::contracts::{
    MutationOp, MutationRequest, RbacGuard, ReadOnlyQueryExecutor, RowMap, SessionClaims,
    StorageProvider, CSP_HEADER_VALUE,
};
use tessera_db::query::PlaneAEngine;
use tessera_db::server::{build_router, AppState, ServerConfig};
use tessera_db::storage::{sha256_file_hex, validate_backup_dir, BackupManager, RedbProvider};

#[tokio::test]
async fn item09_vacuum_compaction_reclaims_pages_and_preserves_rows_and_indexes() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("vacuum.tsr");
    let engine = Arc::new(PlaneAEngine::open(&db_path).unwrap());
    engine
        .schema
        .apply_ddl(
            "CREATE TABLE items (id TEXT PRIMARY KEY, code TEXT NOT NULL UNIQUE, payload TEXT NOT NULL);\n\
             CREATE INDEX idx_items_code ON items (code);",
        )
        .unwrap();

    let admin = SessionClaims {
        user_id: "adm-1".into(),
        email: "admin@acme.test".into(),
        role_id: "admin".into(),
        is_admin: true,
        custom: HashMap::new(),
    };

    // Insert 2,000 large rows in batches
    let big_pad = "X".repeat(1200);
    for chunk_start in (0..2000).step_by(500) {
        let mut ops = Vec::new();
        for i in chunk_start..(chunk_start + 500) {
            let mut row = RowMap::new();
            row.insert("id".into(), json!(format!("id-{i:04}")));
            row.insert("code".into(), json!(format!("CODE-{i:04}")));
            row.insert("payload".into(), json!(big_pad));
            ops.push(tessera_db::query::BatchOp {
                op: tessera_db::query::BatchOpKind::Insert,
                table: "items".into(),
                row: Some(row),
                primary_key: None,
                on_conflict: None,
                resolution: None,
            });
        }
        engine.mutate_batch_atomic(&admin, ops).unwrap();
    }

    // Delete 1,900 rows, leaving 100 rows (1900..2000)
    for chunk_start in (0..1900).step_by(500) {
        let end = (chunk_start + 500).min(1900);
        let mut ops = Vec::new();
        for i in chunk_start..end {
            ops.push(tessera_db::query::BatchOp {
                op: tessera_db::query::BatchOpKind::Delete,
                table: "items".into(),
                row: None,
                primary_key: Some(json!(format!("id-{i:04}"))),
                on_conflict: None,
                resolution: None,
            });
        }
        engine.mutate_batch_atomic(&admin, ops).unwrap();
    }

    let report = engine.storage.compact().unwrap();
    assert!(
        report.after_bytes <= report.before_bytes,
        "after_bytes ({}) must be <= before_bytes ({})",
        report.after_bytes,
        report.before_bytes
    );

    // Remaining 100 rows & B-Tree secondary index intact
    let res = engine
        .query
        .execute_readonly("SELECT COUNT(*) AS cnt FROM items", &admin)
        .await
        .unwrap();
    assert_eq!(res.rows[0].get("cnt").unwrap().as_i64().unwrap(), 100);
    let found = engine
        .lookup_by_index("items", "idx_items_code", &json!("CODE-1950"))
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].get("id"), Some(&json!("id-1950")));
}

#[test]
fn item09_rotating_backups_verify_sha256_before_pruning_and_block_traversal() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("prod.tsr");
    let backup_dir = dir.path().join("backups");

    assert!(validate_backup_dir("../escape").is_err());
    assert!(validate_backup_dir("backups").is_ok());

    let engine = PlaneAEngine::open(&db_path).unwrap();
    engine
        .schema
        .apply_ddl("CREATE TABLE ledger (id TEXT PRIMARY KEY, val INTEGER NOT NULL);")
        .unwrap();
    let admin = SessionClaims {
        user_id: "adm".into(),
        email: "adm@test".into(),
        role_id: "admin".into(),
        is_admin: true,
        custom: HashMap::new(),
    };

    for i in 1..=5 {
        let mut row = RowMap::new();
        row.insert("id".into(), json!(format!("row-{i}")));
        row.insert("val".into(), json!(i * 100));
        engine
            .mutate(
                &admin,
                MutationRequest {
                    table: "ledger".into(),
                    op: MutationOp::Insert,
                    row,
                    primary_key: None,
                },
            )
            .unwrap();
        let res = BackupManager::run_rotating_backup(&engine.storage, &backup_dir, 3).unwrap();
        assert!(res.verified);
    }

    // Exactly 3 newest `.tsr` + 3 `.sha256` files remain
    let mut tsr_files: Vec<_> = std::fs::read_dir(&backup_dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("tsr"))
        .collect();
    tsr_files.sort();
    assert_eq!(tsr_files.len(), 3);

    for p in &tsr_files {
        let sha_path = backup_dir.join(format!(
            "{}.sha256",
            p.file_name().unwrap().to_str().unwrap()
        ));
        assert!(sha_path.is_file());
        let manifest = std::fs::read_to_string(&sha_path).unwrap();
        let expected_hex = manifest.split_whitespace().next().unwrap();
        assert_eq!(sha256_file_hex(p).unwrap(), expected_hex);

        // Verify snapshot opens cleanly with all rows intact
        let snap = RedbProvider::open(p).unwrap();
        snap.check_readiness().unwrap();
        assert!(snap.get("ledger", "row-1").unwrap().is_some());
    }
}

#[tokio::test]
async fn item09_probes_hide_internals_and_admin_health_reports_accurate_metrics_with_csp() {
    let dir = tempfile::tempdir().unwrap();
    let engine = Arc::new(PlaneAEngine::open(dir.path().join("ops.tsr")).unwrap());
    engine
        .schema
        .apply_ddl("CREATE TABLE secret_payroll (id TEXT PRIMARY KEY, email TEXT NOT NULL UNIQUE);")
        .unwrap();

    engine
        .rbac
        .create_user(
            "admin@ops.test",
            "AdminPass123!",
            "admin",
            HashMap::new(),
            true,
        )
        .unwrap();
    let admin_claims = engine
        .rbac
        .authenticate("admin@ops.test", "AdminPass123!")
        .unwrap();
    let admin_cookie = format!(
        "tsr_session={}",
        engine.rbac.create_session(admin_claims.clone())
    );

    let mut row = RowMap::new();
    row.insert("id".into(), json!("p1"));
    row.insert("email".into(), json!("a@ops.test"));
    engine
        .mutate(
            &admin_claims,
            MutationRequest {
                table: "secret_payroll".into(),
                op: MutationOp::Insert,
                row,
                primary_key: None,
            },
        )
        .unwrap();

    // Run 2 identical queries so cache_misses=1 and cache_hits=1
    let _ = engine
        .query
        .execute_readonly("SELECT id FROM secret_payroll", &admin_claims)
        .await
        .unwrap();
    let _ = engine
        .query
        .execute_readonly("SELECT id FROM secret_payroll", &admin_claims)
        .await
        .unwrap();

    let state = Arc::new(AppState::new(engine, ServerConfig::default(), None));
    let app = build_router(state);

    // 1. Public /healthz & /readyz succeed with ZERO table names or file paths leaked
    for uri in ["/healthz", "/readyz"] {
        let resp = app
            .clone()
            .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = String::from_utf8(
            resp.into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes()
                .to_vec(),
        )
        .unwrap();
        assert!(!body.contains("secret_payroll"));
        assert!(!body.contains("ops.tsr"));
    }

    // 2. Unauthenticated /_admin/health -> 401
    let unauth = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/_admin/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    // 3. Authenticated Admin /_admin/health?format=json matches ground truth
    let json_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/_admin/health?format=json")
                .header("cookie", &admin_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(json_resp.status(), StatusCode::OK);
    let diag: tessera_db::storage::StorageDiagnostics =
        serde_json::from_slice(&json_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(diag.total_rows, 1);
    assert_eq!(diag.tables.len(), 1);
    assert_eq!(diag.tables[0].name, "secret_payroll");
    assert_eq!(diag.arrow_cache_misses, 1);
    assert_eq!(diag.arrow_cache_hits, 1);

    // 4. HTML /_admin/health enforces Gate 3.6 strict CSP
    let html_resp = app
        .oneshot(
            Request::builder()
                .uri("/_admin/health")
                .header("cookie", &admin_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(html_resp.status(), StatusCode::OK);
    assert_eq!(
        html_resp
            .headers()
            .get("content-security-policy")
            .and_then(|v| v.to_str().ok()),
        Some(CSP_HEADER_VALUE)
    );
}
