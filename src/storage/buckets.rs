//! ITEM-08: Per-DB Object & File Storage Buckets (`_ai_buckets`, `_ai_objects`, `_ai_blob_chunks`)
//! with Content-Addressed 256 KB Chunk Deduplication, Ref-Counted ACID Garbage Collection,
//! Strict Path Hygiene, MIME/Quota Enforcement, and Constant-Time HMAC-SHA256 Signed URLs.
//!
//! Strictly Plane A: zero imports from Plane B modules (Gate 1.1).
//! Strictly per-DB isolated inside the owning `.tsr` file (Rule 9) and automatically captured by
//! `RedbProvider::snapshot()`.

use std::collections::HashMap;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::contracts::{
    generate_trace_id, AuditActionType, AuditEvent, SessionClaims, StorageProvider, TesseraError,
};
use crate::storage::{RedbProvider, VaultManager};

/// Internal `redb` table holding per-DB `BucketConfig` definitions (protected by `is_system_table`).
pub const BUCKETS_TABLE: &str = "_ai_buckets";
/// Internal `redb` table holding per-object metadata keyed by `"{bucket}/{normalized_path}"`.
pub const OBJECTS_TABLE: &str = "_ai_objects";
/// Internal `redb` table holding raw content-addressed chunks keyed by `"{chunk_sha256_hex}"`.
pub const BLOB_CHUNKS_TABLE: &str = "_ai_blob_chunks";
/// Internal `redb` table holding 8-byte little-endian `u64` refcounts keyed by `"{chunk_sha256_hex}"`.
pub const BLOB_REFS_TABLE: &str = "_ai_blob_chunk_refs";
/// Internal `_ai_settings` key storing the per-DB random 32-byte HMAC signing key (hex).
pub const STORAGE_SIGNING_KEY_SETTING: &str = "storage_signing_key";
/// Optional Vault secret name that overrides the auto-generated per-DB signing key when unlocked.
pub const STORAGE_SIGNING_VAULT_SECRET: &str = "_tessera_storage_signing_key";

/// Fixed chunk size for content-addressed blob storage (`256 KB`).
pub const BLOB_CHUNK_SIZE: usize = 256 * 1024;
/// Default max single-file upload size (`10 MB`).
pub const DEFAULT_MAX_FILE_BYTES: u64 = 10 * 1024 * 1024;
/// Default per-bucket total quota (`250 MB`).
pub const DEFAULT_QUOTA_BYTES: u64 = 250 * 1024 * 1024;
/// Maximum allowed signed URL TTL (`24 hours`).
pub const MAX_SIGNED_URL_TTL_SECS: u64 = 86_400;
/// Default signed URL TTL (`5 minutes`).
pub const DEFAULT_SIGNED_URL_TTL_SECS: u64 = 300;

/// Typed storage operation error preserving exact HTTP status mapping (`400`, `403`, `404`, `413`, `415`)
/// without modifying `src/contracts.rs` (Gate 1.2).
#[derive(Debug, thiserror::Error)]
pub enum StorageOpError {
    #[error("Invalid storage input: {0}")]
    InvalidInput(String),
    #[error("Storage access denied: {0}")]
    Forbidden(String),
    #[error("Storage resource not found: {0}")]
    NotFound(String),
    #[error("Storage payload or quota exceeded: {0}")]
    PayloadTooLarge(String),
    #[error("Unsupported media type: {0}")]
    UnsupportedMediaType(String),
    #[error("Storage engine error: {0}")]
    Internal(#[from] TesseraError),
}

impl From<StorageOpError> for TesseraError {
    fn from(err: StorageOpError) -> Self {
        match err {
            StorageOpError::InvalidInput(m) => TesseraError::InvalidInput(m),
            StorageOpError::Forbidden(m) => TesseraError::Forbidden(m),
            StorageOpError::NotFound(m) => TesseraError::NotFound(m),
            StorageOpError::PayloadTooLarge(m) => TesseraError::InvalidInput(m),
            StorageOpError::UnsupportedMediaType(m) => TesseraError::InvalidInput(m),
            StorageOpError::Internal(e) => e,
        }
    }
}

pub type StorageOpResult<T> = Result<T, StorageOpError>;

/// Per-DB storage bucket configuration persisted inside `_ai_buckets`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BucketConfig {
    pub name: String,
    #[serde(default, alias = "public")]
    pub is_public: bool,
    #[serde(default = "default_max_file_bytes")]
    pub max_file_bytes: u64,
    #[serde(default = "default_quota_bytes", alias = "max_bucket_bytes")]
    pub quota_bytes: u64,
    #[serde(default)]
    pub allowed_mime_types: Vec<String>,
    #[serde(default)]
    pub read_roles: Vec<String>,
    #[serde(default)]
    pub write_roles: Vec<String>,
    #[serde(default = "now_rfc3339")]
    pub created_at: String,
}

fn default_max_file_bytes() -> u64 {
    DEFAULT_MAX_FILE_BYTES
}

fn default_quota_bytes() -> u64 {
    DEFAULT_QUOTA_BYTES
}

fn now_rfc3339() -> String {
    Utc::now().to_rfc3339()
}

/// Stored object metadata persisted in `_ai_objects` under `"{bucket}/{normalized_path}"`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredObjectMeta {
    pub bucket: String,
    pub path: String,
    pub content_type: String,
    pub size_bytes: u64,
    pub sha256_hex: String,
    pub chunk_count: usize,
    pub chunk_hashes: Vec<String>,
    pub owner_user_id: String,
    pub owner_role_id: String,
    pub created_at: String,
    pub updated_at: String,
}

