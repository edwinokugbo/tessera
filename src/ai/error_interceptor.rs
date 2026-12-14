//! RBAC/RLS-Safe Semantic Error Interceptor (Gate 5.1 & Gate 5.3).
//!
//! Translates low-level relational constraint and RLS errors into plain-English guidance
//! plus optional recovery controls while guaranteeing:
//! - Production (`debug_mode == false`) responses NEVER include raw SQL, table DDL,
//!   rewritten plans, stack traces, or unauthorized row contents (`diagnostic: None`).
//! - Every intercepted error generates a `Trace ID` (`TSR-XXXXXX`) and persists the full
//!   `DiagnosticBundle` to `_ai_audit` via `ErrorSink`.
//! - `TesseraError::RlsDenied` NEVER invokes the LLM and NEVER reveals whether a target row exists.

use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;

use crate::contracts::{
    generate_trace_id, DiagnosticBundle, ErrorSink, InferenceProvider, SanitizedErrorResponse,
    SessionClaims, SuggestedFix, TesseraError,
};

/// Intercepts database & security errors, records full diagnostics to `ErrorSink`, and
/// returns an end-user-safe `SanitizedErrorResponse`.
pub struct SemanticErrorInterceptor {
    inference: Option<Arc<dyn InferenceProvider>>,
    error_sink: Arc<dyn ErrorSink>,
    debug_mode: bool,
}

impl SemanticErrorInterceptor {
    /// Creates a new `SemanticErrorInterceptor`.
    pub fn new(
        inference: Option<Arc<dyn InferenceProvider>>,
        error_sink: Arc<dyn ErrorSink>,
        debug_mode: bool,
    ) -> Self {
        Self {
            inference,
            error_sink,
            debug_mode,
        }
    }

    /// Returns whether local diagnostic bundles are attached to responses (`--debug`).
    pub fn is_debug_mode(&self) -> bool {
        self.debug_mode
    }

    /// Intercepts `err`, persists the full `DiagnosticBundle` via `ErrorSink`, and builds an
    /// RBAC/RLS-safe plain-English `SanitizedErrorResponse`.
    pub async fn intercept(
        &self,
        err: &TesseraError,
        claims: Option<&SessionClaims>,
        failing_sql: Option<String>,
        rewritten_plan: Option<String>,
        table_ddl: Option<String>,
    ) -> SanitizedErrorResponse {
        let trace_id = generate_trace_id();
        let error_code = err.error_code().to_string();

        let bundle = DiagnosticBundle {
            trace_id: trace_id.clone(),
            user_id: claims.map(|c| c.user_id.clone()),
            role_id: claims.map(|c| c.role_id.clone()),
            error_code: error_code.clone(),
            raw_error: err.to_string(),
            failing_sql,
            rewritten_plan,
            table_ddl: table_ddl.clone(),
            created_at: Utc::now(),
        };

        // Always record full diagnostics to `_ai_audit` and configured async sinks.
        if let Err(sink_err) = self
            .error_sink
            .emit_diagnostic(&trace_id, bundle.clone())
            .await
        {
            tracing::error!(
                trace_id = %trace_id,
                error = %sink_err,
                "Failed to emit diagnostic bundle to ErrorSink"
            );
        }

        // Start with deterministic, RBAC/RLS-safe plain-English guidance.
        let (mut title, mut explanation, mut suggested_fix) = deterministic_explanation(err);

        // Optionally enrich non-security-denial errors via bound InferenceProvider (strictly
        // passing only sanitized context + filtered DDL — never raw rows or raw SQL errors).
        if !err.is_security_denial() {
            if let Some(inf) = &self.inference {
                let ddl = table_ddl.as_deref().unwrap_or("");
                let enriched = tokio::time::timeout(
                    Duration::from_secs(3),
                    inf.explain_error(&error_code, &explanation, ddl),
                )
                .await;

                if let Ok(Ok(ai_resp)) = enriched {
                    if is_safe_llm_explanation(&ai_resp.title, &ai_resp.explanation) {
                        title = ai_resp.title;
                        explanation = ai_resp.explanation;
                        if ai_resp.suggested_fix.is_some() {
                            suggested_fix = ai_resp.suggested_fix;
                        }
                    }
                }
            }
        }

        SanitizedErrorResponse {
            trace_id,
            error_code,
            title,
            explanation,
            suggested_fix,
            diagnostic: if self.debug_mode { Some(bundle) } else { None },
        }
    }
}

