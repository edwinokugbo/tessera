//! Gate 2.2, 2.3 & 7.3 — Deterministic ACID Import/Export, RLS-Filtered Exports,
//! Portable `.sql` Dump Round-Trip Restore & Windows-Safe Hot `.tsr` Snapshots.

mod common;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use serde_json::{json, Value};
use tempfile::tempdir;

use tessera_db::contracts::{
    ExportFormat, ImportFormat, InferenceConfig, ReadOnlyQueryExecutor, StarterPack,
    StorageProvider,
};
use tessera_db::io::IoEngine;
use tessera_db::query::PlaneAEngine;

#[test]
fn test_import_dry_run_and_acid_rollback_on_constraints() {
    let fixture = common::SeededFinanceFixture::new();
    let io = IoEngine::new(Arc::clone(&fixture.engine));

    let before_invoices = fixture
        .engine
        .storage
        .scan_prefix("invoices", "")
        .unwrap()
        .len();
    let before_vendors = fixture
        .engine
        .storage
        .scan_prefix("vendors", "")
        .unwrap()
        .len();

    // 1. CSV dry-run with CHECK (row 2: amount <= 0), NOT NULL (row 3: missing status),
    //    and FOREIGN KEY (row 4: non-existent vendor_id) violations!
    let bad_csv = format!(
        "id,vendor_id,owner_id,amount,status,due_date\n\
         inv-ok-1,v1,{uid},500,pending,2026-04-01\n\
         inv-bad-chk,v1,{uid},-25,pending,2026-04-01\n\
         inv-bad-null,v1,{uid},200,,2026-04-01\n\
         inv-bad-fk,v-does-not-exist,{uid},300,pending,2026-04-01\n",
        uid = fixture.user_a_id
    );

    let csv_report = io
        .import_table("invoices", ImportFormat::Csv, bad_csv.as_bytes(), true)
        .expect("CSV dry-run should return ImportReport");
    assert!(csv_report.dry_run);
    assert_eq!(csv_report.rows_processed, 4);
    assert_eq!(csv_report.rows_committed, 0);
    assert_eq!(
        csv_report.errors.len(),
        3,
        "Expected 3 row errors, got: {:?}",
        csv_report.errors
    );

    // Exact 1-based failing row numbers and constraint error codes
    assert_eq!(csv_report.errors[0].row_number, 2);
    assert_eq!(csv_report.errors[0].error_code, "ERR_CHECK_VIOLATION");

    assert_eq!(csv_report.errors[1].row_number, 3);
    assert_eq!(csv_report.errors[1].error_code, "ERR_NOT_NULL_VIOLATION");

    assert_eq!(csv_report.errors[2].row_number, 4);
    assert_eq!(csv_report.errors[2].error_code, "ERR_FK_VIOLATION");

    // Zero rows committed on disk!
    assert_eq!(
        fixture
            .engine
            .storage
            .scan_prefix("invoices", "")
            .unwrap()
            .len(),
        before_invoices
    );

    // Even with dry_run == false, a batch containing any invalid row commits ZERO rows (ACID atomicity).
    let atomic_fail = io
        .import_table("invoices", ImportFormat::Csv, bad_csv.as_bytes(), false)
        .expect("Invalid batch returns report with errors");
    assert_eq!(atomic_fail.rows_committed, 0);
    assert_eq!(atomic_fail.errors.len(), 3);
    assert_eq!(
        fixture
            .engine
            .storage
            .scan_prefix("invoices", "")
            .unwrap()
            .len(),
        before_invoices
    );

    // 2. JSON dry-run failing on UNIQUE constraint (duplicate vendor email with existing row & within batch)
    let bad_json = serde_json::to_vec(&json!([
        { "id": "v-uniq-1", "name": "Unique One", "email": "unique1@acme.test", "region": "accra" },
        { "id": "v-uniq-dup-existing", "name": "Dup Existing", "email": "billing@acme.test", "region": "accra" },
        { "id": "v-uniq-dup-batch", "name": "Dup Batch", "email": "unique1@acme.test", "region": "accra" }
    ]))
    .unwrap();

    let json_report = io
        .import_table("vendors", ImportFormat::Json, &bad_json, true)
        .expect("JSON dry-run report");
    assert_eq!(json_report.rows_committed, 0);
    assert_eq!(json_report.errors.len(), 2);
    assert_eq!(json_report.errors[0].row_number, 2);
    assert_eq!(json_report.errors[0].error_code, "ERR_UNIQUE_VIOLATION");
    assert_eq!(json_report.errors[1].row_number, 3);
    assert_eq!(json_report.errors[1].error_code, "ERR_UNIQUE_VIOLATION");
    assert_eq!(
        fixture
            .engine
            .storage
            .scan_prefix("vendors", "")
            .unwrap()
            .len(),
        before_vendors
    );

    // 3. NDJSON dry-run failing on CHECK (amount = 0) at row 2
    let bad_ndjson = format!(
        "{}\n{}\n",
        json!({"id": "inv-nd-1", "vendor_id": "v1", "owner_id": fixture.user_a_id, "amount": 100.0, "status": "pending"}),
        json!({"id": "inv-nd-2", "vendor_id": "v1", "owner_id": fixture.user_a_id, "amount": 0.0, "status": "pending"})
    );
    let ndjson_report = io
        .import_table(
            "invoices",
            ImportFormat::Ndjson,
            bad_ndjson.as_bytes(),
            true,
        )
        .expect("NDJSON dry-run report");
    assert_eq!(ndjson_report.rows_committed, 0);
    assert_eq!(ndjson_report.errors.len(), 1);
    assert_eq!(ndjson_report.errors[0].row_number, 2);
    assert_eq!(ndjson_report.errors[0].error_code, "ERR_CHECK_VIOLATION");
}