/// Aggregate usage statistics for a bucket (used in Admin UI and quota checks).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BucketUsageSummary {
    pub bucket: BucketConfig,
    pub object_count: usize,
    pub used_bytes: u64,
}

/// Signed time-limited download token payload.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignedUrlToken {
    pub bucket: String,
    pub path: String,
    pub exp: i64,
    pub expires_at: String,
    pub sig: String,
}

/// Validates a bucket name: `[a-z0-9][a-z0-9_-]{0,62}`.
pub fn validate_bucket_name(raw: &str) -> StorageOpResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 63 {
        return Err(StorageOpError::InvalidInput(
            "Bucket name must be 1..=63 characters".into(),
        ));
    }
    let bytes = trimmed.as_bytes();
    if !(bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit()) {
        return Err(StorageOpError::InvalidInput(
            "Bucket name must start with a lowercase ASCII letter or digit".into(),
        ));
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_' || *b == b'-')
    {
        return Err(StorageOpError::InvalidInput(
            "Bucket name may only contain [a-z0-9_-]".into(),
        ));
    }
    Ok(trimmed.to_string())
}

/// Strict path hygiene normalizer rejecting traversal (`..`, `.`), leading `/`, `\`,
/// NUL/control characters, Windows drive colons (`:`), empty segments, and segments > 255 bytes.
pub fn normalize_object_path(raw: &str) -> StorageOpResult<String> {
    if raw.is_empty() {
        return Err(StorageOpError::InvalidInput(
            "Object path cannot be empty".into(),
        ));
    }
    if raw.len() > 1024 {
        return Err(StorageOpError::InvalidInput(
            "Object path exceeds 1024 bytes".into(),
        ));
    }
    if raw.starts_with('/') || raw.ends_with('/') {
        return Err(StorageOpError::InvalidInput(
            "Object path must not have leading or trailing '/'".into(),
        ));
    }
    if raw.contains('\\') || raw.contains(':') {
        return Err(StorageOpError::InvalidInput(
            "Object path must not contain backslashes or ':'".into(),
        ));
    }
    if raw.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(StorageOpError::InvalidInput(
            "Object path contains forbidden NUL or control characters".into(),
        ));
    }

    let mut clean_segments = Vec::new();
    for seg in raw.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(StorageOpError::InvalidInput(format!(
                "Invalid path segment '{}' (traversal or empty segment rejected)",
                seg
            )));
        }
        if seg.len() > 255 {
            return Err(StorageOpError::InvalidInput(
                "Object path segment exceeds 255 bytes".into(),
            ));
        }
        clean_segments.push(seg);
    }

    if clean_segments.is_empty() {
        return Err(StorageOpError::InvalidInput(
            "Object path must contain at least one filename segment".into(),
        ));
    }
    Ok(clean_segments.join("/"))
}

/// Extracts base MIME type (`"text/html; charset=utf-8"` -> `"text/html"`).
pub fn normalize_mime(raw: &str) -> String {
    let base = raw.split(';').next().unwrap_or("").trim();
    if base.is_empty() {
        "application/octet-stream".to_string()
    } else {
        base.to_ascii_lowercase()
    }
}

/// Inspects the leading bytes of an uploaded payload to detect disguised active web content
/// (`text/html`, `image/svg+xml`, `application/xhtml+xml`) even if the client lies about `Content-Type`.
pub fn sniff_dangerous_mime(payload: &[u8]) -> Option<&'static str> {
    let probe_len = payload.len().min(1024);
    let mut slice = &payload[..probe_len];
    // Strip UTF-8 BOM if present
    if slice.starts_with(&[0xEF, 0xBB, 0xBF]) {
        slice = &slice[3..];
    }
    let Ok(text) = std::str::from_utf8(slice) else {
        return None;
    };
    let lower = text.trim_start().to_ascii_lowercase();
    if lower.starts_with("<!doctype html")
        || lower.starts_with("<html")
        || lower.starts_with("<script")
        || lower.starts_with("<head")
        || lower.starts_with("<body")
        || lower.contains("<script")
    {
        return Some("text/html");
    }
    if lower.starts_with("<svg")
        || (lower.starts_with("<?xml") && lower.contains("<svg"))
        || lower.contains("<svg ")
    {
        return Some("image/svg+xml");
    }
    if lower.starts_with("<?xml") && lower.contains("xhtml") {
        return Some("application/xhtml+xml");
    }
    None
}

/// Returns `true` if a MIME type matches an allowlist entry (exact or `type/*` prefix or `*/*`).
pub fn mime_matches_pattern(mime: &str, pattern: &str) -> bool {
    let m = normalize_mime(mime);
    let p = normalize_mime(pattern);
    if p == "*" || p == "*/*" {
        return true;
    }
    if let Some(prefix) = p.strip_suffix("/*") {
        return m.split('/').next().map(|t| t == prefix).unwrap_or(false);
    }
    m == p
}

/// Returns `true` if a response MUST carry `Content-Disposition: attachment` to prevent inline
/// browser execution or active content rendering on Tessera's origin.
pub fn should_force_attachment(content_type: &str, payload: &[u8]) -> bool {
    let mime = normalize_mime(content_type);
    if sniff_dangerous_mime(payload).is_some() {
        return true;
    }
    let explicitly_dangerous = matches!(
        mime.as_str(),
        "text/html"
            | "image/svg+xml"
            | "application/javascript"
            | "text/javascript"
            | "application/x-javascript"
            | "application/xhtml+xml"
            | "text/xml"
            | "application/xml"
    );
    if explicitly_dangerous {
        return true;
    }
    // Only safe, non-scriptable passive media may render inline; everything else downloads as attachment.
    !matches!(
        mime.as_str(),
        "image/png" | "image/jpeg" | "image/webp" | "image/gif" | "application/pdf" | "text/plain"
    )
}