/// Deterministic, zero-leakage plain-English explanations for all `TesseraError` variants.
fn deterministic_explanation(err: &TesseraError) -> (String, String, Option<SuggestedFix>) {
    match err {
        TesseraError::RlsDenied { .. } => (
            "Access Restricted".to_string(),
            "You do not have permission to access or modify this record under your role's security policy."
                .to_string(),
            None,
        ),
        TesseraError::Unauthorized(_) => (
            "Sign-In Required".to_string(),
            "Your session is missing or expired. Please sign in to continue.".to_string(),
            Some(SuggestedFix {
                label: "Sign In".to_string(),
                action_url: Some("/login".to_string()),
                method: Some("GET".to_string()),
                fields: None,
            }),
        ),
        TesseraError::Forbidden(_) => (
            "Permission Denied".to_string(),
            "Your current role does not have permission to perform this action.".to_string(),
            None,
        ),
        TesseraError::ForeignKeyViolation {
            table,
            column,
            referenced_table,
            detail,
        } => {
            let safe_table = sanitize_identifier(table);
            let safe_col = sanitize_identifier(column);
            let safe_ref = sanitize_identifier(referenced_table);
            let detail_lower = detail.to_ascii_lowercase();

            if detail_lower.contains("delete")
                || detail_lower.contains("referenced by")
                || detail_lower.contains("still referenced")
                || detail_lower.contains("open")
                || detail_lower.contains("child")
            {
                (
                    "Cannot Delete Linked Record".to_string(),
                    format!(
                        "This {safe_ref} record cannot be deleted because linked {safe_table} records still depend on it. Reassign or close those linked records before deleting."
                    ),
                    Some(SuggestedFix {
                        label: format!("View linked {safe_table}"),
                        action_url: None,
                        method: None,
                        fields: None,
                    }),
                )
            } else {
                (
                    "Related Record Required".to_string(),
                    format!(
                        "The value entered for '{safe_col}' in '{safe_table}' must reference an existing record in '{safe_ref}'. Please select a valid {safe_ref} and try again."
                    ),
                    Some(SuggestedFix {
                        label: format!("Select a valid {safe_ref}"),
                        action_url: None,
                        method: None,
                        fields: None,
                    }),
                )
            }
        }
        TesseraError::CheckViolation {
            table,
            constraint,
            detail,
        } => {
            let safe_table = sanitize_identifier(table);
            let combined = format!(
                "{} {}",
                constraint.to_ascii_lowercase(),
                detail.to_ascii_lowercase()
            );

            if combined.contains("amount")
                || combined.contains("payment")
                || combined.contains("positive")
                || combined.contains("negative")
                || combined.contains("> 0")
                || combined.contains(">= 0")
            {
                (
                    "Invalid Amount".to_string(),
                    format!(
                        "This entry violates a business rule on '{safe_table}': amounts and payments must be greater than zero."
                    ),
                    Some(SuggestedFix {
                        label: "Enter a positive amount".to_string(),
                        action_url: Some(format!("/mutate/{safe_table}")),
                        method: Some("POST".to_string()),
                        fields: None,
                    }),
                )
            } else {
                (
                    "Business Rule Violation".to_string(),
                    format!(
                        "This change could not be saved because one or more values do not satisfy the validation rules for '{safe_table}'. Please review your entries and try again."
                    ),
                    Some(SuggestedFix {
                        label: "Review and update values".to_string(),
                        action_url: None,
                        method: None,
                        fields: None,
                    }),
                )
            }
        }
        TesseraError::NotNullViolation { table, column } => {
            let safe_table = sanitize_identifier(table);
            let safe_col = sanitize_identifier(column);
            (
                "Required Field Missing".to_string(),
                format!(
                    "The '{safe_col}' field is required for '{safe_table}' and cannot be left blank."
                ),
                Some(SuggestedFix {
                    label: format!("Enter a value for '{safe_col}'"),
                    action_url: None,
                    method: None,
                    fields: None,
                }),
            )
        }
        TesseraError::UniqueViolation { table, column } => {
            let safe_table = sanitize_identifier(table);
            let safe_col = sanitize_identifier(column);
            (
                "Duplicate Value".to_string(),
                format!(
                    "A record in '{safe_table}' already uses this '{safe_col}'. Please enter a unique value."
                ),
                Some(SuggestedFix {
                    label: format!("Choose a different '{safe_col}'"),
                    action_url: None,
                    method: None,
                    fields: None,
                }),
            )
        }
        TesseraError::SchemaViolation { table, .. } => {
            let safe_table = sanitize_identifier(table);
            (
                "Invalid Data Format".to_string(),
                format!(
                    "The submitted values do not match the expected field format for '{safe_table}'. Please check your entries and try again."
                ),
                None,
            )
        }
        TesseraError::NotFound(_) => (
            "Record Not Found".to_string(),
            "The requested record or view could not be found.".to_string(),
            None,
        ),
        TesseraError::InvalidInput(_) => (
            "Invalid Input".to_string(),
            "Some submitted fields were invalid. Please review the form and try again.".to_string(),
            None,
        ),
        TesseraError::Storage(_)
        | TesseraError::QueryError(_)
        | TesseraError::InferenceError(_)
        | TesseraError::TemplateValidation(_)
        | TesseraError::ImportExport(_)
        | TesseraError::Internal(_) => (
            "Request Could Not Be Completed".to_string(),
            "Tessera could not complete your request right now. Please try again or provide the reference code to your administrator."
                .to_string(),
            None,
        ),
    }
}

