use std::collections::{HashMap, HashSet};
use std::sync::{Arc, RwLock};

use chrono::Utc;
use datafusion::sql::sqlparser::ast::{DataType as SqlDataType, Expr, Value};
use datafusion::sql::sqlparser::dialect::PostgreSqlDialect;
use datafusion::sql::sqlparser::parser::Parser;
use serde_json::Value as JsonValue;
use uuid::Uuid;

use crate::contracts::{
    generate_trace_id, is_system_table, AuditActionType, AuditEvent, ColumnDef, DataType,
    DatabaseSchema, RowMap, StorageProvider, StorageTx, TableSchema, TesseraError, TesseraResult,
};
use crate::schema::check_eval::evaluate_check_expr;
use crate::storage::{IndexDef, IndexManager, RedbProvider, META_SCHEMA_KEY, META_TABLE};

/// Fixed relational schema DDL registry & deterministic constraint validator.
pub struct SchemaRegistry {
    storage: Arc<RedbProvider>,
    indexes: Arc<IndexManager>,
    cached_schema: RwLock<Option<DatabaseSchema>>,
}

impl SchemaRegistry {
    pub fn new(storage: Arc<RedbProvider>) -> Self {
        let indexes = Arc::new(IndexManager::new(Arc::clone(&storage)));
        Self {
            storage,
            indexes,
            cached_schema: RwLock::new(None),
        }
    }

    /// Creates a `SchemaRegistry` sharing an existing `Arc<IndexManager>` instance.
    pub fn with_indexes(storage: Arc<RedbProvider>, indexes: Arc<IndexManager>) -> Self {
        Self {
            storage,
            indexes,
            cached_schema: RwLock::new(None),
        }
    }

    /// Returns the shared `IndexManager` backing this database's secondary B-Tree indexes.
    pub fn indexes(&self) -> &Arc<IndexManager> {
        &self.indexes
    }

    pub(crate) fn storage_provider(&self) -> &Arc<RedbProvider> {
        &self.storage
    }

    pub(crate) fn refresh_caches_after_evolution(&self, schema: DatabaseSchema) {
        if let Ok(mut guard) = self.cached_schema.write() {
            *guard = Some(schema);
        }
        self.indexes.invalidate_metadata_cache();
    }

    /// Loads the current `DatabaseSchema` from the in-memory cache (populated from `_ai_meta`).
    pub fn get_schema(&self) -> TesseraResult<DatabaseSchema> {
        if let Ok(guard) = self.cached_schema.read() {
            if let Some(ref cached) = *guard {
                return Ok(cached.clone());
            }
        }
        let loaded = self.storage.introspect_schema()?;
        if let Ok(mut guard) = self.cached_schema.write() {
            *guard = Some(loaded.clone());
        }
        Ok(loaded)
    }

    /// Parses one or more `CREATE TABLE` DDL statements and persists them atomically.
    ///
    /// Rejects `_ai_*` system tables and rejects all DDL when `schema.locked == true`.
    pub fn apply_ddl(&self, ddl_sql: &str) -> TesseraResult<DatabaseSchema> {
        self.apply_ddl_internal(ddl_sql, false)
    }

    /// Admin variant that can optionally bypass lock if `allow_when_locked` is true.
    pub fn apply_ddl_admin(
        &self,
        ddl_sql: &str,
        allow_when_locked: bool,
    ) -> TesseraResult<DatabaseSchema> {
        self.apply_ddl_internal(ddl_sql, allow_when_locked)
    }

    fn apply_ddl_internal(
        &self,
        ddl_sql: &str,
        allow_when_locked: bool,
    ) -> TesseraResult<DatabaseSchema> {
        self.apply_ddl_evolution_internal(ddl_sql, allow_when_locked)
    }

    /// Creates a persistent secondary index directly via `IndexManager` (with backfill).
    pub fn create_index(&self, def: IndexDef, if_not_exists: bool) -> TesseraResult<IndexDef> {
        let table_schema = self.get_table(&def.table)?;
        self.indexes.create_index(&table_schema, def, if_not_exists)
    }

    /// Drops a secondary index by name.
    pub fn drop_index(&self, name: &str, if_exists: bool) -> TesseraResult<bool> {
        self.indexes.drop_index(name, if_exists)
    }

    /// Lists secondary indexes (optionally filtered to a single table).
    pub fn list_indexes(&self, table: Option<&str>) -> TesseraResult<Vec<IndexDef>> {
        match table {
            Some(t) => self.indexes.list_indexes_for_table(t),
            None => self.indexes.list_indexes(),
        }
    }

    /// Locks the schema, increments `schema_version`, and logs `AuditActionType::SchemaLock`.
    pub fn lock_schema(&self) -> TesseraResult<DatabaseSchema> {
        let mut schema = self.get_schema()?;
        schema.locked = true;
        schema.schema_version = schema.schema_version.saturating_add(1);
        self.persist_schema(&schema)?;

        let audit = AuditEvent::new(
            generate_trace_id(),
            None,
            AuditActionType::SchemaLock,
            serde_json::json!({
                "locked": true,
                "schema_version": schema.schema_version,
                "table_count": schema.tables.len(),
            }),
        );
        self.storage.write_audit(&audit)?;
        Ok(schema)
    }

    /// Unlocks the schema for admin DDL changes and increments `schema_version`.
    pub fn unlock_schema(&self) -> TesseraResult<DatabaseSchema> {
        let mut schema = self.get_schema()?;
        schema.locked = false;
        schema.schema_version = schema.schema_version.saturating_add(1);
        self.persist_schema(&schema)?;
        Ok(schema)
    }

    /// Safely appends a new column to an existing user table when the schema is unlocked.
    ///
    /// Rejects `_ai_*` system tables, locked schemas, duplicate column names, and adding a
    /// `NOT NULL` column with no default when the table already contains rows.
    pub fn add_column(
        &self,
        table_name: &str,
        mut col: ColumnDef,
    ) -> TesseraResult<DatabaseSchema> {
        let mut schema = self.get_schema()?;
        if schema.locked {
            return Err(TesseraError::SchemaViolation {
                table: table_name.to_string(),
                constraint: "SCHEMA_LOCKED".into(),
                detail:
                    "Schema is locked; unlock the schema in Admin Manager before adding columns"
                        .into(),
            });
        }
        if is_system_table(table_name) {
            return Err(TesseraError::Forbidden(format!(
                "Cannot modify reserved system table '{table_name}'"
            )));
        }

        let col_name = col.name.trim().to_ascii_lowercase();
        if col_name.is_empty()
            || !col_name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
            || col_name.chars().next().is_some_and(|c| c.is_ascii_digit())
        {
            return Err(TesseraError::InvalidInput(format!(
                "Invalid column name '{}': use lowercase letters, digits, and underscores",
                col.name
            )));
        }
        col.name = col_name.clone();
        col.primary_key = false;

        let tbl = schema
            .tables
            .iter_mut()
            .find(|t| t.name.eq_ignore_ascii_case(table_name))
            .ok_or_else(|| TesseraError::NotFound(format!("Table '{table_name}' not found")))?;

        if tbl
            .columns
            .iter()
            .any(|c| c.name.eq_ignore_ascii_case(&col_name))
        {
            return Err(TesseraError::InvalidInput(format!(
                "Column '{col_name}' already exists on table '{}'",
                tbl.name
            )));
        }

        // Prevent breaking existing rows if a NOT NULL column has no default value.
        if !col.nullable && col.default_expr.is_none() {
            let existing = self.storage.scan_rows(&tbl.name)?;
            if !existing.is_empty() {
                return Err(TesseraError::InvalidInput(format!(
                    "Cannot add NOT NULL column '{col_name}' without a default value to non-empty table '{}' ({} rows). Mark nullable or supply a default.",
                    tbl.name,
                    existing.len()
                )));
            }
        }

        let sql_type = match col.data_type {
            DataType::Text => "TEXT",
            DataType::Integer => "INTEGER",
            DataType::Real => "REAL",
            DataType::Boolean => "BOOLEAN",
            DataType::Timestamp => "TIMESTAMP",
            DataType::Json => "JSON",
            DataType::Blob => "BLOB",
        };
        let mut col_sql = format!("{col_name} {sql_type}");
        if !col.nullable {
            col_sql.push_str(" NOT NULL");
        }
        if col.unique {
            col_sql.push_str(" UNIQUE");
        }
        if let Some(ref def) = col.default_expr {
            let trimmed = def.trim();
            if !trimmed.is_empty() {
                let formatted = match col.data_type {
                    DataType::Text | DataType::Timestamp | DataType::Json
                        if !trimmed.starts_with('\'') =>
                    {
                        format!("'{}'", trimmed.replace('\'', "''"))
                    }
                    _ => trimmed.to_string(),
                };
                col.default_expr = Some(formatted.clone());
                col_sql.push_str(&format!(" DEFAULT {formatted}"));
            } else {
                col.default_expr = None;
            }
        }

        // Update persisted DDL by inserting the new column before the closing `)`.
        if let Some(close_pos) = tbl.ddl.rfind(')') {
            let mut updated_ddl = String::with_capacity(tbl.ddl.len() + col_sql.len() + 4);
            updated_ddl.push_str(&tbl.ddl[..close_pos]);
            updated_ddl.push_str(", ");
            updated_ddl.push_str(&col_sql);
            updated_ddl.push_str(&tbl.ddl[close_pos..]);
            tbl.ddl = updated_ddl;
        }
        let added_unique = col.unique;
        let tbl_name_owned = tbl.name.clone();
        tbl.columns.push(col);
        let updated_tbl = tbl.clone();

        schema.schema_version = schema.schema_version.saturating_add(1);
        self.persist_schema(&schema)?;

        if added_unique {
            let def = IndexDef {
                name: format!(
                    "auto_uniq_{}_{}",
                    tbl_name_owned.to_ascii_lowercase(),
                    col_name
                ),
                table: tbl_name_owned,
                columns: vec![col_name],
                unique: true,
                auto: true,
            };
            self.indexes.create_index(&updated_tbl, def, true)?;
        }

        Ok(schema)
    }