/// Sanitizes an object path's leaf filename for safe `Content-Disposition: attachment; filename="..."`.
pub fn sanitize_download_filename(path: &str) -> String {
    let leaf = path.rsplit('/').next().unwrap_or("download");
    let cleaned: String = leaf
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(*c, '.' | '_' | '-' | ' '))
        .take(128)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "download".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Pure-Rust RFC 2104 HMAC-SHA256 helper (kept inside Plane A to preserve Gate 1.1).
fn hmac_sha256_plane_a(key: &[u8], msg: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut k_block = [0u8; BLOCK];
    if key.len() > BLOCK {
        let digest = Sha256::digest(key);
        k_block[..32].copy_from_slice(&digest);
    } else {
        k_block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36u8; BLOCK];
    let mut opad = [0x5cu8; BLOCK];
    for i in 0..BLOCK {
        ipad[i] ^= k_block[i];
        opad[i] ^= k_block[i];
    }

    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(msg);
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    let out = outer.finalize();

    let mut res = [0u8; 32];
    res.copy_from_slice(&out);
    res
}

fn sha256_bytes_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

fn decode_refcount(bytes: Option<Vec<u8>>) -> u64 {
    match bytes {
        Some(ref b) if b.len() == 8 => u64::from_le_bytes(b[..8].try_into().unwrap_or([0u8; 8])),
        _ => 0,
    }
}

/// Plane A per-DB Object Storage Bucket Manager.
pub struct BucketManager {
    storage: Arc<RedbProvider>,
    vault: Arc<VaultManager>,
}

impl BucketManager {
    pub fn new(storage: Arc<RedbProvider>, vault: Arc<VaultManager>) -> Self {
        Self { storage, vault }
    }

    fn db_scope_label(&self) -> String {
        self.storage
            .path()
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("tessera.tsr")
            .to_string()
    }

    /// Creates or updates a storage bucket definition inside `_ai_buckets`.
    pub fn upsert_bucket(
        &self,
        mut cfg: BucketConfig,
        actor_user_id: Option<String>,
    ) -> StorageOpResult<BucketConfig> {
        cfg.name = validate_bucket_name(&cfg.name)?;
        if cfg.max_file_bytes == 0 {
            cfg.max_file_bytes = DEFAULT_MAX_FILE_BYTES;
        }
        if cfg.quota_bytes == 0 {
            cfg.quota_bytes = DEFAULT_QUOTA_BYTES;
        }
        if cfg.max_file_bytes > cfg.quota_bytes {
            return Err(StorageOpError::InvalidInput(
                "max_file_bytes cannot exceed bucket quota_bytes".into(),
            ));
        }
        cfg.allowed_mime_types = cfg
            .allowed_mime_types
            .into_iter()
            .map(|m| m.trim().to_ascii_lowercase())
            .filter(|m| !m.is_empty())
            .collect();
        cfg.read_roles = cfg
            .read_roles
            .into_iter()
            .map(|r| r.trim().to_string())
            .filter(|r| !r.is_empty())
            .collect();
        cfg.write_roles = cfg
            .write_roles
            .into_iter()
            .map(|r| r.trim().to_string())
            .filter(|r| !r.is_empty())
            .collect();

        if let Some(existing) = self
            .storage
            .get_json::<BucketConfig>(BUCKETS_TABLE, &cfg.name)?
        {
            cfg.created_at = existing.created_at;
        } else if cfg.created_at.trim().is_empty() {
            cfg.created_at = Utc::now().to_rfc3339();
        }

        self.storage.put_json(BUCKETS_TABLE, &cfg.name, &cfg)?;

        let audit = AuditEvent::new(
            generate_trace_id(),
            actor_user_id,
            AuditActionType::Mutation,
            json!({
                "action": "storage_bucket_upsert",
                "bucket": cfg.name,
                "is_public": cfg.is_public,
                "max_file_bytes": cfg.max_file_bytes,
                "quota_bytes": cfg.quota_bytes,
            }),
        );
        let _ = self.storage.write_audit(&audit);

        Ok(cfg)
    }

    pub fn get_bucket(&self, bucket_name: &str) -> StorageOpResult<BucketConfig> {
        let name = validate_bucket_name(bucket_name)?;
        self.storage
            .get_json::<BucketConfig>(BUCKETS_TABLE, &name)?
            .ok_or_else(|| StorageOpError::NotFound(format!("Bucket '{name}' not found")))
    }

    pub fn list_buckets(&self) -> StorageOpResult<Vec<BucketConfig>> {
        let mut buckets: Vec<BucketConfig> = self
            .storage
            .scan_json::<BucketConfig>(BUCKETS_TABLE, "")?
            .into_iter()
            .map(|(_, b)| b)
            .collect();
        buckets.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(buckets)
    }

    pub fn list_bucket_summaries(&self) -> StorageOpResult<Vec<BucketUsageSummary>> {
        let buckets = self.list_buckets()?;
        let mut out = Vec::with_capacity(buckets.len());
        for bucket in buckets {
            let prefix = format!("{}/", bucket.name);
            let objs = self
                .storage
                .scan_json::<StoredObjectMeta>(OBJECTS_TABLE, &prefix)?;
            let used_bytes = objs.iter().map(|(_, o)| o.size_bytes).sum();
            out.push(BucketUsageSummary {
                bucket,
                object_count: objs.len(),
                used_bytes,
            });
        }
        Ok(out)
    }

