//! End-to-End Integration & Red-Team Verification Suite for `ITEM-06`:
//! - Safe Schema Evolution (`ALTER TABLE` ADD/DROP/RENAME COLUMN, RENAME TABLE, ALTER COLUMN,
//!   ADD CONSTRAINT CHECK/UNIQUE/FK with atomic rollback on bad existing rows, `DROP TABLE` FK guard)
//! - RLS-Enforced Virtual SQL Views (`CREATE [OR REPLACE] VIEW`, `DROP VIEW`, `security_invoker = true`
//!   in `QueryEngine` & `pgwire`, `information_schema.views` & `pg_catalog.pg_class`, `export_full_sql`,
//!   and `_ai_*` system-table rejection)
//! - Dry-Run Schema Diff Preview, Idempotent Checksum Migration Ledger (`_ai_meta["migrations"]`),
//!   Checksum Drift Rejection, Schema Lock Governance (`SCHEMA_LOCKED`), and Admin `/_admin/migrations` CSP UI

mod common;

use std::collections::HashMap;
use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{json, Value as JsonValue};
use tempfile::tempdir;

use tessera_db::contracts::{
    MutationOp, MutationRequest, PolicyOp, ReadOnlyQueryExecutor, RlsPolicy, Role, RowMap,
    SessionClaims, CSP_HEADER_VALUE,
};
use tessera_db::io::IoEngine;
use tessera_db::query::{execute_pg_select, PlaneAEngine};
use tessera_db::server::{build_router, AppState, ServerConfig};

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
// Test 1: Full ALTER TABLE & DROP TABLE ACID Evolution Suite
// ============================================================================