    fn persist_schema(&self, schema: &DatabaseSchema) -> TesseraResult<()> {
        let bytes = serde_json::to_vec(schema)
            .map_err(|e| TesseraError::Storage(format!("Failed to serialize schema: {e}")))?;
        let mut tx = self.storage.begin_tx()?;
        tx.put(META_TABLE, META_SCHEMA_KEY, &bytes)?;
        self.storage.commit_tx(tx)?;
        if let Ok(mut guard) = self.cached_schema.write() {
            *guard = Some(schema.clone());
        }
        Ok(())
    }

    /// Looks up a single table definition by name (case-insensitive).
    pub fn get_table(&self, table: &str) -> TesseraResult<TableSchema> {
        let schema = self.get_schema()?;
        schema
            .tables
            .into_iter()
            .find(|t| t.name.eq_ignore_ascii_case(table))
            .ok_or_else(|| TesseraError::NotFound(format!("Table '{table}' does not exist")))
    }

    /// Returns the primary key column name for a table (falling back to `"id"` or first column).
    pub fn primary_key_column(table: &TableSchema) -> Option<&ColumnDef> {
        table
            .columns
            .iter()
            .find(|c| c.primary_key)
            .or_else(|| {
                table
                    .columns
                    .iter()
                    .find(|c| c.name.eq_ignore_ascii_case("id"))
            })
            .or_else(|| table.columns.first())
    }

    /// Coerces stringified values (e.g. from HTML forms or CSV) into typed JSON matching `table`.
    pub fn coerce_row(&self, table: &str, row: &mut RowMap) -> TesseraResult<()> {
        let table_schema = self.get_table(table)?;
        coerce_row_for_schema(&table_schema, row)
    }

    /// Validates an incoming row for `INSERT`, applying defaults/PK generation and checking
    /// types, `NOT NULL`, `UNIQUE`, `CHECK`, and `FOREIGN KEY` constraints.
    ///
    /// Returns the canonical string primary key for storage.
    pub fn validate_insert(
        &self,
        table: &str,
        row: &mut RowMap,
        load_table_rows: &dyn Fn(&str) -> TesseraResult<Vec<RowMap>>,
    ) -> TesseraResult<String> {
        let table_schema = self.get_table(table)?;
        let existing_rows = load_table_rows(&table_schema.name)?;

        // Reject unknown columns to uphold strict fixed-schema enforcement
        reject_unknown_columns(&table_schema, row)?;

        // Apply defaults & generate missing primary keys
        for col in &table_schema.columns {
            let is_missing_or_null = matches!(row.get(&col.name), None | Some(JsonValue::Null));
            if is_missing_or_null {
                if let Some(ref def_expr) = col.default_expr {
                    let val = evaluate_default_expr(def_expr, &col.data_type)?;
                    row.insert(col.name.clone(), val);
                } else if col.primary_key {
                    let generated = match col.data_type {
                        DataType::Integer => {
                            let max_id = existing_rows
                                .iter()
                                .filter_map(|r| r.get(&col.name).and_then(|v| v.as_i64()))
                                .max()
                                .unwrap_or(0);
                            JsonValue::from(max_id + 1)
                        }
                        _ => JsonValue::String(Uuid::now_v7().to_string()),
                    };
                    row.insert(col.name.clone(), generated);
                } else {
                    row.entry(col.name.clone()).or_insert(JsonValue::Null);
                }
            }
        }

        // Coerce & validate types and NOT NULL
        coerce_row_for_schema(&table_schema, row)?;
        check_not_null(&table_schema, row)?;

        // Validate UNIQUE & PK uniqueness (including composite UNIQUE indexes)
        let unique_indexes: Vec<IndexDef> = self
            .indexes
            .list_indexes_for_table(&table_schema.name)?
            .into_iter()
            .filter(|i| i.unique)
            .collect();
        check_unique(&table_schema, row, &existing_rows, None, &unique_indexes)?;

        // Validate CHECK constraints
        check_constraints(&table_schema, row)?;

        // Validate FOREIGN KEY constraints
        check_foreign_keys(&table_schema, row, load_table_rows)?;

        // Extract canonical string primary key
        let pk_col = Self::primary_key_column(&table_schema);
        let pk_str = match pk_col {
            Some(c) => match row.get(&c.name) {
                Some(v) if !v.is_null() => pk_value_to_string(v),
                _ => Uuid::now_v7().to_string(),
            },
            None => Uuid::now_v7().to_string(),
        };
        Ok(pk_str)
    }

    /// O(log N) indexed `INSERT` validator using `IndexManager` and `RedbProvider` point lookups,
    /// falling back cleanly to a table scan only for unindexed legacy columns.
    pub fn validate_insert_fast(&self, table: &str, row: &mut RowMap) -> TesseraResult<String> {
        self.validate_insert_staged(table, row, &HashMap::new())
    }

    /// O(log N) indexed `INSERT` validator supporting an optional in-memory `staged` batch
    /// (for multi-row ACID imports and seed batches) without scanning existing committed rows.
    pub fn validate_insert_staged(
        &self,
        table: &str,
        row: &mut RowMap,
        staged: &HashMap<String, Vec<(String, RowMap)>>,
    ) -> TesseraResult<String> {
        self.validate_insert_staged_with_pk_set(table, row, staged, None)
    }