#[tokio::test]
async fn test_valid_acid_csv_json_ndjson_imports() {
    let fixture = common::SeededFinanceFixture::new();
    let io = IoEngine::new(Arc::clone(&fixture.engine));

    // 1. Valid CSV import into vendors
    let csv_data = "id,name,email,region\n\
                    v-csv-1,CSV Supply Co,csv1@supply.test,accra\n\
                    v-csv-2,CSV Freight Co,csv2@freight.test,tema\n";
    let csv_rep = io
        .import_table("vendors", ImportFormat::Csv, csv_data.as_bytes(), false)
        .expect("valid CSV import");
    assert_eq!(csv_rep.rows_committed, 2);
    assert!(csv_rep.errors.is_empty());

    // 2. Valid JSON array import into invoices
    let json_data = serde_json::to_vec(&json!([
        {
            "id": "inv-json-1",
            "vendor_id": "v-csv-1",
            "owner_id": fixture.user_a_id,
            "amount": 750.5,
            "status": "pending",
            "due_date": "2026-05-01"
        },
        {
            "id": "inv-json-2",
            "vendor_id": "v-csv-2",
            "owner_id": fixture.user_b_id,
            "amount": 1250.0,
            "status": "overdue",
            "due_date": "2026-05-10"
        }
    ]))
    .unwrap();
    let json_rep = io
        .import_table("invoices", ImportFormat::Json, &json_data, false)
        .expect("valid JSON import");
    assert_eq!(json_rep.rows_committed, 2);
    assert!(json_rep.errors.is_empty());

    // 3. Valid NDJSON import into invoices
    let ndjson_data = format!(
        "{}\n{}\n",
        json!({"id": "inv-ndjson-1", "vendor_id": "v-csv-1", "owner_id": fixture.user_a_id, "amount": 420.0, "status": "paid", "due_date": "2026-05-15"}),
        json!({"id": "inv-ndjson-2", "vendor_id": "v-csv-2", "owner_id": fixture.user_a_id, "amount": 880.0, "status": "pending", "due_date": "2026-05-20"})
    );
    let nd_rep = io
        .import_table(
            "invoices",
            ImportFormat::Ndjson,
            ndjson_data.as_bytes(),
            false,
        )
        .expect("valid NDJSON import");
    assert_eq!(nd_rep.rows_committed, 2);
    assert!(nd_rep.errors.is_empty());

    // Verify via DataFusion SQL (4 seeded + 4 imported = 8 total invoices)
    let res = fixture
        .engine
        .query
        .execute_readonly(
            "SELECT COUNT(*) AS cnt FROM invoices",
            &fixture.admin_claims,
        )
        .await
        .expect("count imported invoices");
    assert_eq!(res.rows[0]["cnt"], json!(8));
}

