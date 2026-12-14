//! Gate 2.1 — Cross-Platform `SIGKILL` / `TerminateProcess` Crash-Fuzzing Survival
//! and Concurrent Multi-Thread ACID + Hot Snapshot Integrity Test Stand.
//!
//! Invoked in CI via:
//!   `cargo test --release --test acid_fuzz -- --nocapture`
//!
//! - In `--release` builds, executes **1,008 real abrupt-kill (`SIGKILL` / `TerminateProcess`)**
//!   crash cycles across parallel isolated `.tsr` databases, reopening and verifying every
//!   database for zero corrupted pages, zero partial transactions, and zero orphaned `_ai_dblets`.
//! - In debug builds (`cargo test`), executes 24 real abrupt-kill cycles so standard dev/parity
//!   test runs remain fast while exercising the exact same cross-platform crash-recovery path.

mod common;

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use rand::Rng;
use serde_json::json;
use tempfile::tempdir;

use tessera_db::contracts::{
    Dblet, DbletOutputFormat, MutationOp, MutationRequest, ReadOnlyQueryExecutor, RowMap,
    SessionClaims, StorageProvider,
};
use tessera_db::query::PlaneAEngine;

const WORKER_ENV_DB: &str = "TESSERA_ACID_WORKER_DB";
const WORKER_ENV_CYCLE: &str = "TESSERA_ACID_WORKER_CYCLE";
const WORKER_READY_MARKER: &str = "TESSERA_ACID_WORKER_READY";

const LEDGER_DDL: &str = r#"
CREATE TABLE ledger (
    id TEXT PRIMARY KEY,
    cycle INTEGER NOT NULL,
    seq INTEGER NOT NULL,
    amount REAL NOT NULL CHECK (amount > 0),
    payload TEXT NOT NULL
);
"#;

#[cfg(not(debug_assertions))]
const TOTAL_CRASH_CYCLES: usize = 1008;
#[cfg(not(debug_assertions))]
const PARALLEL_SLOTS: usize = 16;

#[cfg(debug_assertions)]
const TOTAL_CRASH_CYCLES: usize = 24;
#[cfg(debug_assertions)]
const PARALLEL_SLOTS: usize = 4;

fn worker_admin_claims() -> SessionClaims {
    SessionClaims {
        user_id: "acid-worker-admin".to_string(),
        email: "acid@acme.test".to_string(),
        role_id: "admin".to_string(),
        is_admin: true,
        custom: HashMap::new(),
    }
}

/// Child-process worker entrypoint invoked by `test_acid_sigkill_crash_recovery` via
/// `current_exe() --exact acid_fuzz_worker --nocapture`.
///
/// When `TESSERA_ACID_WORKER_DB` is not set (standard `cargo test` run), exits cleanly at once.
#[test]
fn acid_fuzz_worker() {
    let Ok(db_path_str) = std::env::var(WORKER_ENV_DB) else {
        return;
    };
    let cycle: i64 = std::env::var(WORKER_ENV_CYCLE)
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);

    let db_path = PathBuf::from(db_path_str);
    let engine = PlaneAEngine::open(&db_path).expect("worker failed to open .tsr database");

    if engine.schema.get_table("ledger").is_err() {
        engine
            .schema
            .apply_ddl(LEDGER_DDL)
            .expect("worker failed to apply LEDGER_DDL");
    }

    let claims = worker_admin_claims();

    // Signal the driver that the database is open and the write storm is starting.
    println!("{WORKER_READY_MARKER}");
    let _ = std::io::Write::flush(&mut std::io::stdout());

    let mut seq: i64 = 0;
    loop {
        let row_id = format!("c{cycle}-s{seq}");
        let mut row = RowMap::new();
        row.insert("id".to_string(), json!(row_id));
        row.insert("cycle".to_string(), json!(cycle));
        row.insert("seq".to_string(), json!(seq));
        row.insert("amount".to_string(), json!((seq + 1) as f64 * 12.5));
        row.insert(
            "payload".to_string(),
            json!(format!("acid-tx-cycle-{cycle}-seq-{seq}")),
        );

        let _ = engine.mutate(
            &claims,
            MutationRequest {
                table: "ledger".to_string(),
                op: MutationOp::Insert,
                row,
                primary_key: None,
            },
        );

        // Interleave `_ai_dblets` persistence every 3rd write to verify zero orphaned DBlets.
        if seq % 3 == 0 {
            let dblet = Dblet {
                id: format!("dbl-{cycle}-{}", seq % 5),
                slug: format!("ledger-view-{}", seq % 5),
                role_id: "admin".to_string(),
                prompt_text: format!("Ledger view cycle {cycle} seq {seq}"),
                bound_sql: "SELECT id, cycle, seq, amount FROM ledger".to_string(),
                html_template: "<section class=\"tsr-card\"><table>{% for row in rows %}<tr><td>{{ row.id }}</td></tr>{% endfor %}</table></section>".to_string(),
                output_format: DbletOutputFormat::Html,
                is_pinned: seq % 2 == 0,
                hit_count: seq as u64,
                schema_version: 1,
            };
            let _ = engine.save_dblet(&dblet);
        }

        // Perform periodic updates to exercise B-tree page splits and rewrites mid-crash.
        if seq > 0 && seq % 4 == 0 {
            let mut update_row = RowMap::new();
            update_row.insert("amount".to_string(), json!((seq + 2) as f64 * 25.0));
            let _ = engine.mutate(
                &claims,
                MutationRequest {
                    table: "ledger".to_string(),
                    op: MutationOp::Update,
                    row: update_row,
                    primary_key: Some(json!(format!("c{cycle}-s{}", seq - 1))),
                },
            );
        }

        seq += 1;
    }
}