    /// Variant of `validate_insert_staged` accepting an optional pre-indexed `HashSet` of staged
    /// primary keys for `O(1)` duplicate detection during large bulk imports.
    pub fn validate_insert_staged_with_pk_set(
        &self,
        table: &str,
        row: &mut RowMap,
        staged: &HashMap<String, Vec<(String, RowMap)>>,
        staged_pk_set: Option<&std::collections::HashSet<String>>,
    ) -> TesseraResult<String> {
        let table_schema = self.get_table(table)?;
        reject_unknown_columns(&table_schema, row)?;

        let table_indexes = self.indexes.list_indexes_for_table(&table_schema.name)?;
        let staged_self = staged.get(&table_schema.name);

        // Apply defaults & generate missing primary keys (O(log N) max_id via PK index when available)
        for col in &table_schema.columns {
            let is_missing_or_null = matches!(row.get(&col.name), None | Some(JsonValue::Null));
            if is_missing_or_null {
                if let Some(ref def_expr) = col.default_expr {
                    let val = evaluate_default_expr(def_expr, &col.data_type)?;
                    row.insert(col.name.clone(), val);
                } else if col.primary_key {
                    let generated = match col.data_type {
                        DataType::Integer => {
                            let mut max_id = if let Some(pk_idx) = table_indexes.iter().find(|i| {
                                i.columns.len() == 1 && i.columns[0].eq_ignore_ascii_case(&col.name)
                            }) {
                                self.indexes.max_integer_value(pk_idx)?.unwrap_or(0)
                            } else {
                                self.storage
                                    .scan_rows(&table_schema.name)?
                                    .into_iter()
                                    .filter_map(|(_, r)| r.get(&col.name).and_then(|v| v.as_i64()))
                                    .max()
                                    .unwrap_or(0)
                            };
                            if let Some(batch) = staged_self {
                                for (_, sr) in batch {
                                    if let Some(v) = sr.get(&col.name).and_then(|v| v.as_i64()) {
                                        if v > max_id {
                                            max_id = v;
                                        }
                                    }
                                }
                            }
                            JsonValue::from(max_id + 1)
                        }
                        _ => JsonValue::String(Uuid::now_v7().to_string()),
                    };
                    row.insert(col.name.clone(), generated);
                } else {
                    row.entry(col.name.clone()).or_insert(JsonValue::Null);
                }
            }
        }

        // Coerce & validate types and NOT NULL
        coerce_row_for_schema(&table_schema, row)?;
        check_not_null(&table_schema, row)?;

        // Extract canonical primary key; PK-less tables use a synthetic UUIDv7 storage key
        // without enforcing uniqueness on columns[0].
        let explicit_pk_col = table_schema.columns.iter().find(|c| c.primary_key);
        let pk_str = match explicit_pk_col {
            Some(c) => match row.get(&c.name) {
                Some(v) if !v.is_null() => pk_value_to_string(v),
                _ => Uuid::now_v7().to_string(),
            },
            None => Uuid::now_v7().to_string(),
        };

        // O(log N) PK uniqueness check against redb + O(1)/O(N) staged batch
        if let Some(pk_def) = explicit_pk_col {
            let dup_in_staged = match staged_pk_set {
                Some(set) => set.contains(&pk_str),
                None => staged_self.is_some_and(|b| b.iter().any(|(spk, _)| spk == &pk_str)),
            };
            if self.storage.get(&table_schema.name, &pk_str)?.is_some() || dup_in_staged {
                return Err(TesseraError::UniqueViolation {
                    table: table_schema.name.clone(),
                    column: pk_def.name.clone(),
                });
            }
        }

        // O(log N) UNIQUE index checks (single-column & composite) + fallback for unindexed columns
        self.check_unique_indexed(&table_schema, row, None, &table_indexes, staged_self)?;

        // Validate CHECK constraints
        check_constraints(&table_schema, row)?;

        // O(log N) forward FOREIGN KEY checks
        self.check_foreign_keys_indexed(&table_schema, row, staged)?;

        Ok(pk_str)
    }

    /// Validates an updated row (`UPDATE`) against types, `NOT NULL`, `UNIQUE` (excluding `pk`),
    /// `CHECK`, and `FOREIGN KEY` constraints.
    pub fn validate_update(
        &self,
        table: &str,
        pk: &str,
        new_row: &RowMap,
        load_table_rows: &dyn Fn(&str) -> TesseraResult<Vec<RowMap>>,
    ) -> TesseraResult<()> {
        let table_schema = self.get_table(table)?;
        reject_unknown_columns(&table_schema, new_row)?;

        let mut normalized = new_row.clone();
        coerce_row_for_schema(&table_schema, &mut normalized)?;
        check_not_null(&table_schema, &normalized)?;

        let existing_rows = load_table_rows(&table_schema.name)?;
        let unique_indexes: Vec<IndexDef> = self
            .indexes
            .list_indexes_for_table(&table_schema.name)?
            .into_iter()
            .filter(|i| i.unique)
            .collect();
        check_unique(
            &table_schema,
            &normalized,
            &existing_rows,
            Some(pk),
            &unique_indexes,
        )?;
        check_constraints(&table_schema, &normalized)?;
        check_foreign_keys(&table_schema, &normalized, load_table_rows)?;
        Ok(())
    }

    /// O(log N) indexed `UPDATE` validator using `IndexManager` and `RedbProvider` point lookups,
    /// falling back cleanly to a table scan only for unindexed legacy columns.
    pub fn validate_update_fast(
        &self,
        table: &str,
        pk: &str,
        new_row: &RowMap,
    ) -> TesseraResult<()> {
        let table_schema = self.get_table(table)?;
        reject_unknown_columns(&table_schema, new_row)?;

        let mut normalized = new_row.clone();
        coerce_row_for_schema(&table_schema, &mut normalized)?;
        check_not_null(&table_schema, &normalized)?;

        // Check PK collision if PK column was edited to a different key
        if let Some(pk_def) = table_schema.columns.iter().find(|c| c.primary_key) {
            if let Some(pk_val) = normalized.get(&pk_def.name) {
                if !pk_val.is_null() {
                    let new_pk = pk_value_to_string(pk_val);
                    if new_pk != pk && self.storage.get(&table_schema.name, &new_pk)?.is_some() {
                        return Err(TesseraError::UniqueViolation {
                            table: table_schema.name.clone(),
                            column: pk_def.name.clone(),
                        });
                    }
                }
            }
        }

        let table_indexes = self.indexes.list_indexes_for_table(&table_schema.name)?;
        self.check_unique_indexed(&table_schema, &normalized, Some(pk), &table_indexes, None)?;
        check_constraints(&table_schema, &normalized)?;
        self.check_foreign_keys_indexed(&table_schema, &normalized, &HashMap::new())?;
        Ok(())
    }

    /// Enforces reverse `FOREIGN KEY` integrity before `DELETE`.
    ///
    /// Rejects deletion with `TesseraError::ForeignKeyViolation` if any child table references
    /// the target row.
    pub fn validate_delete(
        &self,
        table: &str,
        pk: &str,
        existing_row: &RowMap,
        load_table_rows: &dyn Fn(&str) -> TesseraResult<Vec<RowMap>>,
    ) -> TesseraResult<()> {
        let schema = self.get_schema()?;
        let target_table = schema
            .tables
            .iter()
            .find(|t| t.name.eq_ignore_ascii_case(table))
            .ok_or_else(|| TesseraError::NotFound(format!("Table '{table}' does not exist")))?;

        for child_table in &schema.tables {
            for fk in &child_table.foreign_keys {
                if fk.ref_table.eq_ignore_ascii_case(&target_table.name) {
                    let target_val = existing_row
                        .get(&fk.ref_column)
                        .cloned()
                        .unwrap_or_else(|| JsonValue::String(pk.to_string()));
                    if target_val.is_null() {
                        continue;
                    }
                    let child_rows = load_table_rows(&child_table.name)?;
                    let is_referenced = child_rows.iter().any(|child_row| {
                        child_row
                            .get(&fk.column)
                            .is_some_and(|v| !v.is_null() && json_values_equal(v, &target_val))
                    });
                    if is_referenced {
                        return Err(TesseraError::ForeignKeyViolation {
                            table: child_table.name.clone(),
                            column: fk.column.clone(),
                            referenced_table: target_table.name.clone(),
                            detail: format!(
                                "Cannot delete record '{}' from '{}' while referenced by '{}.{}'",
                                pk, target_table.name, child_table.name, fk.column
                            ),
                        });
                    }
                }
            }
        }
        Ok(())
    }

    /// O(log N) indexed reverse `FOREIGN KEY` check before `DELETE`, probing each child table's
    /// FK secondary index (`has_prefix`) and falling back to scan only if unindexed.
    pub fn validate_delete_fast(
        &self,
        table: &str,
        pk: &str,
        existing_row: &RowMap,
    ) -> TesseraResult<()> {
        let schema = self.get_schema()?;
        let target_table = schema
            .tables
            .iter()
            .find(|t| t.name.eq_ignore_ascii_case(table))
            .ok_or_else(|| TesseraError::NotFound(format!("Table '{table}' does not exist")))?;

        for child_table in &schema.tables {
            for fk in &child_table.foreign_keys {
                if !fk.ref_table.eq_ignore_ascii_case(&target_table.name) {
                    continue;
                }
                let target_val = existing_row
                    .get(&fk.ref_column)
                    .cloned()
                    .unwrap_or_else(|| JsonValue::String(pk.to_string()));
                if target_val.is_null() {
                    continue;
                }

                let is_referenced = if let Some(idx) = self
                    .indexes
                    .find_covering_index(&child_table.name, &[fk.column.as_str()])?
                {
                    self.indexes
                        .exists_value(child_table, &idx, &[&target_val])?
                } else {
                    self.storage
                        .scan_rows(&child_table.name)?
                        .into_iter()
                        .any(|(_, child_row)| {
                            child_row
                                .get(&fk.column)
                                .is_some_and(|v| !v.is_null() && json_values_equal(v, &target_val))
                        })
                };

                if is_referenced {
                    return Err(TesseraError::ForeignKeyViolation {
                        table: child_table.name.clone(),
                        column: fk.column.clone(),
                        referenced_table: target_table.name.clone(),
                        detail: format!(
                            "Cannot delete record '{}' from '{}' while referenced by '{}.{}'",
                            pk, target_table.name, child_table.name, fk.column
                        ),
                    });
                }
            }
        }
        Ok(())
    }