    /// Toggles a bucket's `is_public` flag.
    pub fn toggle_bucket_public(
        &self,
        bucket_name: &str,
        actor_user_id: Option<String>,
    ) -> StorageOpResult<BucketConfig> {
        let mut cfg = self.get_bucket(bucket_name)?;
        cfg.is_public = !cfg.is_public;
        self.upsert_bucket(cfg, actor_user_id)
    }

    /// Atomically deletes a bucket, all its objects, and garbage-collects all unreferenced chunks.
    pub fn delete_bucket(
        &self,
        bucket_name: &str,
        actor_user_id: Option<String>,
    ) -> StorageOpResult<bool> {
        let name = validate_bucket_name(bucket_name)?;
        let mut tx = self.storage.begin_tx()?;
        if tx.get(BUCKETS_TABLE, &name)?.is_none() {
            let _ = tx.rollback();
            return Ok(false);
        }

        let prefix = format!("{name}/");
        let entries = tx.scan_prefix(OBJECTS_TABLE, &prefix)?;
        let mut dec_counts: HashMap<String, u64> = HashMap::new();
        for (obj_key, raw) in &entries {
            if let Ok(meta) = serde_json::from_slice::<StoredObjectMeta>(raw) {
                for ch in meta.chunk_hashes {
                    *dec_counts.entry(ch).or_insert(0) += 1;
                }
            }
            let _ = tx.delete(OBJECTS_TABLE, obj_key)?;
        }

        for (chunk_hash, dec) in dec_counts {
            let cur = decode_refcount(tx.get(BLOB_REFS_TABLE, &chunk_hash)?);
            let next = cur.saturating_sub(dec);
            if next == 0 {
                let _ = tx.delete(BLOB_REFS_TABLE, &chunk_hash)?;
                let _ = tx.delete(BLOB_CHUNKS_TABLE, &chunk_hash)?;
            } else {
                tx.put(BLOB_REFS_TABLE, &chunk_hash, &next.to_le_bytes())?;
            }
        }

        let _ = tx.delete(BUCKETS_TABLE, &name)?;
        tx.commit()?;

        let audit = AuditEvent::new(
            generate_trace_id(),
            actor_user_id,
            AuditActionType::Mutation,
            json!({
                "action": "storage_bucket_delete",
                "bucket": name,
                "deleted_objects": entries.len(),
            }),
        );
        let _ = self.storage.write_audit(&audit);

        Ok(true)
    }

    /// Checks whether `claims` may upload/write into `bucket`.
    pub fn authorize_write(
        &self,
        bucket: &BucketConfig,
        claims: &SessionClaims,
    ) -> StorageOpResult<()> {
        if claims.is_admin {
            return Ok(());
        }
        if bucket.write_roles.is_empty()
            || bucket
                .write_roles
                .iter()
                .any(|r| r == "*" || r == &claims.role_id)
        {
            return Ok(());
        }
        Err(StorageOpError::Forbidden(format!(
            "Role '{}' is not authorized to write to bucket '{}'",
            claims.role_id, bucket.name
        )))
    }

    /// Checks whether `claims` may read `meta` inside `bucket`.
    pub fn can_read_object(
        &self,
        bucket: &BucketConfig,
        meta: &StoredObjectMeta,
        claims: Option<&SessionClaims>,
    ) -> bool {
        if bucket.is_public {
            return true;
        }
        let Some(c) = claims else {
            return false;
        };
        if c.is_admin || meta.owner_user_id == c.user_id {
            return true;
        }
        bucket
            .read_roles
            .iter()
            .any(|r| r == "*" || r == &c.role_id)
    }

