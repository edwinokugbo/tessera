use std::path::{Path, PathBuf};
use std::sync::{RwLock, RwLockReadGuard};

use argon2::Argon2;
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    XChaCha20Poly1305, XNonce,
};
use rand::rngs::OsRng;
use rand::RngCore;
use redb::{
    Database, Durability, ReadableTable, ReadableTableMetadata, TableDefinition, TableError,
    TableHandle, WriteTransaction,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::contracts::{
    AuditEvent, DatabaseSchema, RowMap, StorageProvider, StorageTx, TesseraError, TesseraResult,
    SYSTEM_TABLES,
};

/// Internal metadata table holding serialized `DatabaseSchema` and engine state.
pub const META_TABLE: &str = "_ai_meta";

/// Key inside `_ai_meta` storing the JSON-serialized `DatabaseSchema`.
pub const META_SCHEMA_KEY: &str = "schema";

/// Key inside `_ai_meta` storing optional database access-lock & encryption metadata.
pub const META_DB_LOCK_KEY: &str = "__tsr_db_lock__";

const DB_LOCK_MAGIC: &[u8] = b"tessera-db-lock-v1";
const DB_LOCK_AAD: &[u8] = b"tsr-lock-v1";
const ENC_VALUE_MAGIC: &[u8; 4] = b"TSRE";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DbLockMetadata {
    version: u8,
    salt_b64: String,
    nonce_b64: String,
    verifier_b64: String,
    encrypted: bool,
}

#[derive(Clone)]
struct DbCipher {
    key: [u8; 32],
}

impl DbCipher {
    fn should_skip(table: &str, key: &str) -> bool {
        table == META_TABLE && key == META_DB_LOCK_KEY
    }

    fn encrypt(&self, table: &str, key: &str, plaintext: &[u8]) -> TesseraResult<Vec<u8>> {
        if Self::should_skip(table, key) {
            return Ok(plaintext.to_vec());
        }
        let mut nonce_bytes = [0u8; 24];
        OsRng.fill_bytes(&mut nonce_bytes);
        let nonce = XNonce::from_slice(&nonce_bytes);
        let aad = format!("{table}\0{key}");
        let cipher = XChaCha20Poly1305::new((&self.key).into());
        let ciphertext = cipher
            .encrypt(
                nonce,
                Payload {
                    msg: plaintext,
                    aad: aad.as_bytes(),
                },
            )
            .map_err(|e| TesseraError::Storage(format!("DB encryption failed: {e}")))?;
        let mut out = Vec::with_capacity(4 + 24 + ciphertext.len());
        out.extend_from_slice(ENC_VALUE_MAGIC);
        out.extend_from_slice(&nonce_bytes);
        out.extend_from_slice(&ciphertext);
        Ok(out)
    }

    fn decrypt(&self, table: &str, key: &str, stored: &[u8]) -> TesseraResult<Vec<u8>> {
        if Self::should_skip(table, key) {
            return Ok(stored.to_vec());
        }
        if stored.len() < 28 || &stored[..4] != ENC_VALUE_MAGIC {
            return Err(TesseraError::Storage(format!(
                "Encrypted record header mismatch on '{table}.{key}'"
            )));
        }
        let nonce = XNonce::from_slice(&stored[4..28]);
        let aad = format!("{table}\0{key}");
        let cipher = XChaCha20Poly1305::new((&self.key).into());
        cipher
            .decrypt(
                nonce,
                Payload {
                    msg: &stored[28..],
                    aad: aad.as_bytes(),
                },
            )
            .map_err(|_| {
                TesseraError::Unauthorized(format!(
                    "Failed to decrypt record '{table}.{key}': invalid DB key or tampered data"
                ))
            })
    }
}

fn derive_db_lock_key(passphrase: &str, salt: &[u8]) -> TesseraResult<[u8; 32]> {
    let mut key = [0u8; 32];
    Argon2::default()
        .hash_password_into(passphrase.as_bytes(), salt, &mut key)
        .map_err(|e| TesseraError::Internal(format!("DB lock Argon2id KDF failed: {e}")))?;
    Ok(key)
}

fn map_redb_err(err: impl std::fmt::Display) -> TesseraError {
    TesseraError::Storage(err.to_string())
}

/// Active ACID transaction handle backed by `redb::WriteTransaction`.
pub struct RedbTx {
    tx: WriteTransaction,
    cipher: Option<DbCipher>,
}

impl RedbTx {
    fn new(tx: WriteTransaction, cipher: Option<DbCipher>) -> Self {
        Self { tx, cipher }
    }
}

impl StorageTx for RedbTx {
    fn get(&self, table: &str, key: &str) -> TesseraResult<Option<Vec<u8>>> {
        let def: TableDefinition<&str, &[u8]> = TableDefinition::new(table);
        let tbl = match self.tx.open_table(def) {
            Ok(t) => t,
            Err(TableError::TableDoesNotExist(_)) => return Ok(None),
            Err(e) => return Err(map_redb_err(e)),
        };
        let guard = tbl.get(key).map_err(map_redb_err)?;
        match guard {
            Some(v) => {
                let raw = v.value();
                match &self.cipher {
                    Some(c) => Ok(Some(c.decrypt(table, key, raw)?)),
                    None => Ok(Some(raw.to_vec())),
                }
            }
            None => Ok(None),
        }
    }

    fn put(&mut self, table: &str, key: &str, value: &[u8]) -> TesseraResult<()> {
        let def: TableDefinition<&str, &[u8]> = TableDefinition::new(table);
        let mut tbl = self.tx.open_table(def).map_err(map_redb_err)?;
        if let Some(c) = &self.cipher {
            let enc = c.encrypt(table, key, value)?;
            tbl.insert(key, enc.as_slice()).map_err(map_redb_err)?;
        } else {
            tbl.insert(key, value).map_err(map_redb_err)?;
        }
        Ok(())
    }

    fn delete(&mut self, table: &str, key: &str) -> TesseraResult<bool> {
        let def: TableDefinition<&str, &[u8]> = TableDefinition::new(table);
        let mut tbl = self.tx.open_table(def).map_err(map_redb_err)?;
        let removed = tbl.remove(key).map_err(map_redb_err)?;
        Ok(removed.is_some())
    }

    fn scan_prefix(&self, table: &str, prefix: &str) -> TesseraResult<Vec<(String, Vec<u8>)>> {
        let def: TableDefinition<&str, &[u8]> = TableDefinition::new(table);
        let tbl = match self.tx.open_table(def) {
            Ok(t) => t,
            Err(TableError::TableDoesNotExist(_)) => return Ok(Vec::new()),
            Err(e) => return Err(map_redb_err(e)),
        };
        let mut results = Vec::new();
        if prefix.is_empty() {
            for entry in tbl.iter().map_err(map_redb_err)? {
                let (k, v) = entry.map_err(map_redb_err)?;
                let key_str = k.value();
                let val = match &self.cipher {
                    Some(c) => c.decrypt(table, key_str, v.value())?,
                    None => v.value().to_vec(),
                };
                results.push((key_str.to_string(), val));
            }
        } else {
            for entry in tbl.range(prefix..).map_err(map_redb_err)? {
                let (k, v) = entry.map_err(map_redb_err)?;
                let key_str = k.value();
                if !key_str.starts_with(prefix) {
                    break;
                }
                let val = match &self.cipher {
                    Some(c) => c.decrypt(table, key_str, v.value())?,
                    None => v.value().to_vec(),
                };
                results.push((key_str.to_string(), val));
            }
        }
        Ok(results)
    }

    fn commit(self: Box<Self>) -> TesseraResult<()> {
        self.tx.commit().map_err(map_redb_err)
    }

    fn rollback(self: Box<Self>) -> TesseraResult<()> {
        self.tx.abort().map_err(map_redb_err)
    }
}

/// Result of online `VACUUM` storage compaction (`RedbProvider::compact`).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CompactionReport {
    pub before_bytes: u64,
    pub after_bytes: u64,
    pub reclaimed_bytes: u64,
    pub compacted: bool,
}