    fn check_unique_indexed(
        &self,
        table_schema: &TableSchema,
        row: &RowMap,
        self_pk: Option<&str>,
        table_indexes: &[IndexDef],
        staged_self: Option<&Vec<(String, RowMap)>>,
    ) -> TesseraResult<()> {
        let mut covered_single_cols: HashSet<String> = HashSet::new();
        let null_val = JsonValue::Null;

        // 1. Check all UNIQUE secondary indexes (single & composite) in O(log N)
        for idx in table_indexes.iter().filter(|i| i.unique) {
            if idx.columns.len() == 1 {
                covered_single_cols.insert(idx.columns[0].to_ascii_lowercase());
            }

            let mut vals: Vec<&JsonValue> = Vec::with_capacity(idx.columns.len());
            let mut has_null = false;
            for col in &idx.columns {
                let v = row.get(col).unwrap_or(&null_val);
                if v.is_null() {
                    has_null = true;
                    break;
                }
                vals.push(v);
            }
            if has_null {
                // PostgreSQL NULLS DISTINCT: multiple NULLs permitted in UNIQUE index
                continue;
            }

            if let Some(existing_pk) = self.indexes.lookup_unique_pk(table_schema, idx, &vals)? {
                if self_pk != Some(existing_pk.as_str()) {
                    return Err(TesseraError::UniqueViolation {
                        table: table_schema.name.clone(),
                        column: idx.columns.join(", "),
                    });
                }
            }

            if let Some(batch) = staged_self {
                for (spk, srow) in batch {
                    if self_pk == Some(spk.as_str()) {
                        continue;
                    }
                    let all_match = idx.columns.iter().zip(vals.iter()).all(|(col, val)| {
                        srow.get(col)
                            .is_some_and(|sv| !sv.is_null() && json_values_equal(sv, val))
                    });
                    if all_match {
                        return Err(TesseraError::UniqueViolation {
                            table: table_schema.name.clone(),
                            column: idx.columns.join(", "),
                        });
                    }
                }
            }
        }

        // 2. Clean fallback scan ONLY for legacy UNIQUE columns lacking an index
        let mut unindexed_unique_cols: Vec<&ColumnDef> = Vec::new();
        for col in &table_schema.columns {
            if col.unique
                && !col.primary_key
                && !covered_single_cols.contains(&col.name.to_ascii_lowercase())
            {
                if let Some(v) = row.get(&col.name) {
                    if !v.is_null() {
                        unindexed_unique_cols.push(col);
                    }
                }
            }
        }

        if !unindexed_unique_cols.is_empty() {
            let pk_col_name = Self::primary_key_column(table_schema).map(|c| c.name.as_str());
            let mut existing_rows: Vec<RowMap> = self
                .storage
                .scan_rows(&table_schema.name)?
                .into_iter()
                .map(|(_, r)| r)
                .collect();
            if let Some(batch) = staged_self {
                existing_rows.extend(batch.iter().map(|(_, r)| r.clone()));
            }
            for col in unindexed_unique_cols {
                let val = row.get(&col.name).unwrap();
                for existing in &existing_rows {
                    if let (Some(skip_pk), Some(pk_col)) = (self_pk, pk_col_name) {
                        if let Some(existing_pk_val) = existing.get(pk_col) {
                            if pk_value_to_string(existing_pk_val) == skip_pk {
                                continue;
                            }
                        }
                    }
                    if let Some(existing_val) = existing.get(&col.name) {
                        if !existing_val.is_null() && json_values_equal(existing_val, val) {
                            return Err(TesseraError::UniqueViolation {
                                table: table_schema.name.clone(),
                                column: col.name.clone(),
                            });
                        }
                    }
                }
            }
        }

        Ok(())
    }

    fn check_foreign_keys_indexed(
        &self,
        table_schema: &TableSchema,
        row: &RowMap,
        staged: &HashMap<String, Vec<(String, RowMap)>>,
    ) -> TesseraResult<()> {
        for fk in &table_schema.foreign_keys {
            let Some(val) = row.get(&fk.column) else {
                continue;
            };
            if val.is_null() {
                continue;
            }

            let ref_table = self.get_table(&fk.ref_table)?;
            let ref_pk_col = Self::primary_key_column(&ref_table).map(|c| c.name.as_str());

            let found_in_storage =
                if ref_pk_col.is_some_and(|pk_name| pk_name.eq_ignore_ascii_case(&fk.ref_column)) {
                    // O(log N) direct primary-key point lookup in redb
                    self.storage
                        .get(&ref_table.name, &pk_value_to_string(val))?
                        .is_some()
                } else if let Some(idx) = self
                    .indexes
                    .find_covering_index(&ref_table.name, &[fk.ref_column.as_str()])?
                {
                    // O(log N) secondary index probe
                    self.indexes.exists_value(&ref_table, &idx, &[val])?
                } else {
                    // Clean fallback scan for unindexed non-PK FK targets
                    self.storage
                        .scan_rows(&ref_table.name)?
                        .into_iter()
                        .any(|(_, r)| {
                            r.get(&fk.ref_column)
                                .is_some_and(|rv| !rv.is_null() && json_values_equal(rv, val))
                        })
                };

            let found = found_in_storage
                || staged.get(&ref_table.name).is_some_and(|batch| {
                    batch.iter().any(|(_, r)| {
                        r.get(&fk.ref_column)
                            .is_some_and(|rv| !rv.is_null() && json_values_equal(rv, val))
                    })
                });

            if !found {
                return Err(TesseraError::ForeignKeyViolation {
                    table: table_schema.name.clone(),
                    column: fk.column.clone(),
                    referenced_table: fk.ref_table.clone(),
                    detail: format!(
                        "Referenced value '{}' not found in '{}.{}'",
                        pk_value_to_string(val),
                        fk.ref_table,
                        fk.ref_column
                    ),
                });
            }
        }
        Ok(())
    }

    // ========================================================================
    // Transaction-Scoped Validators (See Uncommitted Writes Inside Active `tx`)
    // ========================================================================

    /// Validates an `INSERT` inside an active `StorageTx`, seeing all uncommitted rows and
    /// secondary B-Tree index updates written earlier in the same ACID transaction.
    pub fn validate_insert_in_tx(
        &self,
        tx: &dyn StorageTx,
        table: &str,
        row: &mut RowMap,
    ) -> TesseraResult<String> {
        let table_schema = self.get_table(table)?;
        reject_unknown_columns(&table_schema, row)?;

        let table_indexes = self.indexes.list_indexes_for_table(&table_schema.name)?;

        for col in &table_schema.columns {
            let is_missing_or_null = matches!(row.get(&col.name), None | Some(JsonValue::Null));
            if is_missing_or_null {
                if let Some(ref def_expr) = col.default_expr {
                    let val = evaluate_default_expr(def_expr, &col.data_type)?;
                    row.insert(col.name.clone(), val);
                } else if col.primary_key {
                    let generated = match col.data_type {
                        DataType::Integer => {
                            let max_id = if let Some(pk_idx) = table_indexes.iter().find(|i| {
                                i.columns.len() == 1 && i.columns[0].eq_ignore_ascii_case(&col.name)
                            }) {
                                self.indexes
                                    .max_integer_value_in_tx(tx, pk_idx)?
                                    .unwrap_or(0)
                            } else {
                                scan_rows_in_tx(tx, &table_schema.name)?
                                    .into_iter()
                                    .filter_map(|(_, r)| r.get(&col.name).and_then(|v| v.as_i64()))
                                    .max()
                                    .unwrap_or(0)
                            };
                            JsonValue::from(max_id + 1)
                        }
                        _ => JsonValue::String(Uuid::now_v7().to_string()),
                    };
                    row.insert(col.name.clone(), generated);
                } else {
                    row.entry(col.name.clone()).or_insert(JsonValue::Null);
                }
            }
        }

        coerce_row_for_schema(&table_schema, row)?;
        check_not_null(&table_schema, row)?;

        let explicit_pk_col = table_schema.columns.iter().find(|c| c.primary_key);
        let pk_str = match explicit_pk_col {
            Some(c) => match row.get(&c.name) {
                Some(v) if !v.is_null() => pk_value_to_string(v),
                _ => Uuid::now_v7().to_string(),
            },
            None => Uuid::now_v7().to_string(),
        };

        if let Some(pk_def) = explicit_pk_col {
            if tx.get(&table_schema.name, &pk_str)?.is_some() {
                return Err(TesseraError::UniqueViolation {
                    table: table_schema.name.clone(),
                    column: pk_def.name.clone(),
                });
            }
        }

        self.check_unique_in_tx(tx, &table_schema, row, None, &table_indexes)?;
        check_constraints(&table_schema, row)?;
        self.check_foreign_keys_in_tx(tx, &table_schema, row)?;
        Ok(pk_str)
    }

