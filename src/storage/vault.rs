//! Plane A Pure-Rust Encrypted Secrets Vault (`_ai_vault`, `ITEM-07`).
//!
//! Security Invariants:
//! - Strictly Plane A: zero Plane B / AI / skills / MCP imports (Gate 1.1).
//! - Uses audited pure-Rust `XChaCha20Poly1305` (192-bit OS random nonce + Poly1305 AEAD tag,
//!   zero OpenSSL / C FFI so static Linux `musl` / `FROM scratch` parity is preserved).
//! - Associated Authenticated Data (AAD) binds every ciphertext to `"{db_filename}:{secret_name}"`,
//!   preventing cross-secret or cross-DB ciphertext swapping.
//! - Master key NEVER lives inside the `.tsr` file and NEVER falls back to a default/empty key.
//!   Sourced strictly from `TESSERA_VAULT_KEY` env var, `--vault-key-file <path>`, or explicit
//!   `unlock_with_key_material(...)`. If unconfigured, Vault is LOCKED and fails closed!
//! - `_ai_vault` is automatically protected by `is_system_table("_ai_vault") == true`.
//! - Never exported by `IoEngine::export_full_sql` even with `--include-system`.

use std::path::Path;
use std::sync::{Arc, RwLock};

use argon2::Argon2;
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use chrono::Utc;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::contracts::{
    generate_trace_id, AuditActionType, AuditEvent, StorageProvider, TesseraError, TesseraResult,
};
use crate::storage::RedbProvider;

/// Reserved `redb` table storing encrypted vault entries (auto-protected by `_ai_*` prefix!).
pub const VAULT_TABLE: &str = "_ai_vault";

/// Transparent secret reference prefix resolved by plugins, webhooks, triggers, and inference.
pub const VAULT_URI_PREFIX: &str = "vault://";

/// Environment variable providing the 32-byte master key (hex, base64, or passphrase).
pub const VAULT_KEY_ENV: &str = "TESSERA_VAULT_KEY";

/// Encrypted record stored in `_ai_vault` (never stores plaintext!).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultEntry {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub nonce_hex: String,
    pub ciphertext_hex: String,
    pub created_at: String,
    pub updated_at: String,
}

/// Non-secret metadata view returned to Admin listings (NEVER contains plaintext or ciphertext!).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultSecretSummary {
    pub name: String,
    pub description: String,
    pub created_at: String,
    pub updated_at: String,
}

/// Derives a 32-byte symmetric master key from a 64-char hex string, 32-byte base64 string,
/// or arbitrary non-empty passphrase via Argon2id with a domain-separated salt.
pub fn derive_vault_master_key(raw: &str) -> TesseraResult<[u8; 32]> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(TesseraError::InvalidInput(
            "Vault master key material cannot be empty".into(),
        ));
    }
    if trimmed.len() == 64 {
        if let Ok(bytes) = hex::decode(trimmed) {
            if bytes.len() == 32 {
                let mut key = [0u8; 32];
                key.copy_from_slice(&bytes);
                return Ok(key);
            }
        }
    }
    if let Ok(bytes) = B64.decode(trimmed) {
        if bytes.len() == 32 {
            let mut key = [0u8; 32];
            key.copy_from_slice(&bytes);
            return Ok(key);
        }
    }
    let mut key = [0u8; 32];
    Argon2::default()
        .hash_password_into(trimmed.as_bytes(), b"tessera-vault-kdf-v1", &mut key)
        .map_err(|e| TesseraError::Internal(format!("Vault Argon2id KDF failed: {e}")))?;
    Ok(key)
}

fn validate_secret_name(name: &str) -> TesseraResult<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return Err(TesseraError::InvalidInput(
            "Vault secret name must be 1..=128 characters".into(),
        ));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
    {
        return Err(TesseraError::InvalidInput(format!(
            "Invalid vault secret name '{trimmed}': allowed characters are A-Z, a-z, 0-9, '_', '-', '.'"
        )));
    }
    Ok(trimmed.to_string())
}