    /// Atomically uploads (or overwrites) an object using content-addressed 256 KB chunks.
    pub fn put_object(
        &self,
        bucket_name: &str,
        raw_path: &str,
        payload: &[u8],
        declared_content_type: &str,
        claims: &SessionClaims,
    ) -> StorageOpResult<StoredObjectMeta> {
        let bucket = self.get_bucket(bucket_name)?;
        self.authorize_write(&bucket, claims)?;
        let path = normalize_object_path(raw_path)?;

        let size_bytes = payload.len() as u64;
        if size_bytes > bucket.max_file_bytes {
            return Err(StorageOpError::PayloadTooLarge(format!(
                "Object size ({} bytes) exceeds bucket '{}' max_file_bytes ({} bytes)",
                size_bytes, bucket.name, bucket.max_file_bytes
            )));
        }

        let content_type = normalize_mime(declared_content_type);
        if !bucket.allowed_mime_types.is_empty() {
            let declared_ok = bucket
                .allowed_mime_types
                .iter()
                .any(|p| mime_matches_pattern(&content_type, p));
            if !declared_ok {
                return Err(StorageOpError::UnsupportedMediaType(format!(
                    "MIME type '{}' is not allowed in bucket '{}'",
                    content_type, bucket.name
                )));
            }
            if let Some(sniffed) = sniff_dangerous_mime(payload) {
                let sniffed_ok = bucket
                    .allowed_mime_types
                    .iter()
                    .any(|p| mime_matches_pattern(sniffed, p));
                if !sniffed_ok {
                    return Err(StorageOpError::UnsupportedMediaType(format!(
                        "Payload content sniffed as '{}' which is disallowed in bucket '{}'",
                        sniffed, bucket.name
                    )));
                }
            }
        }

        let sha256_hex = sha256_bytes_hex(payload);
        let mut chunk_slices: Vec<(String, &[u8])> = Vec::new();
        let mut chunk_hashes: Vec<String> = Vec::new();
        for chunk in payload.chunks(BLOB_CHUNK_SIZE) {
            let h = sha256_bytes_hex(chunk);
            chunk_hashes.push(h.clone());
            chunk_slices.push((h, chunk));
        }

        let obj_key = format!("{}/{}", bucket.name, path);
        let now = Utc::now().to_rfc3339();

        let mut tx = self.storage.begin_tx()?;

        // Check existing object for ownership on overwrite + quota delta
        let existing_meta: Option<StoredObjectMeta> = tx
            .get(OBJECTS_TABLE, &obj_key)?
            .map(|raw| {
                serde_json::from_slice(&raw)
                    .map_err(|e| TesseraError::Storage(format!("Corrupt object metadata: {e}")))
            })
            .transpose()?;

        if let Some(ref existing) = existing_meta {
            if !claims.is_admin && existing.owner_user_id != claims.user_id {
                let _ = tx.rollback();
                return Err(StorageOpError::Forbidden(
                    "Cannot overwrite another user's object".into(),
                ));
            }
        }

        // Compute current bucket usage inside the same ACID tx
        let prefix = format!("{}/", bucket.name);
        let existing_entries = tx.scan_prefix(OBJECTS_TABLE, &prefix)?;
        let mut used_bytes: u64 = 0;
        for (k, raw) in existing_entries {
            if k == obj_key {
                continue;
            }
            if let Ok(m) = serde_json::from_slice::<StoredObjectMeta>(&raw) {
                used_bytes = used_bytes.saturating_add(m.size_bytes);
            }
        }
        if used_bytes.saturating_add(size_bytes) > bucket.quota_bytes {
            let _ = tx.rollback();
            return Err(StorageOpError::PayloadTooLarge(format!(
                "Upload ({} bytes) would exceed bucket '{}' quota ({} bytes used / {} bytes max)",
                size_bytes, bucket.name, used_bytes, bucket.quota_bytes
            )));
        }

        // Compute net refcount deltas per chunk hash (handles deduplication + overwrite GC cleanly)
        let mut deltas: HashMap<String, i64> = HashMap::new();
        let mut chunk_bytes_by_hash: HashMap<String, &[u8]> = HashMap::new();
        if let Some(ref existing) = existing_meta {
            for old_h in &existing.chunk_hashes {
                *deltas.entry(old_h.clone()).or_insert(0) -= 1;
            }
        }
        for (new_h, slice) in &chunk_slices {
            *deltas.entry(new_h.clone()).or_insert(0) += 1;
            chunk_bytes_by_hash.entry(new_h.clone()).or_insert(*slice);
        }

        for (chunk_hash, delta) in deltas {
            if delta == 0 {
                continue;
            }
            let cur = decode_refcount(tx.get(BLOB_REFS_TABLE, &chunk_hash)?);
            if delta > 0 {
                let next = cur.saturating_add(delta as u64);
                if cur == 0 {
                    if let Some(data) = chunk_bytes_by_hash.get(&chunk_hash) {
                        tx.put(BLOB_CHUNKS_TABLE, &chunk_hash, data)?;
                    }
                }
                tx.put(BLOB_REFS_TABLE, &chunk_hash, &next.to_le_bytes())?;
            } else {
                let dec = (-delta) as u64;
                let next = cur.saturating_sub(dec);
                if next == 0 {
                    let _ = tx.delete(BLOB_REFS_TABLE, &chunk_hash)?;
                    let _ = tx.delete(BLOB_CHUNKS_TABLE, &chunk_hash)?;
                } else {
                    tx.put(BLOB_REFS_TABLE, &chunk_hash, &next.to_le_bytes())?;
                }
            }
        }

        let meta = StoredObjectMeta {
            bucket: bucket.name.clone(),
            path: path.clone(),
            content_type,
            size_bytes,
            sha256_hex,
            chunk_count: chunk_hashes.len(),
            chunk_hashes,
            owner_user_id: existing_meta
                .as_ref()
                .map(|m| m.owner_user_id.clone())
                .unwrap_or_else(|| claims.user_id.clone()),
            owner_role_id: existing_meta
                .as_ref()
                .map(|m| m.owner_role_id.clone())
                .unwrap_or_else(|| claims.role_id.clone()),
            created_at: existing_meta
                .as_ref()
                .map(|m| m.created_at.clone())
                .unwrap_or_else(|| now.clone()),
            updated_at: now,
        };

        let meta_bytes = serde_json::to_vec(&meta)
            .map_err(|e| TesseraError::Storage(format!("Failed to serialize object meta: {e}")))?;
        tx.put(OBJECTS_TABLE, &obj_key, &meta_bytes)?;
        tx.commit()?;

        let audit = AuditEvent::new(
            generate_trace_id(),
            Some(claims.user_id.clone()),
            AuditActionType::Mutation,
            json!({
                "action": "storage_object_put",
                "bucket": meta.bucket,
                "path": meta.path,
                "size_bytes": meta.size_bytes,
                "chunk_count": meta.chunk_count,
            }),
        );
        let _ = self.storage.write_audit(&audit);

        Ok(meta)
    }