    /// Validates an `UPDATE` inside an active `StorageTx`, seeing all uncommitted rows and
    /// secondary B-Tree index updates written earlier in the same ACID transaction.
    pub fn validate_update_in_tx(
        &self,
        tx: &dyn StorageTx,
        table: &str,
        pk: &str,
        new_row: &RowMap,
    ) -> TesseraResult<()> {
        let table_schema = self.get_table(table)?;
        reject_unknown_columns(&table_schema, new_row)?;

        let mut normalized = new_row.clone();
        coerce_row_for_schema(&table_schema, &mut normalized)?;
        check_not_null(&table_schema, &normalized)?;

        if let Some(pk_def) = table_schema.columns.iter().find(|c| c.primary_key) {
            if let Some(pk_val) = normalized.get(&pk_def.name) {
                if !pk_val.is_null() {
                    let new_pk = pk_value_to_string(pk_val);
                    if new_pk != pk && tx.get(&table_schema.name, &new_pk)?.is_some() {
                        return Err(TesseraError::UniqueViolation {
                            table: table_schema.name.clone(),
                            column: pk_def.name.clone(),
                        });
                    }
                }
            }
        }

        let table_indexes = self.indexes.list_indexes_for_table(&table_schema.name)?;
        self.check_unique_in_tx(tx, &table_schema, &normalized, Some(pk), &table_indexes)?;
        check_constraints(&table_schema, &normalized)?;
        self.check_foreign_keys_in_tx(tx, &table_schema, &normalized)?;
        Ok(())
    }

    /// Validates reverse `FOREIGN KEY` integrity for a `DELETE` inside an active `StorageTx`.
    pub fn validate_delete_in_tx(
        &self,
        tx: &dyn StorageTx,
        table: &str,
        pk: &str,
        existing_row: &RowMap,
    ) -> TesseraResult<()> {
        let schema = self.get_schema()?;
        let target_table = schema
            .tables
            .iter()
            .find(|t| t.name.eq_ignore_ascii_case(table))
            .ok_or_else(|| TesseraError::NotFound(format!("Table '{table}' does not exist")))?;

        for child_table in &schema.tables {
            for fk in &child_table.foreign_keys {
                if !fk.ref_table.eq_ignore_ascii_case(&target_table.name) {
                    continue;
                }
                let target_val = existing_row
                    .get(&fk.ref_column)
                    .cloned()
                    .unwrap_or_else(|| JsonValue::String(pk.to_string()));
                if target_val.is_null() {
                    continue;
                }

                let is_referenced = if let Some(idx) = self
                    .indexes
                    .find_covering_index(&child_table.name, &[fk.column.as_str()])?
                {
                    self.indexes
                        .exists_value_in_tx(tx, child_table, &idx, &[&target_val])?
                } else {
                    scan_rows_in_tx(tx, &child_table.name)?
                        .into_iter()
                        .any(|(_, child_row)| {
                            child_row
                                .get(&fk.column)
                                .is_some_and(|v| !v.is_null() && json_values_equal(v, &target_val))
                        })
                };

                if is_referenced {
                    return Err(TesseraError::ForeignKeyViolation {
                        table: child_table.name.clone(),
                        column: fk.column.clone(),
                        referenced_table: target_table.name.clone(),
                        detail: format!(
                            "Cannot delete record '{}' from '{}' while referenced by '{}.{}'",
                            pk, target_table.name, child_table.name, fk.column
                        ),
                    });
                }
            }
        }
        Ok(())
    }

    fn check_unique_in_tx(
        &self,
        tx: &dyn StorageTx,
        table_schema: &TableSchema,
        row: &RowMap,
        self_pk: Option<&str>,
        table_indexes: &[IndexDef],
    ) -> TesseraResult<()> {
        let mut covered_single_cols: HashSet<String> = HashSet::new();
        let null_val = JsonValue::Null;

        for idx in table_indexes.iter().filter(|i| i.unique) {
            if idx.columns.len() == 1 {
                covered_single_cols.insert(idx.columns[0].to_ascii_lowercase());
            }
            let mut vals: Vec<&JsonValue> = Vec::with_capacity(idx.columns.len());
            let mut has_null = false;
            for col in &idx.columns {
                let v = row.get(col).unwrap_or(&null_val);
                if v.is_null() {
                    has_null = true;
                    break;
                }
                vals.push(v);
            }
            if has_null {
                continue;
            }
            if let Some(existing_pk) =
                self.indexes
                    .lookup_unique_pk_in_tx(tx, table_schema, idx, &vals)?
            {
                if self_pk != Some(existing_pk.as_str()) {
                    return Err(TesseraError::UniqueViolation {
                        table: table_schema.name.clone(),
                        column: idx.columns.join(", "),
                    });
                }
            }
        }

        let mut unindexed_unique_cols: Vec<&ColumnDef> = Vec::new();
        for col in &table_schema.columns {
            if col.unique
                && !col.primary_key
                && !covered_single_cols.contains(&col.name.to_ascii_lowercase())
            {
                if let Some(v) = row.get(&col.name) {
                    if !v.is_null() {
                        unindexed_unique_cols.push(col);
                    }
                }
            }
        }

        if !unindexed_unique_cols.is_empty() {
            let existing_rows = scan_rows_in_tx(tx, &table_schema.name)?;
            for col in unindexed_unique_cols {
                let val = row.get(&col.name).unwrap();
                for (existing_pk, existing) in &existing_rows {
                    if self_pk == Some(existing_pk.as_str()) {
                        continue;
                    }
                    if let Some(existing_val) = existing.get(&col.name) {
                        if !existing_val.is_null() && json_values_equal(existing_val, val) {
                            return Err(TesseraError::UniqueViolation {
                                table: table_schema.name.clone(),
                                column: col.name.clone(),
                            });
                        }
                    }
                }
            }
        }

        Ok(())
    }

    fn check_foreign_keys_in_tx(
        &self,
        tx: &dyn StorageTx,
        table_schema: &TableSchema,
        row: &RowMap,
    ) -> TesseraResult<()> {
        for fk in &table_schema.foreign_keys {
            let Some(val) = row.get(&fk.column) else {
                continue;
            };
            if val.is_null() {
                continue;
            }
            let ref_table = self.get_table(&fk.ref_table)?;
            let ref_pk_col = Self::primary_key_column(&ref_table).map(|c| c.name.as_str());

            let found =
                if ref_pk_col.is_some_and(|pk_name| pk_name.eq_ignore_ascii_case(&fk.ref_column)) {
                    tx.get(&ref_table.name, &pk_value_to_string(val))?.is_some()
                } else if let Some(idx) = self
                    .indexes
                    .find_covering_index(&ref_table.name, &[fk.ref_column.as_str()])?
                {
                    self.indexes
                        .exists_value_in_tx(tx, &ref_table, &idx, &[val])?
                } else {
                    scan_rows_in_tx(tx, &ref_table.name)?
                        .into_iter()
                        .any(|(_, r)| {
                            r.get(&fk.ref_column)
                                .is_some_and(|rv| !rv.is_null() && json_values_equal(rv, val))
                        })
                };

            if !found {
                return Err(TesseraError::ForeignKeyViolation {
                    table: table_schema.name.clone(),
                    column: fk.column.clone(),
                    referenced_table: fk.ref_table.clone(),
                    detail: format!(
                        "Referenced value '{}' not found in '{}.{}'",
                        pk_value_to_string(val),
                        fk.ref_table,
                        fk.ref_column
                    ),
                });
            }
        }
        Ok(())
    }
}