/// Verifies a `.tsr` database after an abrupt `SIGKILL` / `TerminateProcess`:
/// - `PlaneAEngine::open` succeeds cleanly (zero corrupted pages / clean WAL recovery)
/// - `introspect_schema()` preserves `ledger` table definition intact
/// - Every committed `ledger` row deserializes cleanly and satisfies schema & `CHECK (amount > 0)` invariants
/// - Every persisted `_ai_dblets` entry deserializes cleanly with non-empty SQL & template (zero orphans)
fn verify_slot_integrity_sync(db_path: &Path) -> usize {
    let engine = PlaneAEngine::open(db_path).unwrap_or_else(|e| {
        panic!(
            "SIGKILL recovery failed to reopen '{}': {e}",
            db_path.display()
        )
    });

    let schema = engine
        .storage
        .introspect_schema()
        .expect("introspect_schema failed after SIGKILL");
    assert!(
        schema.tables.iter().any(|t| t.name == "ledger"),
        "Schema lost 'ledger' table after SIGKILL recovery"
    );

    let raw_rows = engine
        .storage
        .scan_prefix("ledger", "")
        .expect("scan_prefix('ledger') failed after SIGKILL");

    for (key, bytes) in &raw_rows {
        let row: RowMap = serde_json::from_slice(bytes).unwrap_or_else(|e| {
            panic!("Corrupted partial row JSON for key '{key}': {e}");
        });
        assert_eq!(
            row.get("id").and_then(|v| v.as_str()),
            Some(key.as_str()),
            "Primary key mismatch for row '{key}'"
        );
        let amount = row
            .get("amount")
            .and_then(|v| v.as_f64())
            .expect("Row missing numeric 'amount'");
        assert!(
            amount > 0.0,
            "CHECK (amount > 0) invariant broken after SIGKILL for key '{key}': {amount}"
        );
        assert!(
            row.get("payload")
                .and_then(|v| v.as_str())
                .map(|s| s.starts_with("acid-tx-"))
                .unwrap_or(false),
            "Corrupted payload string for key '{key}'"
        );
    }

    let raw_dblets = engine
        .storage
        .scan_prefix("_ai_dblets", "")
        .expect("scan_prefix('_ai_dblets') failed after SIGKILL");
    for (key, bytes) in &raw_dblets {
        let dblet: Dblet = serde_json::from_slice(bytes).unwrap_or_else(|e| {
            panic!("Corrupted/orphaned _ai_dblets entry '{key}' after SIGKILL: {e}");
        });
        assert_eq!(dblet.id, *key, "Orphaned _ai_dblets key mismatch");
        assert!(
            !dblet.slug.is_empty()
                && !dblet.bound_sql.is_empty()
                && !dblet.html_template.is_empty(),
            "Partially written _ai_dblets entry '{key}' detected after SIGKILL"
        );
    }

    raw_rows.len()
}

