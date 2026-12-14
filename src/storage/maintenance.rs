//! Plane A Storage Maintenance: Rotating Hot `.tsr` Backups with SHA-256 Integrity
//! Verification (`ITEM-09`) and Live Storage/Index/Cache Telemetry Diagnostics.
//!
//! Strictly Plane A: zero imports from `ai/`, `skills/`, or `mcp/`.

use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::contracts::{
    generate_trace_id, is_system_table, AuditActionType, AuditEvent, StorageProvider, TesseraError,
    TesseraResult,
};
use crate::storage::{
    index_table_name, BucketManager, IndexManager, RedbProvider, BUCKETS_TABLE, OBJECTS_TABLE,
};

static BACKUP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Per-table storage & index telemetry snapshot.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TableStorageMetric {
    pub name: String,
    pub row_count: usize,
    pub approx_bytes: u64,
    pub index_count: usize,
}

/// Per-index B-Tree telemetry snapshot.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexStorageMetric {
    pub table_name: String,
    pub index_name: String,
    pub unique: bool,
    pub columns: Vec<String>,
    pub entry_count: usize,
    pub approx_bytes: u64,
}

/// Complete per-DB storage, cache, and connection diagnostics (`/_admin/health`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StorageDiagnostics {
    pub db_filename: String,
    pub file_size_bytes: u64,
    pub schema_version: u64,
    pub policy_epoch: u64,
    pub total_rows: usize,
    pub tables: Vec<TableStorageMetric>,
    pub indexes: Vec<IndexStorageMetric>,
    pub bucket_count: usize,
    pub blob_object_count: usize,
    pub total_blob_bytes: u64,
    pub arrow_cache_hits: u64,
    pub arrow_cache_misses: u64,
    pub dblet_cache_hits: u64,
    pub active_sse_subscribers: usize,
    pub active_pgwire_connections: usize,
    pub uptime_secs: u64,
}

/// Result of a verified rotating hot `.tsr` backup run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupResult {
    pub filename: String,
    pub path: String,
    pub size_bytes: u64,
    pub sha256_hex: String,
    pub verified: bool,
    pub pruned_files: Vec<String>,
}

/// Validates a relative backup destination directory, rejecting empty strings, NUL bytes,
/// `..` traversal, and absolute paths.
pub fn validate_backup_dir(raw: &str) -> TesseraResult<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return Err(TesseraError::InvalidInput(
            "Backup destination directory cannot be empty or contain NUL bytes".into(),
        ));
    }
    let path = PathBuf::from(trimmed);
    if path.is_absolute() {
        return Err(TesseraError::Forbidden(
            "Backup destination directory must be relative to the database backup root (absolute paths are not permitted)"
                .into(),
        ));
    }
    for comp in path.components() {
        if matches!(
            comp,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        ) {
            return Err(TesseraError::Forbidden(
                "Backup destination directory cannot contain '..' traversal or root/drive prefixes"
                    .into(),
            ));
        }
    }
    Ok(path)
}

/// Confines Admin UI / scheduled backup destinations strictly inside
/// `<db_parent>/<db_stem>_backups/` (canonicalized containment check).
pub fn validate_backup_dir_confined(raw: &str, db_path: &Path) -> TesseraResult<PathBuf> {
    let rel = validate_backup_dir(raw)?;
    let parent = db_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let stem = db_path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("tessera");
    let root = parent.join(format!("{stem}_backups"));
    std::fs::create_dir_all(&root).map_err(|e| {
        TesseraError::Storage(format!(
            "Failed to initialize backup root '{}': {e}",
            root.display()
        ))
    })?;
    let canon_root = std::fs::canonicalize(&root).map_err(|e| {
        TesseraError::Storage(format!(
            "Failed to canonicalize backup root '{}': {e}",
            root.display()
        ))
    })?;

    let trimmed = raw.trim();
    let target = if trimmed == "." || trimmed == "backups" {
        canon_root.clone()
    } else {
        canon_root.join(&rel)
    };
    std::fs::create_dir_all(&target).map_err(|e| {
        TesseraError::Storage(format!(
            "Failed to create backup directory '{}': {e}",
            target.display()
        ))
    })?;
    let canon_target = std::fs::canonicalize(&target).map_err(|e| {
        TesseraError::Storage(format!(
            "Failed to canonicalize backup directory '{}': {e}",
            target.display()
        ))
    })?;
    if !canon_target.starts_with(&canon_root) {
        return Err(TesseraError::Forbidden(
            "Backup destination escapes the confined database backup root".into(),
        ));
    }
    Ok(canon_target)
}