    /// Reads an object's metadata without loading its chunks.
    pub fn get_object_meta(
        &self,
        bucket_name: &str,
        raw_path: &str,
    ) -> StorageOpResult<StoredObjectMeta> {
        let bucket = validate_bucket_name(bucket_name)?;
        let path = normalize_object_path(raw_path)?;
        let key = format!("{bucket}/{path}");
        self.storage
            .get_json::<StoredObjectMeta>(OBJECTS_TABLE, &key)?
            .ok_or_else(|| StorageOpError::NotFound(format!("Object '{bucket}/{path}' not found")))
    }

    /// Reassembles all content-addressed chunks for an object.
    /// When `bypass_auth` is `true`, caller has already verified a valid HMAC signed token.
    pub fn get_object(
        &self,
        bucket_name: &str,
        raw_path: &str,
        claims: Option<&SessionClaims>,
        bypass_auth: bool,
    ) -> StorageOpResult<(StoredObjectMeta, Vec<u8>)> {
        let bucket = self.get_bucket(bucket_name)?;
        let path = normalize_object_path(raw_path)?;
        let key = format!("{}/{}", bucket.name, path);

        let meta = self
            .storage
            .get_json::<StoredObjectMeta>(OBJECTS_TABLE, &key)?
            .ok_or_else(|| {
                StorageOpError::NotFound(format!("Object '{}/{path}' not found", bucket.name))
            })?;

        if !bypass_auth && !self.can_read_object(&bucket, &meta, claims) {
            return Err(StorageOpError::Forbidden(format!(
                "Access denied for private object '{}/{}'",
                bucket.name, path
            )));
        }

        let mut payload = Vec::with_capacity(meta.size_bytes as usize);
        for chunk_hash in &meta.chunk_hashes {
            let chunk = self
                .storage
                .get(BLOB_CHUNKS_TABLE, chunk_hash)?
                .ok_or_else(|| {
                    TesseraError::Storage(format!(
                        "Missing blob chunk '{chunk_hash}' for '{}/{}'",
                        bucket.name, path
                    ))
                })?;
            payload.extend_from_slice(&chunk);
        }

        Ok((meta, payload))
    }

    /// Lists objects inside `bucket_name` matching optional `prefix`, strictly filtered to objects
    /// readable by `claims` (owner, role in `read_roles`, public bucket, or Admin).
    pub fn list_objects(
        &self,
        bucket_name: &str,
        prefix: Option<&str>,
        claims: Option<&SessionClaims>,
    ) -> StorageOpResult<Vec<StoredObjectMeta>> {
        let bucket = self.get_bucket(bucket_name)?;
        let clean_prefix = match prefix {
            Some(p) if !p.trim().is_empty() => {
                let p = p.trim();
                if p.contains("..") || p.contains('\\') || p.contains('\0') {
                    return Err(StorageOpError::InvalidInput("Invalid list prefix".into()));
                }
                format!("{}/{}", bucket.name, p.trim_start_matches('/'))
            }
            _ => format!("{}/", bucket.name),
        };

        let mut rows: Vec<StoredObjectMeta> = self
            .storage
            .scan_json::<StoredObjectMeta>(OBJECTS_TABLE, &clean_prefix)?
            .into_iter()
            .map(|(_, m)| m)
            .filter(|m| self.can_read_object(&bucket, m, claims))
            .collect();
        rows.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(rows)
    }

    /// Deletes an object (owner or Admin only) and atomically garbage-collects any chunks whose
    /// refcount reaches 0.
    pub fn delete_object(
        &self,
        bucket_name: &str,
        raw_path: &str,
        claims: &SessionClaims,
    ) -> StorageOpResult<bool> {
        let bucket = self.get_bucket(bucket_name)?;
        let path = normalize_object_path(raw_path)?;
        let key = format!("{}/{}", bucket.name, path);

        let mut tx = self.storage.begin_tx()?;
        let Some(raw) = tx.get(OBJECTS_TABLE, &key)? else {
            let _ = tx.rollback();
            return Ok(false);
        };
        let meta: StoredObjectMeta = serde_json::from_slice(&raw)
            .map_err(|e| TesseraError::Storage(format!("Corrupt object metadata: {e}")))?;

        if !claims.is_admin && meta.owner_user_id != claims.user_id {
            let _ = tx.rollback();
            return Err(StorageOpError::Forbidden(
                "Only the object owner or an Admin may delete this object".into(),
            ));
        }

        let mut dec_counts: HashMap<String, u64> = HashMap::new();
        for ch in &meta.chunk_hashes {
            *dec_counts.entry(ch.clone()).or_insert(0) += 1;
        }
        for (chunk_hash, dec) in dec_counts {
            let cur = decode_refcount(tx.get(BLOB_REFS_TABLE, &chunk_hash)?);
            let next = cur.saturating_sub(dec);
            if next == 0 {
                let _ = tx.delete(BLOB_REFS_TABLE, &chunk_hash)?;
                let _ = tx.delete(BLOB_CHUNKS_TABLE, &chunk_hash)?;
            } else {
                tx.put(BLOB_REFS_TABLE, &chunk_hash, &next.to_le_bytes())?;
            }
        }

        let _ = tx.delete(OBJECTS_TABLE, &key)?;
        tx.commit()?;

        let audit = AuditEvent::new(
            generate_trace_id(),
            Some(claims.user_id.clone()),
            AuditActionType::Mutation,
            json!({
                "action": "storage_object_delete",
                "bucket": bucket.name,
                "path": path,
            }),
        );
        let _ = self.storage.write_audit(&audit);

        Ok(true)
    }