fn scan_rows_in_tx(tx: &dyn StorageTx, table: &str) -> TesseraResult<Vec<(String, RowMap)>> {
    let raw = tx.scan_prefix(table, "")?;
    let mut out = Vec::with_capacity(raw.len());
    for (pk, bytes) in raw {
        let row: RowMap = serde_json::from_slice(&bytes)
            .map_err(|e| TesseraError::Storage(format!("Deserialize row '{table}.{pk}': {e}")))?;
        out.push((pk, row));
    }
    Ok(out)
}

fn reject_unknown_columns(table: &TableSchema, row: &RowMap) -> TesseraResult<()> {
    for key in row.keys() {
        if !table
            .columns
            .iter()
            .any(|c| c.name.eq_ignore_ascii_case(key))
        {
            return Err(TesseraError::SchemaViolation {
                table: table.name.clone(),
                constraint: "UNKNOWN_COLUMN".into(),
                detail: format!("Column '{key}' does not exist on table '{}'", table.name),
            });
        }
    }
    Ok(())
}

fn coerce_row_for_schema(table: &TableSchema, row: &mut RowMap) -> TesseraResult<()> {
    for col in &table.columns {
        let Some(val) = row.get(&col.name).cloned() else {
            continue;
        };
        if val.is_null() {
            continue;
        }
        let coerced = coerce_value(&table.name, col, val)?;
        row.insert(col.name.clone(), coerced);
    }
    Ok(())
}

fn coerce_value(table: &str, col: &ColumnDef, val: JsonValue) -> TesseraResult<JsonValue> {
    match col.data_type {
        DataType::Text => match val {
            JsonValue::String(s) => Ok(JsonValue::String(s)),
            JsonValue::Number(n) => Ok(JsonValue::String(n.to_string())),
            JsonValue::Bool(b) => Ok(JsonValue::String(b.to_string())),
            _ => Err(TesseraError::SchemaViolation {
                table: table.into(),
                constraint: "TYPE_MISMATCH".into(),
                detail: format!("Column '{}' expects TEXT", col.name),
            }),
        },
        DataType::Integer => match val {
            JsonValue::Number(n) => {
                if let Some(i) = n.as_i64() {
                    Ok(JsonValue::from(i))
                } else if let Some(u) = n.as_u64().and_then(|u| i64::try_from(u).ok()) {
                    Ok(JsonValue::from(u))
                } else if let Some(f) = n.as_f64() {
                    if f.fract() == 0.0 && f >= i64::MIN as f64 && f <= i64::MAX as f64 {
                        Ok(JsonValue::from(f as i64))
                    } else {
                        Err(TesseraError::SchemaViolation {
                            table: table.into(),
                            constraint: "TYPE_MISMATCH".into(),
                            detail: format!(
                                "Column '{}' expects INTEGER, got float {}",
                                col.name, f
                            ),
                        })
                    }
                } else {
                    Err(TesseraError::SchemaViolation {
                        table: table.into(),
                        constraint: "TYPE_MISMATCH".into(),
                        detail: format!("Column '{}' expects INTEGER", col.name),
                    })
                }
            }
            JsonValue::String(s) => {
                let trimmed = s.trim();
                if trimmed.is_empty() && col.nullable {
                    return Ok(JsonValue::Null);
                }
                trimmed.parse::<i64>().map(JsonValue::from).map_err(|_| {
                    TesseraError::SchemaViolation {
                        table: table.into(),
                        constraint: "TYPE_MISMATCH".into(),
                        detail: format!("Column '{}' expects INTEGER, got '{}'", col.name, s),
                    }
                })
            }
            _ => Err(TesseraError::SchemaViolation {
                table: table.into(),
                constraint: "TYPE_MISMATCH".into(),
                detail: format!("Column '{}' expects INTEGER", col.name),
            }),
        },
        DataType::Real => match val {
            JsonValue::Number(n) => n
                .as_f64()
                .and_then(serde_json::Number::from_f64)
                .map(JsonValue::Number)
                .ok_or_else(|| TesseraError::SchemaViolation {
                    table: table.into(),
                    constraint: "TYPE_MISMATCH".into(),
                    detail: format!("Column '{}' expects finite REAL number", col.name),
                }),
            JsonValue::String(s) => {
                let trimmed = s.trim();
                if trimmed.is_empty() && col.nullable {
                    return Ok(JsonValue::Null);
                }
                let parsed = trimmed
                    .parse::<f64>()
                    .map_err(|_| TesseraError::SchemaViolation {
                        table: table.into(),
                        constraint: "TYPE_MISMATCH".into(),
                        detail: format!("Column '{}' expects REAL, got '{}'", col.name, s),
                    })?;
                serde_json::Number::from_f64(parsed)
                    .map(JsonValue::Number)
                    .ok_or_else(|| TesseraError::SchemaViolation {
                        table: table.into(),
                        constraint: "TYPE_MISMATCH".into(),
                        detail: format!("Column '{}' expects finite REAL number", col.name),
                    })
            }
            _ => Err(TesseraError::SchemaViolation {
                table: table.into(),
                constraint: "TYPE_MISMATCH".into(),
                detail: format!("Column '{}' expects REAL", col.name),
            }),
        },
        DataType::Boolean => match val {
            JsonValue::Bool(b) => Ok(JsonValue::Bool(b)),
            JsonValue::Number(n) => match n.as_i64() {
                Some(0) => Ok(JsonValue::Bool(false)),
                Some(1) => Ok(JsonValue::Bool(true)),
                _ => Err(TesseraError::SchemaViolation {
                    table: table.into(),
                    constraint: "TYPE_MISMATCH".into(),
                    detail: format!("Column '{}' expects BOOLEAN", col.name),
                }),
            },
            JsonValue::String(s) => match s.trim().to_ascii_lowercase().as_str() {
                "" if col.nullable => Ok(JsonValue::Null),
                "true" | "1" | "yes" | "on" => Ok(JsonValue::Bool(true)),
                "false" | "0" | "no" | "off" => Ok(JsonValue::Bool(false)),
                _ => Err(TesseraError::SchemaViolation {
                    table: table.into(),
                    constraint: "TYPE_MISMATCH".into(),
                    detail: format!("Column '{}' expects BOOLEAN, got '{}'", col.name, s),
                }),
            },
            _ => Err(TesseraError::SchemaViolation {
                table: table.into(),
                constraint: "TYPE_MISMATCH".into(),
                detail: format!("Column '{}' expects BOOLEAN", col.name),
            }),
        },
        DataType::Timestamp => match val {
            JsonValue::String(s) => {
                if s.trim().is_empty() && col.nullable {
                    Ok(JsonValue::Null)
                } else {
                    Ok(JsonValue::String(s))
                }
            }
            _ => Err(TesseraError::SchemaViolation {
                table: table.into(),
                constraint: "TYPE_MISMATCH".into(),
                detail: format!("Column '{}' expects TIMESTAMP string", col.name),
            }),
        },
        DataType::Json => Ok(val),
        DataType::Blob => match val {
            JsonValue::String(s) => Ok(JsonValue::String(s)),
            JsonValue::Array(arr) => Ok(JsonValue::Array(arr)),
            _ => Err(TesseraError::SchemaViolation {
                table: table.into(),
                constraint: "TYPE_MISMATCH".into(),
                detail: format!("Column '{}' expects BLOB (string or byte array)", col.name),
            }),
        },
    }
}

fn check_not_null(table: &TableSchema, row: &RowMap) -> TesseraResult<()> {
    for col in &table.columns {
        if !col.nullable {
            match row.get(&col.name) {
                None | Some(JsonValue::Null) => {
                    return Err(TesseraError::NotNullViolation {
                        table: table.name.clone(),
                        column: col.name.clone(),
                    });
                }
                _ => {}
            }
        }
    }
    Ok(())
}