/// Ensures table/column identifiers interpolated into user prose contain only safe identifier chars.
fn sanitize_identifier(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(64)
        .collect();
    if cleaned.is_empty() {
        "record".to_string()
    } else {
        cleaned
    }
}

/// Guards against an LLM accidentally echoing raw SQL, DDL, or internal engine terms into user text.
fn is_safe_llm_explanation(title: &str, explanation: &str) -> bool {
    if title.trim().is_empty() || explanation.trim().is_empty() {
        return false;
    }
    let combined = format!("{title} {explanation}").to_ascii_lowercase();
    let forbidden_leaks = [
        "create table",
        "select ",
        "table_scan",
        "logicalplan",
        "using_expr",
        "with check",
        "owner_id",
        "_ai_policies",
        "_ai_users",
    ];
    !forbidden_leaks
        .iter()
        .any(|needle| combined.contains(needle))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use async_trait::async_trait;

    use super::*;
    use crate::ai::mock::SpyInferenceProvider;
    use crate::contracts::TesseraResult;

    #[derive(Default)]
    struct RecordingSink {
        bundles: Mutex<Vec<(String, DiagnosticBundle)>>,
    }

    #[async_trait]
    impl ErrorSink for RecordingSink {
        async fn emit_diagnostic(
            &self,
            trace_id: &str,
            diagnostic_bundle: DiagnosticBundle,
        ) -> TesseraResult<()> {
            self.bundles
                .lock()
                .unwrap()
                .push((trace_id.to_string(), diagnostic_bundle));
            Ok(())
        }
    }

    fn test_claims() -> SessionClaims {
        SessionClaims {
            user_id: "u-alice".into(),
            email: "alice@acme.test".into(),
            role_id: "finance".into(),
            is_admin: false,
            custom: HashMap::new(),
        }
    }

    #[tokio::test]
    async fn prod_mode_strips_diagnostic_and_never_leaks_sql_or_row_data() {
        let sink = Arc::new(RecordingSink::default());
        let interceptor = SemanticErrorInterceptor::new(None, sink.clone(), false);

        let err = TesseraError::ForeignKeyViolation {
            table: "invoices".into(),
            column: "vendor_id".into(),
            referenced_table: "vendors".into(),
            detail: "Cannot delete vendor_id='secret-v99' still referenced by open invoice #8812"
                .into(),
        };

        let resp = interceptor
            .intercept(
                &err,
                Some(&test_claims()),
                Some("DELETE FROM vendors WHERE id = 'secret-v99'".into()),
                Some("TableScan: vendors filter=[owner_id = 'u-alice']".into()),
                Some("CREATE TABLE vendors (id TEXT PRIMARY KEY, secret_col TEXT);".into()),
            )
            .await;

        // Gate 5.1: diagnostic MUST be None in prod mode
        assert!(resp.diagnostic.is_none());
        assert!(resp.trace_id.starts_with("TSR-"));
        assert_eq!(resp.error_code, "ERR_FK_VIOLATION");

        // Must NOT leak raw SQL, DDL, plan, or secret row ID
        let user_text = format!("{} {}", resp.title, resp.explanation);
        assert!(!user_text.contains("DELETE FROM"));
        assert!(!user_text.contains("secret-v99"));
        assert!(!user_text.contains("CREATE TABLE"));
        assert!(!user_text.contains("TableScan"));
        assert!(user_text.contains("vendors"));
        assert!(user_text.contains("invoices"));

        // Gate 5.3: Full diagnostic bundle MUST be sent to ErrorSink with matching trace_id
        let recorded = sink.bundles.lock().unwrap();
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].0, resp.trace_id);
        assert_eq!(
            recorded[0].1.failing_sql.as_deref(),
            Some("DELETE FROM vendors WHERE id = 'secret-v99'")
        );
    }

    #[tokio::test]
    async fn debug_mode_attaches_full_diagnostic_bundle() {
        let sink = Arc::new(RecordingSink::default());
        let interceptor = SemanticErrorInterceptor::new(None, sink, true);

        let err = TesseraError::CheckViolation {
            table: "payments".into(),
            constraint: "chk_payment_amount_positive".into(),
            detail: "amount > 0 failed for value -50".into(),
        };

        let resp = interceptor
            .intercept(
                &err,
                Some(&test_claims()),
                Some("INSERT INTO payments (amount) VALUES (-50)".into()),
                None,
                Some("CREATE TABLE payments (amount REAL CHECK(amount > 0));".into()),
            )
            .await;

        assert!(resp.diagnostic.is_some());
        let diag = resp.diagnostic.unwrap();
        assert_eq!(diag.trace_id, resp.trace_id);
        assert_eq!(diag.error_code, "ERR_CHECK_VIOLATION");
        assert!(resp.explanation.contains("greater than zero"));
        assert!(resp.suggested_fix.is_some());
    }

    #[tokio::test]
    async fn rls_denied_never_invokes_llm_and_hides_target_row_existence() {
        let sink = Arc::new(RecordingSink::default());
        let panic_llm = Arc::new(SpyInferenceProvider::panic_on_call());
        let interceptor = SemanticErrorInterceptor::new(Some(panic_llm), sink.clone(), false);

        let err = TesseraError::RlsDenied {
            table: "payroll".into(),
            role_id: "sales".into(),
            reason: "Row salary=250000 belongs to owner_id='ceo-1'".into(),
        };

        let resp = interceptor
            .intercept(&err, Some(&test_claims()), None, None, None)
            .await;

        assert!(resp.diagnostic.is_none());
        assert_eq!(resp.error_code, "ERR_RLS_DENIED");
        assert!(!resp.explanation.contains("250000"));
        assert!(!resp.explanation.contains("ceo-1"));
        assert!(!resp.explanation.contains("payroll"));
        assert!(resp.explanation.contains("security policy"));
        assert_eq!(sink.bundles.lock().unwrap().len(), 1);
    }
}
