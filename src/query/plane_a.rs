use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

use datafusion::sql::sqlparser::ast::{Expr, SetExpr, Statement, UnaryOperator, Value};
use datafusion::sql::sqlparser::dialect::PostgreSqlDialect;
use datafusion::sql::sqlparser::parser::Parser;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as JsonValue};

use crate::contracts::{
    generate_trace_id, is_system_table, normalize_slug, AuditActionType, AuditEvent, DataType,
    DatabaseSchema, Dblet, MutationOp, MutationRequest, MutationResult, PolicyOp, QueryResult,
    RbacGuard, RlsRewriter, RowMap, SessionClaims, StarterPack, StorageProvider, StorageTx,
    TableSchema, TesseraError, TesseraResult,
};
use crate::query::engine::default_system_columns;
use crate::query::realtime::{PendingChange, RealtimeHub};
use crate::query::QueryEngine;
use crate::rbac::{RbacManager, RlsPlanRewriter};
use crate::schema::{json_values_equal, pk_value_to_string, SchemaRegistry};
use crate::settings::SettingsStore;
use crate::storage::{BucketManager, IndexManager, RedbProvider, VaultManager};

/// Hard blast-radius cap for bulk array inserts and atomic `/api/v1/batch` requests (Rule 8).
pub const MAX_BATCH_OPS: usize = 1_000;

/// Conflict resolution strategy for `INSERT ... ON CONFLICT` upserts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ConflictResolution {
    #[default]
    Error,
    MergeDuplicates,
    IgnoreDuplicates,
}

/// Summary returned by atomic bulk insert / upsert operations.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpsertResult {
    pub table: String,
    pub inserted: usize,
    pub updated: usize,
    pub ignored: usize,
    pub affected_rows: usize,
    pub rows: Vec<RowMap>,
}

/// Operation kind supported inside an atomic `POST /api/v1/batch` transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BatchOpKind {
    Insert,
    Update,
    Upsert,
    Delete,
}

/// Single step in an atomic multi-table `POST /api/v1/batch` transaction.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchOp {
    pub op: BatchOpKind,
    pub table: String,
    #[serde(default)]
    pub row: Option<RowMap>,
    #[serde(default)]
    pub primary_key: Option<JsonValue>,
    #[serde(default)]
    pub on_conflict: Option<Vec<String>>,
    #[serde(default)]
    pub resolution: Option<ConflictResolution>,
}

/// Per-step result returned by `PlaneAEngine::mutate_batch_atomic`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchStepResult {
    pub index: usize,
    pub op: BatchOpKind,
    pub table: String,
    pub affected_rows: usize,
    pub returned_row: Option<RowMap>,
}

/// Aggregate result of a committed atomic batch transaction.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchResult {
    pub total_ops: usize,
    pub results: Vec<BatchStepResult>,
}

/// Structured error identifying the exact failing step in a rolled-back atomic batch.
#[derive(Debug, Clone)]
pub struct BatchOpError {
    pub step_index: usize,
    pub error: TesseraError,
}

/// Unified Plane A core facade combining ACID storage, persistent B-Tree secondary indexes,
/// fixed schema registry, RBAC, PostgreSQL-style RLS, settings, and cached DataFusion query execution.
///
/// Zero AI inference or Plane B imports exist anywhere inside `PlaneAEngine`.
pub struct PlaneAEngine {
    pub storage: Arc<RedbProvider>,
    pub indexes: Arc<IndexManager>,
    pub schema: Arc<SchemaRegistry>,
    pub rbac: Arc<RbacManager>,
    pub rls: Arc<RlsPlanRewriter>,
    pub settings: Arc<SettingsStore>,
    pub query: Arc<QueryEngine>,
    pub realtime: Arc<RealtimeHub>,
    pub vault: Arc<VaultManager>,
    pub buckets: Arc<BucketManager>,
    dblet_hits: RwLock<HashMap<String, Arc<AtomicU64>>>,
    cached_dblets: RwLock<Option<Vec<Dblet>>>,
}

impl PlaneAEngine {
    /// Opens or creates a `.tsr` database file and initializes all Plane A subsystems.
    pub fn open(path: impl AsRef<Path>) -> TesseraResult<Self> {
        Self::open_with_key(path, None, false, true)
    }

    /// Opens or creates a `.tsr` database file with optional DB access-lock / `XChaCha20-Poly1305` encryption.
    pub fn open_with_key(
        path: impl AsRef<Path>,
        db_key: Option<&str>,
        init_lock: bool,
        encrypt: bool,
    ) -> TesseraResult<Self> {
        let storage = Arc::new(RedbProvider::open_with_key(
            path, db_key, init_lock, encrypt,
        )?);
        let indexes = Arc::new(IndexManager::new(Arc::clone(&storage)));
        let schema = Arc::new(SchemaRegistry::with_indexes(
            Arc::clone(&storage),
            Arc::clone(&indexes),
        ));
        let rbac = Arc::new(RbacManager::new(Arc::clone(&storage)));
        let rls = Arc::new(RlsPlanRewriter::new());
        let settings = Arc::new(SettingsStore::new(Arc::clone(&storage)));
        let query = Arc::new(QueryEngine::new(
            Arc::clone(&storage),
            Arc::clone(&schema),
            Arc::clone(&rbac),
            Arc::clone(&rls),
        ));
        let realtime = Arc::new(RealtimeHub::new());
        let vault = Arc::new(VaultManager::new(Arc::clone(&storage)));
        let buckets = Arc::new(BucketManager::new(Arc::clone(&storage), Arc::clone(&vault)));

        Ok(Self {
            storage,
            indexes,
            schema,
            rbac,
            rls,
            settings,
            query,
            realtime,
            vault,
            buckets,
            dblet_hits: RwLock::new(HashMap::new()),
            cached_dblets: RwLock::new(None),
        })
    }

    /// Publishes a single committed change event to this database's per-DB `RealtimeHub`.
    /// MUST ONLY be invoked AFTER `storage.commit_tx(tx)` succeeds.
    pub fn publish_change(&self, change: PendingChange) {
        let _ = self.realtime.publish(change);
    }

    /// Publishes an ordered list of committed change events to this database's `RealtimeHub`.
    /// MUST ONLY be invoked AFTER `storage.commit_tx(tx)` succeeds.
    pub fn publish_changes(&self, changes: Vec<PendingChange>) {
        self.realtime.publish_all(changes);
    }

    /// Admin-authorized DDL entrypoint (`CREATE TABLE`, `CREATE [UNIQUE] INDEX`, `DROP INDEX`).
    /// Rejects non-admin callers with `TesseraError::Forbidden` and refreshes the query cache.
    pub fn apply_ddl_checked(
        &self,
        claims: &SessionClaims,
        ddl_sql: &str,
    ) -> TesseraResult<DatabaseSchema> {
        if !claims.is_admin {
            return Err(TesseraError::Forbidden(
                "Schema and index DDL requires an authenticated Administrator session".into(),
            ));
        }
        let updated = self.schema.apply_ddl(ddl_sql)?;
        self.query.invalidate_cache();
        Ok(updated)
    }

    /// Fast-path O(log N) secondary B-Tree index lookup returning matching rows for `value`.
    pub fn lookup_by_index(
        &self,
        table: &str,
        index_name: &str,
        value: &JsonValue,
    ) -> TesseraResult<Vec<RowMap>> {
        self.lookup_by_index_values(table, index_name, &[value])
    }

    /// Fast-path O(log N) secondary B-Tree index lookup supporting single or composite leading values.
    pub fn lookup_by_index_values(
        &self,
        table: &str,
        index_name: &str,
        values: &[&JsonValue],
    ) -> TesseraResult<Vec<RowMap>> {
        if is_system_table(table) {
            return Err(TesseraError::Forbidden(format!(
                "Cannot perform index lookup on reserved system table '{table}'"
            )));
        }
        let table_schema = self.schema.get_table(table)?;
        let index = self
            .indexes
            .get_index(&table_schema.name, index_name)?
            .ok_or_else(|| {
                TesseraError::NotFound(format!(
                    "Index '{index_name}' not found on table '{}'",
                    table_schema.name
                ))
            })?;
        let pks = self.indexes.lookup_pks(&table_schema, &index, values)?;
        let mut rows = Vec::with_capacity(pks.len());
        for pk in pks {
            if let Some(row) = self.storage.get_json::<RowMap>(&table_schema.name, &pk)? {
                rows.push(row);
            }
        }
        Ok(rows)
    }

    /// Deterministic Plane A ACID write pipeline:
    /// 1. RBAC `authorize_mutation`
    /// 2. Load existing row (for `Update` / `Delete`)
    /// 3. `RlsPlanRewriter::evaluate_with_check` (sanitized `ERR_RLS_DENIED` on violation)
    /// 4. `SchemaRegistry` constraint enforcement (`NOT NULL`, types, `UNIQUE`, `CHECK`, `FK`, reverse FK)
    /// 5. Single ACID `redb` transaction commit
    /// 6. Invalidate `QueryEngine` Arrow cache
    /// 7. Write `AuditActionType::Mutation` record to `_ai_audit`
    pub fn mutate(
        &self,
        claims: &SessionClaims,
        req: MutationRequest,
    ) -> TesseraResult<MutationResult> {
        self.rbac.authorize_mutation(claims, &req.table, req.op)?;

        let table_schema = self.schema.get_table(&req.table)?;
        let table_name = table_schema.name.clone();
        let policies = self.rbac.get_rls_policies(Some(&table_name))?;

        let result = match req.op {
            MutationOp::Insert => {
                let mut row = req.row;

                // Enforce RLS WITH CHECK before constraint checks so unauthorized users cannot probe UNIQUE/FK keys
                if let Err(err) = self.rls.evaluate_with_check(
                    claims,
                    &policies,
                    &table_name,
                    PolicyOp::Insert,
                    None,
                    Some(&row),
                ) {
                    self.log_rls_denied(claims, &table_name, "INSERT", &err);
                    return Err(err);
                }

                let pk = self.schema.validate_insert_fast(&table_name, &mut row)?;

                // Re-verify WITH CHECK after defaults/coercion in case defaults populated a policy column
                if let Err(err) = self.rls.evaluate_with_check(
                    claims,
                    &policies,
                    &table_name,
                    PolicyOp::Insert,
                    None,
                    Some(&row),
                ) {
                    self.log_rls_denied(claims, &table_name, "INSERT", &err);
                    return Err(err);
                }

                let bytes = serde_json::to_vec(&row)
                    .map_err(|e| TesseraError::Storage(format!("Failed to serialize row: {e}")))?;
                let audit = AuditEvent::new(
                    generate_trace_id(),
                    Some(claims.user_id.clone()),
                    AuditActionType::Mutation,
                    json!({
                        "table": table_name,
                        "op": MutationOp::Insert,
                        "affected_rows": 1,
                    }),
                );
                let audit_bytes = serde_json::to_vec(&audit).map_err(|e| {
                    TesseraError::Storage(format!("Failed to serialize audit event: {e}"))
                })?;
                let mut tx = self.storage.begin_tx()?;
                tx.put(&table_name, &pk, &bytes)?;
                self.indexes
                    .index_row_in_tx(tx.as_mut(), &table_schema, &pk, &row)?;
                tx.put("_ai_audit", &audit.id, &audit_bytes)?;
                self.storage.commit_tx(tx)?;
                self.publish_change(PendingChange::insert(&table_name, &pk, row.clone()));

                MutationResult {
                    table: table_name.clone(),
                    op: MutationOp::Insert,
                    affected_rows: 1,
                    returned_row: Some(row),
                }
            }
            MutationOp::Update => {
                let pk_col = SchemaRegistry::primary_key_column(&table_schema)
                    .map(|c| c.name.clone())
                    .unwrap_or_else(|| "id".to_string());
                let pk_val = req
                    .primary_key
                    .clone()
                    .or_else(|| req.row.get(&pk_col).cloned())
                    .ok_or_else(|| {
                        TesseraError::InvalidInput(format!(
                            "Primary key '{pk_col}' is required for UPDATE on '{table_name}'"
                        ))
                    })?;
                let pk = pk_value_to_string(&pk_val);

                let existing_row = self
                    .storage
                    .get_json::<RowMap>(&table_name, &pk)?
                    .ok_or_else(|| {
                        TesseraError::NotFound(format!("Record '{pk}' not found in '{table_name}'"))
                    })?;

                let mut merged_row = existing_row.clone();
                for (k, v) in req.row {
                    merged_row.insert(k, v);
                }
                merged_row.entry(pk_col).or_insert(pk_val);

                if let Err(err) = self.rls.evaluate_with_check(
                    claims,
                    &policies,
                    &table_name,
                    PolicyOp::Update,
                    Some(&existing_row),
                    Some(&merged_row),
                ) {
                    self.log_rls_denied(claims, &table_name, "UPDATE", &err);
                    return Err(err);
                }

                self.schema.coerce_row(&table_name, &mut merged_row)?;
                self.schema
                    .validate_update_fast(&table_name, &pk, &merged_row)?;

                // Re-check post-coercion
                if let Err(err) = self.rls.evaluate_with_check(
                    claims,
                    &policies,
                    &table_name,
                    PolicyOp::Update,
                    Some(&existing_row),
                    Some(&merged_row),
                ) {
                    self.log_rls_denied(claims, &table_name, "UPDATE", &err);
                    return Err(err);
                }

                let bytes = serde_json::to_vec(&merged_row)
                    .map_err(|e| TesseraError::Storage(format!("Failed to serialize row: {e}")))?;
                let audit = AuditEvent::new(
                    generate_trace_id(),
                    Some(claims.user_id.clone()),
                    AuditActionType::Mutation,
                    json!({
                        "table": table_name,
                        "op": MutationOp::Update,
                        "affected_rows": 1,
                    }),
                );
                let audit_bytes = serde_json::to_vec(&audit).map_err(|e| {
                    TesseraError::Storage(format!("Failed to serialize audit event: {e}"))
                })?;
                let mut tx = self.storage.begin_tx()?;
                tx.put(&table_name, &pk, &bytes)?;
                self.indexes.update_row_indexes_in_tx(
                    tx.as_mut(),
                    &table_schema,
                    &pk,
                    &existing_row,
                    &merged_row,
                )?;
                tx.put("_ai_audit", &audit.id, &audit_bytes)?;
                self.storage.commit_tx(tx)?;
                self.publish_change(PendingChange::update(
                    &table_name,
                    &pk,
                    existing_row,
                    merged_row.clone(),
                ));

                MutationResult {
                    table: table_name.clone(),
                    op: MutationOp::Update,
                    affected_rows: 1,
                    returned_row: Some(merged_row),
                }
            }
            MutationOp::Delete => {
                let pk_col = SchemaRegistry::primary_key_column(&table_schema)
                    .map(|c| c.name.clone())
                    .unwrap_or_else(|| "id".to_string());
                let pk_val = req
                    .primary_key
                    .clone()
                    .or_else(|| req.row.get(&pk_col).cloned())
                    .ok_or_else(|| {
                        TesseraError::InvalidInput(format!(
                            "Primary key '{pk_col}' is required for DELETE on '{table_name}'"
                        ))
                    })?;
                let pk = pk_value_to_string(&pk_val);

                let existing_row = self
                    .storage
                    .get_json::<RowMap>(&table_name, &pk)?
                    .ok_or_else(|| {
                        TesseraError::NotFound(format!("Record '{pk}' not found in '{table_name}'"))
                    })?;

                if let Err(err) = self.rls.evaluate_with_check(
                    claims,
                    &policies,
                    &table_name,
                    PolicyOp::Delete,
                    Some(&existing_row),
                    None,
                ) {
                    self.log_rls_denied(claims, &table_name, "DELETE", &err);
                    return Err(err);
                }

                self.schema
                    .validate_delete_fast(&table_name, &pk, &existing_row)?;

                let audit = AuditEvent::new(
                    generate_trace_id(),
                    Some(claims.user_id.clone()),
                    AuditActionType::Mutation,
                    json!({
                        "table": table_name,
                        "op": MutationOp::Delete,
                        "affected_rows": 1,
                    }),
                );
                let audit_bytes = serde_json::to_vec(&audit).map_err(|e| {
                    TesseraError::Storage(format!("Failed to serialize audit event: {e}"))
                })?;
                let mut tx = self.storage.begin_tx()?;
                tx.delete(&table_name, &pk)?;
                self.indexes
                    .deindex_row_in_tx(tx.as_mut(), &table_schema, &pk, &existing_row)?;
                tx.put("_ai_audit", &audit.id, &audit_bytes)?;
                self.storage.commit_tx(tx)?;
                self.publish_change(PendingChange::delete(
                    &table_name,
                    &pk,
                    existing_row.clone(),
                ));

                MutationResult {
                    table: table_name.clone(),
                    op: MutationOp::Delete,
                    affected_rows: 1,
                    returned_row: Some(existing_row),
                }
            }
        };

        self.query.invalidate_table(&table_name);
        Ok(result)
    }