#[tokio::test]
async fn test_exports_csv_json_parquet_and_rls_scoping() {
    let fixture = common::SeededFinanceFixture::new();
    let io = IoEngine::new(Arc::clone(&fixture.engine));

    // 1. Admin exports ALL 4 invoices (CSV, JSON, Parquet)
    let admin_csv = String::from_utf8(
        io.export_table("invoices", ExportFormat::Csv, &fixture.admin_claims)
            .await
            .expect("admin CSV export"),
    )
    .unwrap();
    assert!(admin_csv.contains("inv-a1") && admin_csv.contains("inv-b1"));

    let admin_parquet = io
        .export_table("invoices", ExportFormat::Parquet, &fixture.admin_claims)
        .await
        .expect("admin Parquet export");
    assert!(
        admin_parquet.len() >= 8
            && &admin_parquet[..4] == b"PAR1"
            && &admin_parquet[admin_parquet.len() - 4..] == b"PAR1",
        "Exported Parquet must begin and end with PAR1 magic bytes"
    );

    // 2. Non-admin `user_A` exports MUST be strictly RLS-scoped (ZERO `user_B` rows!)
    let user_a_csv = String::from_utf8(
        io.export_table("invoices", ExportFormat::Csv, &fixture.user_a_claims)
            .await
            .expect("user_A CSV export"),
    )
    .unwrap();
    assert!(user_a_csv.contains("inv-a1") && user_a_csv.contains("inv-a2"));
    assert!(
        !user_a_csv.contains("inv-b1") && !user_a_csv.contains("inv-b2"),
        "CSV export leaked user_B rows to user_A: {user_a_csv}"
    );

    let user_a_json_bytes = io
        .export_table("invoices", ExportFormat::Json, &fixture.user_a_claims)
        .await
        .expect("user_A JSON export");
    let user_a_rows: Vec<Value> = serde_json::from_slice(&user_a_json_bytes).unwrap();
    assert_eq!(user_a_rows.len(), 2);
    for row in &user_a_rows {
        assert_eq!(row["owner_id"].as_str(), Some(fixture.user_a_id.as_str()));
    }

    let user_a_parquet = io
        .export_table("invoices", ExportFormat::Parquet, &fixture.user_a_claims)
        .await
        .expect("user_A Parquet export");
    assert!(
        user_a_parquet.len() >= 8
            && &user_a_parquet[..4] == b"PAR1"
            && &user_a_parquet[user_a_parquet.len() - 4..] == b"PAR1"
    );
}

#[tokio::test]
async fn test_portable_sql_full_dump_and_roundtrip_restore() {
    let fixture = common::SeededFinanceFixture::new();

    // Configure an inference API key to verify `export_full_sql(true)` redacts secrets
    let mut settings = fixture.engine.settings.get().unwrap();
    settings.inference = Some(InferenceConfig {
        provider: "openai".into(),
        base_url: "https://api.example.test/v1".into(),
        model: "gpt-test".into(),
        api_key: Some("sk-ULTRA-SECRET-API-KEY-DO-NOT-DUMP".into()),
        timeout_secs: 30,
    });
    fixture.engine.settings.save(&settings).unwrap();

    let io = IoEngine::new(Arc::clone(&fixture.engine));

    // 1. Export without system metadata
    let sql_user_only = io.export_full_sql(false).expect("export_full_sql(false)");
    assert!(sql_user_only.contains("CREATE TABLE vendors"));
    assert!(sql_user_only.contains("CREATE TABLE invoices"));
    assert!(sql_user_only.contains("INSERT INTO \"vendors\""));
    assert!(sql_user_only.contains("INSERT INTO \"invoices\""));
    assert!(!sql_user_only.contains("-- TESSERA_SYS"));

    // 2. Export WITH system metadata — must include metadata, NEVER passwords or API keys
    let sql_with_sys = io.export_full_sql(true).expect("export_full_sql(true)");
    assert!(sql_with_sys.contains("-- TESSERA_SYS _ai_roles"));
    assert!(sql_with_sys.contains("-- TESSERA_SYS _ai_policies"));
    assert!(sql_with_sys.contains("-- TESSERA_SYS _ai_dblets"));
    assert!(sql_with_sys.contains("-- TESSERA_SYS _ai_settings"));
    assert!(
        !sql_with_sys.contains("sk-ULTRA-SECRET-API-KEY-DO-NOT-DUMP"),
        "Portable SQL dump leaked inference api_key!"
    );
    assert!(
        !sql_with_sys.contains("$argon2"),
        "Portable SQL dump leaked Argon2id password hash!"
    );

    // 3. Round-trip restore portable SQL dump into a brand-new `.tsr` database!
    let mut ddl_buf = String::new();
    let mut insert_buf = String::new();
    let mut in_create = false;
    for line in sql_user_only.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("--") {
            continue;
        }
        if trimmed.to_ascii_uppercase().starts_with("CREATE TABLE") {
            in_create = true;
        }
        if in_create {
            ddl_buf.push_str(line);
            ddl_buf.push('\n');
            if trimmed.ends_with(';') {
                in_create = false;
            }
        } else if trimmed.to_ascii_uppercase().starts_with("INSERT INTO") {
            insert_buf.push_str(line);
            insert_buf.push('\n');
        }
    }

    let restore_dir = tempdir().unwrap();
    let restored_path = restore_dir.path().join("restored.tsr");
    let restored = PlaneAEngine::open(&restored_path).expect("open fresh restored.tsr");
    let pack = StarterPack {
        name: "sql-roundtrip".into(),
        version: "0.1.0".into(),
        schema_sql: ddl_buf,
        roles: vec![],
        policies: vec![],
        dblets: vec![],
        demo_seed_sql: Some(insert_buf),
    };
    restored
        .apply_starter_pack(&pack, true)
        .expect("restore exported SQL dump into fresh .tsr database");

    let admin = common::admin_claims();
    let orig_vendors = fixture
        .engine
        .query
        .execute_readonly("SELECT id, name FROM vendors ORDER BY id", &admin)
        .await
        .unwrap();
    let rest_vendors = restored
        .query
        .execute_readonly("SELECT id, name FROM vendors ORDER BY id", &admin)
        .await
        .unwrap();
    assert_eq!(orig_vendors.rows, rest_vendors.rows);

    let orig_invoices = fixture
        .engine
        .query
        .execute_readonly(
            "SELECT id, vendor_id, owner_id, amount, status FROM invoices ORDER BY id",
            &admin,
        )
        .await
        .unwrap();
    let rest_invoices = restored
        .query
        .execute_readonly(
            "SELECT id, vendor_id, owner_id, amount, status FROM invoices ORDER BY id",
            &admin,
        )
        .await
        .unwrap();
    assert_eq!(orig_invoices.rows, rest_invoices.rows);
}