/// Pure-Rust single-file ACID storage provider backed by `redb`.
pub struct RedbProvider {
    db: RwLock<Database>,
    path: PathBuf,
    cipher: Option<DbCipher>,
}

impl RedbProvider {
    fn read_db(&self) -> TesseraResult<RwLockReadGuard<'_, Database>> {
        self.db
            .read()
            .map_err(|_| TesseraError::Storage("Storage RwLock poisoned".into()))
    }

    /// Opens or creates a `.tsr` database file and ensures `_ai_meta` plus all 8 `SYSTEM_TABLES` exist.
    pub fn open(path: impl AsRef<Path>) -> TesseraResult<Self> {
        Self::open_with_key(path, None, false, true)
    }

    /// Opens or creates a `.tsr` database file with optional access-lock / `XChaCha20-Poly1305` encryption.
    ///
    /// - If the `.tsr` already contains `__tsr_db_lock__`, `db_key` MUST match it or opening fails
    ///   with `TesseraError::Unauthorized`.
    /// - If `init_lock` is `true` and `db_key` is `Some(k)` on a fresh database (no `__tsr_db_lock__`),
    ///   initializes the lock metadata (and enables `XChaCha20-Poly1305` value encryption when `encrypt` is `true`).
    pub fn open_with_key(
        path: impl AsRef<Path>,
        db_key: Option<&str>,
        init_lock: bool,
        encrypt: bool,
    ) -> TesseraResult<Self> {
        let path_buf = path.as_ref().to_path_buf();
        if let Some(parent) = path_buf.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| {
                    TesseraError::Storage(format!(
                        "Failed to create database directory '{}': {}",
                        parent.display(),
                        e
                    ))
                })?;
            }
        }

        let db = Database::create(&path_buf).map_err(map_redb_err)?;

        let mut cipher: Option<DbCipher> = None;
        {
            let mut write_tx = db.begin_write().map_err(map_redb_err)?;
            write_tx.set_durability(Durability::Immediate);
            {
                let meta_def: TableDefinition<&str, &[u8]> = TableDefinition::new(META_TABLE);
                let mut meta_tbl = write_tx.open_table(meta_def).map_err(map_redb_err)?;
                let existing_lock = meta_tbl
                    .get(META_DB_LOCK_KEY)
                    .map_err(map_redb_err)?
                    .map(|g| g.value().to_vec());
                let has_existing_schema = meta_tbl
                    .get(META_SCHEMA_KEY)
                    .map_err(map_redb_err)?
                    .is_some();

                if let Some(lock_bytes) = existing_lock {
                    let meta: DbLockMetadata =
                        serde_json::from_slice(&lock_bytes).map_err(|e| {
                            TesseraError::Storage(format!("Invalid DB lock metadata: {e}"))
                        })?;
                    let provided = db_key.map(str::trim).filter(|s| !s.is_empty()).ok_or_else(|| {
                        TesseraError::Unauthorized(format!(
                            "Database '{}' is locked. Supply --db-key or TESSERA_DB_KEY to open it.",
                            path_buf.display()
                        ))
                    })?;
                    let salt = B64
                        .decode(&meta.salt_b64)
                        .map_err(|e| TesseraError::Storage(format!("Corrupt DB lock salt: {e}")))?;
                    let nonce_bytes = B64.decode(&meta.nonce_b64).map_err(|e| {
                        TesseraError::Storage(format!("Corrupt DB lock nonce: {e}"))
                    })?;
                    let verifier = B64.decode(&meta.verifier_b64).map_err(|e| {
                        TesseraError::Storage(format!("Corrupt DB lock verifier: {e}"))
                    })?;
                    if nonce_bytes.len() != 24 {
                        return Err(TesseraError::Storage("Invalid DB lock nonce length".into()));
                    }
                    let dek = derive_db_lock_key(provided, &salt)?;
                    let aead = XChaCha20Poly1305::new((&dek).into());
                    let pt = aead
                        .decrypt(
                            XNonce::from_slice(&nonce_bytes),
                            Payload {
                                msg: &verifier,
                                aad: DB_LOCK_AAD,
                            },
                        )
                        .map_err(|_| {
                            TesseraError::Unauthorized(format!(
                                "Invalid DB access key for '{}'",
                                path_buf.display()
                            ))
                        })?;
                    if pt.as_slice() != DB_LOCK_MAGIC {
                        return Err(TesseraError::Unauthorized(format!(
                            "Invalid DB access key for '{}'",
                            path_buf.display()
                        )));
                    }
                    if meta.encrypted {
                        cipher = Some(DbCipher { key: dek });
                    }
                } else if init_lock {
                    if let Some(raw_key) = db_key.map(str::trim).filter(|s| !s.is_empty()) {
                        if has_existing_schema && encrypt {
                            return Err(TesseraError::InvalidInput(format!(
                                "Cannot enable encryption on already-initialized unlocked database '{}'",
                                path_buf.display()
                            )));
                        }
                        let mut salt = [0u8; 16];
                        let mut nonce_bytes = [0u8; 24];
                        OsRng.fill_bytes(&mut salt);
                        OsRng.fill_bytes(&mut nonce_bytes);
                        let dek = derive_db_lock_key(raw_key, &salt)?;
                        let aead = XChaCha20Poly1305::new((&dek).into());
                        let verifier = aead
                            .encrypt(
                                XNonce::from_slice(&nonce_bytes),
                                Payload {
                                    msg: DB_LOCK_MAGIC,
                                    aad: DB_LOCK_AAD,
                                },
                            )
                            .map_err(|e| {
                                TesseraError::Internal(format!("DB lock encryption failed: {e}"))
                            })?;
                        let meta = DbLockMetadata {
                            version: 1,
                            salt_b64: B64.encode(salt),
                            nonce_b64: B64.encode(nonce_bytes),
                            verifier_b64: B64.encode(verifier),
                            encrypted: encrypt,
                        };
                        let meta_bytes = serde_json::to_vec(&meta).map_err(|e| {
                            TesseraError::Storage(format!("Failed to serialize DB lock: {e}"))
                        })?;
                        meta_tbl
                            .insert(META_DB_LOCK_KEY, meta_bytes.as_slice())
                            .map_err(map_redb_err)?;
                        if encrypt {
                            cipher = Some(DbCipher { key: dek });
                        }
                    }
                }

                for sys_table in SYSTEM_TABLES {
                    let def: TableDefinition<&str, &[u8]> = TableDefinition::new(sys_table);
                    let _ = write_tx.open_table(def).map_err(map_redb_err)?;
                }
            }
            write_tx.commit().map_err(map_redb_err)?;
        }

        Ok(Self {
            db: RwLock::new(db),
            path: path_buf,
            cipher,
        })
    }

    /// Returns `true` if this database is using `XChaCha20-Poly1305` value encryption-at-rest.
    pub fn is_encrypted(&self) -> bool {
        self.cipher.is_some()
    }

    /// Returns the filesystem path of the `.tsr` database file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns the current `.tsr` file size on disk in bytes.
    pub fn file_size_bytes(&self) -> u64 {
        std::fs::metadata(&self.path).map(|m| m.len()).unwrap_or(0)
    }

    /// Opens an existing `.tsr` file strictly read-only (`begin_read`) without mutating its
    /// bytes or SHA-256 digest (used for backup integrity verification).
    pub fn verify_readonly(path: &Path) -> TesseraResult<()> {
        let db = Database::open(path).map_err(map_redb_err)?;
        let read_tx = db.begin_read().map_err(map_redb_err)?;
        let meta_def: TableDefinition<&str, &[u8]> = TableDefinition::new(META_TABLE);
        let _ = read_tx.open_table(meta_def).map_err(map_redb_err)?;
        Ok(())
    }

    /// Lightweight read-transaction readiness check (used by `/readyz` probe).
    pub fn check_readiness(&self) -> TesseraResult<()> {
        let db = self.read_db()?;
        let read_tx = db.begin_read().map_err(map_redb_err)?;
        let meta_def: TableDefinition<&str, &[u8]> = TableDefinition::new(META_TABLE);
        let _ = read_tx.open_table(meta_def).map_err(map_redb_err)?;
        Ok(())
    }

    /// Performs online `VACUUM` storage compaction, reclaiming freed pages from deleted rows
    /// and replaced blobs while preserving all data and secondary indexes.
    pub fn compact(&self) -> TesseraResult<CompactionReport> {
        let before_bytes = self.file_size_bytes();
        let mut compacted = false;
        {
            let mut db = self
                .db
                .write()
                .map_err(|_| TesseraError::Storage("Storage RwLock poisoned".into()))?;
            for attempt in 0..5 {
                match db.compact() {
                    Ok(did_compact) => {
                        compacted = did_compact;
                        break;
                    }
                    Err(redb::CompactionError::TransactionInProgress) if attempt < 4 => {
                        std::thread::sleep(std::time::Duration::from_millis(15));
                    }
                    Err(e) => return Err(map_redb_err(e)),
                }
            }
        }
        let after_bytes = self.file_size_bytes();
        let reclaimed_bytes = before_bytes.saturating_sub(after_bytes);
        Ok(CompactionReport {
            before_bytes,
            after_bytes,
            reclaimed_bytes,
            compacted,
        })
    }

    /// Performs a clean durability checkpoint/sync suitable for graceful shutdown (`SIGTERM` / `Ctrl+C`).
    pub fn flush(&self) -> TesseraResult<()> {
        let db = self.read_db()?;
        let mut write_tx = db.begin_write().map_err(map_redb_err)?;
        write_tx.set_durability(Durability::Immediate);
        {
            let meta_def: TableDefinition<&str, &[u8]> = TableDefinition::new(META_TABLE);
            let _ = write_tx.open_table(meta_def).map_err(map_redb_err)?;
        }
        write_tx.commit().map_err(map_redb_err)
    }

    /// Ensures a named table exists in the underlying `redb` database.
    pub fn ensure_table(&self, table: &str) -> TesseraResult<()> {
        let db = self.read_db()?;
        let write_tx = db.begin_write().map_err(map_redb_err)?;
        {
            let def: TableDefinition<&str, &[u8]> = TableDefinition::new(table);
            let _ = write_tx.open_table(def).map_err(map_redb_err)?;
        }
        write_tx.commit().map_err(map_redb_err)
    }

    /// Deletes a named table from the underlying `redb` database if it exists.
    pub fn delete_table(&self, table: &str) -> TesseraResult<bool> {
        let db = self.read_db()?;
        let mut write_tx = db.begin_write().map_err(map_redb_err)?;
        write_tx.set_durability(Durability::Immediate);
        let def: TableDefinition<&str, &[u8]> = TableDefinition::new(table);
        let existed = match write_tx.delete_table(def) {
            Ok(deleted) => deleted,
            Err(TableError::TableDoesNotExist(_)) => false,
            Err(e) => return Err(map_redb_err(e)),
        };
        write_tx.commit().map_err(map_redb_err)?;
        Ok(existed)
    }

    /// Atomically deletes a secondary index table and updates a `_ai_meta` key inside a
    /// single `redb` `WriteTransaction` (`Durability::Immediate`).
    pub fn drop_table_and_put_meta(
        &self,
        table: &str,
        meta_key: &str,
        meta_bytes: &[u8],
    ) -> TesseraResult<bool> {
        let db = self.read_db()?;
        let mut write_tx = db.begin_write().map_err(map_redb_err)?;
        write_tx.set_durability(Durability::Immediate);
        let def: TableDefinition<&str, &[u8]> = TableDefinition::new(table);
        let existed = match write_tx.delete_table(def) {
            Ok(deleted) => deleted,
            Err(TableError::TableDoesNotExist(_)) => false,
            Err(e) => return Err(map_redb_err(e)),
        };
        {
            let meta_def: TableDefinition<&str, &[u8]> = TableDefinition::new(META_TABLE);
            let mut meta_tbl = write_tx.open_table(meta_def).map_err(map_redb_err)?;
            if let Some(c) = &self.cipher {
                let enc = c.encrypt(META_TABLE, meta_key, meta_bytes)?;
                meta_tbl
                    .insert(meta_key, enc.as_slice())
                    .map_err(map_redb_err)?;
            } else {
                meta_tbl
                    .insert(meta_key, meta_bytes)
                    .map_err(map_redb_err)?;
            }
        }
        write_tx.commit().map_err(map_redb_err)?;
        Ok(existed)
    }

    /// Atomically applies puts, key deletes, and full table drops inside a SINGLE `redb`
    /// `WriteTransaction` (`Durability::Immediate`). Used by Plane A schema migrations (`ITEM-06`).
    pub fn commit_atomic_writes(
        &self,
        puts: &[(String, String, Vec<u8>)],
        deletes: &[(String, String)],
        drop_tables: &[String],
        ensure_tables: &[String],
    ) -> TesseraResult<()> {
        let db = self.read_db()?;
        let mut write_tx = db.begin_write().map_err(map_redb_err)?;
        write_tx.set_durability(Durability::Immediate);

        for tbl_name in drop_tables {
            let def: TableDefinition<&str, &[u8]> = TableDefinition::new(tbl_name.as_str());
            match write_tx.delete_table(def) {
                Ok(_) | Err(TableError::TableDoesNotExist(_)) => {}
                Err(e) => return Err(map_redb_err(e)),
            }
        }

        for tbl_name in ensure_tables {
            let def: TableDefinition<&str, &[u8]> = TableDefinition::new(tbl_name.as_str());
            let _ = write_tx.open_table(def).map_err(map_redb_err)?;
        }

        for (tbl_name, key) in deletes {
            let def: TableDefinition<&str, &[u8]> = TableDefinition::new(tbl_name.as_str());
            let mut tbl = write_tx.open_table(def).map_err(map_redb_err)?;
            let _ = tbl.remove(key.as_str()).map_err(map_redb_err)?;
        }

        for (tbl_name, key, val) in puts {
            let def: TableDefinition<&str, &[u8]> = TableDefinition::new(tbl_name.as_str());
            let mut tbl = write_tx.open_table(def).map_err(map_redb_err)?;
            if let Some(c) = &self.cipher {
                let enc = c.encrypt(tbl_name, key, val)?;
                tbl.insert(key.as_str(), enc.as_slice())
                    .map_err(map_redb_err)?;
            } else {
                tbl.insert(key.as_str(), val.as_slice())
                    .map_err(map_redb_err)?;
            }
        }

        write_tx.commit().map_err(map_redb_err)
    }

    /// O(log N) probe returning the first entry in `table` whose key starts with `prefix`.
    pub fn find_first_prefix(
        &self,
        table: &str,
        prefix: &str,
    ) -> TesseraResult<Option<(String, Vec<u8>)>> {
        let db = self.read_db()?;
        let read_tx = db.begin_read().map_err(map_redb_err)?;
        let def: TableDefinition<&str, &[u8]> = TableDefinition::new(table);
        let tbl = match read_tx.open_table(def) {
            Ok(t) => t,
            Err(TableError::TableDoesNotExist(_)) => return Ok(None),
            Err(e) => return Err(map_redb_err(e)),
        };
        if let Some(entry) = tbl.range(prefix..).map_err(map_redb_err)?.next() {
            let (k, v) = entry.map_err(map_redb_err)?;
            let key_str = k.value();
            if key_str.starts_with(prefix) {
                let val = match &self.cipher {
                    Some(c) => c.decrypt(table, key_str, v.value())?,
                    None => v.value().to_vec(),
                };
                return Ok(Some((key_str.to_string(), val)));
            }
        }
        Ok(None)
    }

    /// O(log N) existence check for any key starting with `prefix` in `table`.
    pub fn has_prefix(&self, table: &str, prefix: &str) -> TesseraResult<bool> {
        Ok(self.find_first_prefix(table, prefix)?.is_some())
    }

    /// O(1) entry count for `table` via `redb` B-Tree metadata.
    pub fn count_entries(&self, table: &str) -> TesseraResult<usize> {
        let db = self.read_db()?;
        let read_tx = db.begin_read().map_err(map_redb_err)?;
        let def: TableDefinition<&str, &[u8]> = TableDefinition::new(table);
        let tbl = match read_tx.open_table(def) {
            Ok(t) => t,
            Err(TableError::TableDoesNotExist(_)) => return Ok(0),
            Err(e) => return Err(map_redb_err(e)),
        };
        let len = tbl.len().map_err(map_redb_err)?;
        Ok(len as usize)
    }

    /// O(log N) lookup returning the lexicographically greatest `(key, value)` in `table`.
    pub fn last_entry(&self, table: &str) -> TesseraResult<Option<(String, Vec<u8>)>> {
        let db = self.read_db()?;
        let read_tx = db.begin_read().map_err(map_redb_err)?;
        let def: TableDefinition<&str, &[u8]> = TableDefinition::new(table);
        let tbl = match read_tx.open_table(def) {
            Ok(t) => t,
            Err(TableError::TableDoesNotExist(_)) => return Ok(None),
            Err(e) => return Err(map_redb_err(e)),
        };
        let Some((k, v)) = tbl.last().map_err(map_redb_err)? else {
            return Ok(None);
        };
        let key_str = k.value();
        let val = match &self.cipher {
            Some(c) => c.decrypt(table, key_str, v.value())?,
            None => v.value().to_vec(),
        };
        Ok(Some((key_str.to_string(), val)))
    }

    /// Serializes `value` as JSON and writes it to `table` under `key`.
    pub fn put_json<T: Serialize>(&self, table: &str, key: &str, value: &T) -> TesseraResult<()> {
        let bytes = serde_json::to_vec(value)
            .map_err(|e| TesseraError::Storage(format!("JSON serialize failed: {e}")))?;
        self.put(table, key, &bytes)
    }

    /// Reads and deserializes a JSON record from `table` under `key`.
    pub fn get_json<T: DeserializeOwned>(
        &self,
        table: &str,
        key: &str,
    ) -> TesseraResult<Option<T>> {
        match self.get(table, key)? {
            Some(bytes) => {
                let parsed = serde_json::from_slice(&bytes)
                    .map_err(|e| TesseraError::Storage(format!("JSON deserialize failed: {e}")))?;
                Ok(Some(parsed))
            }
            None => Ok(None),
        }
    }

    /// Scans all keys starting with `prefix` in `table` and deserializes each JSON payload.
    pub fn scan_json<T: DeserializeOwned>(
        &self,
        table: &str,
        prefix: &str,
    ) -> TesseraResult<Vec<(String, T)>> {
        let raw = self.scan_prefix(table, prefix)?;
        let mut out = Vec::with_capacity(raw.len());
        for (k, bytes) in raw {
            let parsed = serde_json::from_slice(&bytes).map_err(|e| {
                TesseraError::Storage(format!("JSON deserialize failed on '{table}.{k}': {e}"))
            })?;
            out.push((k, parsed));
        }
        Ok(out)
    }

    /// Scans all rows of a table as `(primary_key, RowMap)` pairs.
    pub fn scan_rows(&self, table: &str) -> TesseraResult<Vec<(String, RowMap)>> {
        self.scan_json::<RowMap>(table, "")
    }

    /// Returns the O(1) row count stored in the `redb` B-Tree table metadata without scanning rows.
    pub fn table_len(&self, table: &str) -> TesseraResult<u64> {
        let db = self
            .db
            .read()
            .map_err(|_| TesseraError::Internal("Storage lock poisoned".into()))?;
        let read_tx = db.begin_read().map_err(map_redb_err)?;
        let tbl = match read_tx.open_table(TableDefinition::<&str, &[u8]>::new(table)) {
            Ok(t) => t,
            Err(TableError::TableDoesNotExist(_)) => return Ok(0),
            Err(e) => return Err(map_redb_err(e)),
        };
        tbl.len().map_err(map_redb_err)
    }

    /// Scans up to `limit` rows from `table` without deserializing the remainder of the table.
    pub fn scan_rows_limit(
        &self,
        table: &str,
        limit: Option<usize>,
    ) -> TesseraResult<Vec<(String, RowMap)>> {
        if limit == Some(0) {
            return Ok(Vec::new());
        }
        let db = self
            .db
            .read()
            .map_err(|_| TesseraError::Internal("Storage lock poisoned".into()))?;
        let read_tx = db.begin_read().map_err(map_redb_err)?;
        let tbl = match read_tx.open_table(TableDefinition::<&str, &[u8]>::new(table)) {
            Ok(t) => t,
            Err(TableError::TableDoesNotExist(_)) => return Ok(Vec::new()),
            Err(e) => return Err(map_redb_err(e)),
        };
        let mut out = Vec::with_capacity(limit.unwrap_or(0).min(4096));
        let iter = tbl.iter().map_err(map_redb_err)?;
        for entry in iter {
            let (k, v) = entry.map_err(map_redb_err)?;
            let row: RowMap = serde_json::from_slice(v.value()).map_err(|e| {
                TesseraError::Internal(format!("Failed to decode row '{}': {e}", k.value()))
            })?;
            out.push((k.value().to_string(), row));
            if let Some(max) = limit {
                if out.len() >= max {
                    break;
                }
            }
        }
        Ok(out)
    }

    /// Keyset-paginated chunk scan starting strictly after `after_key`, returning at most `limit` rows.
    pub fn scan_rows_after(
        &self,
        table: &str,
        after_key: Option<&str>,
        limit: usize,
    ) -> TesseraResult<Vec<(String, RowMap)>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let db = self
            .db
            .read()
            .map_err(|_| TesseraError::Internal("Storage lock poisoned".into()))?;
        let read_tx = db.begin_read().map_err(map_redb_err)?;
        let tbl = match read_tx.open_table(TableDefinition::<&str, &[u8]>::new(table)) {
            Ok(t) => t,
            Err(TableError::TableDoesNotExist(_)) => return Ok(Vec::new()),
            Err(e) => return Err(map_redb_err(e)),
        };
        let mut out = Vec::with_capacity(limit.min(4096));
        let iter = match after_key {
            Some(k) => tbl
                .range::<&str>((std::ops::Bound::Excluded(k), std::ops::Bound::Unbounded))
                .map_err(map_redb_err)?,
            None => tbl.iter().map_err(map_redb_err)?,
        };
        for entry in iter {
            let (k, v) = entry.map_err(map_redb_err)?;
            let row: RowMap = serde_json::from_slice(v.value()).map_err(|e| {
                TesseraError::Internal(format!("Failed to decode row '{}': {e}", k.value()))
            })?;
            out.push((k.value().to_string(), row));
            if out.len() >= limit {
                break;
            }
        }
        Ok(out)
    }

    /// Reads a paginated slice of `limit` rows starting at `offset`, skipping earlier B-Tree
    /// entries without JSON deserialization.
    pub fn scan_rows_page(
        &self,
        table: &str,
        offset: usize,
        limit: usize,
    ) -> TesseraResult<Vec<(String, RowMap)>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let db = self
            .db
            .read()
            .map_err(|_| TesseraError::Internal("Storage lock poisoned".into()))?;
        let read_tx = db.begin_read().map_err(map_redb_err)?;
        let tbl = match read_tx.open_table(TableDefinition::<&str, &[u8]>::new(table)) {
            Ok(t) => t,
            Err(TableError::TableDoesNotExist(_)) => return Ok(Vec::new()),
            Err(e) => return Err(map_redb_err(e)),
        };
        let mut out = Vec::with_capacity(limit.min(1024));
        let iter = tbl.iter().map_err(map_redb_err)?;
        for entry in iter.skip(offset).take(limit) {
            let (k, v) = entry.map_err(map_redb_err)?;
            let row: RowMap = serde_json::from_slice(v.value()).map_err(|e| {
                TesseraError::Internal(format!("Failed to decode row '{}': {e}", k.value()))
            })?;
            out.push((k.value().to_string(), row));
        }
        Ok(out)
    }

    /// Returns a sorted list of all table names currently stored in the `.tsr` file.
    pub fn list_all_table_names(&self) -> TesseraResult<Vec<String>> {
        let db = self.read_db()?;
        let read_tx = db.begin_read().map_err(map_redb_err)?;
        let mut names = Vec::new();
        for handle in read_tx.list_tables().map_err(map_redb_err)? {
            names.push(handle.name().to_string());
        }
        names.sort();
        Ok(names)
    }

    /// Appends an `AuditEvent` into `_ai_audit` keyed by its time-ordered UUIDv7 `id`.
    pub fn write_audit(&self, event: &AuditEvent) -> TesseraResult<()> {
        self.put_json("_ai_audit", &event.id, event)
    }

    /// Lists up to `limit` most recent `AuditEvent` records (newest first).
    pub fn list_audit(&self, limit: usize) -> TesseraResult<Vec<AuditEvent>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let db = self.read_db()?;
        let read_tx = db.begin_read().map_err(map_redb_err)?;
        let def: TableDefinition<&str, &[u8]> = TableDefinition::new("_ai_audit");
        let tbl = match read_tx.open_table(def) {
            Ok(t) => t,
            Err(TableError::TableDoesNotExist(_)) => return Ok(Vec::new()),
            Err(e) => return Err(map_redb_err(e)),
        };

        let mut events = Vec::new();
        for entry in tbl.iter().map_err(map_redb_err)?.rev() {
            let (k, v) = entry.map_err(map_redb_err)?;
            let val_bytes = match &self.cipher {
                Some(c) => c.decrypt("_ai_audit", k.value(), v.value())?,
                None => v.value().to_vec(),
            };
            let ev: AuditEvent = serde_json::from_slice(&val_bytes).map_err(|e| {
                TesseraError::Storage(format!("Failed to deserialize audit event: {e}"))
            })?;
            events.push(ev);
            if events.len() >= limit {
                break;
            }
        }
        Ok(events)
    }

    /// Finds all `AuditEvent` records matching the given `trace_id` (newest first).
    pub fn find_audit_by_trace_id(&self, trace_id: &str) -> TesseraResult<Vec<AuditEvent>> {
        let all = self.scan_json::<AuditEvent>("_ai_audit", "")?;
        let mut matched: Vec<AuditEvent> = all
            .into_iter()
            .map(|(_, ev)| ev)
            .filter(|ev| ev.trace_id == trace_id)
            .collect();
        matched.sort_by_key(|ev| std::cmp::Reverse(ev.created_at));
        Ok(matched)
    }
}