    /// Atomic single-row upsert (`ON CONFLICT`) enforcing RBAC, Plane A RLS (`USING` + `WITH CHECK`),
    /// fixed schema constraints, and crash-safe B-Tree index maintenance.
    pub fn upsert_row(
        &self,
        claims: &SessionClaims,
        table: &str,
        row: RowMap,
        conflict_columns: &[String],
        ignore_duplicates: bool,
    ) -> TesseraResult<UpsertResult> {
        let resolution = if ignore_duplicates {
            ConflictResolution::IgnoreDuplicates
        } else {
            ConflictResolution::MergeDuplicates
        };
        self.upsert_rows_atomic(claims, table, vec![row], conflict_columns, resolution)
    }

    /// Atomically inserts or upserts `1..=1000` rows into `table` inside a single `redb` ACID
    /// transaction, maintaining all secondary B-Tree indexes and invalidating only `table`'s cache.
    pub fn upsert_rows_atomic(
        &self,
        claims: &SessionClaims,
        table: &str,
        rows: Vec<RowMap>,
        conflict_columns: &[String],
        resolution: ConflictResolution,
    ) -> TesseraResult<UpsertResult> {
        if rows.is_empty() {
            return Err(TesseraError::InvalidInput(
                "At least one row is required".into(),
            ));
        }
        if rows.len() > MAX_BATCH_OPS {
            return Err(TesseraError::InvalidInput(format!(
                "Bulk insert/upsert exceeds maximum cap of {MAX_BATCH_OPS} rows per request (got {})",
                rows.len()
            )));
        }

        self.rbac
            .authorize_mutation(claims, table, MutationOp::Insert)?;
        if resolution == ConflictResolution::MergeDuplicates {
            self.rbac
                .authorize_mutation(claims, table, MutationOp::Update)?;
        }

        let table_schema = self.schema.get_table(table)?;
        let table_name = table_schema.name.clone();
        let resolved_conflict =
            self.resolve_conflict_columns(&table_schema, conflict_columns, resolution)?;

        let mut tx = self.storage.begin_tx()?;
        let mut inserted = 0usize;
        let mut updated = 0usize;
        let mut ignored = 0usize;
        let mut returned_rows = Vec::with_capacity(rows.len());
        let mut pending_changes = Vec::with_capacity(rows.len());

        for row in rows {
            match self.execute_upsert_in_tx(
                tx.as_mut(),
                claims,
                &table_schema,
                row,
                &resolved_conflict,
                resolution,
            ) {
                Ok(UpsertStepOutcome::Inserted(pk, r)) => {
                    inserted += 1;
                    pending_changes.push(PendingChange::insert(&table_name, pk, r.clone()));
                    returned_rows.push(r);
                }
                Ok(UpsertStepOutcome::Updated(pk, old_r, new_r)) => {
                    updated += 1;
                    pending_changes.push(PendingChange::update(
                        &table_name,
                        pk,
                        old_r,
                        new_r.clone(),
                    ));
                    returned_rows.push(new_r);
                }
                Ok(UpsertStepOutcome::Ignored) => {
                    ignored += 1;
                }
                Err(err) => {
                    let _ = tx.rollback();
                    if err.is_security_denial() {
                        self.log_rls_denied(claims, &table_name, "UPSERT", &err);
                    }
                    return Err(err);
                }
            }
        }

        let affected_rows = inserted + updated;
        let audit = AuditEvent::new(
            generate_trace_id(),
            Some(claims.user_id.clone()),
            AuditActionType::Mutation,
            json!({
                "table": table_name,
                "op": "UPSERT",
                "inserted": inserted,
                "updated": updated,
                "ignored": ignored,
            }),
        );
        let audit_bytes = serde_json::to_vec(&audit)
            .map_err(|e| TesseraError::Storage(format!("Failed to serialize audit event: {e}")))?;
        tx.put("_ai_audit", &audit.id, &audit_bytes)?;
        self.storage.commit_tx(tx)?;
        self.query.invalidate_table(&table_name);
        self.publish_changes(pending_changes);

        Ok(UpsertResult {
            table: table_name,
            inserted,
            updated,
            ignored,
            affected_rows,
            rows: returned_rows,
        })
    }

    /// Atomically updates all rows identified by `pks` in `table` with `patch_fields` inside a
    /// single `redb` ACID transaction, enforcing `PolicyOp::Update` (`USING` + `WITH CHECK`),
    /// schema constraints, and secondary B-Tree index updates on every row.
    pub fn update_rows_by_pks(
        &self,
        claims: &SessionClaims,
        table: &str,
        pks: &[String],
        patch_fields: &RowMap,
    ) -> TesseraResult<Vec<RowMap>> {
        self.rbac
            .authorize_mutation(claims, table, MutationOp::Update)?;
        let table_schema = self.schema.get_table(table)?;
        let table_name = table_schema.name.clone();

        if pks.is_empty() {
            return Ok(Vec::new());
        }
        if pks.len() > MAX_BATCH_OPS {
            return Err(TesseraError::InvalidInput(format!(
                "Filtered PATCH matched {} rows, exceeding single-request cap of {MAX_BATCH_OPS}",
                pks.len()
            )));
        }

        let mut tx = self.storage.begin_tx()?;
        let mut updated_rows = Vec::with_capacity(pks.len());
        let mut pending_changes = Vec::with_capacity(pks.len());
        for pk in pks {
            match self.execute_update_in_tx(
                tx.as_mut(),
                claims,
                &table_schema,
                pk,
                patch_fields.clone(),
            ) {
                Ok((old_row, new_row)) => {
                    pending_changes.push(PendingChange::update(
                        &table_name,
                        pk,
                        old_row,
                        new_row.clone(),
                    ));
                    updated_rows.push(new_row);
                }
                Err(err) => {
                    let _ = tx.rollback();
                    if err.is_security_denial() {
                        self.log_rls_denied(claims, &table_name, "UPDATE", &err);
                    }
                    return Err(err);
                }
            }
        }

        let audit = AuditEvent::new(
            generate_trace_id(),
            Some(claims.user_id.clone()),
            AuditActionType::Mutation,
            json!({
                "table": table_name,
                "op": MutationOp::Update,
                "affected_rows": updated_rows.len(),
            }),
        );
        let audit_bytes = serde_json::to_vec(&audit)
            .map_err(|e| TesseraError::Storage(format!("Failed to serialize audit event: {e}")))?;
        tx.put("_ai_audit", &audit.id, &audit_bytes)?;
        self.storage.commit_tx(tx)?;
        self.query.invalidate_table(&table_name);
        self.publish_changes(pending_changes);
        Ok(updated_rows)
    }

    /// Atomically deletes all rows identified by `pks` in `table` inside a single `redb` ACID
    /// transaction, enforcing `PolicyOp::Delete` (`USING`), reverse FK checks, and index cleanup.
    pub fn delete_rows_by_pks(
        &self,
        claims: &SessionClaims,
        table: &str,
        pks: &[String],
    ) -> TesseraResult<Vec<RowMap>> {
        self.rbac
            .authorize_mutation(claims, table, MutationOp::Delete)?;
        let table_schema = self.schema.get_table(table)?;
        let table_name = table_schema.name.clone();

        if pks.is_empty() {
            return Ok(Vec::new());
        }
        if pks.len() > MAX_BATCH_OPS {
            return Err(TesseraError::InvalidInput(format!(
                "Filtered DELETE matched {} rows, exceeding single-request cap of {MAX_BATCH_OPS}",
                pks.len()
            )));
        }

        let mut tx = self.storage.begin_tx()?;
        let mut deleted_rows = Vec::with_capacity(pks.len());
        let mut pending_changes = Vec::with_capacity(pks.len());
        for pk in pks {
            match self.execute_delete_in_tx(tx.as_mut(), claims, &table_schema, pk) {
                Ok(row) => {
                    pending_changes.push(PendingChange::delete(&table_name, pk, row.clone()));
                    deleted_rows.push(row);
                }
                Err(err) => {
                    let _ = tx.rollback();
                    if err.is_security_denial() {
                        self.log_rls_denied(claims, &table_name, "DELETE", &err);
                    }
                    return Err(err);
                }
            }
        }

        let audit = AuditEvent::new(
            generate_trace_id(),
            Some(claims.user_id.clone()),
            AuditActionType::Mutation,
            json!({
                "table": table_name,
                "op": MutationOp::Delete,
                "affected_rows": deleted_rows.len(),
            }),
        );
        let audit_bytes = serde_json::to_vec(&audit)
            .map_err(|e| TesseraError::Storage(format!("Failed to serialize audit event: {e}")))?;
        tx.put("_ai_audit", &audit.id, &audit_bytes)?;
        self.storage.commit_tx(tx)?;
        self.query.invalidate_table(&table_name);
        self.publish_changes(pending_changes);
        Ok(deleted_rows)
    }