#[tokio::test]
async fn test_hot_tsr_snapshot_under_concurrent_write_load() {
    let fixture = common::SeededFinanceFixture::new();
    let io = Arc::new(IoEngine::new(Arc::clone(&fixture.engine)));
    let snap_dir = tempdir().unwrap();

    let stop = Arc::new(AtomicBool::new(false));
    let eng_writer = Arc::clone(&fixture.engine);
    let admin = fixture.admin_claims.clone();
    let user_a_id = fixture.user_a_id.clone();
    let stop_writer = Arc::clone(&stop);

    // Hammer concurrent ACID writes on a background thread
    let writer = thread::spawn(move || {
        for i in 0..80 {
            if stop_writer.load(Ordering::Relaxed) {
                break;
            }
            common::insert_row(
                &eng_writer,
                &admin,
                "invoices",
                json!({
                    "id": format!("inv-snap-load-{i}"),
                    "vendor_id": "v1",
                    "owner_id": user_a_id,
                    "amount": 50.0 + i as f64,
                    "status": "pending",
                    "due_date": "2026-07-01"
                }),
            );
        }
    });

    // Concurrently take 6 hot `.tsr` snapshots — MUST succeed on Windows with zero os error 32!
    let mut snap_paths = Vec::new();
    for idx in 0..6 {
        let dest = snap_dir.path().join(format!("live_snapshot_{idx}.tsr"));
        io.export_snapshot(&dest)
            .unwrap_or_else(|e| panic!("Hot snapshot #{idx} failed (possible file-lock bug): {e}"));
        snap_paths.push(dest);
        thread::sleep(Duration::from_millis(2));
    }

    stop.store(true, Ordering::Relaxed);
    writer.join().expect("writer thread panicked");

    // Verify every hot snapshot opens independently and executes valid DataFusion queries
    for snap in &snap_paths {
        let snap_engine = PlaneAEngine::open(snap)
            .unwrap_or_else(|e| panic!("Snapshot '{}' failed to reopen: {e}", snap.display()));
        let res = snap_engine
            .query
            .execute_readonly(
                "SELECT COUNT(*) AS cnt FROM invoices",
                &fixture.admin_claims,
            )
            .await
            .expect("query hot snapshot");
        let cnt = res.rows[0]["cnt"].as_u64().unwrap();
        assert!(cnt >= 4, "Snapshot lost initial seeded invoices: {cnt}");
    }
}
