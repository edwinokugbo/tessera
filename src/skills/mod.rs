//! Plane B Opt-In `.tsrskill` Sandbox Boundary (Wasmtime execution in Flight 2).
//! Owned by Agent 2 (Plane B AI & Ecosystem).

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::json;

use crate::contracts::{
    SessionClaims, SkillExecutor, SkillManifest, StorageProvider, TesseraError, TesseraResult,
};

/// Default execution timeout budget for sandboxed skills (Gate 8 blast-radius containment).
const DEFAULT_SKILL_TIMEOUT_SECS: u64 = 10;

/// Registry and Flight 2 Wasmtime boundary for opt-in `.tsrskill` packages stored in `_ai_skills`.
pub struct SkillRegistry {
    storage: Arc<dyn StorageProvider>,
    timeout: Duration,
}

impl SkillRegistry {
    /// Creates a new `SkillRegistry` backed by `_ai_skills` via Plane A `StorageProvider`.
    pub fn new(storage: Arc<dyn StorageProvider>) -> Self {
        Self {
            storage,
            timeout: Duration::from_secs(DEFAULT_SKILL_TIMEOUT_SECS),
        }
    }

    /// Configures a custom timeout budget (clamped to `1..=60` seconds).
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        let clamped = timeout.as_secs().clamp(1, 60);
        self.timeout = Duration::from_secs(clamped);
        self
    }

    /// Lists all registered `SkillManifest` records persisted in `_ai_skills`.
    pub fn list_skills(&self) -> TesseraResult<Vec<SkillManifest>> {
        let rows = self.storage.scan_prefix("_ai_skills", "")?;
        let mut skills = Vec::with_capacity(rows.len());
        for (_key, bytes) in rows {
            let manifest: SkillManifest = serde_json::from_slice(&bytes).map_err(|err| {
                TesseraError::Storage(format!("Failed to deserialize SkillManifest: {err}"))
            })?;
            skills.push(manifest);
        }
        skills.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(skills)
    }

    /// Registers or updates a `SkillManifest` in `_ai_skills`.
    pub fn register_skill(&self, manifest: SkillManifest) -> TesseraResult<()> {
        if manifest.id.trim().is_empty() {
            return Err(TesseraError::InvalidInput(
                "Skill manifest 'id' cannot be empty".into(),
            ));
        }
        if manifest.name.trim().is_empty() {
            return Err(TesseraError::InvalidInput(
                "Skill manifest 'name' cannot be empty".into(),
            ));
        }

        let bytes = serde_json::to_vec(&manifest).map_err(|err| {
            TesseraError::Internal(format!("Failed to serialize SkillManifest: {err}"))
        })?;
        self.storage.put("_ai_skills", &manifest.id, &bytes)
    }

    /// Retrieves a single `SkillManifest` by ID from `_ai_skills`.
    pub fn get_skill(&self, skill_id: &str) -> TesseraResult<Option<SkillManifest>> {
        match self.storage.get("_ai_skills", skill_id)? {
            Some(bytes) => {
                let manifest: SkillManifest = serde_json::from_slice(&bytes).map_err(|err| {
                    TesseraError::Storage(format!("Failed to deserialize SkillManifest: {err}"))
                })?;
                Ok(Some(manifest))
            }
            None => Ok(None),
        }
    }
}

#[async_trait]
impl SkillExecutor for SkillRegistry {
    async fn execute(
        &self,
        skill_id: &str,
        claims: &SessionClaims,
        input: serde_json::Value,
    ) -> TesseraResult<serde_json::Value> {
        let timeout_budget = self.timeout;
        let skill_id_owned = skill_id.to_string();
        let claims_owned = claims.clone();
        let storage = self.storage.clone();

        tokio::time::timeout(timeout_budget, async move {
            let Some(bytes) = storage.get("_ai_skills", &skill_id_owned)? else {
                return Err(TesseraError::NotFound(format!(
                    "Skill '{skill_id_owned}' is not installed"
                )));
            };

            let manifest: SkillManifest = serde_json::from_slice(&bytes).map_err(|err| {
                TesseraError::Storage(format!("Failed to deserialize SkillManifest: {err}"))
            })?;

            if !manifest.enabled {
                return Err(TesseraError::Forbidden(format!(
                    "Skill '{}' is currently disabled",
                    manifest.id
                )));
            }

            if let Some(required_role) = &manifest.required_role {
                if !claims_owned.is_admin && claims_owned.role_id != *required_role {
                    return Err(TesseraError::Forbidden(format!(
                        "Role '{}' is not authorized to execute skill '{}'",
                        claims_owned.role_id, manifest.id
                    )));
                }
            }

            // Flight 1 (v0.1) intentionally ships with zero Wasmtime bloatware.
            // Return a deterministic, structured Flight 2 boundary notice.
            Ok(json!({
                "status": "deferred_flight_2",
                "runtime": "wasmtime-boundary-v0.1",
                "skill_id": manifest.id,
                "name": manifest.name,
                "version": manifest.version,
                "timeout_secs": timeout_budget.as_secs(),
                "input_keys": input.as_object().map(|m| m.keys().cloned().collect::<Vec<_>>()).unwrap_or_default(),
                "notice": "Wasmtime sandbox execution for .tsrskill modules is scheduled for Flight 2 (v1.0). Zero Wasmtime runtime is bundled in v0.1."
            }))
        })
        .await
        .map_err(|_| {
            TesseraError::Internal(format!(
                "Skill '{skill_id}' exceeded execution timeout budget of {}s",
                timeout_budget.as_secs()
            ))
        })?
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, HashMap};
    use std::path::Path;
    use std::sync::Mutex;