impl StorageProvider for RedbProvider {
    fn get(&self, table: &str, key: &str) -> TesseraResult<Option<Vec<u8>>> {
        let db = self.read_db()?;
        let read_tx = db.begin_read().map_err(map_redb_err)?;
        let def: TableDefinition<&str, &[u8]> = TableDefinition::new(table);
        let tbl = match read_tx.open_table(def) {
            Ok(t) => t,
            Err(TableError::TableDoesNotExist(_)) => return Ok(None),
            Err(e) => return Err(map_redb_err(e)),
        };
        let guard = tbl.get(key).map_err(map_redb_err)?;
        match guard {
            Some(v) => {
                let val = match &self.cipher {
                    Some(c) => c.decrypt(table, key, v.value())?,
                    None => v.value().to_vec(),
                };
                Ok(Some(val))
            }
            None => Ok(None),
        }
    }

    fn put(&self, table: &str, key: &str, value: &[u8]) -> TesseraResult<()> {
        let db = self.read_db()?;
        let mut write_tx = db.begin_write().map_err(map_redb_err)?;
        write_tx.set_durability(Durability::Immediate);
        {
            let def: TableDefinition<&str, &[u8]> = TableDefinition::new(table);
            let mut tbl = write_tx.open_table(def).map_err(map_redb_err)?;
            if let Some(c) = &self.cipher {
                let enc = c.encrypt(table, key, value)?;
                tbl.insert(key, enc.as_slice()).map_err(map_redb_err)?;
            } else {
                tbl.insert(key, value).map_err(map_redb_err)?;
            }
        }
        write_tx.commit().map_err(map_redb_err)
    }

