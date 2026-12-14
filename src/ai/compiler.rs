//! UI DBlet Compiler with Plane A `EXPLAIN` validation, Theme Contract v1 linting,
//! and up to 2 self-correction retries (3 total attempts).
//!
//! **Gate 3.3 Guarantee:** Only RBAC-filtered DDL (`rbac.slice_schema_for_role`) and the
//! user prompt are ever sent to `InferenceProvider::compile_dblet` — zero live table rows.

use std::sync::Arc;

use uuid::Uuid;

use crate::ai::theme_lint::ThemeContractLinter;
use crate::contracts::{
    normalize_slug, DatabaseSchema, Dblet, DbletOutputFormat, InferenceProvider, MutationOp,
    RbacGuard, ReadOnlyQueryExecutor, SessionClaims, TesseraError, TesseraResult,
};

/// Maximum number of compile attempts (1 initial attempt + 2 self-correction retries).
const MAX_COMPILE_ATTEMPTS: usize = 3;

/// Compiles role-scoped, verified UI DBlets from RBAC-filtered DDL and natural-language prompts.
pub struct DbletCompiler {
    inference: Arc<dyn InferenceProvider>,
    query_exec: Arc<dyn ReadOnlyQueryExecutor>,
    rbac: Arc<dyn RbacGuard>,
}

impl DbletCompiler {
    /// Creates a new `DbletCompiler` wired exclusively through `crate::contracts` traits.
    pub fn new(
        inference: Arc<dyn InferenceProvider>,
        query_exec: Arc<dyn ReadOnlyQueryExecutor>,
        rbac: Arc<dyn RbacGuard>,
    ) -> Self {
        Self {
            inference,
            query_exec,
            rbac,
        }
    }

    /// Compiles a validated `Dblet` for `claims` from `schema` and `prompt`.
    ///
    /// Steps:
    /// 1. Calls `rbac.slice_schema_for_role(schema, claims)` to obtain strictly DDL-only metadata.
    /// 2. Runs up to 3 attempts (initial + 2 self-correction retries), feeding any prior
    ///    `EXPLAIN` or `ThemeContractLinter` error back as `previous_error`.
    /// 3. Each attempt verifies:
    ///    - `query_exec.explain_readonly(&draft.bound_sql, claims).await` (read-only + valid SQL + RBAC + RLS)
    ///    - `ThemeContractLinter::validate_template_html(&draft.html_template)` (Theme Contract v1 + MiniJinja + XSS)
    pub async fn compile(
        &self,
        schema: &DatabaseSchema,
        claims: &SessionClaims,
        prompt: &str,
    ) -> TesseraResult<Dblet> {
        let trimmed_prompt = prompt.trim();
        if trimmed_prompt.is_empty() {
            return Err(TesseraError::InvalidInput(
                "Prompt cannot be empty when compiling a DBlet".into(),
            ));
        }

        // Gate 3.3: Strictly DDL-only schema slice — zero live row data ever leaves Plane A.
        let filtered_ddl = self.rbac.slice_schema_for_role(schema, claims)?;
        if filtered_ddl.trim().is_empty() {
            return Err(TesseraError::Forbidden(
                "No accessible tables in schema for the current role".into(),
            ));
        }

        let mut previous_error: Option<String> = None;
        let mut last_err: Option<TesseraError> = None;

        for attempt in 1..=MAX_COMPILE_ATTEMPTS {
            let draft = match self
                .inference
                .compile_dblet(&filtered_ddl, trimmed_prompt, previous_error.as_deref())
                .await
            {
                Ok(d) => d,
                Err(err) => {
                    tracing::warn!(
                        attempt,
                        max_attempts = MAX_COMPILE_ATTEMPTS,
                        error = %err,
                        "DBlet inference attempt failed"
                    );
                    // Fail fast on transport/timeout/endpoint errors rather than burning 3x timeout.
                    let msg = err.to_string();
                    if msg.contains("Failed to contact inference provider")
                        || msg.contains("returned HTTP ")
                    {
                        return Err(err);
                    }
                    previous_error = Some(err.to_string());
                    last_err = Some(err);
                    continue;
                }
            };

            // Step 1: Verify read-only SQL via Plane A EXPLAIN (enforces read-only, schema, RBAC & RLS).
            if draft.bound_sql.trim().is_empty() {
                let err = TesseraError::QueryError("Compiled DBlet emitted empty SQL".into());
                previous_error = Some(err.to_string());
                last_err = Some(err);
                continue;
            }

            if let Err(err) = self
                .query_exec
                .explain_readonly(&draft.bound_sql, claims)
                .await
            {
                // Fail fast immediately on RBAC / RLS authorization denial — NEVER retry
                // or leak unauthorized table details back to the LLM.
                if matches!(
                    err,
                    TesseraError::Forbidden(_) | TesseraError::RlsDenied { .. }
                ) {
                    return Err(err);
                }
                tracing::warn!(
                    attempt,
                    max_attempts = MAX_COMPILE_ATTEMPTS,
                    error = %err,
                    "DBlet EXPLAIN validation failed; scheduling retry"
                );
                previous_error = Some(format!("SQL EXPLAIN validation failed: {err}"));
                last_err = Some(err);
                continue;
            }

            // Step 2: Enforce Tessera Theme Contract v1 & MiniJinja AutoEscape::Html compilation.
            if let Err(err) = ThemeContractLinter::validate_template_html(&draft.html_template) {
                tracing::warn!(
                    attempt,
                    max_attempts = MAX_COMPILE_ATTEMPTS,
                    error = %err,
                    "DBlet Theme Contract v1 validation failed; scheduling retry"
                );
                previous_error = Some(format!("Theme Contract v1 validation failed: {err}"));
                last_err = Some(err);
                continue;
            }

            // Step 2b: Verify every `/mutate/<table>` form target is authorized for this role.
            for target_tbl in extract_mutate_targets(&draft.html_template) {
                self.rbac
                    .authorize_mutation(claims, &target_tbl, MutationOp::Insert)?;
            }

            // Step 3: Enforce schema-aware completeness on any INSERT `/mutate/<table>` forms.
            if let Err(err) =
                ThemeContractLinter::validate_forms_against_schema(&draft.html_template, schema)
            {
                tracing::warn!(
                    attempt,
                    max_attempts = MAX_COMPILE_ATTEMPTS,
                    error = %err,
                    "DBlet form schema validation failed; scheduling retry"
                );
                previous_error = Some(format!("Form validation failed: {err}"));
                last_err = Some(err);
                continue;
            }

            let slug_source = if draft.slug.trim().is_empty() {
                trimmed_prompt
            } else {
                draft.slug.as_str()
            };

            return Ok(Dblet {
                id: Uuid::now_v7().to_string(),
                slug: normalize_slug(slug_source),
                role_id: claims.role_id.clone(),
                prompt_text: trimmed_prompt.to_string(),
                bound_sql: draft.bound_sql,
                html_template: draft.html_template,
                output_format: DbletOutputFormat::Html,
                is_pinned: false,
                hit_count: 0,
                schema_version: schema.schema_version,
            });
        }

        Err(last_err.unwrap_or_else(|| {
            TesseraError::InferenceError(format!(
                "DBlet compilation failed after {MAX_COMPILE_ATTEMPTS} attempts"
            ))
        }))
    }
}