fn check_unique(
    table: &TableSchema,
    row: &RowMap,
    existing_rows: &[RowMap],
    self_pk: Option<&str>,
    unique_indexes: &[IndexDef],
) -> TesseraResult<()> {
    let pk_col_name = SchemaRegistry::primary_key_column(table).map(|c| c.name.as_str());

    for col in &table.columns {
        if !col.unique && !col.primary_key {
            continue;
        }
        let Some(val) = row.get(&col.name) else {
            continue;
        };
        if val.is_null() {
            continue;
        }

        for existing in existing_rows {
            if let (Some(skip_pk), Some(pk_col)) = (self_pk, pk_col_name) {
                if let Some(existing_pk_val) = existing.get(pk_col) {
                    if pk_value_to_string(existing_pk_val) == skip_pk {
                        continue;
                    }
                }
            }
            if let Some(existing_val) = existing.get(&col.name) {
                if !existing_val.is_null() && json_values_equal(existing_val, val) {
                    return Err(TesseraError::UniqueViolation {
                        table: table.name.clone(),
                        column: col.name.clone(),
                    });
                }
            }
        }
    }

    // Also enforce multi-column composite UNIQUE indexes
    for idx in unique_indexes
        .iter()
        .filter(|i| i.unique && i.columns.len() > 1)
    {
        let mut vals: Vec<&JsonValue> = Vec::with_capacity(idx.columns.len());
        let mut has_null = false;
        for col in &idx.columns {
            match row.get(col) {
                Some(v) if !v.is_null() => vals.push(v),
                _ => {
                    has_null = true;
                    break;
                }
            }
        }
        if has_null {
            continue;
        }
        for existing in existing_rows {
            if let (Some(skip_pk), Some(pk_col)) = (self_pk, pk_col_name) {
                if let Some(existing_pk_val) = existing.get(pk_col) {
                    if pk_value_to_string(existing_pk_val) == skip_pk {
                        continue;
                    }
                }
            }
            let all_match = idx.columns.iter().zip(vals.iter()).all(|(col, val)| {
                existing
                    .get(col)
                    .is_some_and(|ev| !ev.is_null() && json_values_equal(ev, val))
            });
            if all_match {
                return Err(TesseraError::UniqueViolation {
                    table: table.name.clone(),
                    column: idx.columns.join(", "),
                });
            }
        }
    }

    Ok(())
}

fn check_constraints(table: &TableSchema, row: &RowMap) -> TesseraResult<()> {
    for chk in &table.check_constraints {
        if !evaluate_check_expr(&chk.expression, row)? {
            return Err(TesseraError::CheckViolation {
                table: table.name.clone(),
                constraint: chk.name.clone(),
                detail: format!("Row failed CHECK ({})", chk.expression),
            });
        }
    }
    Ok(())
}

fn check_foreign_keys(
    table: &TableSchema,
    row: &RowMap,
    load_table_rows: &dyn Fn(&str) -> TesseraResult<Vec<RowMap>>,
) -> TesseraResult<()> {
    for fk in &table.foreign_keys {
        let Some(val) = row.get(&fk.column) else {
            continue;
        };
        if val.is_null() {
            continue;
        }
        let ref_rows = load_table_rows(&fk.ref_table)?;
        let found = ref_rows.iter().any(|r| {
            r.get(&fk.ref_column)
                .is_some_and(|rv| !rv.is_null() && json_values_equal(rv, val))
        });
        if !found {
            return Err(TesseraError::ForeignKeyViolation {
                table: table.name.clone(),
                column: fk.column.clone(),
                referenced_table: fk.ref_table.clone(),
                detail: format!(
                    "Referenced value '{}' not found in '{}.{}'",
                    pk_value_to_string(val),
                    fk.ref_table,
                    fk.ref_column
                ),
            });
        }
    }
    Ok(())
}

pub(crate) fn evaluate_default_expr(
    expr_str: &str,
    data_type: &DataType,
) -> TesseraResult<JsonValue> {
    let trimmed = expr_str.trim();
    let upper = trimmed.to_ascii_uppercase();
    if upper == "CURRENT_TIMESTAMP" || upper == "NOW()" || upper == "CURRENT_DATE" {
        return Ok(JsonValue::String(Utc::now().to_rfc3339()));
    }
    if upper == "NULL" {
        return Ok(JsonValue::Null);
    }

    let dialect = PostgreSqlDialect {};
    if let Ok(mut parser) = Parser::new(&dialect).try_with_sql(trimmed) {
        if let Ok(Expr::Value(val)) = parser.parse_expr() {
            return match val {
                Value::SingleQuotedString(s) | Value::DoubleQuotedString(s) => {
                    Ok(JsonValue::String(s))
                }
                Value::Boolean(b) => Ok(JsonValue::Bool(b)),
                Value::Number(n, _) => match data_type {
                    DataType::Integer => n
                        .parse::<i64>()
                        .map(JsonValue::from)
                        .map_err(|_| TesseraError::InvalidInput(format!("Bad int default '{n}'"))),
                    DataType::Real => n
                        .parse::<f64>()
                        .ok()
                        .and_then(serde_json::Number::from_f64)
                        .map(JsonValue::Number)
                        .ok_or_else(|| {
                            TesseraError::InvalidInput(format!("Bad real default '{n}'"))
                        }),
                    _ => Ok(JsonValue::String(n)),
                },
                Value::Null => Ok(JsonValue::Null),
                _ => Ok(JsonValue::String(trimmed.to_string())),
            };
        }
    }

    Ok(JsonValue::String(trimmed.trim_matches('\'').to_string()))
}

pub(crate) fn map_sql_data_type(sql_ty: &SqlDataType) -> DataType {
    match sql_ty {
        SqlDataType::TinyInt(_)
        | SqlDataType::SmallInt(_)
        | SqlDataType::Int(_)
        | SqlDataType::Integer(_)
        | SqlDataType::BigInt(_)
        | SqlDataType::Int2(_)
        | SqlDataType::Int4(_)
        | SqlDataType::Int8(_)
        | SqlDataType::UnsignedInt(_)
        | SqlDataType::UnsignedInteger(_)
        | SqlDataType::UnsignedBigInt(_) => DataType::Integer,

        SqlDataType::Float(_)
        | SqlDataType::Float4
        | SqlDataType::Float8
        | SqlDataType::Float64
        | SqlDataType::Double
        | SqlDataType::DoublePrecision
        | SqlDataType::Real
        | SqlDataType::Decimal(_)
        | SqlDataType::Numeric(_) => DataType::Real,

        SqlDataType::Boolean | SqlDataType::Bool => DataType::Boolean,

        SqlDataType::Timestamp(_, _)
        | SqlDataType::Datetime(_)
        | SqlDataType::Date
        | SqlDataType::Time(_, _) => DataType::Timestamp,

        SqlDataType::JSON | SqlDataType::JSONB => DataType::Json,

        SqlDataType::Blob(_)
        | SqlDataType::Bytea
        | SqlDataType::Binary(_)
        | SqlDataType::Varbinary(_) => DataType::Blob,

        SqlDataType::Custom(name, _) => {
            let lower = name.to_string().to_ascii_lowercase();
            match lower.as_str() {
                "serial" | "bigserial" | "int" | "integer" | "bigint" => DataType::Integer,
                "real" | "float" | "double" | "numeric" | "decimal" => DataType::Real,
                "bool" | "boolean" => DataType::Boolean,
                "timestamp" | "timestamptz" | "datetime" => DataType::Timestamp,
                "json" | "jsonb" => DataType::Json,
                "blob" | "bytea" => DataType::Blob,
                _ => DataType::Text,
            }
        }

        _ => DataType::Text,
    }
}

/// Converts a JSON primary-key value into a deterministic string key for `redb`.
pub fn pk_value_to_string(val: &JsonValue) -> String {
    match val {
        JsonValue::String(s) => s.clone(),
        JsonValue::Number(n) => n.to_string(),
        JsonValue::Bool(b) => b.to_string(),
        other => other.to_string(),
    }
}