#[tokio::test]
async fn test_acid_sigkill_crash_recovery() {
    let dir = tempdir().expect("create temp dir for acid fuzz");
    let exe = std::env::current_exe().expect("resolve current test binary path");

    let cycles_per_slot = TOTAL_CRASH_CYCLES / PARALLEL_SLOTS;
    let total_expected = cycles_per_slot * PARALLEL_SLOTS;
    let completed = Arc::new(AtomicUsize::new(0));
    let start = Instant::now();

    let mut slot_paths = Vec::with_capacity(PARALLEL_SLOTS);
    for slot in 0..PARALLEL_SLOTS {
        let db_path = dir.path().join(format!("acid_slot_{slot}.tsr"));
        // Initialize database + schema before crash loops start.
        {
            let engine = PlaneAEngine::open(&db_path).expect("init slot db");
            engine
                .schema
                .apply_ddl(LEDGER_DDL)
                .expect("apply LEDGER_DDL to slot");
            engine.flush().expect("flush initial slot");
        }
        slot_paths.push(db_path);
    }

    let mut handles = Vec::with_capacity(PARALLEL_SLOTS);
    for (slot_idx, db_path) in slot_paths.iter().cloned().enumerate() {
        let exe_clone = exe.clone();
        let completed_clone = Arc::clone(&completed);

        let handle = thread::spawn(move || {
            let mut rng = rand::thread_rng();
            let mut prev_rows = 0usize;

            for local_cycle in 0..cycles_per_slot {
                let global_cycle = slot_idx * cycles_per_slot + local_cycle;
                let mut child = Command::new(&exe_clone)
                    .arg("--exact")
                    .arg("acid_fuzz_worker")
                    .arg("--nocapture")
                    .env(WORKER_ENV_DB, &db_path)
                    .env(WORKER_ENV_CYCLE, global_cycle.to_string())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null())
                    .spawn()
                    .expect("spawn acid_fuzz_worker child process");

                // Wait for worker READY marker so we always kill it actively mid-write.
                if let Some(stdout) = child.stdout.take() {
                    let mut reader = BufReader::new(stdout);
                    let mut line = String::new();
                    loop {
                        line.clear();
                        match reader.read_line(&mut line) {
                            Ok(0) => break,
                            Ok(_) if line.contains(WORKER_READY_MARKER) => break,
                            Ok(_) => continue,
                            Err(_) => break,
                        }
                    }
                }

                // Randomized 1–12ms write window before abrupt SIGKILL / TerminateProcess.
                let kill_delay_ms = rng.gen_range(1..=12);
                thread::sleep(Duration::from_millis(kill_delay_ms));

                // Sends SIGKILL on Unix and TerminateProcess on Windows.
                let _ = child.kill();
                let _ = child.wait();

                // Reopen & verify durability/integrity on every single crash cycle!
                let recovered_rows = verify_slot_integrity_sync(&db_path);
                assert!(
                    recovered_rows >= prev_rows,
                    "Committed row count regressed on slot {slot_idx} cycle {local_cycle}: {recovered_rows} < {prev_rows}"
                );
                prev_rows = recovered_rows;

                completed_clone.fetch_add(1, Ordering::Relaxed);
            }
        });
        handles.push(handle);
    }

    for h in handles {
        h.join().expect("acid fuzz worker thread panicked");
    }

    let elapsed = start.elapsed();
    let total_kills = completed.load(Ordering::SeqCst);
    assert_eq!(total_kills, total_expected);

    // Final DataFusion SQL COUNT(*) + full integrity pass across every slot .tsr file.
    let claims = worker_admin_claims();
    let mut grand_total_rows = 0usize;
    let mut grand_total_dblets = 0usize;

    for db_path in &slot_paths {
        let engine = PlaneAEngine::open(db_path).expect("final reopen after SIGKILL storm");
        let raw_count = engine
            .storage
            .scan_prefix("ledger", "")
            .expect("final scan_prefix")
            .len();

        let query_res = engine
            .query
            .execute_readonly("SELECT COUNT(*) AS cnt FROM ledger", &claims)
            .await
            .expect("DataFusion SELECT COUNT(*) failed after SIGKILL storm");

        let df_count = query_res
            .rows
            .first()
            .and_then(|r| r.get("cnt"))
            .and_then(|v| v.as_u64())
            .expect("COUNT(*) result missing") as usize;

        assert_eq!(
            df_count, raw_count,
            "DataFusion COUNT(*) ({df_count}) diverged from redb row count ({raw_count})"
        );
        grand_total_rows += df_count;
        grand_total_dblets += engine
            .list_all_dblets()
            .expect("list_all_dblets failed after SIGKILL")
            .len();
    }

    println!(
        "[Gate 2.1] ACID SIGKILL Crash-Fuzzing PASSED: {total_kills} abrupt kills across {PARALLEL_SLOTS} databases in {:.2}s | recovered {grand_total_rows} committed rows & {grand_total_dblets} intact DBlets with 0 corruptions.",
        elapsed.as_secs_f64()
    );
}

