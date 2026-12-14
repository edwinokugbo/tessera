//! ITEM-01 Certification Suite:
//! - 10,000-row O(log N) UNIQUE insert validation & `lookup_by_index` (< 2ms benchmark)
//! - Per-table incremental Arrow cache preservation (Table A mutation -> Table B generation unchanged)
//! - Admin DB Browser UI verification (Active B-Tree Indexes panel + EXPLAIN ANALYZE toggle + Gate 3.6 CSP)
//! - Non-admin security isolation on index DDL & `EXPLAIN ANALYZE`

mod common;

use std::collections::HashMap;
use std::time::Instant;

use axum::http::StatusCode;
use serde_json::json;
use tempfile::tempdir;

use tessera_db::contracts::{
    MutationOp, MutationRequest, ReadOnlyQueryExecutor, RowMap, SessionClaims, StorageProvider,
    CSP_HEADER_VALUE,
};
use tessera_db::query::PlaneAEngine;
use tessera_db::server::ServerConfig;

#[tokio::test]
async fn item01_10k_row_indexed_unique_and_lookup_under_2ms_and_zero_rebuild_on_sibling_table() {
    let dir = tempdir().unwrap();
    let engine = PlaneAEngine::open(dir.path().join("bench10k.tsr")).unwrap();

    let admin = SessionClaims {
        user_id: "adm-bench".into(),
        email: "admin@bench.test".into(),
        role_id: "admin".into(),
        is_admin: true,
        custom: HashMap::new(),
    };

    engine
        .apply_ddl_checked(
            &admin,
            "CREATE TABLE catalog_10k (id TEXT PRIMARY KEY, sku TEXT NOT NULL UNIQUE, category TEXT NOT NULL, price REAL NOT NULL);\n\
             CREATE TABLE warehouses (id TEXT PRIMARY KEY, name TEXT NOT NULL);\n\
             CREATE INDEX idx_catalog_category ON catalog_10k(category);",
        )
        .unwrap();

    // Bulk-seed 10,000 rows + secondary indexes in a single ACID transaction
    let cat_schema = engine.schema.get_table("catalog_10k").unwrap();
    let wh_schema = engine.schema.get_table("warehouses").unwrap();
    {
        let mut tx = engine.storage.begin_tx().unwrap();
        for i in 0..10_000usize {
            let pk = format!("item-{i:05}");
            let mut row = RowMap::new();
            row.insert("id".into(), json!(pk));
            row.insert("sku".into(), json!(format!("SKU-{i:05}")));
            row.insert("category".into(), json!(format!("cat-{}", i % 200)));
            row.insert("price".into(), json!(10.0 + (i % 100) as f64));
            let bytes = serde_json::to_vec(&row).unwrap();
            tx.put("catalog_10k", &pk, &bytes).unwrap();
            engine
                .indexes
                .index_row_in_tx(tx.as_mut(), &cat_schema, &pk, &row)
                .unwrap();
        }
        let mut wh = RowMap::new();
        wh.insert("id".into(), json!("wh-1"));
        wh.insert("name".into(), json!("Accra Central"));
        tx.put("warehouses", "wh-1", &serde_json::to_vec(&wh).unwrap())
            .unwrap();
        engine
            .indexes
            .index_row_in_tx(tx.as_mut(), &wh_schema, "wh-1", &wh)
            .unwrap();
        engine.storage.commit_tx(tx).unwrap();
    }

    // 1. Verify O(log N) UNIQUE insert check on 10,000-row table completes in < 2ms
    let mut fresh_row = RowMap::new();
    fresh_row.insert("id".into(), json!("item-10000"));
    fresh_row.insert("sku".into(), json!("SKU-10000"));
    fresh_row.insert("category".into(), json!("cat-1"));
    fresh_row.insert("price".into(), json!(42.5));

    let t_unique = Instant::now();
    let pk_ok = engine
        .schema
        .validate_insert_fast("catalog_10k", &mut fresh_row)
        .unwrap();
    let unique_us = t_unique.elapsed().as_micros();
    assert_eq!(pk_ok, "item-10000");

    // Duplicate SKU check must ALSO reject in O(log N)
    let mut dup_row = RowMap::new();
    dup_row.insert("id".into(), json!("item-dup"));
    dup_row.insert("sku".into(), json!("SKU-05555"));
    dup_row.insert("category".into(), json!("cat-1"));
    dup_row.insert("price".into(), json!(12.0));
    let t_dup = Instant::now();
    let dup_err = engine
        .schema
        .validate_insert_fast("catalog_10k", &mut dup_row)
        .unwrap_err();
    let dup_us = t_dup.elapsed().as_micros();
    assert_eq!(dup_err.error_code(), "ERR_UNIQUE_VIOLATION");

    // 2. Verify O(log N) indexed point lookup completes in < 2ms
    let t_lookup = Instant::now();
    let hit = engine
        .lookup_by_index(
            "catalog_10k",
            "auto_uniq_catalog_10k_sku",
            &json!("SKU-07777"),
        )
        .unwrap();
    let lookup_us = t_lookup.elapsed().as_micros();
    assert_eq!(hit.len(), 1);
    assert_eq!(hit[0].get("id"), Some(&json!("item-07777")));

    println!(
        "[ITEM-01 10k Benchmark] validate_insert_fast={unique_us}us dup_unique_check={dup_us}us lookup_by_index={lookup_us}us"
    );

    // Budget: < 2ms (2,000us) in release; allow modest headroom in unoptimized debug builds
    #[cfg(not(debug_assertions))]
    let budget_us: u128 = 2_000;
    #[cfg(debug_assertions)]
    let budget_us: u128 = 15_000;

    assert!(
        unique_us < budget_us,
        "O(log N) UNIQUE check took {unique_us}us (limit {budget_us}us)"
    );
    assert!(
        lookup_us < budget_us,
        "O(log N) lookup_by_index took {lookup_us}us (limit {budget_us}us)"
    );

    // 3. Per-table incremental Arrow cache: mutate catalog_10k (Table A), assert warehouses (Table B)
    //    keeps generation == 1 (ZERO rebuild!)
    let w1 = engine
        .query
        .execute_readonly("SELECT id, name FROM warehouses", &admin)
        .await
        .unwrap();
    assert_eq!(w1.total_rows, 1);
    let c1 = engine
        .query
        .execute_readonly("SELECT COUNT(*) AS cnt FROM catalog_10k", &admin)
        .await
        .unwrap();
    assert_eq!(c1.rows[0].get("cnt"), Some(&json!(10_000)));

    assert_eq!(engine.query.table_cache_generation("warehouses"), 1);
    assert_eq!(engine.query.table_cache_generation("catalog_10k"), 1);

    engine
        .mutate(
            &admin,
            MutationRequest {
                table: "catalog_10k".into(),
                op: MutationOp::Insert,
                row: fresh_row,
                primary_key: None,
            },
        )
        .unwrap();

    let c2 = engine
        .query
        .execute_readonly("SELECT COUNT(*) AS cnt FROM catalog_10k", &admin)
        .await
        .unwrap();
    assert_eq!(c2.rows[0].get("cnt"), Some(&json!(10_001)));

    // Table A rebuilt once (gen 1 -> 2), Table B stayed gen 1 (ZERO rebuild!)
    assert_eq!(engine.query.table_cache_generation("catalog_10k"), 2);
    assert_eq!(engine.query.table_cache_generation("warehouses"), 1);
}