    /// Returns total unique chunks currently stored in `_ai_blob_chunks` (for diagnostics & tests).
    pub fn chunk_count(&self) -> StorageOpResult<usize> {
        Ok(self.storage.scan_prefix(BLOB_CHUNKS_TABLE, "")?.len())
    }

    /// Loads or initializes the per-DB 32-byte HMAC signing key (prefers unlocked Vault secret
    /// `_tessera_storage_signing_key`, otherwise generates and persists a random 32-byte key in
    /// `_ai_settings["storage_signing_key"]`). Never uses a hardcoded default!
    fn signing_key_bytes(&self) -> StorageOpResult<[u8; 32]> {
        if self.vault.is_unlocked() {
            if let Ok(secret) = self.vault.get_secret(STORAGE_SIGNING_VAULT_SECRET) {
                let digest = Sha256::digest(secret.as_bytes());
                let mut key = [0u8; 32];
                key.copy_from_slice(&digest);
                return Ok(key);
            }
        }

        if let Some(hex_key) = self
            .storage
            .get_json::<String>("_ai_settings", STORAGE_SIGNING_KEY_SETTING)?
        {
            if let Ok(decoded) = hex::decode(hex_key.trim()) {
                if decoded.len() == 32 {
                    let mut key = [0u8; 32];
                    key.copy_from_slice(&decoded);
                    return Ok(key);
                }
            }
        }

        let mut fresh = [0u8; 32];
        rand::rngs::OsRng.fill_bytes(&mut fresh);
        let hex_key = hex::encode(fresh);
        self.storage
            .put_json("_ai_settings", STORAGE_SIGNING_KEY_SETTING, &hex_key)?;
        Ok(fresh)
    }

    /// Issues an HMAC-SHA256 signed download token bound to `(db, bucket, normalized_path, exp)`.
    pub fn issue_signed_token(
        &self,
        bucket_name: &str,
        raw_path: &str,
        ttl_secs: u64,
        claims: &SessionClaims,
    ) -> StorageOpResult<SignedUrlToken> {
        if ttl_secs == 0 || ttl_secs > MAX_SIGNED_URL_TTL_SECS {
            return Err(StorageOpError::InvalidInput(format!(
                "Signed URL expires_in must be between 1 and {MAX_SIGNED_URL_TTL_SECS} seconds"
            )));
        }
        let bucket = self.get_bucket(bucket_name)?;
        let path = normalize_object_path(raw_path)?;
        let meta = self.get_object_meta(&bucket.name, &path)?;
        if !self.can_read_object(&bucket, &meta, Some(claims)) {
            return Err(StorageOpError::Forbidden(format!(
                "Not authorized to sign object '{}/{}'",
                bucket.name, path
            )));
        }

        let key = self.signing_key_bytes()?;
        let exp_dt = Utc::now() + chrono::Duration::seconds(ttl_secs as i64);
        let exp = exp_dt.timestamp();
        let signing_input = format!(
            "{}\n{}\n{}\n{}",
            self.db_scope_label(),
            bucket.name,
            path,
            exp
        );
        let sig = hex::encode(hmac_sha256_plane_a(&key, signing_input.as_bytes()));

        Ok(SignedUrlToken {
            bucket: bucket.name,
            path,
            exp,
            expires_at: exp_dt.to_rfc3339(),
            sig,
        })
    }