/// Per-DB pure-Rust AEAD encrypted secrets vault backed by `_ai_vault` in `RedbProvider`.
pub struct VaultManager {
    storage: Arc<RedbProvider>,
    db_filename: String,
    master_key: RwLock<Option<[u8; 32]>>,
}

impl VaultManager {
    /// Initializes a `VaultManager`, attempting to load `TESSERA_VAULT_KEY` from the environment.
    /// If `TESSERA_VAULT_KEY` is unset/empty, starts LOCKED (fail-closed!).
    pub fn new(storage: Arc<RedbProvider>) -> Self {
        let db_filename = storage
            .path()
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("tessera.tsr")
            .to_string();
        let env_key = std::env::var(VAULT_KEY_ENV)
            .ok()
            .and_then(|raw| derive_vault_master_key(&raw).ok());
        Self {
            storage,
            db_filename,
            master_key: RwLock::new(env_key),
        }
    }

    /// Returns `true` if a 32-byte master key is currently loaded in memory.
    pub fn is_unlocked(&self) -> bool {
        self.master_key.read().map(|g| g.is_some()).unwrap_or(false)
    }

    /// Loads the vault master key from raw hex, base64, or passphrase material.
    pub fn unlock_with_key_material(&self, raw: &str) -> TesseraResult<()> {
        let key = derive_vault_master_key(raw)?;
        let mut guard = self
            .master_key
            .write()
            .map_err(|_| TesseraError::Internal("Vault lock poisoned".into()))?;
        *guard = Some(key);
        Ok(())
    }

    /// Loads the vault master key from a dedicated key file (`--vault-key-file <path>`).
    pub fn unlock_from_key_file(&self, path: &Path) -> TesseraResult<()> {
        let raw = std::fs::read_to_string(path).map_err(|e| {
            TesseraError::InvalidInput(format!(
                "Failed to read vault key file '{}': {e}",
                path.display()
            ))
        })?;
        self.unlock_with_key_material(&raw)
    }

    /// Locks the vault and zeroes the in-memory master key.
    pub fn lock(&self) {
        if let Ok(mut guard) = self.master_key.write() {
            if let Some(ref mut key) = *guard {
                for b in key.iter_mut() {
                    *b = 0;
                }
            }
            *guard = None;
        }
    }

    fn require_key(&self) -> TesseraResult<[u8; 32]> {
        self.master_key.read().ok().and_then(|g| *g).ok_or_else(|| {
            TesseraError::Forbidden(format!(
                "Vault is locked: configure {VAULT_KEY_ENV} or pass --vault-key-file <path>"
            ))
        })
    }

    fn aad_for(&self, secret_name: &str) -> Vec<u8> {
        format!("{}:{secret_name}", self.db_filename).into_bytes()
    }