    /// Executes an ordered sequence of `1..=1000` multi-table mutations (`insert`, `update`,
    /// `upsert`, `delete`) inside a **single `redb` ACID `WriteTransaction`**.
    ///
    /// Later steps observe earlier steps' uncommitted rows & secondary B-Tree indexes (e.g.,
    /// inserting a parent `vendor` in step 0 and a child `invoice` in step 1). Any single RBAC,
    /// RLS, FK, CHECK, NOT NULL, or UNIQUE failure rolls back the ENTIRE batch with zero partial
    /// writes and returns `BatchOpError { step_index, error }`.
    pub fn mutate_batch_atomic(
        &self,
        claims: &SessionClaims,
        ops: Vec<BatchOp>,
    ) -> Result<BatchResult, BatchOpError> {
        if ops.is_empty() {
            return Err(BatchOpError {
                step_index: 0,
                error: TesseraError::InvalidInput(
                    "Batch must contain at least one operation".into(),
                ),
            });
        }
        if ops.len() > MAX_BATCH_OPS {
            return Err(BatchOpError {
                step_index: 0,
                error: TesseraError::InvalidInput(format!(
                    "Batch exceeds maximum cap of {MAX_BATCH_OPS} operations (got {})",
                    ops.len()
                )),
            });
        }

        let mut tx = self.storage.begin_tx().map_err(|error| BatchOpError {
            step_index: 0,
            error,
        })?;
        let mut results = Vec::with_capacity(ops.len());
        let mut touched_tables: BTreeSet<String> = BTreeSet::new();
        let mut pending_changes: Vec<PendingChange> = Vec::with_capacity(ops.len());

        for (step_index, step) in ops.into_iter().enumerate() {
            let step_res: TesseraResult<(BatchStepResult, Option<PendingChange>)> = (|| {
                let table_schema = self.schema.get_table(&step.table)?;
                let table_name = table_schema.name.clone();

                match step.op {
                    BatchOpKind::Insert => {
                        self.rbac
                            .authorize_mutation(claims, &table_name, MutationOp::Insert)?;
                        let row = step.row.ok_or_else(|| {
                            TesseraError::InvalidInput(format!(
                                "Step {step_index}: 'row' object is required for insert on '{table_name}'"
                            ))
                        })?;
                        let (pk, inserted) =
                            self.execute_insert_in_tx(tx.as_mut(), claims, &table_schema, row)?;
                        touched_tables.insert(table_name.clone());
                        let change = PendingChange::insert(&table_name, pk, inserted.clone());
                        Ok((
                            BatchStepResult {
                                index: step_index,
                                op: BatchOpKind::Insert,
                                table: table_name,
                                affected_rows: 1,
                                returned_row: Some(inserted),
                            },
                            Some(change),
                        ))
                    }
                    BatchOpKind::Update => {
                        self.rbac
                            .authorize_mutation(claims, &table_name, MutationOp::Update)?;
                        let row = step.row.unwrap_or_default();
                        let pk_col = SchemaRegistry::primary_key_column(&table_schema)
                            .map(|c| c.name.clone())
                            .unwrap_or_else(|| "id".to_string());
                        let pk_val = step
                            .primary_key
                            .or_else(|| row.get(&pk_col).cloned())
                            .ok_or_else(|| {
                                TesseraError::InvalidInput(format!(
                                    "Step {step_index}: 'primary_key' is required for update on '{table_name}'"
                                ))
                            })?;
                        let pk = pk_value_to_string(&pk_val);
                        let (old_row, updated) = self.execute_update_in_tx(
                            tx.as_mut(),
                            claims,
                            &table_schema,
                            &pk,
                            row,
                        )?;
                        touched_tables.insert(table_name.clone());
                        let change =
                            PendingChange::update(&table_name, pk, old_row, updated.clone());
                        Ok((
                            BatchStepResult {
                                index: step_index,
                                op: BatchOpKind::Update,
                                table: table_name,
                                affected_rows: 1,
                                returned_row: Some(updated),
                            },
                            Some(change),
                        ))
                    }
                    BatchOpKind::Upsert => {
                        let resolution = step
                            .resolution
                            .unwrap_or(ConflictResolution::MergeDuplicates);
                        self.rbac
                            .authorize_mutation(claims, &table_name, MutationOp::Insert)?;
                        if resolution == ConflictResolution::MergeDuplicates {
                            self.rbac.authorize_mutation(
                                claims,
                                &table_name,
                                MutationOp::Update,
                            )?;
                        }
                        let row = step.row.ok_or_else(|| {
                            TesseraError::InvalidInput(format!(
                                "Step {step_index}: 'row' object is required for upsert on '{table_name}'"
                            ))
                        })?;
                        let conflict_cols = step.on_conflict.unwrap_or_default();
                        let resolved_conflict = self.resolve_conflict_columns(
                            &table_schema,
                            &conflict_cols,
                            resolution,
                        )?;
                        let outcome = self.execute_upsert_in_tx(
                            tx.as_mut(),
                            claims,
                            &table_schema,
                            row,
                            &resolved_conflict,
                            resolution,
                        )?;
                        touched_tables.insert(table_name.clone());
                        let (affected_rows, returned_row, change) = match outcome {
                            UpsertStepOutcome::Inserted(pk, r) => (
                                1,
                                Some(r.clone()),
                                Some(PendingChange::insert(&table_name, pk, r)),
                            ),
                            UpsertStepOutcome::Updated(pk, old_r, new_r) => (
                                1,
                                Some(new_r.clone()),
                                Some(PendingChange::update(&table_name, pk, old_r, new_r)),
                            ),
                            UpsertStepOutcome::Ignored => (0, None, None),
                        };
                        Ok((
                            BatchStepResult {
                                index: step_index,
                                op: BatchOpKind::Upsert,
                                table: table_name,
                                affected_rows,
                                returned_row,
                            },
                            change,
                        ))
                    }
                    BatchOpKind::Delete => {
                        self.rbac
                            .authorize_mutation(claims, &table_name, MutationOp::Delete)?;
                        let pk_col = SchemaRegistry::primary_key_column(&table_schema)
                            .map(|c| c.name.clone())
                            .unwrap_or_else(|| "id".to_string());
                        let pk_val = step
                            .primary_key
                            .or_else(|| step.row.as_ref().and_then(|r| r.get(&pk_col).cloned()))
                            .ok_or_else(|| {
                                TesseraError::InvalidInput(format!(
                                    "Step {step_index}: 'primary_key' is required for delete on '{table_name}'"
                                ))
                            })?;
                        let pk = pk_value_to_string(&pk_val);
                        let deleted =
                            self.execute_delete_in_tx(tx.as_mut(), claims, &table_schema, &pk)?;
                        touched_tables.insert(table_name.clone());
                        let change = PendingChange::delete(&table_name, pk, deleted.clone());
                        Ok((
                            BatchStepResult {
                                index: step_index,
                                op: BatchOpKind::Delete,
                                table: table_name,
                                affected_rows: 1,
                                returned_row: Some(deleted),
                            },
                            Some(change),
                        ))
                    }
                }
            })(
            );

            match step_res {
                Ok((sr, maybe_change)) => {
                    results.push(sr);
                    if let Some(ch) = maybe_change {
                        pending_changes.push(ch);
                    }
                }
                Err(err) => {
                    let _ = tx.rollback();
                    if err.is_security_denial() {
                        self.log_rls_denied(claims, "batch", "BATCH", &err);
                    }
                    return Err(BatchOpError {
                        step_index,
                        error: err,
                    });
                }
            }
        }

        let tables_vec: Vec<String> = touched_tables.iter().cloned().collect();
        let audit = AuditEvent::new(
            generate_trace_id(),
            Some(claims.user_id.clone()),
            AuditActionType::Mutation,
            json!({
                "op": "BATCH",
                "total_ops": results.len(),
                "tables": tables_vec,
            }),
        );
        let audit_bytes = serde_json::to_vec(&audit).map_err(|e| BatchOpError {
            step_index: results.len().saturating_sub(1),
            error: TesseraError::Storage(format!("Failed to serialize batch audit: {e}")),
        })?;
        tx.put("_ai_audit", &audit.id, &audit_bytes)
            .map_err(|error| BatchOpError {
                step_index: results.len().saturating_sub(1),
                error,
            })?;
        self.storage.commit_tx(tx).map_err(|error| BatchOpError {
            step_index: results.len().saturating_sub(1),
            error,
        })?;

        for tbl in &touched_tables {
            self.query.invalidate_table(tbl);
        }
        self.publish_changes(pending_changes);

        Ok(BatchResult {
            total_ops: results.len(),
            results,
        })
    }

    fn resolve_conflict_columns(
        &self,
        table_schema: &TableSchema,
        conflict_columns: &[String],
        resolution: ConflictResolution,
    ) -> TesseraResult<Vec<String>> {
        if conflict_columns.is_empty() {
            if resolution == ConflictResolution::Error {
                return Ok(Vec::new());
            }
            let pk_col = SchemaRegistry::primary_key_column(table_schema)
                .map(|c| c.name.clone())
                .ok_or_else(|| {
                    TesseraError::InvalidInput(format!(
                        "Table '{}' has no primary key; specify on_conflict columns",
                        table_schema.name
                    ))
                })?;
            return Ok(vec![pk_col]);
        }

        let mut canonical = Vec::with_capacity(conflict_columns.len());
        for raw_col in conflict_columns {
            let col = table_schema
                .columns
                .iter()
                .find(|c| c.name.eq_ignore_ascii_case(raw_col.trim()))
                .ok_or_else(|| {
                    TesseraError::InvalidInput(format!(
                        "on_conflict column '{raw_col}' does not exist on table '{}'",
                        table_schema.name
                    ))
                })?;
            canonical.push(col.name.clone());
        }

        // Verify conflict target is a PRIMARY KEY, UNIQUE column, or UNIQUE index
        let is_pk = canonical.len() == 1
            && SchemaRegistry::primary_key_column(table_schema)
                .is_some_and(|pk| pk.name.eq_ignore_ascii_case(&canonical[0]));
        let is_unique_col = canonical.len() == 1
            && table_schema
                .columns
                .iter()
                .any(|c| c.name.eq_ignore_ascii_case(&canonical[0]) && c.unique);
        let is_unique_idx = self
            .indexes
            .list_indexes_for_table(&table_schema.name)?
            .iter()
            .any(|idx| {
                idx.unique
                    && idx.columns.len() == canonical.len()
                    && idx
                        .columns
                        .iter()
                        .zip(canonical.iter())
                        .all(|(a, b)| a.eq_ignore_ascii_case(b))
            });

        if !is_pk && !is_unique_col && !is_unique_idx {
            return Err(TesseraError::InvalidInput(format!(
                "on_conflict target ({}) on '{}' must match a PRIMARY KEY or UNIQUE constraint/index",
                canonical.join(", "),
                table_schema.name
            )));
        }

        Ok(canonical)
    }

    fn find_conflicting_row_in_tx(
        &self,
        tx: &dyn StorageTx,
        table_schema: &TableSchema,
        row: &RowMap,
        conflict_cols: &[String],
    ) -> TesseraResult<Option<(String, RowMap)>> {
        if conflict_cols.is_empty() {
            return Ok(None);
        }

        let mut vals: Vec<&JsonValue> = Vec::with_capacity(conflict_cols.len());
        for col in conflict_cols {
            let Some(v) = row.get(col) else {
                return Ok(None);
            };
            if v.is_null() {
                // PostgreSQL NULLS DISTINCT: NULL never conflicts with another NULL
                return Ok(None);
            }
            vals.push(v);
        }

        // Fast path 1: primary key conflict -> O(log N) direct lookup in tx
        if conflict_cols.len() == 1
            && SchemaRegistry::primary_key_column(table_schema)
                .is_some_and(|pk| pk.name.eq_ignore_ascii_case(&conflict_cols[0]))
        {
            let pk_str = pk_value_to_string(vals[0]);
            if let Some(bytes) = tx.get(&table_schema.name, &pk_str)? {
                let existing: RowMap = serde_json::from_slice(&bytes).map_err(|e| {
                    TesseraError::Storage(format!("Deserialize conflicting row: {e}"))
                })?;
                return Ok(Some((pk_str, existing)));
            }
            return Ok(None);
        }

        // Fast path 2: matching UNIQUE secondary index -> O(log N) lookup in tx
        let table_indexes = self.indexes.list_indexes_for_table(&table_schema.name)?;
        if let Some(idx) = table_indexes.iter().find(|i| {
            i.unique
                && i.columns.len() == conflict_cols.len()
                && i.columns
                    .iter()
                    .zip(conflict_cols.iter())
                    .all(|(a, b)| a.eq_ignore_ascii_case(b))
        }) {
            if let Some(existing_pk) =
                self.indexes
                    .lookup_unique_pk_in_tx(tx, table_schema, idx, &vals)?
            {
                if let Some(bytes) = tx.get(&table_schema.name, &existing_pk)? {
                    let existing: RowMap = serde_json::from_slice(&bytes).map_err(|e| {
                        TesseraError::Storage(format!("Deserialize conflicting row: {e}"))
                    })?;
                    return Ok(Some((existing_pk, existing)));
                }
            }
            return Ok(None);
        }

        // Clean fallback scan for unindexed legacy UNIQUE column
        for (pk, bytes) in tx.scan_prefix(&table_schema.name, "")? {
            let existing: RowMap = serde_json::from_slice(&bytes)
                .map_err(|e| TesseraError::Storage(format!("Deserialize row: {e}")))?;
            let matched = conflict_cols.iter().zip(vals.iter()).all(|(col, val)| {
                existing
                    .get(col)
                    .is_some_and(|ev| !ev.is_null() && json_values_equal(ev, val))
            });
            if matched {
                return Ok(Some((pk, existing)));
            }
        }
        Ok(None)
    }

    fn execute_insert_in_tx(
        &self,
        tx: &mut dyn StorageTx,
        claims: &SessionClaims,
        table_schema: &TableSchema,
        mut row: RowMap,
    ) -> TesseraResult<(String, RowMap)> {
        let table_name = &table_schema.name;
        let policies = self.rbac.get_rls_policies(Some(table_name))?;

        // Enforce RLS WITH CHECK BEFORE constraint checks (prevents UNIQUE/FK oracle)
        self.rls.evaluate_with_check(
            claims,
            &policies,
            table_name,
            PolicyOp::Insert,
            None,
            Some(&row),
        )?;

        let pk = self
            .schema
            .validate_insert_in_tx(tx, table_name, &mut row)?;

        // Re-verify WITH CHECK after defaults/coercion
        self.rls.evaluate_with_check(
            claims,
            &policies,
            table_name,
            PolicyOp::Insert,
            None,
            Some(&row),
        )?;

        let bytes = serde_json::to_vec(&row)
            .map_err(|e| TesseraError::Storage(format!("Failed to serialize row: {e}")))?;
        tx.put(table_name, &pk, &bytes)?;
        self.indexes.index_row_in_tx(tx, table_schema, &pk, &row)?;
        Ok((pk, row))
    }

    fn execute_update_in_tx(
        &self,
        tx: &mut dyn StorageTx,
        claims: &SessionClaims,
        table_schema: &TableSchema,
        pk: &str,
        patch: RowMap,
    ) -> TesseraResult<(RowMap, RowMap)> {
        let table_name = &table_schema.name;
        let policies = self.rbac.get_rls_policies(Some(table_name))?;
        let pk_col = SchemaRegistry::primary_key_column(table_schema)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "id".to_string());

        let existing_bytes = tx.get(table_name, pk)?.ok_or_else(|| {
            TesseraError::NotFound(format!("Record '{pk}' not found in '{table_name}'"))
        })?;
        let existing_row: RowMap = serde_json::from_slice(&existing_bytes)
            .map_err(|e| TesseraError::Storage(format!("Deserialize existing row: {e}")))?;