#[test]
fn item06_alter_table_add_drop_rename_alter_column_constraints_and_drop_table() {
    let dir = tempdir().unwrap();
    let engine = PlaneAEngine::open(dir.path().join("mig_alter.tsr")).unwrap();

    engine
        .schema
        .apply_ddl(
            "CREATE TABLE vendors (id TEXT PRIMARY KEY, name TEXT NOT NULL);
             CREATE TABLE invoices (
                 id TEXT PRIMARY KEY,
                 vendor_id TEXT NOT NULL REFERENCES vendors(id),
                 owner_id TEXT NOT NULL,
                 code TEXT NOT NULL,
                 amount INTEGER NOT NULL,
                 note TEXT
             );
             CREATE TABLE scratch (id TEXT PRIMARY KEY, label TEXT NOT NULL);
             CREATE INDEX idx_invoices_note ON invoices (note);
             CREATE INDEX idx_scratch_label ON scratch (label);",
        )
        .unwrap();

    // Register RLS policy referencing `owner_id` so we verify DROP COLUMN blocks RLS-referenced cols!
    engine
        .rbac
        .upsert_policy(RlsPolicy {
            id: "pol-owner".into(),
            table_name: "invoices".into(),
            role_id: "*".into(),
            operation: PolicyOp::Select,
            using_expr: "owner_id = :auth_uid".into(),
            check_expr: None,
            description: None,
        })
        .unwrap();

    // Seed existing rows
    engine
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
    engine
        .mutate(
            &admin_claims(),
            MutationRequest {
                table: "invoices".into(),
                op: MutationOp::Insert,
                row: row_map(&[
                    ("id", json!("inv-1")),
                    ("vendor_id", json!("v-1")),
                    ("owner_id", json!("u-a")),
                    ("code", json!("INV-001")),
                    ("amount", json!(100)),
                    ("note", JsonValue::Null),
                ]),
                primary_key: None,
            },
        )
        .unwrap();
    engine
        .mutate(
            &admin_claims(),
            MutationRequest {
                table: "scratch".into(),
                op: MutationOp::Insert,
                row: row_map(&[("id", json!("s-1")), ("label", json!("alpha"))]),
                primary_key: None,
            },
        )
        .unwrap();

    // 1. ADD COLUMN NOT NULL without DEFAULT on non-empty table MUST fail
    assert!(engine
        .schema
        .apply_ddl("ALTER TABLE invoices ADD COLUMN bad_col TEXT NOT NULL;")
        .is_err());

    // 2. ADD COLUMN NOT NULL WITH DEFAULT backfills existing rows atomically
    engine
        .schema
        .apply_ddl("ALTER TABLE invoices ADD COLUMN discount INTEGER NOT NULL DEFAULT 15;")
        .unwrap();
    let r1 = engine
        .storage
        .get_json::<RowMap>("invoices", "inv-1")
        .unwrap()
        .unwrap();
    assert_eq!(r1.get("discount"), Some(&json!(15)));

    // 3. RENAME COLUMN rewrites existing row keys atomically
    engine
        .schema
        .apply_ddl("ALTER TABLE invoices RENAME COLUMN discount TO discount_cents;")
        .unwrap();
    let r2 = engine
        .storage
        .get_json::<RowMap>("invoices", "inv-1")
        .unwrap()
        .unwrap();
    assert!(!r2.contains_key("discount"));
    assert_eq!(r2.get("discount_cents"), Some(&json!(15)));

    // 4. ALTER COLUMN SET NOT NULL rejects when NULL rows exist, succeeds after populating
    assert!(engine
        .schema
        .apply_ddl("ALTER TABLE invoices ALTER COLUMN note SET NOT NULL;")
        .is_err());
    engine
        .mutate(
            &admin_claims(),
            MutationRequest {
                table: "invoices".into(),
                op: MutationOp::Update,
                row: row_map(&[("note", json!("ok"))]),
                primary_key: Some(json!("inv-1")),
            },
        )
        .unwrap();
    engine
        .schema
        .apply_ddl("ALTER TABLE invoices ALTER COLUMN note SET NOT NULL;")
        .unwrap();
    assert!(
        !engine
            .schema
            .get_table("invoices")
            .unwrap()
            .columns
            .iter()
            .find(|c| c.name == "note")
            .unwrap()
            .nullable
    );

    // 5. Multi-statement migration with failing ADD CONSTRAINT CHECK rolls back ENTIRE migration atomically!
    assert!(engine
        .schema
        .apply_ddl(
            "ALTER TABLE invoices ADD COLUMN ephemeral TEXT;
             ALTER TABLE invoices ADD CONSTRAINT chk_min_500 CHECK (amount > 500);",
        )
        .is_err());
    assert!(
        !engine
            .schema
            .get_table("invoices")
            .unwrap()
            .columns
            .iter()
            .any(|c| c.name == "ephemeral"),
        "Failed multi-statement DDL must leave zero partial column changes"
    );

    // Valid ADD CONSTRAINT CHECK & UNIQUE succeed and backfill unique index
    engine
        .schema
        .apply_ddl(
            "ALTER TABLE invoices ADD CONSTRAINT chk_pos CHECK (amount > 0);
             ALTER TABLE invoices ADD CONSTRAINT uq_code UNIQUE (code);",
        )
        .unwrap();
    assert!(engine
        .indexes
        .find_index_by_name("uq_code")
        .unwrap()
        .is_some());

    // 6. DROP COLUMN safety guards: PK, FK-referenced, own FK, RLS-referenced blocked; safe col strips rows + index!
    assert!(engine
        .schema
        .apply_ddl("ALTER TABLE invoices DROP COLUMN id;")
        .is_err());
    assert!(engine
        .schema
        .apply_ddl("ALTER TABLE vendors DROP COLUMN id;")
        .is_err());
    assert!(engine
        .schema
        .apply_ddl("ALTER TABLE invoices DROP COLUMN vendor_id;")
        .is_err());
    assert!(engine
        .schema
        .apply_ddl("ALTER TABLE invoices DROP COLUMN owner_id;")
        .is_err());

    engine
        .schema
        .apply_ddl("ALTER TABLE invoices DROP COLUMN note;")
        .unwrap();
    let r3 = engine
        .storage
        .get_json::<RowMap>("invoices", "inv-1")
        .unwrap()
        .unwrap();
    assert!(!r3.contains_key("note"));
    assert!(engine
        .indexes
        .find_index_by_name("idx_invoices_note")
        .unwrap()
        .is_none());

    // 7. RENAME TABLE moves rows & rebuilds indexes atomically
    engine
        .schema
        .apply_ddl("ALTER TABLE scratch RENAME TO scratch_v2;")
        .unwrap();
    assert!(engine.schema.get_table("scratch").is_err());
    let moved = engine
        .storage
        .get_json::<RowMap>("scratch_v2", "s-1")
        .unwrap()
        .unwrap();
    assert_eq!(moved.get("label"), Some(&json!("alpha")));
    let idx_hits = engine
        .lookup_by_index("scratch_v2", "idx_scratch_label", &json!("alpha"))
        .unwrap();
    assert_eq!(idx_hits.len(), 1);

    // 8. DROP TABLE guards: `_ai_*` forbidden, FK-referenced blocked without CASCADE, leaf table drops cleanly
    assert!(engine.schema.apply_ddl("DROP TABLE _ai_users;").is_err());
    assert!(engine.schema.apply_ddl("DROP TABLE vendors;").is_err());
    engine.schema.apply_ddl("DROP TABLE scratch_v2;").unwrap();
    assert!(engine.schema.get_table("scratch_v2").is_err());
    assert!(engine
        .indexes
        .find_index_by_name("idx_scratch_label")
        .unwrap()
        .is_none());
}

