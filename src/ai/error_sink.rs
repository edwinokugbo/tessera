//! Production diagnostic `CompositeErrorSink` (`_ai_audit`, structured logs, async webhook & email).
//!
//! Enforces Gate 5.3: every failed write or query persists a complete diagnostic record to
//! `_ai_audit` keyed by `trace_id`, while optional webhook/email alerts dispatch asynchronously
//! via `tokio::spawn` without ever blocking the end-user HTTP response.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use reqwest::Client;

use crate::contracts::{
    AuditActionType, AuditEvent, DiagnosticBundle, ErrorSink, ErrorSinkMode, StorageProvider,
    TesseraError, TesseraResult,
};

/// Composite diagnostic sink writing to `_ai_audit` and dispatching configured alert channels.
pub struct CompositeErrorSink {
    storage: Arc<dyn StorageProvider>,
    modes: Vec<ErrorSinkMode>,
    admin_email: Option<String>,
    webhook_url: Option<String>,
    http_client: Client,
}

impl CompositeErrorSink {
    /// Creates a new `CompositeErrorSink` backed by Plane A `StorageProvider`.
    pub fn new(
        storage: Arc<dyn StorageProvider>,
        modes: Vec<ErrorSinkMode>,
        admin_email: Option<String>,
        webhook_url: Option<String>,
    ) -> Self {
        let http_client = Client::builder()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap_or_else(|_| Client::new());

        Self {
            storage,
            modes,
            admin_email,
            webhook_url,
            http_client,
        }
    }
}

#[async_trait]
impl ErrorSink for CompositeErrorSink {
    async fn emit_diagnostic(
        &self,
        trace_id: &str,
        diagnostic_bundle: DiagnosticBundle,
    ) -> TesseraResult<()> {
        let action_type = if diagnostic_bundle.error_code == "ERR_RLS_DENIED" {
            AuditActionType::RlsDenied
        } else {
            AuditActionType::ErrorIntercept
        };

        let payload = serde_json::to_value(&diagnostic_bundle).map_err(|err| {
            TesseraError::Internal(format!("Failed to serialize DiagnosticBundle: {err}"))
        })?;

        let event = AuditEvent::new(
            trace_id,
            diagnostic_bundle.user_id.clone(),
            action_type,
            payload,
        );

        let bytes = serde_json::to_vec(&event).map_err(|err| {
            TesseraError::Internal(format!("Failed to serialize AuditEvent: {err}"))
        })?;

        // Always persist full diagnostic record into `_ai_audit`.
        self.storage.put("_ai_audit", &event.id, &bytes)?;

        if self.modes.contains(&ErrorSinkMode::Log) {
            tracing::warn!(
                trace_id = %trace_id,
                error_code = %diagnostic_bundle.error_code,
                user_id = ?diagnostic_bundle.user_id,
                role_id = ?diagnostic_bundle.role_id,
                raw_error = %diagnostic_bundle.raw_error,
                "Tessera diagnostic error recorded"
            );
        }

        if self.modes.contains(&ErrorSinkMode::Webhook) {
            if let Some(url) = self
                .webhook_url
                .as_deref()
                .map(str::trim)
                .filter(|u| !u.is_empty())
                .map(std::string::ToString::to_string)
            {
                let client = self.http_client.clone();
                let bundle = diagnostic_bundle.clone();
                let tid = trace_id.to_string();
                tokio::spawn(async move {
                    match client.post(&url).json(&bundle).send().await {
                        Ok(resp) if resp.status().is_success() => {
                            tracing::debug!(
                                trace_id = %tid,
                                webhook_url = %url,
                                "Dispatched diagnostic webhook alert"
                            );
                        }
                        Ok(resp) => {
                            tracing::warn!(
                                trace_id = %tid,
                                webhook_url = %url,
                                status = %resp.status(),
                                "Diagnostic webhook returned non-2xx status"
                            );
                        }
                        Err(err) => {
                            tracing::warn!(
                                trace_id = %tid,
                                webhook_url = %url,
                                error = %err,
                                "Diagnostic webhook delivery failed"
                            );
                        }
                    }
                });
            }
        }

        if self.modes.contains(&ErrorSinkMode::Email) {
            if let Some(recipient) = self
                .admin_email
                .as_deref()
                .map(str::trim)
                .filter(|e| !e.is_empty())
                .map(std::string::ToString::to_string)
            {
                let tid = trace_id.to_string();
                let error_code = diagnostic_bundle.error_code.clone();
                let raw_error = diagnostic_bundle.raw_error.clone();
                tokio::spawn(async move {
                    // Non-blocking structured alert dispatch hook (SMTP transport deferred to Flight 2).
                    tracing::warn!(
                        target: "tessera::error_sink::email",
                        recipient = %recipient,
                        trace_id = %tid,
                        error_code = %error_code,
                        raw_error = %raw_error,
                        "Queued admin diagnostic email alert"
                    );
                });
            }
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::Path;
    use std::sync::Mutex;

    use chrono::Utc;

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
            Err(TesseraError::Internal("unused in test".into()))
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

    #[tokio::test]
    async fn writes_rls_and_error_intercept_events_to_ai_audit() {
        let storage = Arc::new(MemStorage::default());
        let sink = CompositeErrorSink::new(
            storage.clone(),
            vec![ErrorSinkMode::Log, ErrorSinkMode::Email],
            Some("ops@acme.test".into()),
            None,
        );

        let rls_bundle = DiagnosticBundle {
            trace_id: "TSR-AAA111".into(),
            user_id: Some("u-42".into()),
            role_id: Some("sales".into()),
            error_code: "ERR_RLS_DENIED".into(),
            raw_error: "ERR_RLS_DENIED: owner_id mismatch".into(),
            failing_sql: None,
            rewritten_plan: None,
            table_ddl: None,
            created_at: Utc::now(),
        };
        sink.emit_diagnostic("TSR-AAA111", rls_bundle)
            .await
            .unwrap();

        let fk_bundle = DiagnosticBundle {
            trace_id: "TSR-BBB222".into(),
            user_id: Some("u-42".into()),
            role_id: Some("finance".into()),
            error_code: "ERR_FK_VIOLATION".into(),
            raw_error: "FK failed".into(),
            failing_sql: Some("DELETE FROM vendors".into()),
            rewritten_plan: None,
            table_ddl: None,
            created_at: Utc::now(),
        };
        sink.emit_diagnostic("TSR-BBB222", fk_bundle).await.unwrap();

        let entries = storage.scan_prefix("_ai_audit", "").unwrap();
        assert_eq!(entries.len(), 2);

        let events: Vec<AuditEvent> = entries
            .into_iter()
            .map(|(_, bytes)| serde_json::from_slice(&bytes).unwrap())
            .collect();

        assert!(events
            .iter()
            .any(|e| e.trace_id == "TSR-AAA111" && e.action_type == AuditActionType::RlsDenied));
        assert!(events.iter().any(
            |e| e.trace_id == "TSR-BBB222" && e.action_type == AuditActionType::ErrorIntercept
        ));
    }
}