    /// Encrypts and stores a secret in `_ai_vault` with a fresh 192-bit OS random nonce and
    /// domain-bound AAD, logging ONLY the secret `name` (never the value!) to `_ai_audit`.
    pub fn put_secret(
        &self,
        name: &str,
        plaintext_value: &str,
        description: &str,
        actor_user_id: Option<String>,
    ) -> TesseraResult<VaultSecretSummary> {
        let key = self.require_key()?;
        let clean_name = validate_secret_name(name)?;
        if plaintext_value.is_empty() {
            return Err(TesseraError::InvalidInput(
                "Vault secret value cannot be empty".into(),
            ));
        }

        let cipher = XChaCha20Poly1305::new((&key).into());
        let mut nonce_bytes = [0u8; 24];
        rand::rngs::OsRng.fill_bytes(&mut nonce_bytes);
        let nonce = XNonce::from_slice(&nonce_bytes);
        let aad = self.aad_for(&clean_name);

        let ciphertext = cipher
            .encrypt(
                nonce,
                Payload {
                    msg: plaintext_value.as_bytes(),
                    aad: &aad,
                },
            )
            .map_err(|_| TesseraError::Internal("Vault AEAD encryption failed".into()))?;

        let now = Utc::now().to_rfc3339();
        let created_at = self
            .storage
            .get_json::<VaultEntry>(VAULT_TABLE, &clean_name)?
            .map(|e| e.created_at)
            .unwrap_or_else(|| now.clone());

        let entry = VaultEntry {
            name: clean_name.clone(),
            description: description.trim().chars().take(240).collect(),
            nonce_hex: hex::encode(nonce_bytes),
            ciphertext_hex: hex::encode(ciphertext),
            created_at: created_at.clone(),
            updated_at: now.clone(),
        };

        self.storage.put_json(VAULT_TABLE, &clean_name, &entry)?;

        let audit = AuditEvent::new(
            generate_trace_id(),
            actor_user_id,
            AuditActionType::Mutation,
            json!({
                "action": "vault_secret_put",
                "secret_name": clean_name,
            }),
        );
        let _ = self.storage.write_audit(&audit);

        Ok(VaultSecretSummary {
            name: clean_name,
            description: entry.description,
            created_at,
            updated_at: now,
        })
    }

    /// Decrypts a stored secret in memory using `XChaCha20Poly1305` + AAD verification.
    /// Fails closed if the vault is locked, key is wrong, ciphertext/nonce is tampered, or AAD mismatches.
    pub fn get_secret(&self, name: &str) -> TesseraResult<String> {
        let key = self.require_key()?;
        let clean_name = validate_secret_name(name)?;
        let entry = self
            .storage
            .get_json::<VaultEntry>(VAULT_TABLE, &clean_name)?
            .ok_or_else(|| {
                TesseraError::NotFound(format!("Vault secret '{clean_name}' not found"))
            })?;

        let nonce_bytes = hex::decode(&entry.nonce_hex)
            .map_err(|_| TesseraError::Storage("Corrupt vault nonce encoding".into()))?;
        if nonce_bytes.len() != 24 {
            return Err(TesseraError::Storage("Invalid vault nonce length".into()));
        }
        let ciphertext = hex::decode(&entry.ciphertext_hex)
            .map_err(|_| TesseraError::Storage("Corrupt vault ciphertext encoding".into()))?;

        let cipher = XChaCha20Poly1305::new((&key).into());
        let nonce = XNonce::from_slice(&nonce_bytes);
        let aad = self.aad_for(&clean_name);

        let plaintext = cipher
            .decrypt(
                nonce,
                Payload {
                    msg: ciphertext.as_slice(),
                    aad: &aad,
                },
            )
            .map_err(|_| {
                TesseraError::Forbidden(format!(
                    "Vault AEAD decryption failed for '{clean_name}' (wrong master key or tampered ciphertext/AAD)"
                ))
            })?;

        String::from_utf8(plaintext)
            .map_err(|_| TesseraError::Storage("Decrypted vault secret is not valid UTF-8".into()))
    }

    /// Transparently resolves `vault://<secret_name>` references into decrypted secret strings.
    /// Non-`vault://` inputs pass through unchanged.
    pub fn resolve_secret(&self, raw: &str) -> TesseraResult<String> {
        let trimmed = raw.trim();
        if let Some(secret_name) = trimmed.strip_prefix(VAULT_URI_PREFIX) {
            self.get_secret(secret_name)
        } else {
            Ok(raw.to_string())
        }
    }

    /// Lists secret metadata (names, descriptions, timestamps) — NEVER returns plaintext or ciphertext!
    pub fn list_secrets(&self) -> TesseraResult<Vec<VaultSecretSummary>> {
        let entries = self.storage.scan_json::<VaultEntry>(VAULT_TABLE, "")?;
        let mut summaries: Vec<VaultSecretSummary> = entries
            .into_iter()
            .map(|(_, e)| VaultSecretSummary {
                name: e.name,
                description: e.description,
                created_at: e.created_at,
                updated_at: e.updated_at,
            })
            .collect();
        summaries.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(summaries)
    }