/// Deterministic concurrent multi-thread ACID write + live hot snapshot integrity test.
#[tokio::test]
async fn test_concurrent_multithread_acid_writes_and_hot_snapshot() {
    let dir = tempdir().expect("create tempdir");
    let db_path = dir.path().join("concurrent.tsr");
    let engine = Arc::new(PlaneAEngine::open(&db_path).expect("open concurrent.tsr"));

    engine
        .schema
        .apply_ddl(common::FINANCE_SCHEMA_DDL)
        .expect("apply schema");

    let admin = common::admin_claims();
    common::insert_row(
        &engine,
        &admin,
        "vendors",
        json!({"id": "v-shared", "name": "Shared Vendor", "email": "shared@acme.test", "region": "accra"}),
    );

    let writers = 6usize;
    let rows_per_writer = 25usize;
    let done = Arc::new(AtomicBool::new(false));
    let mut write_handles = Vec::with_capacity(writers);

    for w in 0..writers {
        let eng = Arc::clone(&engine);
        let adm = admin.clone();
        write_handles.push(thread::spawn(move || {
            for i in 0..rows_per_writer {
                let id = format!("inv-w{w}-i{i}");
                common::insert_row(
                    &eng,
                    &adm,
                    "invoices",
                    json!({
                        "id": id,
                        "vendor_id": "v-shared",
                        "owner_id": format!("user-{w}"),
                        "amount": ((i + 1) * 100) as f64,
                        "status": "pending",
                        "due_date": "2026-06-01"
                    }),
                );
            }
        }));
    }

    // Concurrently capture multiple hot `.tsr` snapshots while writers hammer ACID commits.
    let snap_dir = dir.path().to_path_buf();
    let snap_eng = Arc::clone(&engine);
    let snap_done = Arc::clone(&done);
    let snap_handle = thread::spawn(move || {
        let mut snapshots = Vec::new();
        let mut idx = 0usize;
        while !snap_done.load(Ordering::Relaxed) || idx < 3 {
            let dest = snap_dir.join(format!("hot_snap_{idx}.tsr"));
            snap_eng.storage.snapshot(&dest).unwrap_or_else(|e| {
                panic!("Hot snapshot #{idx} failed under concurrent writes: {e}")
            });
            snapshots.push(dest);
            idx += 1;
            if idx >= 8 {
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
        snapshots
    });

    for h in write_handles {
        h.join().expect("writer thread panicked");
    }
    done.store(true, Ordering::Relaxed);
    let snapshot_paths = snap_handle.join().expect("snapshot thread panicked");

    // Verify all expected rows committed cleanly in the primary database.
    let final_res = engine
        .query
        .execute_readonly("SELECT COUNT(*) AS cnt FROM invoices", &admin)
        .await
        .expect("query primary DB");
    let final_cnt = final_res.rows[0]["cnt"].as_u64().unwrap() as usize;
    assert_eq!(final_cnt, writers * rows_per_writer);

    // Verify every hot snapshot opens cleanly as an independent valid `.tsr` database.
    for snap_path in &snapshot_paths {
        let snap_engine = PlaneAEngine::open(snap_path).unwrap_or_else(|e| {
            panic!("Failed to open hot snapshot '{}': {e}", snap_path.display())
        });
        let res = snap_engine
            .query
            .execute_readonly("SELECT COUNT(*) AS cnt FROM invoices", &admin)
            .await
            .expect("query hot snapshot");
        let cnt = res.rows[0]["cnt"].as_u64().unwrap() as usize;
        assert!(
            cnt <= writers * rows_per_writer,
            "Snapshot row count {cnt} exceeded committed ceiling"
        );
    }
}