        let mut merged_row = existing_row.clone();
        for (k, v) in patch {
            merged_row.insert(k, v);
        }
        if let Some(existing_pk_val) = existing_row.get(&pk_col).cloned() {
            merged_row.entry(pk_col).or_insert(existing_pk_val);
        }

        self.rls.evaluate_with_check(
            claims,
            &policies,
            table_name,
            PolicyOp::Update,
            Some(&existing_row),
            Some(&merged_row),
        )?;

        self.schema.coerce_row(table_name, &mut merged_row)?;
        self.schema
            .validate_update_in_tx(tx, table_name, pk, &merged_row)?;

        // Re-verify post-coercion
        self.rls.evaluate_with_check(
            claims,
            &policies,
            table_name,
            PolicyOp::Update,
            Some(&existing_row),
            Some(&merged_row),
        )?;

        let bytes = serde_json::to_vec(&merged_row)
            .map_err(|e| TesseraError::Storage(format!("Failed to serialize row: {e}")))?;
        tx.put(table_name, pk, &bytes)?;
        self.indexes
            .update_row_indexes_in_tx(tx, table_schema, pk, &existing_row, &merged_row)?;
        Ok((existing_row, merged_row))
    }

    fn execute_delete_in_tx(
        &self,
        tx: &mut dyn StorageTx,
        claims: &SessionClaims,
        table_schema: &TableSchema,
        pk: &str,
    ) -> TesseraResult<RowMap> {
        let table_name = &table_schema.name;
        let policies = self.rbac.get_rls_policies(Some(table_name))?;

        let existing_bytes = tx.get(table_name, pk)?.ok_or_else(|| {
            TesseraError::NotFound(format!("Record '{pk}' not found in '{table_name}'"))
        })?;
        let existing_row: RowMap = serde_json::from_slice(&existing_bytes)
            .map_err(|e| TesseraError::Storage(format!("Deserialize existing row: {e}")))?;

        self.rls.evaluate_with_check(
            claims,
            &policies,
            table_name,
            PolicyOp::Delete,
            Some(&existing_row),
            None,
        )?;

        self.schema
            .validate_delete_in_tx(tx, table_name, pk, &existing_row)?;

        tx.delete(table_name, pk)?;
        self.indexes
            .deindex_row_in_tx(tx, table_schema, pk, &existing_row)?;
        Ok(existing_row)
    }

    fn execute_upsert_in_tx(
        &self,
        tx: &mut dyn StorageTx,
        claims: &SessionClaims,
        table_schema: &TableSchema,
        mut row: RowMap,
        conflict_cols: &[String],
        resolution: ConflictResolution,
    ) -> TesseraResult<UpsertStepOutcome> {
        if resolution == ConflictResolution::Error || conflict_cols.is_empty() {
            let (pk, inserted) = self.execute_insert_in_tx(tx, claims, table_schema, row)?;
            return Ok(UpsertStepOutcome::Inserted(pk, inserted));
        }

        // Coerce conflict columns cleanly before probing
        self.schema.coerce_row(&table_schema.name, &mut row)?;

        if let Some((existing_pk, existing_row)) =
            self.find_conflicting_row_in_tx(tx, table_schema, &row, conflict_cols)?
        {
            match resolution {
                ConflictResolution::IgnoreDuplicates => {
                    // Verify caller would have been allowed to insert this row (blocks tenant forgery)
                    let policies = self.rbac.get_rls_policies(Some(&table_schema.name))?;
                    self.rls.evaluate_with_check(
                        claims,
                        &policies,
                        &table_schema.name,
                        PolicyOp::Insert,
                        None,
                        Some(&row),
                    )?;
                    return Ok(UpsertStepOutcome::Ignored);
                }
                ConflictResolution::MergeDuplicates => {
                    // Never allow an upsert merge on a non-PK unique column to overwrite the existing PK
                    let pk_col = SchemaRegistry::primary_key_column(table_schema)
                        .map(|c| c.name.clone())
                        .unwrap_or_else(|| "id".to_string());
                    let mut patch = row;
                    if let Some(orig_pk_val) = existing_row.get(&pk_col).cloned() {
                        patch.insert(pk_col, orig_pk_val);
                    }
                    let (old_row, updated) =
                        self.execute_update_in_tx(tx, claims, table_schema, &existing_pk, patch)?;
                    return Ok(UpsertStepOutcome::Updated(existing_pk, old_row, updated));
                }
                ConflictResolution::Error => {
                    return Err(TesseraError::UniqueViolation {
                        table: table_schema.name.clone(),
                        column: conflict_cols.join(", "),
                    });
                }
            }
        }

        let (pk, inserted) = self.execute_insert_in_tx(tx, claims, table_schema, row)?;
        Ok(UpsertStepOutcome::Inserted(pk, inserted))
    }

    fn log_rls_denied(&self, claims: &SessionClaims, table: &str, op: &str, err: &TesseraError) {
        let audit = AuditEvent::new(
            generate_trace_id(),
            Some(claims.user_id.clone()),
            AuditActionType::RlsDenied,
            json!({
                "table": table,
                "op": op,
                "role_id": claims.role_id,
                "error_code": err.error_code(),
            }),
        );
        let _ = self.storage.write_audit(&audit);
    }

    /// Applies an opt-in `.tsrpack` starter pack (schema DDL, roles, RLS policies, pre-compiled
    /// DBlets, and optional demo seed data). Never creates default admin credentials.
    pub fn apply_starter_pack(
        &self,
        pack: &StarterPack,
        load_demo_seed: bool,
    ) -> TesseraResult<()> {
        if !pack.schema_sql.trim().is_empty() {
            self.schema.apply_ddl(&pack.schema_sql)?;
        }

        for role in &pack.roles {
            self.rbac.create_role(role.clone())?;
        }

        for policy in &pack.policies {
            self.rbac.upsert_policy(policy.clone())?;
        }

        for dblet in &pack.dblets {
            self.save_dblet(dblet)?;
        }

        if load_demo_seed {
            if let Some(ref seed_sql) = pack.demo_seed_sql {
                self.apply_seed_inserts(seed_sql)?;
            }
        }

        if let Ok(mut guard) = self.cached_dblets.write() {
            *guard = None;
        }
        self.query.invalidate_cache();
        Ok(())
    }

    fn apply_seed_inserts(&self, seed_sql: &str) -> TesseraResult<()> {
        let dialect = PostgreSqlDialect {};
        let statements = Parser::parse_sql(&dialect, seed_sql)
            .map_err(|e| TesseraError::InvalidInput(format!("Failed to parse seed SQL: {e}")))?;

        let mut staged: HashMap<String, Vec<(String, RowMap)>> = HashMap::new();

        for stmt in statements {
            let Statement::Insert(insert) = stmt else {
                return Err(TesseraError::InvalidInput(
                    "Demo seed SQL may only contain INSERT INTO statements".into(),
                ));
            };

            let table_name = insert
                .table_name
                .0
                .last()
                .map(|i| i.value.clone())
                .ok_or_else(|| TesseraError::InvalidInput("Missing table name in INSERT".into()))?;
            let table_schema = self.schema.get_table(&table_name)?;

            let col_names: Vec<String> = if insert.columns.is_empty() {
                table_schema
                    .columns
                    .iter()
                    .map(|c| c.name.clone())
                    .collect()
            } else {
                insert.columns.iter().map(|i| i.value.clone()).collect()
            };

            let Some(source) = insert.source else {
                continue;
            };
            let SetExpr::Values(values) = *source.body else {
                return Err(TesseraError::InvalidInput(
                    "Only INSERT ... VALUES (...) is supported in seed SQL".into(),
                ));
            };

            for value_row in values.rows {
                if value_row.len() != col_names.len() {
                    return Err(TesseraError::InvalidInput(format!(
                        "Column/value count mismatch in INSERT INTO '{}'",
                        table_schema.name
                    )));
                }
                let mut row = RowMap::new();
                for (col_name, expr) in col_names.iter().zip(value_row.iter()) {
                    row.insert(col_name.clone(), sql_expr_to_json(expr)?);
                }

                let pk =
                    self.schema
                        .validate_insert_staged(&table_schema.name, &mut row, &staged)?;
                staged
                    .entry(table_schema.name.clone())
                    .or_default()
                    .push((pk, row));
            }
        }

        let mut tx = self.storage.begin_tx()?;
        for (tbl, entries) in staged {
            let tbl_schema = self.schema.get_table(&tbl)?;
            for (pk, row) in entries {
                let bytes = serde_json::to_vec(&row).map_err(|e| {
                    TesseraError::Storage(format!("Failed to serialize seed row: {e}"))
                })?;
                tx.put(&tbl, &pk, &bytes)?;
                self.indexes
                    .index_row_in_tx(tx.as_mut(), &tbl_schema, &pk, &row)?;
            }
        }
        self.storage.commit_tx(tx)?;
        Ok(())
    }

    // ========================================================================
    // Compiled UI DBlet Persistence Helpers (`_ai_dblets`)
    // ========================================================================

    pub fn save_dblet(&self, dblet: &Dblet) -> TesseraResult<()> {
        let mut normalized = dblet.clone();
        normalized.slug = normalize_slug(&dblet.slug);

        // Deduplicate by (role_id, slug): update in place preserving pin state and hit count,
        // and clean up any duplicate entries with the same (role_id, slug).
        let existing_all = self.list_all_dblets().unwrap_or_default();
        let mut stale_ids = Vec::new();
        let mut matched_id: Option<String> = None;
        for existing in existing_all {
            if existing.role_id == normalized.role_id && existing.slug == normalized.slug {
                if matched_id.is_none() {
                    matched_id = Some(existing.id.clone());
                    normalized.id = existing.id;
                    normalized.is_pinned = normalized.is_pinned || existing.is_pinned;
                    normalized.hit_count = normalized.hit_count.max(existing.hit_count);
                } else {
                    stale_ids.push(existing.id);
                }
            }
        }

        let mut tx = self.storage.begin_tx()?;
        for stale in stale_ids {
            tx.delete("_ai_dblets", &stale)?;
        }
        let bytes = serde_json::to_vec(&normalized)
            .map_err(|e| TesseraError::Storage(format!("Failed to serialize DBlet: {e}")))?;
        tx.put("_ai_dblets", &normalized.id, &bytes)?;
        self.storage.commit_tx(tx)?;

        if let Ok(mut guard) = self.cached_dblets.write() {
            *guard = None;
        }
        Ok(())
    }

    pub fn get_dblet_by_slug(&self, slug: &str, role_id: &str) -> TesseraResult<Option<Dblet>> {
        let target_slug = normalize_slug(slug);
        let all = self.list_all_dblets()?;
        Ok(all
            .into_iter()
            .find(|d| d.slug == target_slug && (d.role_id == role_id || d.role_id == "*")))
    }

    pub fn list_dblets_for_role(&self, role_id: &str) -> TesseraResult<Vec<Dblet>> {
        let mut dblets: Vec<Dblet> = self
            .list_all_dblets()?
            .into_iter()
            .filter(|d| d.role_id == role_id || d.role_id == "*")
            .collect();
        dblets.sort_by(|a, b| {
            b.is_pinned
                .cmp(&a.is_pinned)
                .then_with(|| a.slug.cmp(&b.slug))
        });
        Ok(dblets)
    }

    pub fn list_all_dblets(&self) -> TesseraResult<Vec<Dblet>> {
        let base: Vec<Dblet> = {
            let cached = self.cached_dblets.read().ok().and_then(|g| g.clone());
            match cached {
                Some(list) => list,
                None => {
                    let mut loaded: Vec<Dblet> = self
                        .storage
                        .scan_json::<Dblet>("_ai_dblets", "")?
                        .into_iter()
                        .map(|(_, d)| d)
                        .collect();
                    loaded.sort_by(|a, b| {
                        a.slug.cmp(&b.slug).then_with(|| a.role_id.cmp(&b.role_id))
                    });
                    if let Ok(mut guard) = self.cached_dblets.write() {
                        *guard = Some(loaded.clone());
                    }
                    loaded
                }
            }
        };

        let dblets: Vec<Dblet> = base
            .into_iter()
            .map(|mut d| {
                let pending_hits = self.pending_dblet_hits(&d.id);
                d.hit_count = d.hit_count.saturating_add(pending_hits);
                d
            })
            .collect();
        Ok(dblets)
    }

    pub fn set_dblet_pinned(&self, id: &str, pinned: bool) -> TesseraResult<()> {
        let mut dblet = self
            .storage
            .get_json::<Dblet>("_ai_dblets", id)?
            .ok_or_else(|| TesseraError::NotFound(format!("DBlet '{id}' not found")))?;
        dblet.is_pinned = pinned;
        dblet.hit_count = dblet
            .hit_count
            .saturating_add(self.take_pending_dblet_hits(id));
        self.storage.put_json("_ai_dblets", id, &dblet)?;
        if let Ok(mut guard) = self.cached_dblets.write() {
            *guard = None;
        }
        Ok(())
    }

    /// Lock-free / sub-microsecond atomic hit counter so hot `<5ms` DBlet reads never block on disk I/O.
    /// Accumulated counts are reflected immediately in `list_*` / `get_*` and persisted on `flush()`.
    pub fn increment_dblet_hit(&self, id: &str) -> TesseraResult<()> {
        if let Ok(map) = self.dblet_hits.read() {
            if let Some(counter) = map.get(id) {
                counter.fetch_add(1, Ordering::Relaxed);
                return Ok(());
            }
        }
        if let Ok(mut map) = self.dblet_hits.write() {
            let counter = map
                .entry(id.to_string())
                .or_insert_with(|| Arc::new(AtomicU64::new(0)));
            counter.fetch_add(1, Ordering::Relaxed);
        }
        Ok(())
    }

    fn pending_dblet_hits(&self, id: &str) -> u64 {
        self.dblet_hits
            .read()
            .ok()
            .and_then(|m| m.get(id).map(|c| c.load(Ordering::Relaxed)))
            .unwrap_or(0)
    }

    fn take_pending_dblet_hits(&self, id: &str) -> u64 {
        self.dblet_hits
            .read()
            .ok()
            .and_then(|m| m.get(id).map(|c| c.swap(0, Ordering::Relaxed)))
            .unwrap_or(0)
    }

    fn flush_dblet_hits(&self) -> TesseraResult<()> {
        let ids: Vec<String> = self
            .dblet_hits
            .read()
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default();
        let mut flushed_any = false;
        for id in ids {
            let delta = self.take_pending_dblet_hits(&id);
            if delta == 0 {
                continue;
            }
            if let Some(mut dblet) = self.storage.get_json::<Dblet>("_ai_dblets", &id)? {
                dblet.hit_count = dblet.hit_count.saturating_add(delta);
                self.storage.put_json("_ai_dblets", &id, &dblet)?;
                flushed_any = true;
            }
        }
        if flushed_any {
            if let Ok(mut guard) = self.cached_dblets.write() {
                *guard = None;
            }
        }
        Ok(())
    }

    // ========================================================================
    // Admin DB Browser Pagination Helper (User & `_ai_*` System Tables)
    // ========================================================================

    /// Lists paginated rows for any user table or `_ai_*` system table (1-based `page`,
    /// also gracefully treating `page == 0` as page 1).
    pub fn list_table_rows_paginated(
        &self,
        table: &str,
        page: usize,
        page_size: usize,
    ) -> TesseraResult<QueryResult> {
        self.browse_table_rows(
            table,
            &TableBrowseQuery {
                page,
                page_size,
                ..Default::default()
            },
        )
    }

    /// Deterministic Plane A table browser with clickable column sorting and multi-field
    /// conditional filtering (`=`, `!=`, `>`, `>=`, `<`, `<=`, `contains`, `starts_with`,
    /// `is_null`, `is_not_null`) combined via `AND` or `OR`. Zero AI calls.
    pub fn browse_table_rows(
        &self,
        table: &str,
        query: &TableBrowseQuery,
    ) -> TesseraResult<QueryResult> {
        let effective_size = query.page_size.max(1);
        let page_index = query.page.saturating_sub(1);
        let offset = page_index.saturating_mul(effective_size);

        let active_filters: Vec<&TableFilterCond> = query
            .filters
            .iter()
            .filter(|f| !f.column.trim().is_empty() && !f.op.trim().is_empty())
            .collect();
        let has_sort = query
            .sort_col
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());

        // Fast O(1)-count paginated path for unfiltered, unsorted user tables (avoids loading
        // millions of rows into RAM just to view page 1 in /_admin/browser).
        if !is_system_table(table) && active_filters.is_empty() && !has_sort {
            let table_schema = self.schema.get_table(table)?;
            let total_rows = self.storage.table_len(&table_schema.name)? as usize;
            let columns: Vec<String> = table_schema
                .columns
                .iter()
                .map(|c| c.name.clone())
                .collect();
            let page_rows: Vec<RowMap> = self
                .storage
                .scan_rows_page(&table_schema.name, offset, effective_size)?
                .into_iter()
                .map(|(_, r)| r)
                .collect();
            return Ok(QueryResult {
                columns,
                rows: page_rows,
                total_rows,
            });
        }

        let (columns, mut all_rows): (Vec<String>, Vec<RowMap>) = if is_system_table(table) {
            let raw = self.storage.scan_prefix(table, "")?;
            let mut col_set: BTreeSet<String> = BTreeSet::new();
            let mut rows = Vec::with_capacity(raw.len());
            for (key, bytes) in raw {
                let row: RowMap = match serde_json::from_slice::<JsonValue>(&bytes) {
                    Ok(JsonValue::Object(map)) => map.into_iter().collect(),
                    Ok(other) => {
                        let mut m = RowMap::new();
                        m.insert("key".into(), JsonValue::String(key));
                        m.insert("value".into(), other);
                        m
                    }
                    Err(_) => {
                        let mut m = RowMap::new();
                        m.insert("key".into(), JsonValue::String(key));
                        m.insert(
                            "value".into(),
                            JsonValue::String(String::from_utf8_lossy(&bytes).into_owned()),
                        );
                        m
                    }
                };
                for k in row.keys() {
                    col_set.insert(k.clone());
                }
                rows.push(row);
            }
            if col_set.is_empty() {
                for c in default_system_columns(table) {
                    col_set.insert((*c).to_string());
                }
            }
            (col_set.into_iter().collect(), rows)
        } else {
            let table_schema = self.schema.get_table(table)?;
            let all = self.storage.scan_rows(&table_schema.name)?;
            let cols: Vec<String> = table_schema
                .columns
                .iter()
                .map(|c| c.name.clone())
                .collect();
            let rows: Vec<RowMap> = all.into_iter().map(|(_, r)| r).collect();
            (cols, rows)
        };

        // 1. Apply active conditional filters (AND / OR).
        let active_filters: Vec<&TableFilterCond> = query
            .filters
            .iter()
            .filter(|f| !f.column.trim().is_empty() && !f.op.trim().is_empty())
            .collect();
        if !active_filters.is_empty() {
            all_rows.retain(|row| {
                if query.match_any {
                    active_filters.iter().any(|f| eval_browse_filter(row, f))
                } else {
                    active_filters.iter().all(|f| eval_browse_filter(row, f))
                }
            });
        }

        // 2. Apply deterministic numeric-aware column sort.
        if let Some(ref sort_col) = query.sort_col {
            if !sort_col.trim().is_empty() {
                let col_key = sort_col.trim();
                all_rows.sort_by(|a, b| {
                    let ord = compare_json_cells(a.get(col_key), b.get(col_key));
                    if query.sort_desc {
                        ord.reverse()
                    } else {
                        ord
                    }
                });
            }
        }

        let total_rows = all_rows.len();
        let page_rows: Vec<RowMap> = all_rows
            .into_iter()
            .skip(offset)
            .take(effective_size)
            .collect();

        Ok(QueryResult {
            columns,
            rows: page_rows,
            total_rows,
        })
    }

    /// Dry-run preview for Admin Table Merge / Query-to-New-Table (`CREATE TABLE AS SELECT`).
    ///
    /// Executes `select_sql` read-only, infers column types, checks duplicate PKs and null keys,
    /// builds proposed `CREATE TABLE` DDL, and returns up to 10 sample rows without mutating data.
    pub async fn preview_ctas(
        &self,
        target_table: &str,
        select_sql: &str,
        claims: &SessionClaims,
    ) -> TesseraResult<CtasPreview> {
        if !claims.is_admin {
            return Err(TesseraError::Forbidden(
                "Table merge / CTAS is restricted to Administrators".into(),
            ));
        }
        let target = target_table.trim().to_ascii_lowercase();
        if target.is_empty()
            || !target
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
            || target
                .chars()
                .next()
                .map(|c| c.is_ascii_digit())
                .unwrap_or(true)
        {
            return Err(TesseraError::InvalidInput(format!(
                "Invalid target table name '{target_table}': use snake_case letters, digits, and underscores"
            )));
        }
        if is_system_table(&target) {
            return Err(TesseraError::Forbidden(format!(
                "Cannot create reserved system table '{target}'"
            )));
        }
        if self.schema.get_table(&target).is_ok() {
            return Err(TesseraError::InvalidInput(format!(
                "Table '{target}' already exists; choose a new target table name"
            )));
        }

        let sql_trimmed = select_sql.trim().trim_end_matches(';');
        if sql_trimmed.is_empty() {
            return Err(TesseraError::InvalidInput(
                "SELECT query is required for table merge / CTAS".into(),
            ));
        }

        let res = self.query.execute_admin_sql(sql_trimmed, claims).await?;
        if res.columns.is_empty() {
            return Err(TesseraError::InvalidInput(
                "CTAS query returned zero columns".into(),
            ));
        }

        let mut inferred_columns: Vec<(String, DataType)> = Vec::new();
        let has_id_col = res.columns.iter().any(|c| c.eq_ignore_ascii_case("id"));
        if !has_id_col {
            inferred_columns.push(("id".to_string(), DataType::Text));
        }

        for col in &res.columns {
            let clean_col = col
                .trim()
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '_' {
                        c.to_ascii_lowercase()
                    } else {
                        '_'
                    }
                })
                .collect::<String>();
            let clean_col = if clean_col.is_empty() {
                "col".to_string()
            } else {
                clean_col
            };
            let dt = infer_column_data_type(&res.rows, col);
            inferred_columns.push((clean_col, dt));
        }

        // Check duplicate PKs & null keys when an `id` column is present in SELECT
        let mut seen_pks: BTreeSet<String> = BTreeSet::new();
        let mut duplicate_pk_count = 0usize;
        let mut null_key_count = 0usize;
        if has_id_col {
            let id_key = res
                .columns
                .iter()
                .find(|c| c.eq_ignore_ascii_case("id"))
                .cloned()
                .unwrap_or_else(|| "id".to_string());
            for row in &res.rows {
                match row.get(&id_key) {
                    None | Some(JsonValue::Null) => null_key_count += 1,
                    Some(v) => {
                        let s = pk_value_to_string(v);
                        if s.trim().is_empty() {
                            null_key_count += 1;
                        } else if !seen_pks.insert(s) {
                            duplicate_pk_count += 1;
                        }
                    }
                }
            }
        }

        let col_defs: Vec<String> = inferred_columns
            .iter()
            .map(|(name, dt)| {
                let ty = match dt {
                    DataType::Integer => "INTEGER",
                    DataType::Real => "REAL",
                    DataType::Boolean => "BOOLEAN",
                    DataType::Timestamp => "TIMESTAMP",
                    _ => "TEXT",
                };
                if name == "id" {
                    format!("{name} {ty} PRIMARY KEY")
                } else {
                    format!("{name} {ty}")
                }
            })
            .collect();
        let proposed_ddl = format!("CREATE TABLE {target} ({});", col_defs.join(", "));
        let sample_rows = res.rows.into_iter().take(10).collect();

        Ok(CtasPreview {
            target_table: target,
            inferred_columns,
            proposed_ddl,
            row_count: res.total_rows,
            duplicate_pk_count,
            null_key_count,
            sample_rows,
        })
    }

    /// Commits a dry-run-verified Admin Table Merge / Query-to-New-Table (`CTAS`) atomically:
    /// checks unlocked schema, registers the new table DDL, inserts all rows in a single `redb`
    /// transaction, invalidates the Arrow cache, and logs an immutable `_ai_audit` event.
    pub async fn commit_ctas(
        &self,
        target_table: &str,
        select_sql: &str,
        claims: &SessionClaims,
    ) -> TesseraResult<CtasPreview> {
        let schema = self.schema.get_schema()?;
        if schema.locked {
            return Err(TesseraError::SchemaViolation {
                table: target_table.to_string(),
                constraint: "SCHEMA_LOCKED".into(),
                detail: "Unlock the schema in /_admin before committing a merged table (CTAS)"
                    .into(),
            });
        }

        let preview = self.preview_ctas(target_table, select_sql, claims).await?;
        if preview.duplicate_pk_count > 0 {
            return Err(TesseraError::InvalidInput(format!(
                "CTAS dry-run detected {} duplicate 'id' values; deduplicate with SELECT DISTINCT or GROUP BY before committing",
                preview.duplicate_pk_count
            )));
        }
        if preview.null_key_count > 0 {
            return Err(TesseraError::InvalidInput(format!(
                "CTAS dry-run detected {} NULL/empty 'id' values; filter NULL keys or omit 'id' to auto-generate UUIDs",
                preview.null_key_count
            )));
        }

        let sql_trimmed = select_sql.trim().trim_end_matches(';');
        let res = self.query.execute_admin_sql(sql_trimmed, claims).await?;
        let has_id_col = res.columns.iter().any(|c| c.eq_ignore_ascii_case("id"));

        // 1. Register new table schema via Plane A SchemaRegistry
        self.schema.apply_ddl(&preview.proposed_ddl)?;
        let target_schema = self.schema.get_table(&preview.target_table)?;

        // 2. Insert all materialized rows & maintain secondary indexes in a single ACID transaction
        let mut tx = self.storage.begin_tx()?;
        for row in &res.rows {
            let mut normalized = RowMap::new();
            for (raw_col, val) in row {
                let clean_col: String = raw_col
                    .trim()
                    .chars()
                    .map(|c| {
                        if c.is_ascii_alphanumeric() || c == '_' {
                            c.to_ascii_lowercase()
                        } else {
                            '_'
                        }
                    })
                    .collect();
                normalized.insert(clean_col, val.clone());
            }
            let pk = if has_id_col {
                pk_value_to_string(
                    normalized
                        .get("id")
                        .unwrap_or(&JsonValue::String(uuid::Uuid::now_v7().to_string())),
                )
            } else {
                let gen_id = uuid::Uuid::now_v7().to_string();
                normalized.insert("id".to_string(), JsonValue::String(gen_id.clone()));
                gen_id
            };
            let bytes = serde_json::to_vec(&normalized)
                .map_err(|e| TesseraError::Storage(format!("Serialize CTAS row: {e}")))?;
            tx.put(&preview.target_table, &pk, &bytes)?;
            self.indexes
                .index_row_in_tx(tx.as_mut(), &target_schema, &pk, &normalized)?;
        }

        let audit = AuditEvent::new(
            generate_trace_id(),
            Some(claims.user_id.clone()),
            AuditActionType::AdminSql,
            json!({
                "action": "ctas_commit",
                "target_table": preview.target_table,
                "row_count": preview.row_count,
                "ddl": preview.proposed_ddl,
            }),
        );
        let audit_bytes = serde_json::to_vec(&audit)
            .map_err(|e| TesseraError::Storage(format!("Serialize CTAS audit: {e}")))?;
        tx.put("_ai_audit", &audit.id, &audit_bytes)?;
        self.storage.commit_tx(tx)?;

        self.query.invalidate_cache();
        Ok(preview)
    }

    /// Returns total DBlet hydration hits (persisted + buffered in memory).
    pub fn total_dblet_hits(&self) -> u64 {
        let persisted: u64 = self
            .list_all_dblets()
            .unwrap_or_default()
            .into_iter()
            .map(|d| d.hit_count)
            .sum();
        let pending: u64 = self
            .dblet_hits
            .read()
            .map(|m| m.values().map(|c| c.load(Ordering::Relaxed)).sum())
            .unwrap_or(0);
        persisted.saturating_add(pending)
    }

    /// Collects live storage, index, blob, and cache telemetry for `/_admin/health`.
    pub fn collect_diagnostics(
        &self,
        active_pgwire_connections: usize,
        uptime_secs: u64,
    ) -> TesseraResult<crate::storage::StorageDiagnostics> {
        let (hits, misses) = self.query.cache_stats();
        crate::storage::collect_storage_metrics(
            &self.storage,
            &self.indexes,
            &self.buckets,
            self.rbac.policy_epoch(),
            hits,
            misses,
            self.total_dblet_hits(),
            self.realtime.active_subscriber_count(),
            active_pgwire_connections,
            uptime_secs,
        )
    }

    /// Flushes buffered DBlet hit counters and checkpoints the `redb` WAL cleanly.
    pub fn flush(&self) -> TesseraResult<()> {
        self.flush_dblet_hits()?;
        self.storage.flush()
    }
}