    fn delete(&self, table: &str, key: &str) -> TesseraResult<bool> {
        let db = self.read_db()?;
        let mut write_tx = db.begin_write().map_err(map_redb_err)?;
        write_tx.set_durability(Durability::Immediate);
        let existed = {
            let def: TableDefinition<&str, &[u8]> = TableDefinition::new(table);
            let mut tbl = write_tx.open_table(def).map_err(map_redb_err)?;
            let removed = tbl.remove(key).map_err(map_redb_err)?.is_some();
            removed
        };
        write_tx.commit().map_err(map_redb_err)?;
        Ok(existed)
    }

    fn scan_prefix(&self, table: &str, prefix: &str) -> TesseraResult<Vec<(String, Vec<u8>)>> {
        let db = self.read_db()?;
        let read_tx = db.begin_read().map_err(map_redb_err)?;
        let def: TableDefinition<&str, &[u8]> = TableDefinition::new(table);
        let tbl = match read_tx.open_table(def) {
            Ok(t) => t,
            Err(TableError::TableDoesNotExist(_)) => return Ok(Vec::new()),
            Err(e) => return Err(map_redb_err(e)),
        };
        let mut results = Vec::new();
        if prefix.is_empty() {
            for entry in tbl.iter().map_err(map_redb_err)? {
                let (k, v) = entry.map_err(map_redb_err)?;
                let key_str = k.value();
                let val = match &self.cipher {
                    Some(c) => c.decrypt(table, key_str, v.value())?,
                    None => v.value().to_vec(),
                };
                results.push((key_str.to_string(), val));
            }
        } else {
            for entry in tbl.range(prefix..).map_err(map_redb_err)? {
                let (k, v) = entry.map_err(map_redb_err)?;
                let key_str = k.value();
                if !key_str.starts_with(prefix) {
                    break;
                }
                let val = match &self.cipher {
                    Some(c) => c.decrypt(table, key_str, v.value())?,
                    None => v.value().to_vec(),
                };
                results.push((key_str.to_string(), val));
            }
        }
        Ok(results)
    }