// ============================================================================
// Test 2: RLS-Enforced Virtual SQL Views (`security_invoker = true`) + Catalog + Export
// ============================================================================

#[tokio::test]
async fn item06_virtual_views_enforce_rls_security_invoker_rbac_pgwire_and_sql_export() {
    let dir = tempdir().unwrap();
    let engine = Arc::new(PlaneAEngine::open(dir.path().join("mig_views.tsr")).unwrap());

    engine
        .schema
        .apply_ddl(
            "CREATE TABLE vendors (id TEXT PRIMARY KEY, name TEXT NOT NULL);
             CREATE TABLE invoices (
                 id TEXT PRIMARY KEY,
                 owner_id TEXT NOT NULL,
                 amount INTEGER NOT NULL
             );",
        )
        .unwrap();

    // Red-team: Views referencing `_ai_*` system tables MUST be rejected!
    assert!(engine
        .schema
        .apply_ddl("CREATE VIEW v_hack AS SELECT * FROM _ai_users;")
        .is_err());

    // Create legitimate virtual view over `invoices`
    engine
        .schema
        .apply_ddl(
            "CREATE VIEW v_high_invoices AS
             SELECT id, owner_id, amount FROM invoices WHERE amount > 500;",
        )
        .unwrap();

    // Setup roles & RLS
    engine
        .rbac
        .create_role(Role {
            id: "rep".into(),
            name: "Rep".into(),
            allowed_tables: vec!["invoices".into()],
            can_write: false,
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
    engine
        .rbac
        .upsert_policy(RlsPolicy {
            id: "pol-inv-sel".into(),
            table_name: "invoices".into(),
            role_id: "rep".into(),
            operation: PolicyOp::Select,
            using_expr: "owner_id = :auth_uid".into(),
            check_expr: None,
            description: None,
        })
        .unwrap();

    // Seed rows for User A (1000 & 100) and User B (2000)
    for (id, owner, amt) in [
        ("inv-a-hi", "user_a", 1000),
        ("inv-a-lo", "user_a", 100),
        ("inv-b-hi", "user_b", 2000),
    ] {
        engine
            .mutate(
                &admin_claims(),
                MutationRequest {
                    table: "invoices".into(),
                    op: MutationOp::Insert,
                    row: row_map(&[
                        ("id", json!(id)),
                        ("owner_id", json!(owner)),
                        ("amount", json!(amt)),
                    ]),
                    primary_key: None,
                },
            )
            .unwrap();
    }

    let claims_a = SessionClaims {
        user_id: "user_a".into(),
        email: "a@acme.test".into(),
        role_id: "rep".into(),
        is_admin: false,
        custom: HashMap::new(),
    };
    let claims_b = SessionClaims {
        user_id: "user_b".into(),
        email: "b@acme.test".into(),
        role_id: "rep".into(),
        is_admin: false,
        custom: HashMap::new(),
    };
    let claims_c = SessionClaims {
        user_id: "user_c".into(),
        email: "c@acme.test".into(),
        role_id: "vendor_only".into(),
        is_admin: false,
        custom: HashMap::new(),
    };

    // 1. QueryEngine enforces PostgreSQL `security_invoker = true` RLS & RBAC on views!
    let res_a = engine
        .query
        .execute_readonly("SELECT id, amount FROM v_high_invoices", &claims_a)
        .await
        .unwrap();
    assert_eq!(res_a.rows.len(), 1);
    assert_eq!(res_a.rows[0].get("id"), Some(&json!("inv-a-hi")));

    let res_b = engine
        .query
        .execute_readonly("SELECT id, amount FROM v_high_invoices", &claims_b)
        .await
        .unwrap();
    assert_eq!(res_b.rows.len(), 1);
    assert_eq!(res_b.rows[0].get("id"), Some(&json!("inv-b-hi")));

    // User C lacks `invoices` -> MUST be blocked with Forbidden even when querying the view!
    let err_c = engine
        .query
        .execute_readonly("SELECT * FROM v_high_invoices", &claims_c)
        .await
        .unwrap_err();
    assert!(err_c.is_security_denial());

    // 2. pgwire `execute_pg_select` + `information_schema.views` + `pg_catalog.pg_class`
    let pg_a = execute_pg_select(
        &engine,
        "mig_views",
        "SELECT id FROM v_high_invoices",
        &claims_a,
        None,
    )
    .await
    .unwrap();
    assert_eq!(pg_a.rows.len(), 1);
    assert_eq!(pg_a.rows[0].get("id"), Some(&json!("inv-a-hi")));

    let pg_c = execute_pg_select(
        &engine,
        "mig_views",
        "SELECT id FROM v_high_invoices",
        &claims_c,
        None,
    )
    .await;
    assert!(pg_c.is_err());

    let views_a = execute_pg_select(
        &engine,
        "mig_views",
        "SELECT table_name FROM information_schema.views",
        &claims_a,
        None,
    )
    .await
    .unwrap();
    assert_eq!(views_a.rows.len(), 1);
    assert_eq!(
        views_a.rows[0].get("table_name"),
        Some(&json!("v_high_invoices"))
    );

    let views_c = execute_pg_select(
        &engine,
        "mig_views",
        "SELECT table_name FROM information_schema.views",
        &claims_c,
        None,
    )
    .await
    .unwrap();
    assert!(
        views_c.rows.is_empty(),
        "Unauthorized role must NOT see views over unauthorized base tables"
    );

    let pg_cls_a = execute_pg_select(
        &engine,
        "mig_views",
        "SELECT relname FROM pg_catalog.pg_class WHERE relkind = 'v'",
        &claims_a,
        None,
    )
    .await
    .unwrap();
    assert_eq!(pg_cls_a.rows.len(), 1);
    assert_eq!(
        pg_cls_a.rows[0].get("relname"),
        Some(&json!("v_high_invoices"))
    );

    // 3. `export_full_sql` includes `CREATE OR REPLACE VIEW`
    let io = IoEngine::new(Arc::clone(&engine));
    let dump = io.export_full_sql(false).unwrap();
    assert!(dump.contains("CREATE OR REPLACE VIEW \"v_high_invoices\" AS"));
}

// ============================================================================
// Test 3: Dry-Run Diff + Idempotent Ledger + Checksum Drift + Lock + Admin CSP UI
// ============================================================================

#[tokio::test]
async fn item06_dry_run_diff_idempotent_migrations_checksum_drift_schema_lock_and_admin_ui() {
    let dir = tempdir().unwrap();
    let engine = Arc::new(PlaneAEngine::open(dir.path().join("mig_ledger.tsr")).unwrap());
    let tok = engine.rbac.generate_setup_token();
    engine
        .rbac
        .claim_admin(&tok, "admin@acme.test", "AdminPass123!")
        .unwrap();
    engine
        .schema
        .apply_ddl("CREATE TABLE items (id TEXT PRIMARY KEY, name TEXT NOT NULL, legacy TEXT);")
        .unwrap();

    let v_before = engine.schema.get_schema().unwrap().schema_version;

    let mig_sql = "ALTER TABLE items ADD COLUMN price INTEGER NOT NULL DEFAULT 0;
                   ALTER TABLE items DROP COLUMN legacy;
                   CREATE VIEW v_items AS SELECT id, name, price FROM items;";

    // 1. Dry-run preview reports exact diff & destructive warning WITHOUT changing schema_version
    let preview = engine
        .schema
        .preview_migration("001_items_v2", mig_sql)
        .unwrap();
    assert_eq!(preview.columns_added, vec!["items.price"]);
    assert_eq!(preview.columns_dropped, vec!["items.legacy"]);
    assert_eq!(preview.views_added, vec!["v_items"]);
    assert!(!preview.destructive_warnings.is_empty());
    assert_eq!(engine.schema.get_schema().unwrap().schema_version, v_before);

    // 2. Schema lock blocks applying migrations (`SCHEMA_LOCKED`)
    engine.schema.lock_schema().unwrap();
    let locked_err = engine
        .schema
        .apply_migration("001_items_v2", mig_sql, false)
        .unwrap_err();
    assert_eq!(locked_err.error_code(), "ERR_SCHEMA_VIOLATION");

    // 3. Unlock & apply via Admin HTTP UI `/_admin/migrations*` (testing auth + CSP + apply)
    engine.schema.unlock_schema().unwrap();
    let state = Arc::new(AppState::new(
        Arc::clone(&engine),
        ServerConfig::default(),
        None,
    ));
    let router = build_router(Arc::clone(&state));

    let unauth = common::send_get(&router, "/_admin/migrations", None, &[]).await;
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    let cookie = common::login_as(&router, "admin@acme.test", "AdminPass123!").await;
    let page = common::send_get(&router, "/_admin/migrations", Some(&cookie), &[]).await;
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

    // Dry-run via HTTP `/_admin/migrations/preview`
    let v_before_http_preview = engine.schema.get_schema().unwrap().schema_version;
    let prev_resp = common::send_post_form(
        &router,
        "/_admin/migrations/preview",
        Some(&cookie),
        &[("name", "001_items_v2"), ("sql", mig_sql)],
        &[],
    )
    .await;
    assert_eq!(prev_resp.status(), StatusCode::OK);
    let prev_body = common::response_text(prev_resp).await;
    assert!(prev_body.contains("Dry-Run Schema Diff Preview"));
    assert_eq!(
        engine.schema.get_schema().unwrap().schema_version,
        v_before_http_preview
    );

    // Apply via HTTP `/_admin/migrations/apply`
    let apply_resp = common::send_post_form(
        &router,
        "/_admin/migrations/apply",
        Some(&cookie),
        &[("name", "001_items_v2"), ("sql", mig_sql)],
        &[],
    )
    .await;
    assert_eq!(apply_resp.status(), StatusCode::OK);

    let ledger = engine.schema.list_migrations().unwrap();
    assert_eq!(ledger.len(), 1);
    assert_eq!(ledger[0].version, 1);
    assert_eq!(ledger[0].name, "001_items_v2");

    // 4. Re-applying identical migration is an idempotent no-op!
    let v_after = engine.schema.get_schema().unwrap().schema_version;
    let replay = engine
        .schema
        .apply_migration("001_items_v2", mig_sql, false)
        .unwrap();
    assert!(replay.already_applied);
    assert_eq!(engine.schema.get_schema().unwrap().schema_version, v_after);

    // 5. Re-applying same name with modified SQL is REJECTED (checksum drift!)
    let drift = engine.schema.apply_migration(
        "001_items_v2",
        "ALTER TABLE items ADD COLUMN extra TEXT;",
        false,
    );
    assert!(drift.is_err());
    assert!(drift.unwrap_err().to_string().contains("checksum drift"));
}