    /// Verifies a signed download token in constant time (validating expiry, path hygiene, and HMAC).
    pub fn verify_signed_token(
        &self,
        bucket_name: &str,
        raw_path: &str,
        exp: i64,
        provided_sig: &str,
    ) -> StorageOpResult<String> {
        let bucket = validate_bucket_name(bucket_name)?;
        let path = normalize_object_path(raw_path)?;

        let now = Utc::now().timestamp();
        if now > exp {
            return Err(StorageOpError::Forbidden("Signed URL has expired".into()));
        }
        let trimmed_sig = provided_sig.trim().to_ascii_lowercase();
        if trimmed_sig.len() != 64 {
            return Err(StorageOpError::Forbidden(
                "Invalid signed URL signature".into(),
            ));
        }

        let key = self.signing_key_bytes()?;
        let signing_input = format!("{}\n{}\n{}\n{}", self.db_scope_label(), bucket, path, exp);
        let expected_sig = hex::encode(hmac_sha256_plane_a(&key, signing_input.as_bytes()));

        if !bool::from(expected_sig.as_bytes().ct_eq(trimmed_sig.as_bytes())) {
            return Err(StorageOpError::Forbidden(
                "Invalid signed URL signature".into(),
            ));
        }
        let _ = DateTime::from_timestamp(exp, 0);
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap as StdHashMap;
    use tempfile::tempdir;

    fn admin_claims() -> SessionClaims {
        SessionClaims {
            user_id: "u_admin".into(),
            email: "admin@test.local".into(),
            role_id: "admin".into(),
            is_admin: true,
            custom: StdHashMap::new(),
        }
    }

    fn user_claims(id: &str, role: &str) -> SessionClaims {
        SessionClaims {
            user_id: id.into(),
            email: format!("{id}@test.local"),
            role_id: role.into(),
            is_admin: false,
            custom: StdHashMap::new(),
        }
    }

    #[test]
    fn path_hygiene_and_mime_sniffing_block_traversal_and_disguised_html() {
        assert_eq!(
            normalize_object_path("invoices/2026/inv-01.pdf").unwrap(),
            "invoices/2026/inv-01.pdf"
        );
        for bad in [
            "",
            "/etc/passwd",
            "../secret.txt",
            "a/../../etc/passwd",
            "a\\b.txt",
            "C:/windows/win.ini",
            "bad\0file.txt",
            "dir//file.txt",
            "trailing/",
            "./dot.txt",
        ] {
            assert!(
                normalize_object_path(bad).is_err(),
                "expected path '{bad}' to be rejected"
            );
        }

        assert_eq!(
            sniff_dangerous_mime(b"<!DOCTYPE html><html><script>alert(1)</script></html>"),
            Some("text/html")
        );
        assert_eq!(
            sniff_dangerous_mime(
                b"<svg xmlns=\"http://www.w3.org/2000/svg\" onload=\"alert(1)\"/>"
            ),
            Some("image/svg+xml")
        );
        assert!(should_force_attachment(
            "image/png",
            b"<svg onload=alert(1)>"
        ));
        assert!(should_force_attachment("text/html", b"hello"));
        assert!(!should_force_attachment(
            "image/png",
            &[0x89, b'P', b'N', b'G']
        ));
    }

    #[test]
    fn chunk_deduplication_refcounted_gc_quota_and_signed_urls_work_atomically() {
        let dir = tempdir().unwrap();
        let storage = Arc::new(RedbProvider::open(dir.path().join("blobs.tsr")).unwrap());
        let vault = Arc::new(VaultManager::new(Arc::clone(&storage)));
        let mgr = BucketManager::new(Arc::clone(&storage), vault);

        mgr.upsert_bucket(
            BucketConfig {
                name: "docs".into(),
                is_public: false,
                max_file_bytes: 1_024 * 1_024,
                quota_bytes: 2 * 1_024 * 1_024,
                allowed_mime_types: vec!["application/pdf".into(), "text/plain".into()],
                read_roles: vec![],
                write_roles: vec!["staff".into()],
                created_at: String::new(),
            },
            Some("u_admin".into()),
        )
        .unwrap();

        let alice = user_claims("u_alice", "staff");
        let bob = user_claims("u_bob", "staff");

        // 650 KB deterministic payload -> 3 chunks (256 KB + 256 KB + 138 KB)
        let mut payload = vec![0u8; 650 * 1024];
        for (i, b) in payload.iter_mut().enumerate() {
            *b = ((i * 31) % 251) as u8;
        }

        let m1 = mgr
            .put_object(
                "docs",
                "reports/q1.pdf",
                &payload,
                "application/pdf",
                &alice,
            )
            .unwrap();
        assert_eq!(m1.chunk_count, 3);
        assert_eq!(mgr.chunk_count().unwrap(), 3);

        // Upload identical payload under second path -> deduplicated (still 3 chunks!)
        let m2 = mgr
            .put_object(
                "docs",
                "reports/q1-copy.pdf",
                &payload,
                "application/pdf",
                &alice,
            )
            .unwrap();
        assert_eq!(m2.sha256_hex, m1.sha256_hex);
        assert_eq!(mgr.chunk_count().unwrap(), 3);

        // Private isolation: Bob cannot read or delete Alice's object
        assert!(matches!(
            mgr.get_object("docs", "reports/q1.pdf", Some(&bob), false),
            Err(StorageOpError::Forbidden(_))
        ));
        assert!(matches!(
            mgr.delete_object("docs", "reports/q1.pdf", &bob),
            Err(StorageOpError::Forbidden(_))
        ));

        // Disguised HTML uploaded as text/plain -> blocked with 415!
        assert!(matches!(
            mgr.put_object(
                "docs",
                "evil.txt",
                b"<html><script>alert(1)</script></html>",
                "text/plain",
                &alice
            ),
            Err(StorageOpError::UnsupportedMediaType(_))
        ));

        // Quota exceeded (1.3 MB used + 800 KB > 2 MB quota) -> 413 and zero leaked chunks!
        let big = vec![0x42u8; 800 * 1024];
        assert!(matches!(
            mgr.put_object("docs", "too-much.txt", &big, "text/plain", &alice),
            Err(StorageOpError::PayloadTooLarge(_))
        ));
        assert_eq!(mgr.chunk_count().unwrap(), 3);

        // Signed URL round-trip + tamper + expiry rejection
        let tok = mgr
            .issue_signed_token("docs", "reports/q1.pdf", 120, &alice)
            .unwrap();
        assert!(mgr
            .verify_signed_token("docs", "reports/q1.pdf", tok.exp, &tok.sig)
            .is_ok());
        assert!(mgr
            .verify_signed_token("docs", "reports/q1-copy.pdf", tok.exp, &tok.sig)
            .is_err());
        assert!(mgr
            .verify_signed_token("docs", "reports/q1.pdf", tok.exp + 1, &tok.sig)
            .is_err());
        assert!(mgr
            .verify_signed_token("docs", "reports/q1.pdf", 1, &tok.sig)
            .is_err());

        // Delete first copy -> chunks stay alive (refcount 2 -> 1)
        assert!(mgr.delete_object("docs", "reports/q1.pdf", &alice).unwrap());
        assert_eq!(mgr.chunk_count().unwrap(), 3);
        let (_, downloaded) = mgr
            .get_object("docs", "reports/q1-copy.pdf", Some(&alice), false)
            .unwrap();
        assert_eq!(downloaded, payload);

        // Delete second copy -> refcount hits 0 -> all 3 chunks GC'd!
        assert!(mgr
            .delete_object("docs", "reports/q1-copy.pdf", &alice)
            .unwrap());
        assert_eq!(mgr.chunk_count().unwrap(), 0);

        // Admin can still clean up empty bucket
        assert!(mgr
            .delete_bucket("docs", Some(admin_claims().user_id))
            .unwrap());
    }
}