/// Compares two JSON values with numeric-aware equality (`1 == 1.0`).
pub fn json_values_equal(a: &JsonValue, b: &JsonValue) -> bool {
    if a == b {
        return true;
    }
    match (a, b) {
        (JsonValue::Number(na), JsonValue::Number(nb)) => {
            if let (Some(ia), Some(ib)) = (na.as_i64(), nb.as_i64()) {
                return ia == ib;
            }
            if let (Some(fa), Some(fb)) = (na.as_f64(), nb.as_f64()) {
                return (fa - fb).abs() < f64::EPSILON;
            }
            false
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tempfile::tempdir;

    #[test]
    fn ddl_parsing_constraints_and_reverse_fk_delete() {
        let dir = tempdir().unwrap();
        let storage = Arc::new(RedbProvider::open(dir.path().join("schema.tsr")).unwrap());
        let reg = SchemaRegistry::new(storage);

        let ddl = r#"
            CREATE TABLE vendors (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL UNIQUE,
                region TEXT DEFAULT 'accra'
            );
            CREATE TABLE invoices (
                id TEXT PRIMARY KEY,
                vendor_id TEXT NOT NULL REFERENCES vendors(id),
                owner_id TEXT NOT NULL,
                amount REAL NOT NULL CHECK (amount > 0),
                status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'paid', 'overdue'))
            );
        "#;

        let schema = reg.apply_ddl(ddl).unwrap();
        assert_eq!(schema.tables.len(), 2);
        assert_eq!(schema.schema_version, 1);

        let mut vendors_rows: Vec<RowMap> = Vec::new();
        let mut invoices_rows: Vec<RowMap> = Vec::new();

        // Insert vendor
        let mut v1 = RowMap::new();
        v1.insert("id".into(), json!("v-1"));
        v1.insert("name".into(), json!("Acme Corp"));
        let pk = reg
            .validate_insert("vendors", &mut v1, &|t| {
                Ok(if t == "vendors" {
                    vendors_rows.clone()
                } else {
                    invoices_rows.clone()
                })
            })
            .unwrap();
        assert_eq!(pk, "v-1");
        assert_eq!(v1.get("region"), Some(&json!("accra")));
        vendors_rows.push(v1.clone());

        // Reject duplicate vendor name (UNIQUE)
        let mut v_dup = RowMap::new();
        v_dup.insert("id".into(), json!("v-2"));
        v_dup.insert("name".into(), json!("Acme Corp"));
        let err = reg
            .validate_insert("vendors", &mut v_dup, &|_| Ok(vendors_rows.clone()))
            .unwrap_err();
        assert_eq!(err.error_code(), "ERR_UNIQUE_VIOLATION");

        // Reject negative invoice amount (CHECK)
        let mut bad_inv = RowMap::new();
        bad_inv.insert("vendor_id".into(), json!("v-1"));
        bad_inv.insert("owner_id".into(), json!("u-1"));
        bad_inv.insert("amount".into(), json!(-50.0));
        let err = reg
            .validate_insert("invoices", &mut bad_inv, &|t| {
                Ok(if t == "vendors" {
                    vendors_rows.clone()
                } else {
                    invoices_rows.clone()
                })
            })
            .unwrap_err();
        assert_eq!(err.error_code(), "ERR_CHECK_VIOLATION");

        // Reject bad FK
        let mut bad_fk = RowMap::new();
        bad_fk.insert("vendor_id".into(), json!("v-missing"));
        bad_fk.insert("owner_id".into(), json!("u-1"));
        bad_fk.insert("amount".into(), json!(100.0));
        let err = reg
            .validate_insert("invoices", &mut bad_fk, &|t| {
                Ok(if t == "vendors" {
                    vendors_rows.clone()
                } else {
                    invoices_rows.clone()
                })
            })
            .unwrap_err();
        assert_eq!(err.error_code(), "ERR_FK_VIOLATION");

        // Valid invoice insert
        let mut good_inv = RowMap::new();
        good_inv.insert("id".into(), json!("inv-1"));
        good_inv.insert("vendor_id".into(), json!("v-1"));
        good_inv.insert("owner_id".into(), json!("u-1"));
        good_inv.insert("amount".into(), json!(1200.5));
        reg.validate_insert("invoices", &mut good_inv, &|t| {
            Ok(if t == "vendors" {
                vendors_rows.clone()
            } else {
                invoices_rows.clone()
            })
        })
        .unwrap();
        assert_eq!(good_inv.get("status"), Some(&json!("pending")));
        invoices_rows.push(good_inv);

        // Reverse FK check blocks deleting vendor v-1
        let err = reg
            .validate_delete("vendors", "v-1", &v1, &|t| {
                Ok(if t == "vendors" {
                    vendors_rows.clone()
                } else {
                    invoices_rows.clone()
                })
            })
            .unwrap_err();
        assert_eq!(err.error_code(), "ERR_FK_VIOLATION");

        // Lock schema rejects further DDL
        let locked = reg.lock_schema().unwrap();
        assert!(locked.locked);
        assert!(reg
            .apply_ddl("CREATE TABLE extra (id TEXT PRIMARY KEY);")
            .is_err());

        // System table DDL is always rejected
        reg.unlock_schema().unwrap();
        assert!(reg
            .apply_ddl("CREATE TABLE _ai_hack (id TEXT PRIMARY KEY);")
            .is_err());
    }

    #[test]
    fn add_column_respects_lock_and_not_null_rules() {
        let dir = tempdir().unwrap();
        let store = Arc::new(RedbProvider::open(dir.path().join("add_col.tsr")).unwrap());
        let reg = SchemaRegistry::new(store.clone());

        reg.apply_ddl("CREATE TABLE items (id TEXT PRIMARY KEY, name TEXT NOT NULL);")
            .unwrap();

        // Seed one row so non-empty NOT NULL guard is exercised
        let mut row = RowMap::new();
        row.insert("id".into(), json!("item-1"));
        row.insert("name".into(), json!("Widget"));
        store.put_json("items", "item-1", &row).unwrap();

        // 1. Adding a nullable column works when unlocked and updates DDL + version
        let before_v = reg.get_schema().unwrap().schema_version;
        let updated = reg
            .add_column(
                "items",
                ColumnDef {
                    name: "notes".into(),
                    data_type: DataType::Text,
                    nullable: true,
                    primary_key: false,
                    unique: false,
                    default_expr: None,
                },
            )
            .unwrap();
        assert_eq!(updated.schema_version, before_v + 1);
        let tbl = updated.tables.iter().find(|t| t.name == "items").unwrap();
        assert!(tbl.columns.iter().any(|c| c.name == "notes" && c.nullable));
        assert!(tbl.ddl.contains("notes TEXT"));

        // 2. Duplicate column name is rejected
        let dup = reg.add_column(
            "items",
            ColumnDef {
                name: "notes".into(),
                data_type: DataType::Text,
                nullable: true,
                primary_key: false,
                unique: false,
                default_expr: None,
            },
        );
        assert!(dup.is_err());

        // 3. NOT NULL without default on non-empty table is rejected
        let bad_nn = reg.add_column(
            "items",
            ColumnDef {
                name: "sku".into(),
                data_type: DataType::Text,
                nullable: false,
                primary_key: false,
                unique: false,
                default_expr: None,
            },
        );
        assert!(bad_nn.is_err());

        // 4. NOT NULL WITH default succeeds on non-empty table
        let ok_nn = reg
            .add_column(
                "items",
                ColumnDef {
                    name: "category".into(),
                    data_type: DataType::Text,
                    nullable: false,
                    primary_key: false,
                    unique: false,
                    default_expr: Some("general".into()),
                },
            )
            .unwrap();
        let tbl2 = ok_nn.tables.iter().find(|t| t.name == "items").unwrap();
        let cat = tbl2.columns.iter().find(|c| c.name == "category").unwrap();
        assert!(!cat.nullable);
        assert_eq!(cat.default_expr.as_deref(), Some("'general'"));

        // 5. Locked schema rejects add_column
        reg.lock_schema().unwrap();
        let locked_err = reg
            .add_column(
                "items",
                ColumnDef {
                    name: "extra".into(),
                    data_type: DataType::Integer,
                    nullable: true,
                    primary_key: false,
                    unique: false,
                    default_expr: None,
                },
            )
            .unwrap_err();
        assert_eq!(locked_err.error_code(), "ERR_SCHEMA_VIOLATION");
    }

    #[test]
    fn pkless_table_allows_duplicate_first_column() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("pkless.tsr");
        let storage = Arc::new(RedbProvider::open(&db_path).unwrap());
        let reg = SchemaRegistry::new(Arc::clone(&storage));
        reg.apply_ddl("CREATE TABLE audit_log (facility_id INTEGER NOT NULL, note TEXT)")
            .unwrap();

        let mut staged: HashMap<String, Vec<(String, RowMap)>> = HashMap::new();
        let mut pk_set = std::collections::HashSet::new();

        let mut r1 = RowMap::new();
        r1.insert("facility_id".into(), JsonValue::from(42));
        r1.insert("note".into(), JsonValue::from("first"));
        let pk1 = reg
            .validate_insert_staged_with_pk_set("audit_log", &mut r1, &staged, Some(&pk_set))
            .unwrap();
        pk_set.insert(pk1.clone());
        staged
            .entry("audit_log".into())
            .or_default()
            .push((pk1, r1));

        let mut r2 = RowMap::new();
        r2.insert("facility_id".into(), JsonValue::from(42));
        r2.insert("note".into(), JsonValue::from("second"));
        let pk2 = reg
            .validate_insert_staged_with_pk_set("audit_log", &mut r2, &staged, Some(&pk_set))
            .unwrap();
        assert_ne!(pk2, "42");
    }
}