enum UpsertStepOutcome {
    Inserted(String, RowMap),
    Updated(String, RowMap, RowMap),
    Ignored,
}

/// Result of a dry-run or committed Admin Table Merge / Query-to-New-Table (`CTAS`).
#[derive(Debug, Clone)]
pub struct CtasPreview {
    pub target_table: String,
    pub inferred_columns: Vec<(String, DataType)>,
    pub proposed_ddl: String,
    pub row_count: usize,
    pub duplicate_pk_count: usize,
    pub null_key_count: usize,
    pub sample_rows: Vec<RowMap>,
}

fn infer_column_data_type(rows: &[RowMap], col: &str) -> DataType {
    let mut saw_bool = false;
    let mut saw_int = false;
    let mut saw_real = false;
    let mut saw_text = false;
    for row in rows {
        match row.get(col) {
            None | Some(JsonValue::Null) => {}
            Some(JsonValue::Bool(_)) => saw_bool = true,
            Some(JsonValue::Number(n)) => {
                if n.is_i64() || n.is_u64() {
                    saw_int = true;
                } else {
                    saw_real = true;
                }
            }
            Some(_) => saw_text = true,
        }
    }
    if saw_text {
        DataType::Text
    } else if saw_real {
        DataType::Real
    } else if saw_int {
        DataType::Integer
    } else if saw_bool {
        DataType::Boolean
    } else {
        DataType::Text
    }
}