fn extract_mutate_targets(html: &str) -> Vec<String> {
    let mut out = Vec::new();
    let lower = html.to_ascii_lowercase();
    let mut rest = lower.as_str();
    while let Some(pos) = rest.find("/mutate/") {
        let after = &rest[pos + "/mutate/".len()..];
        let tbl: String = after
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        if !tbl.is_empty() && !out.contains(&tbl) {
            out.push(tbl);
        }
        rest = after;
    }
    out
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use async_trait::async_trait;

    use super::*;
    use crate::ai::mock::MockInferenceProvider;
    use crate::contracts::{CompiledDbletDraft, MutationOp, QueryResult, RlsPolicy, TableSchema};

    struct StubRbac {
        ddl: String,
    }

    impl RbacGuard for StubRbac {
        fn authenticate(&self, _email: &str, _password: &str) -> TesseraResult<SessionClaims> {
            Err(TesseraError::Unauthorized("stub".into()))
        }

        fn slice_schema_for_role(
            &self,
            _schema: &DatabaseSchema,
            _claims: &SessionClaims,
        ) -> TesseraResult<String> {
            Ok(self.ddl.clone())
        }

        fn authorize_mutation(
            &self,
            _claims: &SessionClaims,
            _table: &str,
            _op: MutationOp,
        ) -> TesseraResult<()> {
            Ok(())
        }

        fn get_rls_policies(&self, _table: Option<&str>) -> TesseraResult<Vec<RlsPolicy>> {
            Ok(vec![])
        }
    }

    struct StubQueryExec {
        reject_sql_containing: Option<String>,
        explain_calls: AtomicUsize,
    }

    #[async_trait]
    impl ReadOnlyQueryExecutor for StubQueryExec {
        async fn explain_readonly(
            &self,
            sql: &str,
            _claims: &SessionClaims,
        ) -> TesseraResult<String> {
            self.explain_calls.fetch_add(1, Ordering::SeqCst);
            if let Some(bad) = &self.reject_sql_containing {
                if sql.contains(bad) {
                    return Err(TesseraError::QueryError(format!(
                        "Disallowed or invalid SQL containing '{bad}'"
                    )));
                }
            }
            Ok("Projection: id".into())
        }

        async fn execute_readonly(
            &self,
            _sql: &str,
            _claims: &SessionClaims,
        ) -> TesseraResult<QueryResult> {
            Ok(QueryResult::default())
        }
    }

    fn test_claims() -> SessionClaims {
        SessionClaims {
            user_id: "u-1".into(),
            email: "finance@acme.test".into(),
            role_id: "finance_mgr".into(),
            is_admin: false,
            custom: HashMap::new(),
        }
    }

    fn test_schema() -> DatabaseSchema {
        DatabaseSchema {
            schema_version: 3,
            locked: true,
            tables: vec![TableSchema {
                name: "invoices".into(),
                columns: vec![],
                foreign_keys: vec![],
                check_constraints: vec![],
                ddl: "CREATE TABLE invoices (id TEXT PRIMARY KEY, amount REAL, status TEXT);"
                    .into(),
            }],
        }
    }

    #[tokio::test]
    async fn retries_on_bad_sql_and_bad_theme_then_succeeds_on_attempt_three() {
        let drafts = vec![
            // Attempt 1: bad SQL (fails EXPLAIN)
            CompiledDbletDraft {
                slug: "Invoices View".into(),
                title: "Invoices".into(),
                bound_sql: "SELECT nonexistent_col FROM invoices".into(),
                html_template: "<section class=\"tsr-card\"></section>".into(),
            },
            // Attempt 2: valid SQL, bad Tailwind class (fails ThemeContractLinter)
            CompiledDbletDraft {
                slug: "Invoices View".into(),
                title: "Invoices".into(),
                bound_sql: "SELECT id, amount, status FROM invoices".into(),
                html_template: "<section class=\"bg-red-500\"><p>Bad</p></section>".into(),
            },
            // Attempt 3: valid SQL + valid Theme Contract v1
            CompiledDbletDraft {
                slug: "Invoices View!".into(),
                title: "Invoices".into(),
                bound_sql: "SELECT id, amount, status FROM invoices".into(),
                html_template: "<section class=\"tsr-card\"><table><tbody>{% for row in rows %}<tr><td>{{ row.id }}</td></tr>{% endfor %}</tbody></table></section>".into(),
            },
        ];

        let mock = Arc::new(MockInferenceProvider::with_scripted_drafts(drafts));
        let query_exec = Arc::new(StubQueryExec {
            reject_sql_containing: Some("nonexistent_col".into()),
            explain_calls: AtomicUsize::new(0),
        });
        let rbac = Arc::new(StubRbac {
            ddl: "CREATE TABLE invoices (id TEXT PRIMARY KEY, amount REAL, status TEXT);".into(),
        });

        let compiler = DbletCompiler::new(mock.clone(), query_exec.clone(), rbac);
        let dblet = compiler
            .compile(&test_schema(), &test_claims(), "Show invoices")
            .await
            .expect("should succeed on 3rd attempt");

        assert_eq!(dblet.slug, "invoices-view");
        assert_eq!(dblet.role_id, "finance_mgr");
        assert_eq!(dblet.schema_version, 3);
        assert_eq!(dblet.output_format, DbletOutputFormat::Html);
        assert_eq!(mock.call_count(), 3);
        assert_eq!(query_exec.explain_calls.load(Ordering::SeqCst), 3);

        // Verify previous_error feedback was passed to retries
        let calls = mock.compile_calls();
        assert!(calls[0].previous_error.is_none());
        assert!(calls[1]
            .previous_error
            .as_deref()
            .unwrap()
            .contains("SQL EXPLAIN validation failed"));
        assert!(calls[2]
            .previous_error
            .as_deref()
            .unwrap()
            .contains("Theme Contract v1 validation failed"));
    }

    #[tokio::test]
    async fn fails_after_three_invalid_attempts() {
        let bad_draft = CompiledDbletDraft {
            slug: "bad".into(),
            title: "Bad".into(),
            bound_sql: "SELECT id FROM invoices".into(),
            html_template: "<script>alert(1)</script>".into(),
        };
        let mock = Arc::new(MockInferenceProvider::with_scripted_drafts(vec![
            bad_draft.clone(),
            bad_draft.clone(),
            bad_draft,
        ]));
        let query_exec = Arc::new(StubQueryExec {
            reject_sql_containing: None,
            explain_calls: AtomicUsize::new(0),
        });
        let rbac = Arc::new(StubRbac {
            ddl: "CREATE TABLE invoices (id TEXT PRIMARY KEY);".into(),
        });

        let compiler = DbletCompiler::new(mock.clone(), query_exec, rbac);
        let err = compiler
            .compile(&test_schema(), &test_claims(), "Show invoices")
            .await
            .unwrap_err();

        assert!(matches!(err, TesseraError::TemplateValidation(_)));
        assert_eq!(mock.call_count(), 3);
    }
}