    use super::*;
    use crate::contracts::{DatabaseSchema, StorageTx};

    #[derive(Default)]
    struct MemStorage {
        data: Mutex<BTreeMap<(String, String), Vec<u8>>>,
    }

    impl StorageProvider for MemStorage {
        fn get(&self, table: &str, key: &str) -> TesseraResult<Option<Vec<u8>>> {
            Ok(self
                .data
                .lock()
                .unwrap()
                .get(&(table.into(), key.into()))
                .cloned())
        }

        fn put(&self, table: &str, key: &str, value: &[u8]) -> TesseraResult<()> {
            self.data
                .lock()
                .unwrap()
                .insert((table.into(), key.into()), value.to_vec());
            Ok(())
        }

        fn delete(&self, table: &str, key: &str) -> TesseraResult<bool> {
            Ok(self
                .data
                .lock()
                .unwrap()
                .remove(&(table.into(), key.into()))
                .is_some())
        }

        fn scan_prefix(&self, table: &str, prefix: &str) -> TesseraResult<Vec<(String, Vec<u8>)>> {
            let guard = self.data.lock().unwrap();
            Ok(guard
                .iter()
                .filter(|((t, k), _)| t == table && k.starts_with(prefix))
                .map(|((_, k), v)| (k.clone(), v.clone()))
                .collect())
        }

        fn begin_tx(&self) -> TesseraResult<Box<dyn StorageTx>> {
            Err(TesseraError::Internal("unused".into()))
        }

        fn commit_tx(&self, _tx: Box<dyn StorageTx>) -> TesseraResult<()> {
            Ok(())
        }

        fn introspect_schema(&self) -> TesseraResult<DatabaseSchema> {
            Ok(DatabaseSchema::default())
        }

        fn snapshot(&self, _dest_path: &Path) -> TesseraResult<()> {
            Ok(())
        }
    }

    fn claims(role: &str, is_admin: bool) -> SessionClaims {
        SessionClaims {
            user_id: "u-1".into(),
            email: "u@acme.test".into(),
            role_id: role.into(),
            is_admin,
            custom: HashMap::new(),
        }
    }

    #[tokio::test]
    async fn enforces_enabled_and_required_role_then_returns_flight2_notice() {
        let storage = Arc::new(MemStorage::default());
        let registry = SkillRegistry::new(storage);

        registry
            .register_skill(SkillManifest {
                id: "pdf-invoicer".into(),
                name: "PDF Invoicer".into(),
                version: "0.1.0".into(),
                source_url: None,
                permissions: vec!["read:invoices".into()],
                required_role: Some("finance".into()),
                enabled: true,
            })
            .unwrap();

        registry
            .register_skill(SkillManifest {
                id: "disabled-skill".into(),
                name: "Disabled Skill".into(),
                version: "0.1.0".into(),
                source_url: None,
                permissions: vec![],
                required_role: None,
                enabled: false,
            })
            .unwrap();

        assert_eq!(registry.list_skills().unwrap().len(), 2);

        // Wrong role rejected
        let err = registry
            .execute("pdf-invoicer", &claims("sales", false), json!({}))
            .await
            .unwrap_err();
        assert!(matches!(err, TesseraError::Forbidden(_)));

        // Disabled skill rejected
        let err = registry
            .execute("disabled-skill", &claims("admin", true), json!({}))
            .await
            .unwrap_err();
        assert!(matches!(err, TesseraError::Forbidden(_)));

        // Authorized role succeeds with Flight 2 notice
        let res = registry
            .execute(
                "pdf-invoicer",
                &claims("finance", false),
                json!({"invoice_id": "inv-1"}),
            )
            .await
            .unwrap();
        assert_eq!(res["status"], "deferred_flight_2");
        assert_eq!(res["skill_id"], "pdf-invoicer");

        // Admin bypasses required_role
        let admin_res = registry
            .execute("pdf-invoicer", &claims("root", true), json!({}))
            .await
            .unwrap();
        assert_eq!(admin_res["status"], "deferred_flight_2");
    }
}
