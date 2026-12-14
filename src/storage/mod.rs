//! Plane A Storage Engine (`RedbProvider`, persistent B-Tree secondary indexes, & hot `.tsr` snapshots).
//! Owned by Agent 1 (Plane A Core). Zero imports from `ai/`, `skills/`, or `mcp/`.

pub mod buckets;
mod indexes;
pub mod maintenance;
mod redb_provider;
pub mod vault;

pub use buckets::{
    mime_matches_pattern, normalize_mime, normalize_object_path, sanitize_download_filename,
    should_force_attachment, sniff_dangerous_mime, validate_bucket_name, BucketConfig,
    BucketManager, BucketUsageSummary, SignedUrlToken, StorageOpError, StorageOpResult,
    StoredObjectMeta, BLOB_CHUNKS_TABLE, BLOB_CHUNK_SIZE, BLOB_REFS_TABLE, BUCKETS_TABLE,
    DEFAULT_MAX_FILE_BYTES, DEFAULT_QUOTA_BYTES, DEFAULT_SIGNED_URL_TTL_SECS,
    MAX_SIGNED_URL_TTL_SECS, OBJECTS_TABLE,
};
pub use indexes::{
    encode_index_key, encode_index_value, encode_row_index_key, index_table_name, IndexDef,
    IndexManager, IndexStats, META_INDEXES_KEY,
};
pub use maintenance::{
    collect_storage_metrics, sha256_file_hex, validate_backup_dir, validate_backup_dir_confined,
    BackupManager, BackupResult, IndexStorageMetric, StorageDiagnostics, TableStorageMetric,
};
pub use redb_provider::{CompactionReport, RedbProvider, RedbTx, META_SCHEMA_KEY, META_TABLE};
pub use vault::{
    derive_vault_master_key, VaultEntry, VaultManager, VaultSecretSummary, VAULT_KEY_ENV,
    VAULT_TABLE, VAULT_URI_PREFIX,
};