/// Computes the hex-encoded SHA-256 digest of a file on disk.
pub fn sha256_file_hex(path: &Path) -> TesseraResult<String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).map_err(|e| {
        TesseraError::Storage(format!(
            "Failed to open '{}' for SHA-256 verification: {e}",
            path.display()
        ))
    })?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65_536];
    loop {
        let n = file.read(&mut buf).map_err(|e| {
            TesseraError::Storage(format!(
                "Failed reading '{}' for SHA-256 verification: {e}",
                path.display()
            ))
        })?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// Collects live per-table, per-index, and blob storage metrics from `RedbProvider` + `IndexManager`.
#[allow(clippy::too_many_arguments)]
pub fn collect_storage_metrics(
    storage: &RedbProvider,
    indexes: &IndexManager,
    buckets: &BucketManager,
    policy_epoch: u64,
    arrow_cache_hits: u64,
    arrow_cache_misses: u64,
    dblet_cache_hits: u64,
    active_sse_subscribers: usize,
    active_pgwire_connections: usize,
    uptime_secs: u64,
) -> TesseraResult<StorageDiagnostics> {
    let schema = storage.introspect_schema()?;
    let idx_defs = indexes.list_indexes()?;

    let mut tables = Vec::with_capacity(schema.tables.len());
    let mut total_rows = 0usize;
    for tbl in &schema.tables {
        if is_system_table(&tbl.name) {
            continue;
        }
        let entries = storage.scan_prefix(&tbl.name, "")?;
        let row_count = entries.len();
        let approx_bytes: u64 = entries
            .iter()
            .map(|(k, v)| (k.len() + v.len()) as u64)
            .sum();
        let index_count = idx_defs
            .iter()
            .filter(|i| i.table.eq_ignore_ascii_case(&tbl.name))
            .count();
        total_rows += row_count;
        tables.push(TableStorageMetric {
            name: tbl.name.clone(),
            row_count,
            approx_bytes,
            index_count,
        });
    }

    let mut index_metrics = Vec::with_capacity(idx_defs.len());
    for def in &idx_defs {
        let phys = index_table_name(&def.table, &def.name);
        let entries = storage.scan_prefix(&phys, "")?;
        let entry_count = entries.len();
        let approx_bytes: u64 = entries
            .iter()
            .map(|(k, v)| (k.len() + v.len()) as u64)
            .sum();
        index_metrics.push(IndexStorageMetric {
            table_name: def.table.clone(),
            index_name: def.name.clone(),
            unique: def.unique,
            columns: def.columns.clone(),
            entry_count,
            approx_bytes,
        });
    }

    let bucket_count = storage.count_entries(BUCKETS_TABLE).unwrap_or(0);
    let blob_object_count = storage.count_entries(OBJECTS_TABLE).unwrap_or(0);
    let total_blob_bytes: u64 = buckets
        .list_bucket_summaries()
        .unwrap_or_default()
        .into_iter()
        .map(|u| u.used_bytes)
        .sum();

    let db_filename = storage
        .path()
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("tessera.tsr")
        .to_string();

    Ok(StorageDiagnostics {
        db_filename,
        file_size_bytes: storage.file_size_bytes(),
        schema_version: schema.schema_version,
        policy_epoch,
        total_rows,
        tables,
        indexes: index_metrics,
        bucket_count,
        blob_object_count,
        total_blob_bytes,
        arrow_cache_hits,
        arrow_cache_misses,
        dblet_cache_hits,
        active_sse_subscribers,
        active_pgwire_connections,
        uptime_secs,
    })
}

/// Manages crash-safe rotating hot `.tsr` backups with SHA-256 verification BEFORE rotation.
pub struct BackupManager;

impl BackupManager {
    /// Creates a timestamped hot `.tsr` snapshot in `dest_dir`, writes `<file>.sha256`,
    /// verifies both the SHA-256 digest AND `RedbProvider::open` integrity BEFORE pruning
    /// any older backups beyond `retention_count`, and logs an `_ai_audit` event.
    pub fn run_rotating_backup(
        storage: &RedbProvider,
        dest_dir: &Path,
        retention_count: usize,
    ) -> TesseraResult<BackupResult> {
        let keep = retention_count.clamp(1, 365);
        std::fs::create_dir_all(dest_dir).map_err(|e| {
            TesseraError::Storage(format!(
                "Failed to create backup directory '{}': {e}",
                dest_dir.display()
            ))
        })?;

        let db_stem = storage
            .path()
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("tessera");
        let seq = BACKUP_SEQ.fetch_add(1, Ordering::Relaxed) % 10_000;
        let ts = Utc::now().format("%Y%m%dT%H%M%SZ");
        let filename = format!("{db_stem}-{ts}-{seq:04}.tsr");
        let snap_path = dest_dir.join(&filename);
        let sha_path = dest_dir.join(format!("{filename}.sha256"));

        // 1. Take Windows/Linux-safe hot `.tsr` snapshot
        storage.snapshot(&snap_path)?;

        // 2. Compute SHA-256 & write sidecar manifest
        let sha256_hex = match sha256_file_hex(&snap_path) {
            Ok(h) => h,
            Err(e) => {
                let _ = std::fs::remove_file(&snap_path);
                return Err(e);
            }
        };
        let manifest_line = format!("{sha256_hex}  {filename}\n");
        if let Err(e) = std::fs::write(&sha_path, manifest_line.as_bytes()) {
            let _ = std::fs::remove_file(&snap_path);
            return Err(TesseraError::Storage(format!(
                "Failed writing SHA-256 manifest '{}': {e}",
                sha_path.display()
            )));
        }

        // 3. Verify integrity BEFORE deleting any older retained backups!
        let verify_res: TesseraResult<()> = (|| {
            let recheck = sha256_file_hex(&snap_path)?;
            if recheck != sha256_hex {
                return Err(TesseraError::Storage(
                    "Backup SHA-256 verification mismatch".into(),
                ));
            }
            // Verify readability strictly read-only without mutating snapshot bytes or SHA-256
            RedbProvider::verify_readonly(&snap_path)?;
            Ok(())
        })();

        if let Err(err) = verify_res {
            let _ = std::fs::remove_file(&snap_path);
            let _ = std::fs::remove_file(&sha_path);
            return Err(err);
        }

        let size_bytes = std::fs::metadata(&snap_path).map(|m| m.len()).unwrap_or(0);

        // 4. Prune oldest backups beyond `keep` ONLY after verification succeeded
        let prefix = format!("{db_stem}-");
        let mut backups: Vec<String> = Vec::new();
        if let Ok(entries) = std::fs::read_dir(dest_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if !p.is_file() {
                    continue;
                }
                if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
                    if name.starts_with(&prefix) && name.ends_with(".tsr") {
                        backups.push(name.to_string());
                    }
                }
            }
        }
        // Lexicographical descending sort works cleanly because timestamps are `YYYYMMDDTHHMMSSZ-seq`
        backups.sort_by(|a, b| b.cmp(a));

        let mut pruned_files = Vec::new();
        for old_name in backups.into_iter().skip(keep) {
            let old_tsr = dest_dir.join(&old_name);
            let old_sha = dest_dir.join(format!("{old_name}.sha256"));
            if std::fs::remove_file(&old_tsr).is_ok() {
                pruned_files.push(old_name);
            }
            let _ = std::fs::remove_file(&old_sha);
        }

        // 5. Log audit event
        let audit = AuditEvent::new(
            generate_trace_id(),
            Some("system:backup".into()),
            AuditActionType::ImportExport,
            json!({
                "action": "rotating_backup",
                "filename": filename,
                "size_bytes": size_bytes,
                "sha256": sha256_hex,
                "retention_count": keep,
                "pruned_count": pruned_files.len(),
            }),
        );
        let _ = storage.write_audit(&audit);

        Ok(BackupResult {
            filename,
            path: snap_path.display().to_string(),
            size_bytes,
            sha256_hex,
            verified: true,
            pruned_files,
        })
    }
}