/// A single conditional filter rule for the deterministic Plane A table browser.
#[derive(Debug, Clone, Default)]
pub struct TableFilterCond {
    pub column: String,
    pub op: String,
    pub value: String,
}

impl TableFilterCond {
    /// Parses a Supabase-style inline quick filter expression such as:
    /// `= 90`, `!= "paid"`, `NOT "john"`, `> 100`, `>= 50`, `< 20`, `<= 10`,
    /// `EMPTY` / `IS NULL`, `!EMPTY` / `NOT NULL`, `^prefix`, `~ text`, or plain text.
    pub fn parse_quick_expr(column: &str, raw_expr: &str) -> Option<Self> {
        let col = column.trim();
        let trimmed = raw_expr.trim();
        if col.is_empty() || trimmed.is_empty() {
            return None;
        }
        let upper = trimmed.to_ascii_uppercase();
        if matches!(upper.as_str(), "EMPTY" | "NULL" | "IS NULL") {
            return Some(Self {
                column: col.to_string(),
                op: "is_null".to_string(),
                value: String::new(),
            });
        }
        if matches!(
            upper.as_str(),
            "!EMPTY" | "NOT EMPTY" | "NOT NULL" | "IS NOT NULL"
        ) {
            return Some(Self {
                column: col.to_string(),
                op: "is_not_null".to_string(),
                value: String::new(),
            });
        }

        let unquote = |s: &str| -> String {
            let t = s.trim();
            if (t.starts_with('"') && t.ends_with('"') && t.len() >= 2)
                || (t.starts_with('\'') && t.ends_with('\'') && t.len() >= 2)
            {
                t[1..t.len() - 1].to_string()
            } else {
                t.to_string()
            }
        };

        let (op, rest) = if let Some(r) = trimmed.strip_prefix(">=") {
            (">=", r)
        } else if let Some(r) = trimmed.strip_prefix("<=") {
            ("<=", r)
        } else if let Some(r) = trimmed.strip_prefix("!=") {
            ("!=", r)
        } else if let Some(r) = trimmed.strip_prefix("<>") {
            ("!=", r)
        } else if let Some(r) = trimmed.strip_prefix('>') {
            (">", r)
        } else if let Some(r) = trimmed.strip_prefix('<') {
            ("<", r)
        } else if let Some(r) = trimmed.strip_prefix('=') {
            ("=", r)
        } else if upper.starts_with("NOT ") {
            ("not_contains", &trimmed[4..])
        } else if let Some(r) = trimmed.strip_prefix('!') {
            ("not_contains", r)
        } else if let Some(r) = trimmed.strip_prefix('^') {
            ("starts_with", r)
        } else if let Some(r) = trimmed.strip_prefix('~') {
            ("contains", r)
        } else {
            ("contains", trimmed)
        };

        let val = unquote(rest);
        if val.is_empty() {
            return None;
        }
        Some(Self {
            column: col.to_string(),
            op: op.to_string(),
            value: val,
        })
    }
}

/// Deterministic query parameters for sorting, conditional filtering, and paginating a table.
#[derive(Debug, Clone)]
pub struct TableBrowseQuery {
    pub page: usize,
    pub page_size: usize,
    pub sort_col: Option<String>,
    pub sort_desc: bool,
    pub filters: Vec<TableFilterCond>,
    /// `false` = `AND` (all conditions must match), `true` = `OR` (any condition matches).
    pub match_any: bool,
}

impl Default for TableBrowseQuery {
    fn default() -> Self {
        Self {
            page: 1,
            page_size: 50,
            sort_col: None,
            sort_desc: false,
            filters: Vec::new(),
            match_any: false,
        }
    }
}