    /// Deletes a secret by name and writes an immutable audit event (name only).
    pub fn delete_secret(&self, name: &str, actor_user_id: Option<String>) -> TesseraResult<bool> {
        let clean_name = validate_secret_name(name)?;
        let existed = self
            .storage
            .get_json::<VaultEntry>(VAULT_TABLE, &clean_name)?
            .is_some();
        if existed {
            self.storage.delete(VAULT_TABLE, &clean_name)?;
            let audit = AuditEvent::new(
                generate_trace_id(),
                actor_user_id,
                AuditActionType::Mutation,
                json!({
                    "action": "vault_secret_delete",
                    "secret_name": clean_name,
                }),
            );
            let _ = self.storage.write_audit(&audit);
        }
        Ok(existed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn vault_aead_roundtrip_tamper_detection_wrong_key_and_fail_closed() {
        let dir = tempdir().unwrap();
        let storage = Arc::new(RedbProvider::open(dir.path().join("vault_test.tsr")).unwrap());
        let vault = VaultManager::new(Arc::clone(&storage));
        vault.lock();

        // 1. Fail-closed when locked
        assert!(!vault.is_unlocked());
        assert!(vault
            .put_secret("stripe_key", "sk_live_999", "Stripe", None)
            .is_err());

        // 2. Unlock & store secret; raw redb bytes MUST NOT contain plaintext
        vault
            .unlock_with_key_material("super-secret-master-passphrase-2026")
            .unwrap();
        assert!(vault.is_unlocked());
        vault
            .put_secret("stripe_key", "sk_live_999_secret", "Stripe live key", None)
            .unwrap();

        let raw_bytes = storage.get(VAULT_TABLE, "stripe_key").unwrap().unwrap();
        let raw_text = String::from_utf8_lossy(&raw_bytes);
        assert!(!raw_text.contains("sk_live_999_secret"));

        // 3. Round-trip decrypt & transparent `vault://` resolution
        assert_eq!(
            vault.get_secret("stripe_key").unwrap(),
            "sk_live_999_secret"
        );
        assert_eq!(
            vault.resolve_secret("vault://stripe_key").unwrap(),
            "sk_live_999_secret"
        );
        assert_eq!(vault.resolve_secret("plain_val").unwrap(), "plain_val");

        // 4. Wrong master key fails AEAD decryption
        vault
            .unlock_with_key_material("wrong-master-passphrase")
            .unwrap();
        assert!(vault.get_secret("stripe_key").is_err());

        // 5. Restore valid key, tamper 1 byte of ciphertext -> AEAD decryption fails!
        vault
            .unlock_with_key_material("super-secret-master-passphrase-2026")
            .unwrap();
        let mut entry: VaultEntry = storage
            .get_json(VAULT_TABLE, "stripe_key")
            .unwrap()
            .unwrap();
        let mut ct = hex::decode(&entry.ciphertext_hex).unwrap();
        ct[0] ^= 0xff;
        entry.ciphertext_hex = hex::encode(ct);
        storage.put_json(VAULT_TABLE, "stripe_key", &entry).unwrap();
        assert!(vault.get_secret("stripe_key").is_err());

        // 6. AAD mismatch check: copy valid entry under different secret name -> fails decryption!
        vault
            .put_secret("orig_secret", "secret_payload", "orig", None)
            .unwrap();
        let valid_entry: VaultEntry = storage
            .get_json(VAULT_TABLE, "orig_secret")
            .unwrap()
            .unwrap();
        storage
            .put_json(VAULT_TABLE, "swapped_secret", &valid_entry)
            .unwrap();
        assert!(vault.get_secret("swapped_secret").is_err());
    }
}