    fn begin_tx(&self) -> TesseraResult<Box<dyn StorageTx>> {
        let db = self.read_db()?;
        let mut tx = db.begin_write().map_err(map_redb_err)?;
        tx.set_durability(Durability::Immediate);
        Ok(Box::new(RedbTx::new(tx, self.cipher.clone())))
    }

    fn commit_tx(&self, tx: Box<dyn StorageTx>) -> TesseraResult<()> {
        tx.commit()
    }

    fn introspect_schema(&self) -> TesseraResult<DatabaseSchema> {
        match self.get_json::<DatabaseSchema>(META_TABLE, META_SCHEMA_KEY)? {
            Some(schema) => Ok(schema),
            None => Ok(DatabaseSchema::default()),
        }
    }

    /// Windows-safe hot `.tsr` binary snapshot (Gate 2.3 & 7.3).
    ///
    /// Takes a consistent `redb` read transaction on the live database, copies every table and KV
    /// entry into a freshly created temporary `.tsr` file in `dest_path`'s parent directory, drops
    /// the temporary `redb::Database` handle completely, and atomically replaces `dest_path`.
    fn snapshot(&self, dest_path: &Path) -> TesseraResult<()> {
        let parent_dir = match dest_path.parent() {
            Some(p) if !p.as_os_str().is_empty() => {
                std::fs::create_dir_all(p).map_err(|e| {
                    TesseraError::Storage(format!(
                        "Failed to create snapshot directory '{}': {}",
                        p.display(),
                        e
                    ))
                })?;
                p.to_path_buf()
            }
            _ => PathBuf::from("."),
        };

        let temp_name = format!(".tsr-snap-{}.tmp", Uuid::new_v4().simple());
        let temp_path = parent_dir.join(temp_name);

        let copy_result: TesseraResult<()> = (|| {
            let db = self.read_db()?;
            let read_tx = db.begin_read().map_err(map_redb_err)?;
            let table_names: Vec<String> = read_tx
                .list_tables()
                .map_err(map_redb_err)?
                .map(|h| h.name().to_string())
                .collect();

            {
                let snap_db = Database::create(&temp_path).map_err(map_redb_err)?;
                let mut snap_write = snap_db.begin_write().map_err(map_redb_err)?;
                snap_write.set_durability(Durability::Immediate);

                // Ensure metadata and all system tables always exist in the snapshot
                {
                    let meta_def: TableDefinition<&str, &[u8]> = TableDefinition::new(META_TABLE);
                    let _ = snap_write.open_table(meta_def).map_err(map_redb_err)?;
                    for sys_table in SYSTEM_TABLES {
                        let def: TableDefinition<&str, &[u8]> = TableDefinition::new(sys_table);
                        let _ = snap_write.open_table(def).map_err(map_redb_err)?;
                    }
                }

                for table_name in &table_names {
                    let src_def: TableDefinition<&str, &[u8]> =
                        TableDefinition::new(table_name.as_str());
                    let dst_def: TableDefinition<&str, &[u8]> =
                        TableDefinition::new(table_name.as_str());

                    let src_tbl = match read_tx.open_table(src_def) {
                        Ok(t) => t,
                        Err(TableError::TableDoesNotExist(_)) => continue,
                        Err(e) => return Err(map_redb_err(e)),
                    };
                    let mut dst_tbl = snap_write.open_table(dst_def).map_err(map_redb_err)?;
                    for entry in src_tbl.iter().map_err(map_redb_err)? {
                        let (k, v) = entry.map_err(map_redb_err)?;
                        dst_tbl.insert(k.value(), v.value()).map_err(map_redb_err)?;
                    }
                }

                snap_write.commit().map_err(map_redb_err)?;
                // `snap_db` is explicitly dropped here before renaming (critical on Windows).
            }

            drop(read_tx);
            Ok(())
        })();

        if let Err(err) = copy_result {
            let _ = std::fs::remove_file(&temp_path);
            return Err(err);
        }

        // Replace destination file cleanly on both Windows and Linux.
        if dest_path.exists() {
            if let Err(e) = std::fs::remove_file(dest_path) {
                let _ = std::fs::remove_file(&temp_path);
                return Err(TesseraError::Storage(format!(
                    "Failed to replace existing snapshot '{}': {}",
                    dest_path.display(),
                    e
                )));
            }
        }

        if let Err(e) = std::fs::rename(&temp_path, dest_path) {
            let _ = std::fs::remove_file(&temp_path);
            return Err(TesseraError::Storage(format!(
                "Failed to finalize snapshot '{}': {}",
                dest_path.display(),
                e
            )));
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::{generate_trace_id, AuditActionType};
    use serde_json::json;
    use tempfile::tempdir;

    #[test]
    fn open_creates_system_tables_and_roundtrips_kv_and_audit() {
        let dir = tempdir().unwrap();
        let db_path = dir.path().join("test.tsr");
        let provider = RedbProvider::open(&db_path).unwrap();

        let tables = provider.list_all_table_names().unwrap();
        assert!(tables.contains(&META_TABLE.to_string()));
        for sys in SYSTEM_TABLES {
            assert!(tables.contains(&sys.to_string()), "missing {sys}");
        }

        provider.put("items", "k1", b"hello").unwrap();
        assert_eq!(
            provider.get("items", "k1").unwrap(),
            Some(b"hello".to_vec())
        );
        assert_eq!(provider.get("nonexistent", "k1").unwrap(), None);

        let mut tx = provider.begin_tx().unwrap();
        tx.put("items", "k2", b"world").unwrap();
        tx.put("items", "other", b"skip").unwrap();
        provider.commit_tx(tx).unwrap();

        let pref = provider.scan_prefix("items", "k").unwrap();
        assert_eq!(pref.len(), 2);
        assert_eq!(pref[0].0, "k1");
        assert_eq!(pref[1].0, "k2");

        let trace = generate_trace_id();
        let ev = AuditEvent::new(
            trace.clone(),
            Some("u1".into()),
            AuditActionType::Mutation,
            json!({"table": "items"}),
        );
        provider.write_audit(&ev).unwrap();

        let found = provider.find_audit_by_trace_id(&trace).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, ev.id);

        let listed = provider.list_audit(10).unwrap();
        assert_eq!(listed.len(), 1);

        provider.flush().unwrap();
    }

    #[test]
    fn hot_snapshot_produces_valid_independent_tsr_database() {
        let dir = tempdir().unwrap();
        let live_path = dir.path().join("live.tsr");
        let snap_path = dir.path().join("backup.tsr");

        let live = RedbProvider::open(&live_path).unwrap();
        live.put_json("invoices", "inv-1", &json!({"id": "inv-1", "amount": 1500}))
            .unwrap();

        // Snapshot while live DB is still open (and verify overwrite works too)
        live.snapshot(&snap_path).unwrap();
        live.put_json("invoices", "inv-2", &json!({"id": "inv-2", "amount": 2500}))
            .unwrap();

        // First snapshot must still only contain inv-1
        {
            let snap = RedbProvider::open(&snap_path).unwrap();
            assert!(snap.get("invoices", "inv-1").unwrap().is_some());
            assert!(snap.get("invoices", "inv-2").unwrap().is_none());
        }

        // Overwrite existing snapshot safely (Windows rename test)
        live.snapshot(&snap_path).unwrap();
        {
            let snap2 = RedbProvider::open(&snap_path).unwrap();
            assert!(snap2.get("invoices", "inv-1").unwrap().is_some());
            assert!(snap2.get("invoices", "inv-2").unwrap().is_some());
        }
    }

    #[test]
    fn db_lock_and_xchacha20_encryption_protects_stolen_tsr_files() {
        let dir = tempdir().unwrap();
        let db_path = dir.path().join("locked.tsr");

        // 1. Create encrypted DB with access key
        {
            let provider =
                RedbProvider::open_with_key(&db_path, Some("correct-horse-battery"), true, true)
                    .unwrap();
            assert!(provider.is_encrypted());
            provider
                .put_json(
                    "patients",
                    "p-1",
                    &json!({"id": "p-1", "secret_note": "TOP_SECRET_CLINICAL_DATA"}),
                )
                .unwrap();
            let mut tx = provider.begin_tx().unwrap();
            tx.put(
                "patients",
                "p-2",
                b"{\"id\":\"p-2\",\"secret_note\":\"TX_SECRET\"}",
            )
            .unwrap();
            tx.commit().unwrap();
        }

        // 2. Plaintext secret must NOT appear anywhere in the raw .tsr file on disk
        let raw_disk_bytes = std::fs::read(&db_path).unwrap();
        let needle = b"TOP_SECRET_CLINICAL_DATA";
        assert!(
            !raw_disk_bytes.windows(needle.len()).any(|w| w == needle),
            "Plaintext leaked to disk on encrypted .tsr!"
        );

        // 3. Opening without a key or with the wrong key must fail with Unauthorized
        let no_key = RedbProvider::open(&db_path);
        assert!(matches!(no_key, Err(TesseraError::Unauthorized(_))));

        let wrong_key = RedbProvider::open_with_key(&db_path, Some("wrong-key"), false, true);
        assert!(matches!(wrong_key, Err(TesseraError::Unauthorized(_))));

        // 4. Opening with the correct key decrypts transparently
        let reopened =
            RedbProvider::open_with_key(&db_path, Some("correct-horse-battery"), false, true)
                .unwrap();
        assert!(reopened.is_encrypted());
        let p1: serde_json::Value = reopened.get_json("patients", "p-1").unwrap().unwrap();
        assert_eq!(p1["secret_note"], "TOP_SECRET_CLINICAL_DATA");
        let p2 = reopened.get("patients", "p-2").unwrap().unwrap();
        assert!(String::from_utf8_lossy(&p2).contains("TX_SECRET"));
    }
}