#[tokio::test]
async fn item01_admin_browser_shows_active_indexes_and_explain_plan_with_strict_csp() {
    let fixture = common::SeededFinanceFixture::new();
    let (_state, router) = fixture.build_app(ServerConfig::default(), None);

    let admin_cookie = common::login_as(&router, "admin@acme.test", "SuperSecretAdmin123!").await;
    let alice_cookie = common::login_as(&router, "alice@acme.test", "AlicePass123!").await;

    // 1. Table browser displays Active B-Tree Indexes (auto_fk_invoices_vendor_id) + strict CSP
    let tbl_resp = common::send_get(
        &router,
        "/_admin/browser/table/invoices",
        Some(&admin_cookie),
        &[],
    )
    .await;
    assert_eq!(tbl_resp.status(), StatusCode::OK);
    assert_eq!(
        tbl_resp
            .headers()
            .get("content-security-policy")
            .and_then(|v| v.to_str().ok()),
        Some(CSP_HEADER_VALUE)
    );
    let tbl_html = common::response_text(tbl_resp).await;
    assert!(
        tbl_html.contains("Active B-Tree Indexes"),
        "Missing Active B-Tree Indexes panel"
    );
    assert!(
        tbl_html.contains("auto_fk_invoices_vendor_id"),
        "Missing auto FK index in table view"
    );
    assert!(!tbl_html.contains("<script>"));
    assert!(!tbl_html.contains("<style"));
    assert!(!tbl_html.contains("style="));
    assert!(!tbl_html.contains("onclick="));

    // 2. Admin SQL Console renders Explain Plan checkbox & executes EXPLAIN ANALYZE
    let sql_get = common::send_get(&router, "/_admin/browser/sql", Some(&admin_cookie), &[]).await;
    assert_eq!(sql_get.status(), StatusCode::OK);
    let sql_get_html = common::response_text(sql_get).await;
    assert!(sql_get_html.contains("Explain Plan (EXPLAIN ANALYZE)"));

    let sql_post = common::send_post_form(
        &router,
        "/_admin/browser/sql",
        Some(&admin_cookie),
        &[
            (
                "sql",
                "SELECT id, amount FROM invoices WHERE vendor_id = 'v1'",
            ),
            ("explain", "true"),
        ],
        &[],
    )
    .await;
    assert_eq!(sql_post.status(), StatusCode::OK);
    assert_eq!(
        sql_post
            .headers()
            .get("content-security-policy")
            .and_then(|v| v.to_str().ok()),
        Some(CSP_HEADER_VALUE)
    );
    let explain_html = common::response_text(sql_post).await;
    assert!(explain_html.contains("EXPLAIN ANALYZE Plan"));
    assert!(explain_html.contains("Optimized Logical Plan"));
    assert!(explain_html.contains("Physical Execution Plan"));
    assert!(explain_html.contains("auto_fk_invoices_vendor_id"));
    assert!(!explain_html.contains("<script>"));
    assert!(!explain_html.contains("<style"));
    assert!(!explain_html.contains("style="));
    assert!(!explain_html.contains("onclick="));

    // 3. Non-admin cannot access Admin SQL Console / EXPLAIN
    let forbidden_resp = common::send_post_form(
        &router,
        "/_admin/browser/sql",
        Some(&alice_cookie),
        &[("sql", "SELECT * FROM invoices"), ("explain", "true")],
        &[],
    )
    .await;
    assert_eq!(forbidden_resp.status(), StatusCode::FORBIDDEN);
}