fn json_cell_as_f64(val: &JsonValue) -> Option<f64> {
    match val {
        JsonValue::Number(n) => n.as_f64(),
        JsonValue::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn json_cell_as_string(val: &JsonValue) -> String {
    match val {
        JsonValue::Null => String::new(),
        JsonValue::String(s) => s.clone(),
        JsonValue::Bool(b) => b.to_string(),
        JsonValue::Number(n) => n.to_string(),
        other => other.to_string(),
    }
}

fn compare_json_cells(a: Option<&JsonValue>, b: Option<&JsonValue>) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    match (a, b) {
        (None | Some(JsonValue::Null), None | Some(JsonValue::Null)) => Ordering::Equal,
        (None | Some(JsonValue::Null), Some(_)) => Ordering::Greater,
        (Some(_), None | Some(JsonValue::Null)) => Ordering::Less,
        (Some(va), Some(vb)) => {
            if let (Some(fa), Some(fb)) = (json_cell_as_f64(va), json_cell_as_f64(vb)) {
                fa.total_cmp(&fb)
            } else {
                json_cell_as_string(va)
                    .to_ascii_lowercase()
                    .cmp(&json_cell_as_string(vb).to_ascii_lowercase())
            }
        }
    }
}

fn eval_browse_filter(row: &RowMap, cond: &TableFilterCond) -> bool {
    let cell = row.get(cond.column.trim());
    let op = cond.op.trim().to_ascii_lowercase();
    let target = cond.value.trim();

    match op.as_str() {
        "is_null" => matches!(cell, None | Some(JsonValue::Null)),
        "is_not_null" => !matches!(cell, None | Some(JsonValue::Null)),
        _ => {
            let Some(val) = cell else {
                return false;
            };
            if val.is_null() {
                return false;
            }
            let cell_str = json_cell_as_string(val);
            match op.as_str() {
                "=" | "eq" => {
                    if let (Some(a), Ok(b)) = (json_cell_as_f64(val), target.parse::<f64>()) {
                        (a - b).abs() < 1e-9
                    } else {
                        cell_str.eq_ignore_ascii_case(target)
                    }
                }
                "!=" | "neq" => {
                    if let (Some(a), Ok(b)) = (json_cell_as_f64(val), target.parse::<f64>()) {
                        (a - b).abs() >= 1e-9
                    } else {
                        !cell_str.eq_ignore_ascii_case(target)
                    }
                }
                ">" | "gt" => match (json_cell_as_f64(val), target.parse::<f64>()) {
                    (Some(a), Ok(b)) => a > b,
                    _ => cell_str.to_ascii_lowercase() > target.to_ascii_lowercase(),
                },
                ">=" | "gte" => match (json_cell_as_f64(val), target.parse::<f64>()) {
                    (Some(a), Ok(b)) => a >= b,
                    _ => cell_str.to_ascii_lowercase() >= target.to_ascii_lowercase(),
                },
                "<" | "lt" => match (json_cell_as_f64(val), target.parse::<f64>()) {
                    (Some(a), Ok(b)) => a < b,
                    _ => cell_str.to_ascii_lowercase() < target.to_ascii_lowercase(),
                },
                "<=" | "lte" => match (json_cell_as_f64(val), target.parse::<f64>()) {
                    (Some(a), Ok(b)) => a <= b,
                    _ => cell_str.to_ascii_lowercase() <= target.to_ascii_lowercase(),
                },
                "contains" => cell_str
                    .to_ascii_lowercase()
                    .contains(&target.to_ascii_lowercase()),
                "not_contains" => !cell_str
                    .to_ascii_lowercase()
                    .contains(&target.to_ascii_lowercase()),
                "starts_with" => cell_str
                    .to_ascii_lowercase()
                    .starts_with(&target.to_ascii_lowercase()),
                _ => true,
            }
        }
    }
}

fn sql_expr_to_json(expr: &Expr) -> TesseraResult<JsonValue> {
    match expr {
        Expr::Value(val) => match val {
            Value::Null => Ok(JsonValue::Null),
            Value::Boolean(b) => Ok(JsonValue::Bool(*b)),
            Value::SingleQuotedString(s) | Value::DoubleQuotedString(s) => {
                Ok(JsonValue::String(s.clone()))
            }
            Value::Number(n, _) => {
                if let Ok(i) = n.parse::<i64>() {
                    Ok(JsonValue::from(i))
                } else if let Ok(f) = n.parse::<f64>() {
                    serde_json::Number::from_f64(f)
                        .map(JsonValue::Number)
                        .ok_or_else(|| {
                            TesseraError::InvalidInput(format!("Invalid float literal '{n}'"))
                        })
                } else {
                    Err(TesseraError::InvalidInput(format!(
                        "Invalid numeric literal '{n}'"
                    )))
                }
            }
            other => Ok(JsonValue::String(other.to_string())),
        },
        Expr::UnaryOp {
            op: UnaryOperator::Minus,
            expr: inner,
        } => match sql_expr_to_json(inner)? {
            JsonValue::Number(n) => {
                if let Some(i) = n.as_i64() {
                    Ok(JsonValue::from(-i))
                } else if let Some(f) = n.as_f64() {
                    serde_json::Number::from_f64(-f)
                        .map(JsonValue::Number)
                        .ok_or_else(|| TesseraError::InvalidInput("Invalid negated float".into()))
                } else {
                    Err(TesseraError::InvalidInput("Invalid negated number".into()))
                }
            }
            _ => Err(TesseraError::InvalidInput(
                "Unary minus requires numeric literal".into(),
            )),
        },
        other => Err(TesseraError::InvalidInput(format!(
            "Unsupported seed SQL value expression: {other}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::{ReadOnlyQueryExecutor, RlsPolicy, Role};
    use crate::schema::PackLoader;
    use tempfile::tempdir;

    #[tokio::test]
    async fn plane_a_engine_end_to_end_rls_and_mutations() {
        let dir = tempdir().unwrap();
        let engine = PlaneAEngine::open(dir.path().join("acme.tsr")).unwrap();

        let pack_dir = PackLoader::resolve_pack_path("acme-billing").unwrap();
        let pack = PackLoader::load_from_dir(&pack_dir).unwrap();
        engine.apply_starter_pack(&pack, true).unwrap();

        let sales_a = SessionClaims {
            user_id: "demo-user-a".into(),
            email: "a@acme.test".into(),
            role_id: "sales_rep".into(),
            is_admin: false,
            custom: HashMap::new(),
        };

        // Sales rep A sees only demo-user-a's 2 invoices (inv-1001, inv-1003), not demo-user-b's
        let res = engine
            .query
            .execute_readonly("SELECT id, amount FROM invoices ORDER BY id", &sales_a)
            .await
            .unwrap();
        assert_eq!(res.total_rows, 2);
        assert_eq!(res.rows[0].get("id"), Some(&json!("inv-1001")));
        assert_eq!(res.rows[1].get("id"), Some(&json!("inv-1003")));

        // EXPLAIN includes Filter node
        let plan_txt = engine
            .query
            .explain_readonly("SELECT * FROM invoices", &sales_a)
            .await
            .unwrap();
        assert!(plan_txt.contains("Filter:"));

        // Reject SQL injection / DML via read-only executor
        assert!(engine
            .query
            .execute_readonly("DROP TABLE invoices", &sales_a)
            .await
            .is_err());
        assert!(engine
            .query
            .execute_readonly("SELECT * FROM invoices; DROP TABLE invoices", &sales_a)
            .await
            .is_err());

        // WITH CHECK blocks forged owner_id insert
        let mut forged = RowMap::new();
        forged.insert("id".into(), json!("inv-forged"));
        forged.insert("vendor_id".into(), json!("vnd-1"));
        forged.insert("owner_id".into(), json!("demo-user-b"));
        forged.insert("amount".into(), json!(500.0));
        let err = engine
            .mutate(
                &sales_a,
                MutationRequest {
                    table: "invoices".into(),
                    op: MutationOp::Insert,
                    row: forged,
                    primary_key: None,
                },
            )
            .unwrap_err();
        assert_eq!(err.error_code(), "ERR_RLS_DENIED");

        // Valid insert succeeds & invalidates cache immediately
        let mut mine = RowMap::new();
        mine.insert("id".into(), json!("inv-mine"));
        mine.insert("vendor_id".into(), json!("vnd-1"));
        mine.insert("owner_id".into(), json!("demo-user-a"));
        mine.insert("amount".into(), json!(300.0));
        engine
            .mutate(
                &sales_a,
                MutationRequest {
                    table: "invoices".into(),
                    op: MutationOp::Insert,
                    row: mine,
                    primary_key: None,
                },
            )
            .unwrap();

        let res2 = engine
            .query
            .execute_readonly("SELECT COUNT(*) AS c FROM invoices", &sales_a)
            .await
            .unwrap();
        assert_eq!(res2.rows[0].get("c"), Some(&json!(3)));

        // Admin SQL console can inspect `_ai_policies`
        let admin = SessionClaims {
            user_id: "admin-1".into(),
            email: "admin@acme.test".into(),
            role_id: "admin".into(),
            is_admin: true,
            custom: HashMap::new(),
        };
        let sys_res = engine
            .query
            .execute_admin_sql("SELECT id, table_name FROM _ai_policies", &admin)
            .await
            .unwrap();
        assert_eq!(sys_res.total_rows, 4);

        // Non-admin blocked from Admin SQL
        assert!(engine
            .query
            .execute_admin_sql("SELECT * FROM _ai_policies", &sales_a)
            .await
            .is_err());

        // DBlet hit counter + flush
        engine.increment_dblet_hit("dblet_open_invoices").unwrap();
        engine.increment_dblet_hit("dblet_open_invoices").unwrap();
        let dblet = engine
            .get_dblet_by_slug("open-invoices", "finance_manager")
            .unwrap()
            .unwrap();
        assert_eq!(dblet.hit_count, 2);
        engine.flush().unwrap();

        // Unused imports silenced via quick role/policy sanity
        let _r: Option<Role> = engine.rbac.get_role("sales_rep").unwrap();
        let _p: Vec<RlsPolicy> = engine.rbac.get_rls_policies(Some("invoices")).unwrap();
    }

    #[test]
    fn browse_table_rows_sorts_and_filters_deterministically() {
        let dir = tempdir().unwrap();
        let engine = PlaneAEngine::open(dir.path().join("browse.tsr")).unwrap();
        engine
            .schema
            .apply_ddl(
                "CREATE TABLE ledger (
                    id TEXT PRIMARY KEY,
                    account TEXT NOT NULL,
                    amount REAL NOT NULL,
                    status TEXT NOT NULL,
                    memo TEXT
                );",
            )
            .unwrap();

        let seed = vec![
            (
                "l-1",
                "Acme Hardware",
                50.0,
                "pending",
                Some("urgent order"),
            ),
            ("l-2", "Acme Cloud", 1200.0, "paid", None),
            (
                "l-3",
                "Beacon Logistics",
                300.0,
                "overdue",
                Some("follow up"),
            ),
            ("l-4", "Cobalt Supply", 95.5, "pending", None),
        ];
        for (id, account, amount, status, memo) in seed {
            let mut row = RowMap::new();
            row.insert("id".into(), json!(id));
            row.insert("account".into(), json!(account));
            row.insert("amount".into(), json!(amount));
            row.insert("status".into(), json!(status));
            if let Some(m) = memo {
                row.insert("memo".into(), json!(m));
            }
            engine.storage.put_json("ledger", id, &row).unwrap();
        }

        let row_ids = |res: &QueryResult| -> Vec<String> {
            res.rows
                .iter()
                .map(|r| {
                    r.get("id")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string()
                })
                .collect()
        };

        // 1. Numeric sort descending on amount (1200 > 300 > 95.5 > 50, NOT lexicographical)
        let res = engine
            .browse_table_rows(
                "ledger",
                &TableBrowseQuery {
                    sort_col: Some("amount".into()),
                    sort_desc: true,
                    page: 1,
                    page_size: 10,
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(res.total_rows, 4);
        assert_eq!(row_ids(&res), vec!["l-2", "l-3", "l-4", "l-1"]);

        // 2. AND conditional filter: status = 'pending' AND amount > 60
        let res = engine
            .browse_table_rows(
                "ledger",
                &TableBrowseQuery {
                    filters: vec![
                        TableFilterCond {
                            column: "status".into(),
                            op: "eq".into(),
                            value: "pending".into(),
                        },
                        TableFilterCond {
                            column: "amount".into(),
                            op: "gt".into(),
                            value: "60".into(),
                        },
                    ],
                    match_any: false,
                    page: 1,
                    page_size: 10,
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(res.total_rows, 1);
        assert_eq!(row_ids(&res), vec!["l-4"]);

        // 3. OR conditional filter: status = 'overdue' OR account starts_with 'Acme'
        let res = engine
            .browse_table_rows(
                "ledger",
                &TableBrowseQuery {
                    sort_col: Some("id".into()),
                    sort_desc: false,
                    filters: vec![
                        TableFilterCond {
                            column: "status".into(),
                            op: "eq".into(),
                            value: "overdue".into(),
                        },
                        TableFilterCond {
                            column: "account".into(),
                            op: "starts_with".into(),
                            value: "acme".into(),
                        },
                    ],
                    match_any: true,
                    page: 1,
                    page_size: 10,
                },
            )
            .unwrap();
        assert_eq!(res.total_rows, 3);
        assert_eq!(row_ids(&res), vec!["l-1", "l-2", "l-3"]);

        // 4. is_null + contains + pagination
        let res = engine
            .browse_table_rows(
                "ledger",
                &TableBrowseQuery {
                    sort_col: Some("id".into()),
                    filters: vec![TableFilterCond {
                        column: "memo".into(),
                        op: "is_null".into(),
                        value: String::new(),
                    }],
                    page: 1,
                    page_size: 1,
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(res.total_rows, 2);
        assert_eq!(res.rows.len(), 1);
        assert_eq!(row_ids(&res), vec!["l-2"]);

        let res = engine
            .browse_table_rows(
                "ledger",
                &TableBrowseQuery {
                    filters: vec![TableFilterCond {
                        column: "memo".into(),
                        op: "contains".into(),
                        value: "URGENT".into(),
                    }],
                    page: 1,
                    page_size: 10,
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(res.total_rows, 1);
        assert_eq!(row_ids(&res), vec!["l-1"]);

        // 5. Supabase-style quick filter expressions (= 95.5, NOT "acme", > 100, EMPTY)
        let q_eq = TableFilterCond::parse_quick_expr("amount", "= 95.5").unwrap();
        let res = engine
            .browse_table_rows(
                "ledger",
                &TableBrowseQuery {
                    filters: vec![q_eq],
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(row_ids(&res), vec!["l-4"]);

        let q_not = TableFilterCond::parse_quick_expr("account", "NOT \"acme\"").unwrap();
        let res = engine
            .browse_table_rows(
                "ledger",
                &TableBrowseQuery {
                    sort_col: Some("id".into()),
                    filters: vec![q_not],
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(row_ids(&res), vec!["l-3", "l-4"]);

        let q_empty = TableFilterCond::parse_quick_expr("memo", "EMPTY").unwrap();
        assert_eq!(q_empty.op, "is_null");
    }

    #[tokio::test]
    async fn unauthorized_table_and_fabricated_select_are_strictly_blocked() {
        let dir = tempdir().unwrap();
        let engine = PlaneAEngine::open(dir.path().join("rbac_guard.tsr")).unwrap();
        engine
            .schema
            .apply_ddl(
                "CREATE TABLE invoices (id TEXT PRIMARY KEY, amount REAL NOT NULL);
                 CREATE TABLE secrets (id TEXT PRIMARY KEY, salary REAL NOT NULL);",
            )
            .unwrap();

        let mut srow = RowMap::new();
        srow.insert("id".into(), json!("s-1"));
        srow.insert("salary".into(), json!(250000.0));
        engine.storage.put_json("secrets", "s-1", &srow).unwrap();

        engine
            .rbac
            .create_role(Role {
                id: "finance_manager".into(),
                name: "Finance Manager".into(),
                allowed_tables: vec!["invoices".into()],
                can_write: true,
                can_compile_dblets: true,
                can_use_mcp: false,
            })
            .unwrap();

        let fm_user = SessionClaims {
            user_id: "u-fm".into(),
            email: "fm@acme.test".into(),
            role_id: "finance_manager".into(),
            is_admin: false,
            custom: HashMap::new(),
        };

        // 1. Direct SELECT on unauthorized table is blocked in both EXPLAIN and execute
        let e1 = engine
            .query
            .explain_readonly("SELECT * FROM secrets", &fm_user)
            .await
            .unwrap_err();
        assert_eq!(e1.error_code(), "ERR_FORBIDDEN");

        let e2 = engine
            .query
            .execute_readonly("SELECT * FROM secrets", &fm_user)
            .await
            .unwrap_err();
        assert_eq!(e2.error_code(), "ERR_FORBIDDEN");

        // 2. Subquery peeking into unauthorized table is blocked
        let e3 = engine
            .query
            .execute_readonly(
                "SELECT * FROM invoices WHERE id IN (SELECT id FROM secrets)",
                &fm_user,
            )
            .await
            .unwrap_err();
        assert_eq!(e3.error_code(), "ERR_FORBIDDEN");

        // 3. Tableless fabricated literal SELECT is blocked for non-admin
        let e4 = engine
            .query
            .execute_readonly("SELECT 'fake' AS secret, 100 AS salary", &fm_user)
            .await
            .unwrap_err();
        assert_eq!(e4.error_code(), "ERR_FORBIDDEN");

        // 4. Schema slicing never leaks unauthorized table DDL
        let schema = engine.schema.get_schema().unwrap();
        let ddl = engine
            .rbac
            .slice_schema_for_role(&schema, &fm_user)
            .unwrap();
        assert!(ddl.contains("invoices"));
        assert!(!ddl.contains("secrets"));

        // 5. Even a user with is_admin=true assigned to a restricted custom role obeys role's allowed_tables
        let restricted_admin = SessionClaims {
            user_id: "u-adm-fm".into(),
            email: "adm-fm@acme.test".into(),
            role_id: "finance_manager".into(),
            is_admin: true,
            custom: HashMap::new(),
        };
        let e5 = engine
            .query
            .execute_readonly("SELECT * FROM secrets", &restricted_admin)
            .await
            .unwrap_err();
        assert_eq!(e5.error_code(), "ERR_FORBIDDEN");
    }

    #[tokio::test]
    async fn ctas_preview_and_commit_merges_two_tables_and_respects_schema_lock() {
        let dir = tempfile::tempdir().unwrap();
        let engine = PlaneAEngine::open(dir.path().join("ctas.tsr")).unwrap();
        engine
            .schema
            .apply_ddl(
                "CREATE TABLE leads_2025 (id TEXT PRIMARY KEY, email TEXT NOT NULL, score INTEGER);\n\
                 CREATE TABLE leads_2026 (id TEXT PRIMARY KEY, email TEXT NOT NULL, score INTEGER);",
            )
            .unwrap();

        let admin = SessionClaims {
            user_id: "adm-1".into(),
            email: "admin@acme.test".into(),
            role_id: "admin".into(),
            is_admin: true,
            custom: HashMap::new(),
        };

        let mut tx = engine.storage.begin_tx().unwrap();
        for (tbl, id, email, score) in [
            ("leads_2025", "l1", "a@acme.test", 80),
            ("leads_2025", "l2", "b@acme.test", 90),
            ("leads_2026", "l3", "c@acme.test", 95),
        ] {
            let mut r = RowMap::new();
            r.insert("id".into(), json!(id));
            r.insert("email".into(), json!(email));
            r.insert("score".into(), json!(score));
            tx.put(tbl, id, &serde_json::to_vec(&r).unwrap()).unwrap();
        }
        engine.storage.commit_tx(tx).unwrap();

        let merge_sql =
            "SELECT email, score FROM leads_2025 UNION SELECT email, score FROM leads_2026";
        let preview = engine
            .preview_ctas("all_leads", merge_sql, &admin)
            .await
            .unwrap();
        assert_eq!(preview.row_count, 3);
        assert_eq!(preview.duplicate_pk_count, 0);
        assert!(preview.proposed_ddl.contains("CREATE TABLE all_leads"));
        // Preview must not have mutated schema!
        assert!(engine.schema.get_table("all_leads").is_err());

        // Locked schema must block commit_ctas
        engine.schema.lock_schema().unwrap();
        let locked_err = engine
            .commit_ctas("all_leads", merge_sql, &admin)
            .await
            .unwrap_err();
        assert_eq!(locked_err.error_code(), "ERR_SCHEMA_VIOLATION");

        // Unlock and commit atomically
        engine.schema.unlock_schema().unwrap();
        let committed = engine
            .commit_ctas("all_leads", merge_sql, &admin)
            .await
            .unwrap();
        assert_eq!(committed.row_count, 3);
        assert!(engine.schema.get_table("all_leads").is_ok());
        assert_eq!(engine.storage.scan_rows("all_leads").unwrap().len(), 3);
    }

    #[tokio::test]
    async fn item01_indexes_ddl_atomicity_rollback_and_lookup() {
        let dir = tempdir().unwrap();
        let engine = PlaneAEngine::open(dir.path().join("idx_atomic.tsr")).unwrap();

        let admin = SessionClaims {
            user_id: "adm-1".into(),
            email: "admin@acme.test".into(),
            role_id: "admin".into(),
            is_admin: true,
            custom: HashMap::new(),
        };
        let non_admin = SessionClaims {
            user_id: "u-1".into(),
            email: "user@acme.test".into(),
            role_id: "sales_rep".into(),
            is_admin: false,
            custom: HashMap::new(),
        };

        // 1. CREATE TABLE auto-registers UNIQUE, FK, and INTEGER PK indexes
        engine
            .apply_ddl_checked(
                &admin,
                "CREATE TABLE vendors (id INTEGER PRIMARY KEY, code TEXT UNIQUE, name TEXT NOT NULL);\n\
                 CREATE TABLE orders (id TEXT PRIMARY KEY, vendor_id INTEGER NOT NULL REFERENCES vendors(id), email TEXT, amount REAL NOT NULL CHECK (amount > 0));\n\
                 CREATE INDEX IF NOT EXISTS idx_orders_email ON orders(email);\n\
                 CREATE UNIQUE INDEX idx_orders_vendor_email ON orders(vendor_id, email);",
            )
            .unwrap();

        let v_idxs = engine.indexes.list_indexes_for_table("vendors").unwrap();
        assert!(v_idxs.iter().any(|i| i.name == "auto_pk_vendors_id"));
        assert!(v_idxs
            .iter()
            .any(|i| i.name == "auto_uniq_vendors_code" && i.unique));

        let o_idxs = engine.indexes.list_indexes_for_table("orders").unwrap();
        assert!(o_idxs.iter().any(|i| i.name == "auto_fk_orders_vendor_id"));
        assert!(o_idxs
            .iter()
            .any(|i| i.name == "idx_orders_email" && !i.unique));
        assert!(o_idxs
            .iter()
            .any(|i| i.name == "idx_orders_vendor_email" && i.unique));

        // 2. Non-admin cannot create or drop indexes, and system tables are always blocked
        let err_non_admin = engine
            .apply_ddl_checked(&non_admin, "CREATE INDEX idx_nope ON orders(amount);")
            .unwrap_err();
        assert_eq!(err_non_admin.error_code(), "ERR_FORBIDDEN");
        let err_sys = engine
            .apply_ddl_checked(&admin, "CREATE INDEX idx_sys ON _ai_users(email);")
            .unwrap_err();
        assert_eq!(err_sys.error_code(), "ERR_FORBIDDEN");
        let err_sys_drop = engine
            .apply_ddl_checked(&admin, "DROP INDEX _ai_idx__orders__idx_orders_email;")
            .unwrap_err();
        assert_eq!(err_sys_drop.error_code(), "ERR_FORBIDDEN");

        // 3. Insert vendor (auto-increment INTEGER PK via O(log N) PK index)
        let mut v1 = RowMap::new();
        v1.insert("code".into(), json!("V-ACME"));
        v1.insert("name".into(), json!("Acme"));
        let res_v1 = engine
            .mutate(
                &admin,
                MutationRequest {
                    table: "vendors".into(),
                    op: MutationOp::Insert,
                    row: v1,
                    primary_key: None,
                },
            )
            .unwrap();
        assert_eq!(res_v1.returned_row.unwrap().get("id"), Some(&json!(1)));

        // Insert order & verify fast lookup_by_index
        let mut o1 = RowMap::new();
        o1.insert("id".into(), json!("ord-1"));
        o1.insert("vendor_id".into(), json!(1));
        o1.insert("email".into(), json!("buyer@acme.test"));
        o1.insert("amount".into(), json!(250.0));
        engine
            .mutate(
                &admin,
                MutationRequest {
                    table: "orders".into(),
                    op: MutationOp::Insert,
                    row: o1,
                    primary_key: None,
                },
            )
            .unwrap();
        let found = engine
            .lookup_by_index("orders", "idx_orders_email", &json!("buyer@acme.test"))
            .unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].get("id"), Some(&json!("ord-1")));

        // 4. Failing CHECK or composite UNIQUE leaves ZERO orphaned index entries
        let mut bad_chk = RowMap::new();
        bad_chk.insert("id".into(), json!("ord-bad-chk"));
        bad_chk.insert("vendor_id".into(), json!(1));
        bad_chk.insert("email".into(), json!("ghost@acme.test"));
        bad_chk.insert("amount".into(), json!(-10.0));
        let err_chk = engine
            .mutate(
                &admin,
                MutationRequest {
                    table: "orders".into(),
                    op: MutationOp::Insert,
                    row: bad_chk,
                    primary_key: None,
                },
            )
            .unwrap_err();
        assert_eq!(err_chk.error_code(), "ERR_CHECK_VIOLATION");
        assert!(engine
            .lookup_by_index("orders", "idx_orders_email", &json!("ghost@acme.test"))
            .unwrap()
            .is_empty());

        let mut bad_dup = RowMap::new();
        bad_dup.insert("id".into(), json!("ord-bad-dup"));
        bad_dup.insert("vendor_id".into(), json!(1));
        bad_dup.insert("email".into(), json!("buyer@acme.test"));
        bad_dup.insert("amount".into(), json!(99.0));
        let err_dup = engine
            .mutate(
                &admin,
                MutationRequest {
                    table: "orders".into(),
                    op: MutationOp::Insert,
                    row: bad_dup,
                    primary_key: None,
                },
            )
            .unwrap_err();
        assert_eq!(err_dup.error_code(), "ERR_UNIQUE_VIOLATION");
        let stats = engine.indexes.index_stats(Some("orders")).unwrap();
        for st in &stats {
            assert_eq!(st.entry_count, 1, "orphaned entry in index '{}'", st.name);
        }

        // 5. Multiple NULLs in composite UNIQUE index are permitted (PostgreSQL semantics)
        for id in ["ord-null-1", "ord-null-2"] {
            let mut r = RowMap::new();
            r.insert("id".into(), json!(id));
            r.insert("vendor_id".into(), json!(1));
            r.insert("email".into(), JsonValue::Null);
            r.insert("amount".into(), json!(10.0));
            engine
                .mutate(
                    &admin,
                    MutationRequest {
                        table: "orders".into(),
                        op: MutationOp::Insert,
                        row: r,
                        primary_key: None,
                    },
                )
                .unwrap();
        }

        // 6. UPDATE moves index key cleanly (old value gone, new value present)
        let mut upd = RowMap::new();
        upd.insert("email".into(), json!("newbuyer@acme.test"));
        engine
            .mutate(
                &admin,
                MutationRequest {
                    table: "orders".into(),
                    op: MutationOp::Update,
                    row: upd,
                    primary_key: Some(json!("ord-1")),
                },
            )
            .unwrap();
        assert!(engine
            .lookup_by_index("orders", "idx_orders_email", &json!("buyer@acme.test"))
            .unwrap()
            .is_empty());
        assert_eq!(
            engine
                .lookup_by_index("orders", "idx_orders_email", &json!("newbuyer@acme.test"))
                .unwrap()
                .len(),
            1
        );

        // 7. Reverse FK check uses auto_fk index to block vendor deletion while referenced
        let fk_err = engine
            .mutate(
                &admin,
                MutationRequest {
                    table: "vendors".into(),
                    op: MutationOp::Delete,
                    row: RowMap::new(),
                    primary_key: Some(json!(1)),
                },
            )
            .unwrap_err();
        assert_eq!(fk_err.error_code(), "ERR_FK_VIOLATION");

        // 8. DROP INDEX IF EXISTS removes the index & its redb table
        engine
            .apply_ddl_checked(&admin, "DROP INDEX IF EXISTS idx_orders_email;")
            .unwrap();
        assert!(engine
            .indexes
            .get_index("orders", "idx_orders_email")
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn item01_incremental_cache_preserves_unaffected_tables_and_explain_enforces_rls() {
        let dir = tempdir().unwrap();
        let engine = PlaneAEngine::open(dir.path().join("inc_cache.tsr")).unwrap();

        let admin = SessionClaims {
            user_id: "adm".into(),
            email: "admin@acme.test".into(),
            role_id: "admin".into(),
            is_admin: true,
            custom: HashMap::new(),
        };

        engine
            .apply_ddl_checked(
                &admin,
                "CREATE TABLE vendors (id TEXT PRIMARY KEY, name TEXT NOT NULL UNIQUE);\n\
                 CREATE TABLE invoices (id TEXT PRIMARY KEY, vendor_id TEXT NOT NULL REFERENCES vendors(id), owner_id TEXT NOT NULL, amount REAL NOT NULL);\n\
                 CREATE TABLE secrets (id TEXT PRIMARY KEY, secret TEXT NOT NULL);\n\
                 CREATE INDEX idx_invoices_owner ON invoices(owner_id);",
            )
            .unwrap();

        engine
            .rbac
            .create_role(Role {
                id: "sales".into(),
                name: "Sales".into(),
                allowed_tables: vec!["invoices".into(), "vendors".into()],
                can_write: true,
                can_compile_dblets: false,
                can_use_mcp: false,
            })
            .unwrap();
        engine
            .rbac
            .upsert_policy(RlsPolicy {
                id: "pol-sales-inv".into(),
                table_name: "invoices".into(),
                role_id: "sales".into(),
                operation: PolicyOp::Select,
                using_expr: "owner_id = :auth_uid".into(),
                check_expr: None,
                description: None,
            })
            .unwrap();

        let mut v1 = RowMap::new();
        v1.insert("id".into(), json!("v1"));
        v1.insert("name".into(), json!("Alpha"));
        engine
            .mutate(
                &admin,
                MutationRequest {
                    table: "vendors".into(),
                    op: MutationOp::Insert,
                    row: v1,
                    primary_key: None,
                },
            )
            .unwrap();

        for (id, owner, amt) in [("i1", "alice", 100.0), ("i2", "bob", 200.0)] {
            let mut inv = RowMap::new();
            inv.insert("id".into(), json!(id));
            inv.insert("vendor_id".into(), json!("v1"));
            inv.insert("owner_id".into(), json!(owner));
            inv.insert("amount".into(), json!(amt));
            engine
                .mutate(
                    &admin,
                    MutationRequest {
                        table: "invoices".into(),
                        op: MutationOp::Insert,
                        row: inv,
                        primary_key: None,
                    },
                )
                .unwrap();
        }

        let alice = SessionClaims {
            user_id: "alice".into(),
            email: "alice@acme.test".into(),
            role_id: "sales".into(),
            is_admin: false,
            custom: HashMap::new(),
        };

        // Warm cache for BOTH vendors and invoices
        let v_res = engine
            .query
            .execute_readonly("SELECT id, name FROM vendors", &alice)
            .await
            .unwrap();
        assert_eq!(v_res.total_rows, 1);
        let i_res = engine
            .query
            .execute_readonly("SELECT id, amount FROM invoices", &alice)
            .await
            .unwrap();
        assert_eq!(i_res.total_rows, 1);
        assert_eq!(engine.query.cached_result_count(), 2);

        let vendors_gen_before = engine.query.table_cache_generation("vendors");
        let invoices_gen_before = engine.query.table_cache_generation("invoices");
        assert_eq!(vendors_gen_before, 1);
        assert_eq!(invoices_gen_before, 1);

        // Mutate ONLY invoices (Table A)
        let mut inv3 = RowMap::new();
        inv3.insert("id".into(), json!("i3"));
        inv3.insert("vendor_id".into(), json!("v1"));
        inv3.insert("owner_id".into(), json!("alice"));
        inv3.insert("amount".into(), json!(300.0));
        engine
            .mutate(
                &admin,
                MutationRequest {
                    table: "invoices".into(),
                    op: MutationOp::Insert,
                    row: inv3,
                    primary_key: None,
                },
            )
            .unwrap();

        // Re-query both: invoices rebuilds (gen 1 -> 2), vendors MUST stay gen 1 (zero rebuild!)
        let i_res2 = engine
            .query
            .execute_readonly("SELECT id, amount FROM invoices", &alice)
            .await
            .unwrap();
        assert_eq!(i_res2.total_rows, 2);
        assert_eq!(
            engine.query.table_cache_generation("invoices"),
            invoices_gen_before + 1
        );
        assert_eq!(
            engine.query.table_cache_generation("vendors"),
            vendors_gen_before,
            "Mutating invoices must NOT rebuild vendors Arrow MemTable!"
        );
        // Cached result for vendors was preserved AND invoices re-cached -> 2 cached results
        assert_eq!(engine.query.cached_result_count(), 2);

        // Security on EXPLAIN ANALYZE: non-admin cannot EXPLAIN unauthorized or _ai_* tables
        let err_unauth = engine
            .query
            .explain_analyze_readonly("SELECT * FROM secrets", &alice)
            .await
            .unwrap_err();
        assert_eq!(err_unauth.error_code(), "ERR_FORBIDDEN");
        let err_sys = engine
            .query
            .explain_analyze_readonly("SELECT * FROM _ai_users", &alice)
            .await
            .unwrap_err();
        assert!(err_sys.is_security_denial());
        assert_eq!(err_sys.error_code(), "ERR_RLS_DENIED");

        // Authorized EXPLAIN ANALYZE includes RLS Filter predicate, physical plan, index notes & RLS row_count
        let report = engine
            .query
            .explain_analyze_readonly(
                "SELECT id, amount FROM invoices WHERE owner_id = 'alice'",
                &alice,
            )
            .await
            .unwrap();
        assert!(report.rls_applied);
        assert_eq!(report.row_count, 2);
        assert!(report.logical_plan.contains("Filter:"));
        assert!(!report.physical_plan.is_empty());
        assert!(report
            .index_usage_notes
            .iter()
            .any(|n| n.contains("idx_invoices_owner") && n.contains("matches filter predicate")));
    }
}
