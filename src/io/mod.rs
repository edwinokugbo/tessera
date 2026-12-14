//! Plane A Deterministic ACID Table & Full-DB Import/Export (CSV, JSON, NDJSON, Parquet, SQL).
//! Owned by Agent 1 (Plane A Core). Zero imports from `ai/`, `skills/`, or `mcp/`.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::sync::Arc;

use datafusion::parquet::arrow::ArrowWriter;
use datafusion::parquet::file::properties::WriterProperties;
use datafusion::sql::sqlparser::ast::{Expr, Insert, SetExpr, Statement, UnaryOperator, Value};
use datafusion::sql::sqlparser::dialect::{MySqlDialect, PostgreSqlDialect};
use datafusion::sql::sqlparser::parser::Parser;

use crate::contracts::{
    generate_trace_id, is_system_table, AuditActionType, AuditEvent, ExportFormat, ImportFormat,
    ImportReport, ImportRowError, ReadOnlyQueryExecutor, RowMap, SessionClaims, StorageProvider,
    TableSchema, TesseraError, TesseraResult,
};
use crate::query::{normalize_sql_dialect, query_result_to_record_batch, PlaneAEngine};
use serde_json::{json, Value as JsonValue};

/// Deterministic Plane A Import & Export engine (zero AI involvement).
pub struct IoEngine {
    engine: Arc<PlaneAEngine>,
}

impl IoEngine {
    pub fn new(engine: Arc<PlaneAEngine>) -> Self {
        Self { engine }
    }

    /// Parses `Csv`, `Json` (array), or `Ndjson` input and validates EVERY row against
    /// `SchemaRegistry` (including cross-row uniqueness and foreign keys).
    ///
    /// - When `dry_run == true` or any row fails validation, commits ZERO rows and returns
    ///   exact 1-based `ImportRowError`s.
    /// - When `dry_run == false` and all rows are valid, commits ALL rows in a single ACID
    ///   `redb` transaction, invalidates the `QueryEngine` cache, and writes an audit record.
    pub fn import_table(
        &self,
        table: &str,
        format: ImportFormat,
        data: &[u8],
        dry_run: bool,
    ) -> TesseraResult<ImportReport> {
        let table_schema = self.engine.schema.get_table(table)?;
        let table_name = table_schema.name.clone();

        let parsed_rows = match format {
            ImportFormat::Csv => parse_csv_rows(data)?,
            ImportFormat::Json => parse_json_array_rows(data)?,
            ImportFormat::Ndjson => parse_ndjson_rows(data)?,
        };
        let fmt_label = match format {
            ImportFormat::Csv => "csv",
            ImportFormat::Json => "json",
            ImportFormat::Ndjson => "ndjson",
        };
        self.import_parsed_rows(&table_name, parsed_rows, fmt_label, dry_run)
    }

    /// Imports rows from the first worksheet of an Excel (`.xlsx` / `.xls` / `.ods`) workbook
    /// into `table` inside a single ACID transaction with full schema validation and `--dry-run` support.
    pub fn import_table_xlsx(
        &self,
        table: &str,
        data: &[u8],
        dry_run: bool,
    ) -> TesseraResult<ImportReport> {
        let parsed_rows = parse_xlsx_rows(data)?;
        self.import_parsed_rows(table, parsed_rows, "xlsx", dry_run)
    }

    fn import_parsed_rows(
        &self,
        table: &str,
        parsed_rows: Vec<RowMap>,
        format_label: &str,
        dry_run: bool,
    ) -> TesseraResult<ImportReport> {
        let table_schema = self.engine.schema.get_table(table)?;
        let table_name = table_schema.name.clone();

        let rows_processed = parsed_rows.len();
        let mut errors: Vec<ImportRowError> = Vec::new();
        let mut staged_map: HashMap<String, Vec<(String, RowMap)>> = HashMap::new();
        let mut staged_pks: HashSet<String> = HashSet::with_capacity(rows_processed);
        staged_map.insert(table_name.clone(), Vec::with_capacity(rows_processed));

        for (idx, mut row) in parsed_rows.into_iter().enumerate() {
            let row_number = idx + 1;

            match self.engine.schema.validate_insert_staged_with_pk_set(
                &table_name,
                &mut row,
                &staged_map,
                Some(&staged_pks),
            ) {
                Ok(pk) => {
                    staged_pks.insert(pk.clone());
                    staged_map
                        .entry(table_name.clone())
                        .or_default()
                        .push((pk, row));
                }
                Err(err) => errors.push(ImportRowError {
                    row_number,
                    error_code: err.error_code().to_string(),
                    message: err.to_string(),
                }),
            }
        }

        let staged = staged_map.remove(&table_name).unwrap_or_default();

        if dry_run || !errors.is_empty() {
            return Ok(ImportReport {
                table: table_name,
                dry_run,
                rows_processed,
                rows_committed: 0,
                errors,
            });
        }

        // Single ACID transaction for all validated rows + secondary B-Tree indexes
        let mut tx = self.engine.storage.begin_tx()?;
        for (pk, row) in &staged {
            let bytes = serde_json::to_vec(row)
                .map_err(|e| TesseraError::Storage(format!("Failed to serialize row: {e}")))?;
            tx.put(&table_name, pk, &bytes)?;
            self.engine
                .indexes
                .index_row_in_tx(tx.as_mut(), &table_schema, pk, row)?;
        }
        self.engine.storage.commit_tx(tx)?;

        self.engine.query.invalidate_table(&table_name);
        let changes: Vec<crate::query::PendingChange> = staged
            .iter()
            .map(|(pk, row)| crate::query::PendingChange::insert(&table_name, pk, row.clone()))
            .collect();
        self.engine.publish_changes(changes);

        let audit = AuditEvent::new(
            generate_trace_id(),
            None,
            AuditActionType::ImportExport,
            json!({
                "direction": "import",
                "table": table_name,
                "format": format_label,
                "rows_committed": staged.len(),
            }),
        );
        let _ = self.engine.storage.write_audit(&audit);

        Ok(ImportReport {
            table: table_name,
            dry_run: false,
            rows_processed,
            rows_committed: staged.len(),
            errors: Vec::new(),
        })
    }

    /// Deterministically imports a `.sql` script containing `CREATE TABLE` and/or `INSERT INTO`
    /// statements (supporting PostgreSQL, Tessera portable dumps, and MySQL backtick dumps).
    ///
    /// - Rejects `_ai_*` system tables and destructive `DROP`/`DELETE`/`TRUNCATE` statements.
    /// - Validates all `INSERT` rows atomically against fixed schema constraints (`FK`, `CHECK`,
    ///   `UNIQUE`, `NOT NULL`) before committing in a single ACID `redb` transaction.
    /// - When `dry_run == true`, validates statements and rows without mutating the database.
    pub fn import_sql(&self, raw_sql: &str, dry_run: bool) -> TesseraResult<ImportReport> {
        let normalized = normalize_sql_dialect(raw_sql);
        let cleaned = strip_mysql_conditional_comments(&normalized);
        if cleaned.trim().is_empty() {
            return Err(TesseraError::InvalidInput(
                "SQL import input is empty".into(),
            ));
        }

        let statements = Parser::parse_sql(&PostgreSqlDialect {}, &cleaned).or_else(|pg_err| {
            Parser::parse_sql(&MySqlDialect {}, raw_sql).map_err(|_| {
                TesseraError::InvalidInput(format!("Failed to parse SQL file: {pg_err}"))
            })
        })?;

        if statements.is_empty() {
            return Err(TesseraError::InvalidInput(
                "No SQL statements found in file".into(),
            ));
        }

        let mut create_ddls: Vec<String> = Vec::new();
        let mut insert_stmts: Vec<Insert> = Vec::new();

        for stmt in statements {
            match stmt {
                Statement::CreateTable(ct) => {
                    let tbl_name = ct
                        .name
                        .0
                        .last()
                        .map(|i| i.value.clone())
                        .unwrap_or_default();
                    if is_system_table(&tbl_name) {
                        return Err(TesseraError::Forbidden(format!(
                            "Cannot import reserved system table '{tbl_name}'"
                        )));
                    }
                    let mut clean_ct = ct;
                    clean_ct.engine = None;
                    clean_ct.default_charset = None;
                    clean_ct.collation = None;
                    create_ddls.push(format!("{clean_ct};"));
                }
                Statement::CreateIndex(ci) => {
                    let tbl_name = ci
                        .table_name
                        .0
                        .last()
                        .map(|i| i.value.clone())
                        .unwrap_or_default();
                    if is_system_table(&tbl_name) {
                        return Err(TesseraError::Forbidden(format!(
                            "Cannot import index on reserved system table '{tbl_name}'"
                        )));
                    }
                    create_ddls.push(format!("{};", Statement::CreateIndex(ci)));
                }
                Statement::Insert(ins) => {
                    let tbl_name = ins
                        .table_name
                        .0
                        .last()
                        .map(|i| i.value.clone())
                        .unwrap_or_default();
                    if is_system_table(&tbl_name) {
                        return Err(TesseraError::Forbidden(format!(
                            "Cannot import rows into reserved system table '{tbl_name}'"
                        )));
                    }
                    insert_stmts.push(ins);
                }
                Statement::StartTransaction { .. }
                | Statement::Commit { .. }
                | Statement::SetVariable { .. }
                | Statement::Use(_)
                | Statement::Comment { .. } => {}
                other => {
                    return Err(TesseraError::Forbidden(format!(
                        "SQL import permits CREATE TABLE and INSERT INTO only (blocked: '{}')",
                        other.to_string().chars().take(60).collect::<String>()
                    )));
                }
            }
        }

        let tables_created = create_ddls.len();
        if !create_ddls.is_empty() {
            if self.engine.schema.get_schema()?.locked {
                return Err(TesseraError::SchemaViolation {
                    table: "_ai_meta".into(),
                    constraint: "SCHEMA_LOCKED".into(),
                    detail: "Schema is locked; unlock the schema in Admin Manager before importing CREATE TABLE statements.".into(),
                });
            }
            if !dry_run {
                let combined_ddl = create_ddls.join("\n");
                self.engine.schema.apply_ddl(&combined_ddl)?;
            }
        }

        let mut rows_processed = 0usize;
        let mut errors: Vec<ImportRowError> = Vec::new();
        let mut staged: HashMap<String, Vec<(String, RowMap)>> = HashMap::new();

        for insert in insert_stmts {
            let table_name = insert
                .table_name
                .0
                .last()
                .map(|i| i.value.clone())
                .ok_or_else(|| TesseraError::InvalidInput("Missing table name in INSERT".into()))?;

            let table_schema = match self.engine.schema.get_table(&table_name) {
                Ok(ts) => ts,
                Err(_) if dry_run && !create_ddls.is_empty() => {
                    if let Some(source) = insert.source {
                        if let SetExpr::Values(values) = *source.body {
                            rows_processed += values.rows.len();
                        }
                    }
                    continue;
                }
                Err(err) => {
                    rows_processed += 1;
                    errors.push(ImportRowError {
                        row_number: rows_processed,
                        error_code: err.error_code().to_string(),
                        message: err.to_string(),
                    });
                    continue;
                }
            };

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
                rows_processed += 1;
                errors.push(ImportRowError {
                    row_number: rows_processed,
                    error_code: "ERR_INVALID_INPUT".into(),
                    message: format!(
                        "Only INSERT ... VALUES (...) is supported for '{table_name}'"
                    ),
                });
                continue;
            };

            for value_row in values.rows {
                rows_processed += 1;
                if value_row.len() != col_names.len() {
                    errors.push(ImportRowError {
                        row_number: rows_processed,
                        error_code: "ERR_INVALID_INPUT".into(),
                        message: format!(
                            "Column/value count mismatch in INSERT INTO '{}' ({} cols vs {} values)",
                            table_schema.name,
                            col_names.len(),
                            value_row.len()
                        ),
                    });
                    continue;
                }
                let mut row = RowMap::new();
                let mut expr_err = None;
                for (col_name, expr) in col_names.iter().zip(value_row.iter()) {
                    match sql_literal_to_json(expr) {
                        Ok(v) => {
                            row.insert(col_name.clone(), v);
                        }
                        Err(e) => {
                            expr_err = Some(e);
                            break;
                        }
                    }
                }
                if let Some(err) = expr_err {
                    errors.push(ImportRowError {
                        row_number: rows_processed,
                        error_code: err.error_code().to_string(),
                        message: err.to_string(),
                    });
                    continue;
                }

                match self.engine.schema.validate_insert_staged(
                    &table_schema.name,
                    &mut row,
                    &staged,
                ) {
                    Ok(pk) => {
                        staged
                            .entry(table_schema.name.clone())
                            .or_default()
                            .push((pk, row));
                    }
                    Err(err) => {
                        errors.push(ImportRowError {
                            row_number: rows_processed,
                            error_code: err.error_code().to_string(),
                            message: err.to_string(),
                        });
                    }
                }
            }
        }

        let summary_label = if tables_created > 0 {
            format!("SQL Import ({tables_created} table(s))")
        } else {
            "SQL Import".to_string()
        };

        if dry_run || !errors.is_empty() {
            return Ok(ImportReport {
                table: summary_label,
                dry_run,
                rows_processed,
                rows_committed: 0,
                errors,
            });
        }

        let mut committed = 0usize;
        let mut mutated_tables: Vec<String> = Vec::new();
        let mut pending_changes: Vec<crate::query::PendingChange> = Vec::new();
        if !staged.is_empty() {
            let mut tx = self.engine.storage.begin_tx()?;
            for (tbl, entries) in staged {
                let tbl_schema = self.engine.schema.get_table(&tbl)?;
                for (pk, row) in entries {
                    let bytes = serde_json::to_vec(&row).map_err(|e| {
                        TesseraError::Storage(format!("Failed to serialize SQL import row: {e}"))
                    })?;
                    tx.put(&tbl, &pk, &bytes)?;
                    self.engine
                        .indexes
                        .index_row_in_tx(tx.as_mut(), &tbl_schema, &pk, &row)?;
                    pending_changes.push(crate::query::PendingChange::insert(&tbl, pk, row));
                    committed += 1;
                }
                mutated_tables.push(tbl);
            }
            self.engine.storage.commit_tx(tx)?;
        }

        if tables_created > 0 {
            self.engine.query.invalidate_cache();
        } else {
            for tbl in &mutated_tables {
                self.engine.query.invalidate_table(tbl);
            }
        }
        self.engine.publish_changes(pending_changes);

        let audit = AuditEvent::new(
            generate_trace_id(),
            None,
            AuditActionType::ImportExport,
            json!({
                "direction": "import",
                "format": "Sql",
                "tables_created": tables_created,
                "rows_processed": rows_processed,
                "rows_committed": committed,
            }),
        );
        let _ = self.engine.storage.write_audit(&audit);

        Ok(ImportReport {
            table: summary_label,
            dry_run: false,
            rows_processed,
            rows_committed: committed,
            errors: Vec::new(),
        })
    }

    /// Streams a large `.sql` dump file (MySQL/MariaDB, PostgreSQL/Supabase, or Tessera portable SQL)
    /// statement-by-statement with constant memory, applying `CREATE TABLE` DDLs in dependency order
    /// and committing `INSERT INTO` rows in chunked 5,000-row ACID `redb` transactions.
    pub fn import_sql_file(&self, path: &Path, dry_run: bool) -> TesseraResult<ImportReport> {
        const CHUNK_ROWS: usize = 10_000;

        let file = std::fs::File::open(path).map_err(|e| {
            TesseraError::ImportExport(format!("Failed to open SQL file '{}': {e}", path.display()))
        })?;
        let mut reader = BufReader::with_capacity(64 * 1024, file);
        let mut scanner = SqlStreamScanner::new(&mut reader);

        let mut pending_ddls: Vec<String> = Vec::new();
        let mut tables_created = 0usize;
        let mut rows_processed = 0usize;
        let mut rows_committed = 0usize;
        let mut errors: Vec<ImportRowError> = Vec::new();
        let mut staged: HashMap<String, Vec<(String, RowMap)>> = HashMap::new();
        let mut staged_pks: HashMap<String, HashSet<String>> = HashMap::new();
        let mut staged_count = 0usize;
        let mut mutated_tables: HashSet<String> = HashSet::new();
        let mut table_cache: HashMap<String, TableSchema> = HashMap::new();
        let mut skipped_unknown_tables: HashSet<String> = HashSet::new();

        let started = std::time::Instant::now();
        let mut last_log_rows = 0usize;

        while let Some(raw_stmt) = scanner.next_statement()? {
            let trimmed = raw_stmt.trim();
            if trimmed.is_empty() {
                continue;
            }
            let upper_prefix: String = trimmed
                .chars()
                .take(32)
                .collect::<String>()
                .to_ascii_uppercase();

            // Skip benign dump session/lock/comment boilerplate
            if upper_prefix.starts_with("SET ")
                || upper_prefix.starts_with("USE ")
                || upper_prefix.starts_with("LOCK TABLES")
                || upper_prefix.starts_with("UNLOCK TABLES")
                || upper_prefix.starts_with("START TRANSACTION")
                || upper_prefix.starts_with("BEGIN")
                || upper_prefix.starts_with("COMMIT")
                || upper_prefix.starts_with("DROP TABLE")
                || upper_prefix.starts_with("CREATE DATABASE")
                || upper_prefix.starts_with("CREATE SCHEMA")
                || upper_prefix.starts_with("ALTER DATABASE")
                || upper_prefix.starts_with("ALTER TABLE")
            {
                continue;
            }

            if upper_prefix.starts_with("CREATE TABLE")
                || upper_prefix.starts_with("CREATE UNIQUE INDEX")
                || upper_prefix.starts_with("CREATE INDEX")
            {
                if self.engine.schema.get_schema()?.locked {
                    return Err(TesseraError::SchemaViolation {
                        table: "_ai_meta".into(),
                        constraint: "SCHEMA_LOCKED".into(),
                        detail: "Schema is locked; unlock the schema in Admin Manager before importing CREATE TABLE statements.".into(),
                    });
                }
                if let Some(cleaned_ddl) = clean_foreign_ddl_statement(trimmed)? {
                    pending_ddls.push(cleaned_ddl);
                    tables_created += 1;
                }
                continue;
            }

            if upper_prefix.starts_with("INSERT ") {
                if !pending_ddls.is_empty() && !dry_run {
                    apply_ddls_dependency_ordered(&self.engine, &pending_ddls)?;
                    pending_ddls.clear();
                }

                if let Some((table_name, explicit_cols, values_slice)) =
                    split_fast_insert_values(trimmed)
                {
                    if is_system_table(&table_name) {
                        return Err(TesseraError::Forbidden(format!(
                            "Cannot import rows into reserved system table '{table_name}'"
                        )));
                    }

                    let table_schema = if let Some(ts) = table_cache.get(&table_name) {
                        ts.clone()
                    } else {
                        match self.engine.schema.get_table(&table_name) {
                            Ok(ts) => {
                                table_cache.insert(table_name.clone(), ts.clone());
                                ts
                            }
                            Err(_) if dry_run && tables_created > 0 => {
                                rows_processed += count_top_level_tuples(values_slice);
                                continue;
                            }
                            Err(err) => {
                                if skipped_unknown_tables.insert(table_name.clone())
                                    && errors.len() < 100
                                {
                                    errors.push(ImportRowError {
                                        row_number: rows_processed + 1,
                                        error_code: err.error_code().to_string(),
                                        message: err.to_string(),
                                    });
                                }
                                continue;
                            }
                        }
                    };

                    let col_names: Vec<String> = if explicit_cols.is_empty() {
                        table_schema
                            .columns
                            .iter()
                            .map(|c| c.name.clone())
                            .collect()
                    } else {
                        explicit_cols
                    };

                    let mut tuple_cursor = values_slice.as_bytes();
                    while let Some((vals, rest)) = next_fast_sql_tuple(tuple_cursor)? {
                        tuple_cursor = rest;
                        rows_processed += 1;
                        if vals.len() != col_names.len() {
                            if errors.len() < 100 {
                                errors.push(ImportRowError {
                                    row_number: rows_processed,
                                    error_code: "ERR_INVALID_INPUT".into(),
                                    message: format!(
                                        "Column/value count mismatch in '{}' ({} cols vs {} values)",
                                        table_schema.name,
                                        col_names.len(),
                                        vals.len()
                                    ),
                                });
                            }
                            continue;
                        }
                        let mut row = RowMap::new();
                        for (col_name, v) in col_names.iter().zip(vals) {
                            row.insert(col_name.clone(), v);
                        }
                        match self.engine.schema.validate_insert_staged_with_pk_set(
                            &table_schema.name,
                            &mut row,
                            &staged,
                            staged_pks.get(&table_schema.name),
                        ) {
                            Ok(pk) => {
                                staged_pks
                                    .entry(table_schema.name.clone())
                                    .or_default()
                                    .insert(pk.clone());
                                staged
                                    .entry(table_schema.name.clone())
                                    .or_default()
                                    .push((pk, row));
                                staged_count += 1;
                            }
                            Err(err) => {
                                if errors.len() < 100 {
                                    errors.push(ImportRowError {
                                        row_number: rows_processed,
                                        error_code: err.error_code().to_string(),
                                        message: err.to_string(),
                                    });
                                }
                            }
                        }
                        if !dry_run && staged_count >= CHUNK_ROWS {
                            let flushed = self.flush_sql_chunk(
                                &mut staged,
                                &table_cache,
                                &mut mutated_tables,
                            )?;
                            staged_pks.clear();
                            rows_committed += flushed;
                            staged_count = 0;
                            if rows_committed - last_log_rows >= 25_000 {
                                let secs = started.elapsed().as_secs_f64().max(0.001);
                                eprintln!(
                                    "[tessera import] committed {} rows ({:.0} rows/s, {:.1}s)...",
                                    rows_committed,
                                    (rows_committed as f64) / secs,
                                    secs
                                );
                                last_log_rows = rows_committed;
                            }
                        }
                    }
                    continue;
                }

                let parsed = Parser::parse_sql(&MySqlDialect {}, trimmed)
                    .or_else(|_| Parser::parse_sql(&PostgreSqlDialect {}, trimmed));
                let stmts = match parsed {
                    Ok(s) => s,
                    Err(e) => {
                        rows_processed += 1;
                        if errors.len() < 100 {
                            errors.push(ImportRowError {
                                row_number: rows_processed,
                                error_code: "ERR_SQL_PARSE".into(),
                                message: format!("INSERT parse error: {e}"),
                            });
                        }
                        continue;
                    }
                };

                for stmt in stmts {
                    let Statement::Insert(insert) = stmt else {
                        continue;
                    };
                    let table_name = insert
                        .table_name
                        .0
                        .last()
                        .map(|i| i.value.clone())
                        .unwrap_or_default();
                    if is_system_table(&table_name) {
                        return Err(TesseraError::Forbidden(format!(
                            "Cannot import rows into reserved system table '{table_name}'"
                        )));
                    }

                    let table_schema = if let Some(ts) = table_cache.get(&table_name) {
                        ts.clone()
                    } else {
                        match self.engine.schema.get_table(&table_name) {
                            Ok(ts) => {
                                table_cache.insert(table_name.clone(), ts.clone());
                                ts
                            }
                            Err(_) if dry_run && tables_created > 0 => {
                                if let Some(source) = insert.source {
                                    if let SetExpr::Values(values) = *source.body {
                                        rows_processed += values.rows.len();
                                    }
                                }
                                continue;
                            }
                            Err(err) => {
                                if skipped_unknown_tables.insert(table_name.clone())
                                    && errors.len() < 100
                                {
                                    errors.push(ImportRowError {
                                        row_number: rows_processed + 1,
                                        error_code: err.error_code().to_string(),
                                        message: err.to_string(),
                                    });
                                }
                                continue;
                            }
                        }
                    };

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
                        continue;
                    };

                    for value_row in values.rows {
                        rows_processed += 1;
                        if value_row.len() != col_names.len() {
                            if errors.len() < 100 {
                                errors.push(ImportRowError {
                                    row_number: rows_processed,
                                    error_code: "ERR_INVALID_INPUT".into(),
                                    message: format!(
                                        "Column/value count mismatch in '{}' ({} cols vs {} values)",
                                        table_schema.name,
                                        col_names.len(),
                                        value_row.len()
                                    ),
                                });
                            }
                            continue;
                        }
                        let mut row = RowMap::new();
                        let mut expr_err = None;
                        for (col_name, expr) in col_names.iter().zip(value_row.iter()) {
                            match sql_literal_to_json(expr) {
                                Ok(v) => {
                                    row.insert(col_name.clone(), v);
                                }
                                Err(e) => {
                                    expr_err = Some(e);
                                    break;
                                }
                            }
                        }
                        if let Some(err) = expr_err {
                            if errors.len() < 100 {
                                errors.push(ImportRowError {
                                    row_number: rows_processed,
                                    error_code: err.error_code().to_string(),
                                    message: err.to_string(),
                                });
                            }
                            continue;
                        }

                        match self.engine.schema.validate_insert_staged_with_pk_set(
                            &table_schema.name,
                            &mut row,
                            &staged,
                            staged_pks.get(&table_schema.name),
                        ) {
                            Ok(pk) => {
                                staged_pks
                                    .entry(table_schema.name.clone())
                                    .or_default()
                                    .insert(pk.clone());
                                staged
                                    .entry(table_schema.name.clone())
                                    .or_default()
                                    .push((pk, row));
                                staged_count += 1;
                            }
                            Err(err) => {
                                if errors.len() < 100 {
                                    errors.push(ImportRowError {
                                        row_number: rows_processed,
                                        error_code: err.error_code().to_string(),
                                        message: err.to_string(),
                                    });
                                }
                            }
                        }

                        if !dry_run && staged_count >= CHUNK_ROWS {
                            let flushed = self.flush_sql_chunk(
                                &mut staged,
                                &table_cache,
                                &mut mutated_tables,
                            )?;
                            staged_pks.clear();
                            rows_committed += flushed;
                            staged_count = 0;
                        }
                    }
                }
            }
        }

        if !pending_ddls.is_empty() && !dry_run {
            apply_ddls_dependency_ordered(&self.engine, &pending_ddls)?;
        }

        if !dry_run && staged_count > 0 {
            let flushed = self.flush_sql_chunk(&mut staged, &table_cache, &mut mutated_tables)?;
            rows_committed += flushed;
        }

        if !dry_run {
            if tables_created > 0 {
                self.engine.query.invalidate_cache();
            } else {
                for tbl in &mutated_tables {
                    self.engine.query.invalidate_table(tbl);
                }
            }
            let audit = AuditEvent::new(
                generate_trace_id(),
                None,
                AuditActionType::ImportExport,
                json!({
                    "direction": "import",
                    "format": "SqlStream",
                    "tables_created": tables_created,
                    "rows_processed": rows_processed,
                    "rows_committed": rows_committed,
                    "errors": errors.len(),
                }),
            );
            let _ = self.engine.storage.write_audit(&audit);
        }

        Ok(ImportReport {
            table: format!("SQL Stream ({tables_created} table(s))"),
            dry_run,
            rows_processed,
            rows_committed,
            errors,
        })
    }

    fn flush_sql_chunk(
        &self,
        staged: &mut HashMap<String, Vec<(String, RowMap)>>,
        table_cache: &HashMap<String, TableSchema>,
        mutated_tables: &mut HashSet<String>,
    ) -> TesseraResult<usize> {
        let drained = std::mem::take(staged);
        let mut committed = 0usize;
        let mut tx = self.engine.storage.begin_tx()?;
        for (tbl, entries) in drained {
            let tbl_schema = match table_cache.get(&tbl) {
                Some(s) => s.clone(),
                None => self.engine.schema.get_table(&tbl)?,
            };
            for (pk, row) in entries {
                let bytes = serde_json::to_vec(&row).map_err(|e| {
                    TesseraError::Storage(format!("Failed to serialize SQL import row: {e}"))
                })?;
                tx.put(&tbl, &pk, &bytes)?;
                self.engine
                    .indexes
                    .index_row_in_tx(tx.as_mut(), &tbl_schema, &pk, &row)?;
                committed += 1;
            }
            mutated_tables.insert(tbl);
        }
        self.engine.storage.commit_tx(tx)?;
        Ok(committed)
    }

    /// Exports rows of `table` through `QueryEngine::execute_readonly`, automatically enforcing
    /// RBAC and Plane A RLS for non-admin sessions.
    pub async fn export_table(
        &self,
        table: &str,
        format: ExportFormat,
        claims: &SessionClaims,
    ) -> TesseraResult<Vec<u8>> {
        let table_schema = self.engine.schema.get_table(table)?;
        let table_name = table_schema.name.clone();

        // Quote identifier cleanly using canonical schema table name
        let sql = format!("SELECT * FROM \"{}\"", table_name.replace('"', "\"\""));
        let result = self.engine.query.execute_readonly(&sql, claims).await?;

        let bytes = match format {
            ExportFormat::Csv => encode_csv(&result.columns, &result.rows)?,
            ExportFormat::Json => serde_json::to_vec_pretty(&result.rows)
                .map_err(|e| TesseraError::ImportExport(format!("JSON encode failed: {e}")))?,
            ExportFormat::Parquet => {
                let (arrow_schema, maybe_batch) =
                    query_result_to_record_batch(Some(&table_schema), &result)?;
                let mut buf: Vec<u8> = Vec::new();
                let props = WriterProperties::builder().build();
                let mut writer = ArrowWriter::try_new(&mut buf, arrow_schema, Some(props))
                    .map_err(|e| {
                        TesseraError::ImportExport(format!("Parquet writer init failed: {e}"))
                    })?;
                if let Some(batch) = maybe_batch {
                    writer.write(&batch).map_err(|e| {
                        TesseraError::ImportExport(format!("Parquet write failed: {e}"))
                    })?;
                }
                writer.close().map_err(|e| {
                    TesseraError::ImportExport(format!("Parquet close failed: {e}"))
                })?;
                buf
            }
            ExportFormat::Sql => {
                let mut out = String::new();
                out.push_str(table_schema.ddl.trim_end_matches(';'));
                out.push_str(";\n");
                for row in &result.rows {
                    out.push_str(&format_insert_sql(&table_schema, row));
                    out.push('\n');
                }
                out.into_bytes()
            }
        };

        let audit = AuditEvent::new(
            generate_trace_id(),
            Some(claims.user_id.clone()),
            AuditActionType::ImportExport,
            json!({
                "direction": "export",
                "table": table_name,
                "format": format,
                "rows_exported": result.total_rows,
            }),
        );
        let _ = self.engine.storage.write_audit(&audit);

        Ok(bytes)
    }

    /// Exports an RLS- & column-masking-scoped table to a real Excel `.xlsx` workbook in memory.
    pub async fn export_table_xlsx(
        &self,
        table: &str,
        claims: &SessionClaims,
    ) -> TesseraResult<Vec<u8>> {
        let table_schema = self.engine.schema.get_table(table)?;
        let table_name = table_schema.name.clone();
        let sql = format!("SELECT * FROM \"{}\"", table_name.replace('"', "\"\""));
        let result = self.engine.query.execute_readonly(&sql, claims).await?;
        let bytes = encode_xlsx(&table_name, &result.columns, &result.rows)?;

        let audit = AuditEvent::new(
            generate_trace_id(),
            Some(claims.user_id.clone()),
            AuditActionType::ImportExport,
            json!({
                "direction": "export",
                "table": table_name,
                "format": "xlsx",
                "rows_exported": result.total_rows,
            }),
        );
        let _ = self.engine.storage.write_audit(&audit);

        Ok(bytes)
    }

    /// Exports a portable `.sql` dump containing `CREATE TABLE` DDLs (topologically sorted by
    /// foreign-key dependencies) and deterministic `INSERT INTO` statements for all user tables.
    ///
    /// When `include_system == true`, appends non-secret system table metadata (`_ai_roles`,
    /// `_ai_policies`, `_ai_dblets`, and sanitized `_ai_settings` with `api_key` redacted).
    /// Never exports `_ai_users` password hashes.
    pub fn export_full_sql(&self, include_system: bool) -> TesseraResult<String> {
        let db_schema = self.engine.schema.get_schema()?;
        let ordered_tables = topological_sort_tables(&db_schema.tables);

        let mut sql = String::new();
        sql.push_str("-- Tessera Portable SQL Dump\n");
        sql.push_str(&format!(
            "-- schema_version: {}\n\n",
            db_schema.schema_version
        ));

        for tbl in &ordered_tables {
            sql.push_str(tbl.ddl.trim_end_matches(';'));
            sql.push_str(";\n\n");
            if let Ok(idxs) = self.engine.indexes.list_indexes_for_table(&tbl.name) {
                for idx in idxs.into_iter().filter(|i| !i.auto) {
                    let unique_kw = if idx.unique { "UNIQUE " } else { "" };
                    let cols = idx
                        .columns
                        .iter()
                        .map(|c| format!("\"{}\"", c.replace('"', "\"\"")))
                        .collect::<Vec<_>>()
                        .join(", ");
                    sql.push_str(&format!(
                        "CREATE {unique_kw}INDEX IF NOT EXISTS \"{}\" ON \"{}\" ({cols});\n",
                        idx.name.replace('"', "\"\""),
                        idx.table.replace('"', "\"\""),
                    ));
                }
            }
        }

        for tbl in &ordered_tables {
            let rows = self.engine.storage.scan_rows(&tbl.name)?;
            for (_, row) in rows {
                sql.push_str(&format_insert_sql(tbl, &row));
                sql.push('\n');
            }
            sql.push('\n');
        }

        if let Ok(views) = self.engine.schema.list_views() {
            if !views.is_empty() {
                sql.push_str("-- Virtual SQL Views (RLS security_invoker = true)\n");
                for v in views {
                    sql.push_str(&format!(
                        "CREATE OR REPLACE VIEW \"{}\" AS {};\n",
                        v.name.replace('"', "\"\""),
                        v.sql.trim().trim_end_matches(';'),
                    ));
                }
                sql.push('\n');
            }
        }

        if include_system {
            sql.push_str("-- ============================================================\n");
            sql.push_str("-- Optional Tessera System Metadata (Passwords & Secrets Redacted)\n");
            sql.push_str("-- ============================================================\n");

            let roles = self.engine.rbac.list_roles()?;
            for role in roles {
                let payload = serde_json::to_string(&role).unwrap_or_default();
                sql.push_str(&format!(
                    "-- TESSERA_SYS _ai_roles {}: {}\n",
                    role.id, payload
                ));
            }

            let policies = self
                .engine
                .storage
                .scan_json::<crate::contracts::RlsPolicy>("_ai_policies", "")?;
            for (k, pol) in policies {
                let payload = serde_json::to_string(&pol).unwrap_or_default();
                sql.push_str(&format!("-- TESSERA_SYS _ai_policies {}: {}\n", k, payload));
            }

            let dblets = self.engine.list_all_dblets()?;
            for dblet in dblets {
                let payload = serde_json::to_string(&dblet).unwrap_or_default();
                sql.push_str(&format!(
                    "-- TESSERA_SYS _ai_dblets {}: {}\n",
                    dblet.id, payload
                ));
            }

            let mut settings = self.engine.settings.get()?;
            if let Some(ref mut inf) = settings.inference {
                inf.api_key = None; // Never export API secrets in SQL dumps
            }
            let payload = serde_json::to_string(&settings).unwrap_or_default();
            sql.push_str(&format!(
                "-- TESSERA_SYS _ai_settings org_settings: {}\n",
                payload
            ));
        }

        Ok(sql)
    }

    /// Writes a crash-safe, Windows-safe hot `.tsr` binary snapshot to `dest_path`.
    pub fn export_snapshot(&self, dest_path: &Path) -> TesseraResult<()> {
        self.engine.flush()?;
        self.engine.storage.snapshot(dest_path)
    }
}

// ============================================================================
// Parsing & Encoding Helpers
// ============================================================================

fn parse_csv_rows(data: &[u8]) -> TesseraResult<Vec<RowMap>> {
    let mut reader = csv::ReaderBuilder::new()
        .trim(csv::Trim::Headers)
        .from_reader(data);

    let headers: Vec<String> = reader
        .headers()
        .map_err(|e| TesseraError::ImportExport(format!("Failed to read CSV headers: {e}")))?
        .iter()
        .map(|h| h.trim().to_string())
        .collect();

    if headers.is_empty() {
        return Err(TesseraError::ImportExport("CSV file has no headers".into()));
    }

    let mut rows = Vec::new();
    for (idx, record_res) in reader.records().enumerate() {
        let record = record_res.map_err(|e| {
            TesseraError::ImportExport(format!("CSV parse error at row {}: {e}", idx + 1))
        })?;
        let mut row = RowMap::new();
        for (col_idx, header) in headers.iter().enumerate() {
            let cell = record.get(col_idx).unwrap_or("");
            if cell.is_empty() {
                row.insert(header.clone(), JsonValue::Null);
            } else {
                row.insert(header.clone(), JsonValue::String(cell.to_string()));
            }
        }
        rows.push(row);
    }

    Ok(rows)
}

fn parse_json_array_rows(data: &[u8]) -> TesseraResult<Vec<RowMap>> {
    let parsed: JsonValue = serde_json::from_slice(data)
        .map_err(|e| TesseraError::ImportExport(format!("Invalid JSON input: {e}")))?;
    let JsonValue::Array(items) = parsed else {
        return Err(TesseraError::ImportExport(
            "JSON import payload must be a top-level array of row objects".into(),
        ));
    };

    let mut rows = Vec::with_capacity(items.len());
    for (idx, item) in items.into_iter().enumerate() {
        let JsonValue::Object(obj) = item else {
            return Err(TesseraError::ImportExport(format!(
                "JSON row {} is not an object",
                idx + 1
            )));
        };
        rows.push(obj.into_iter().collect());
    }
    Ok(rows)
}

fn parse_ndjson_rows(data: &[u8]) -> TesseraResult<Vec<RowMap>> {
    let text = std::str::from_utf8(data)
        .map_err(|e| TesseraError::ImportExport(format!("NDJSON input is not valid UTF-8: {e}")))?;
    let mut rows = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let val: JsonValue = serde_json::from_str(trimmed).map_err(|e| {
            TesseraError::ImportExport(format!("Invalid NDJSON on line {}: {e}", idx + 1))
        })?;
        let JsonValue::Object(obj) = val else {
            return Err(TesseraError::ImportExport(format!(
                "NDJSON line {} is not a JSON object",
                idx + 1
            )));
        };
        rows.push(obj.into_iter().collect());
    }
    Ok(rows)
}

fn encode_csv(columns: &[String], rows: &[RowMap]) -> TesseraResult<Vec<u8>> {
    let mut wtr = csv::Writer::from_writer(Vec::new());
    wtr.write_record(columns)
        .map_err(|e| TesseraError::ImportExport(format!("CSV header write failed: {e}")))?;
    for row in rows {
        let record: Vec<String> = columns
            .iter()
            .map(|c| match row.get(c) {
                None | Some(JsonValue::Null) => String::new(),
                Some(JsonValue::String(s)) => s.clone(),
                Some(other) => other.to_string(),
            })
            .collect();
        wtr.write_record(&record)
            .map_err(|e| TesseraError::ImportExport(format!("CSV row write failed: {e}")))?;
    }
    wtr.into_inner()
        .map_err(|e| TesseraError::ImportExport(format!("CSV flush failed: {e}")))
}

fn strip_mysql_conditional_comments(sql: &str) -> String {
    let mut out = String::with_capacity(sql.len());
    let mut rest = sql;
    while let Some(start) = rest.find("/*!") {
        out.push_str(&rest[..start]);
        if let Some(end) = rest[start..].find("*/") {
            rest = &rest[start + end + 2..];
            if let Some(after_semi) = rest.strip_prefix(';') {
                rest = after_semi;
            }
        } else {
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out
}

fn sql_literal_to_json(expr: &Expr) -> TesseraResult<JsonValue> {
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
            expr,
        } => match sql_literal_to_json(expr)? {
            JsonValue::Number(n) => {
                if let Some(i) = n.as_i64() {
                    Ok(JsonValue::from(-i))
                } else if let Some(f) = n.as_f64() {
                    serde_json::Number::from_f64(-f)
                        .map(JsonValue::Number)
                        .ok_or_else(|| TesseraError::InvalidInput("Invalid negated number".into()))
                } else {
                    Err(TesseraError::InvalidInput("Invalid negated number".into()))
                }
            }
            _ => Err(TesseraError::InvalidInput(
                "Unary minus only supported on numeric literals in INSERT".into(),
            )),
        },
        other => Ok(JsonValue::String(other.to_string())),
    }
}

fn format_insert_sql(table: &TableSchema, row: &RowMap) -> String {
    let col_list: Vec<String> = table
        .columns
        .iter()
        .map(|c| format!("\"{}\"", c.name.replace('"', "\"\"")))
        .collect();
    let val_list: Vec<String> = table
        .columns
        .iter()
        .map(|c| match row.get(&c.name) {
            None | Some(JsonValue::Null) => "NULL".to_string(),
            Some(JsonValue::Bool(b)) => {
                if *b {
                    "TRUE".to_string()
                } else {
                    "FALSE".to_string()
                }
            }
            Some(JsonValue::Number(n)) => n.to_string(),
            Some(JsonValue::String(s)) => format!("'{}'", s.replace('\'', "''")),
            Some(other) => format!("'{}'", other.to_string().replace('\'', "''")),
        })
        .collect();

    format!(
        "INSERT INTO \"{}\" ({}) VALUES ({});",
        table.name.replace('"', "\"\""),
        col_list.join(", "),
        val_list.join(", ")
    )
}

fn topological_sort_tables(tables: &[TableSchema]) -> Vec<TableSchema> {
    let by_name: HashMap<String, &TableSchema> = tables
        .iter()
        .map(|t| (t.name.to_ascii_lowercase(), t))
        .collect();
    let mut visited: HashSet<String> = HashSet::new();
    let mut visiting: HashSet<String> = HashSet::new();
    let mut out: Vec<TableSchema> = Vec::with_capacity(tables.len());

    fn visit(
        name: &str,
        by_name: &HashMap<String, &TableSchema>,
        visited: &mut HashSet<String>,
        visiting: &mut HashSet<String>,
        out: &mut Vec<TableSchema>,
    ) {
        let key = name.to_ascii_lowercase();
        if visited.contains(&key) || visiting.contains(&key) {
            return;
        }
        let Some(tbl) = by_name.get(&key) else {
            return;
        };
        visiting.insert(key.clone());
        for fk in &tbl.foreign_keys {
            visit(&fk.ref_table, by_name, visited, visiting, out);
        }
        visiting.remove(&key);
        visited.insert(key);
        out.push((*tbl).clone());
    }

    for tbl in tables {
        visit(&tbl.name, &by_name, &mut visited, &mut visiting, &mut out);
    }
    out
}

/// Streaming, low-memory SQL statement scanner supporting MySQL (`\'` + `/*!...*/` + `#`)
/// and PostgreSQL (`''` + `--` + `/* ... */`).
struct SqlStreamScanner<'a, R: BufRead> {
    reader: &'a mut R,
    line_buf: Vec<u8>,
    pos: usize,
    eof: bool,
}

impl<'a, R: BufRead> SqlStreamScanner<'a, R> {
    fn new(reader: &'a mut R) -> Self {
        Self {
            reader,
            line_buf: Vec::with_capacity(8192),
            pos: 0,
            eof: false,
        }
    }

    fn next_byte(&mut self) -> TesseraResult<Option<u8>> {
        loop {
            if self.pos < self.line_buf.len() {
                let b = self.line_buf[self.pos];
                self.pos += 1;
                return Ok(Some(b));
            }
            if self.eof {
                return Ok(None);
            }
            self.line_buf.clear();
            self.pos = 0;
            let n = self
                .reader
                .read_until(b'\n', &mut self.line_buf)
                .map_err(|e| TesseraError::ImportExport(format!("SQL stream read error: {e}")))?;
            if n == 0 {
                self.eof = true;
                return Ok(None);
            }
        }
    }

    fn peek_byte(&mut self) -> TesseraResult<Option<u8>> {
        if self.pos < self.line_buf.len() {
            return Ok(Some(self.line_buf[self.pos]));
        }
        if self.eof {
            return Ok(None);
        }
        self.line_buf.clear();
        self.pos = 0;
        let n = self
            .reader
            .read_until(b'\n', &mut self.line_buf)
            .map_err(|e| TesseraError::ImportExport(format!("SQL stream read error: {e}")))?;
        if n == 0 {
            self.eof = true;
            return Ok(None);
        }
        Ok(Some(self.line_buf[0]))
    }

    fn next_statement(&mut self) -> TesseraResult<Option<String>> {
        let mut out: Vec<u8> = Vec::with_capacity(1024);
        let mut in_single = false;
        let mut in_double = false;
        let mut in_backtick = false;
        let mut escaped = false;

        while let Some(b) = self.next_byte()? {
            if in_single {
                out.push(b);
                if escaped {
                    escaped = false;
                } else if b == b'\\' {
                    escaped = true;
                } else if b == b'\'' {
                    if self.peek_byte()? == Some(b'\'') {
                        if let Some(nb) = self.next_byte()? {
                            out.push(nb);
                        }
                    } else {
                        in_single = false;
                    }
                }
                continue;
            }
            if in_double {
                out.push(b);
                if b == b'"' {
                    in_double = false;
                }
                continue;
            }
            if in_backtick {
                out.push(b);
                if b == b'`' {
                    in_backtick = false;
                }
                continue;
            }

            // Skip `--` or `#` line comments outside quotes
            if b == b'#' || (b == b'-' && self.peek_byte()? == Some(b'-')) {
                while let Some(cb) = self.next_byte()? {
                    if cb == b'\n' {
                        break;
                    }
                }
                if !out.is_empty() {
                    out.push(b'\n');
                }
                continue;
            }

            // Skip `/* ... */` block comments (including MySQL `/*!40101 ... */`)
            if b == b'/' && self.peek_byte()? == Some(b'*') {
                let _ = self.next_byte()?;
                let mut prev = 0u8;
                while let Some(cb) = self.next_byte()? {
                    if prev == b'*' && cb == b'/' {
                        break;
                    }
                    prev = cb;
                }
                if self.peek_byte()? == Some(b';') && out.iter().all(|c| c.is_ascii_whitespace()) {
                    let _ = self.next_byte()?;
                    out.clear();
                }
                continue;
            }

            match b {
                b'\'' => {
                    in_single = true;
                    out.push(b);
                }
                b'"' => {
                    in_double = true;
                    out.push(b);
                }
                b'`' => {
                    in_backtick = true;
                    out.push(b);
                }
                b';' => {
                    let s = String::from_utf8_lossy(&out).trim().to_string();
                    if !s.is_empty() {
                        return Ok(Some(format!("{s};")));
                    }
                    out.clear();
                }
                _ => out.push(b),
            }
        }

        let rem = String::from_utf8_lossy(&out).trim().to_string();
        if rem.is_empty() {
            Ok(None)
        } else {
            Ok(Some(format!("{rem};")))
        }
    }
}

/// Cleans MySQL/MariaDB and PostgreSQL/Supabase DDL statements into Tessera-compatible SQL.
fn clean_foreign_ddl_statement(raw: &str) -> TesseraResult<Option<String>> {
    let trimmed = raw.trim().trim_end_matches(';').trim();
    let up = trimmed.to_ascii_uppercase();
    if up.starts_with("CREATE INDEX") || up.starts_with("CREATE UNIQUE INDEX") {
        let no_bt = trimmed.replace('`', "\"");
        let parsed = Parser::parse_sql(&PostgreSqlDialect {}, &no_bt)
            .or_else(|_| Parser::parse_sql(&MySqlDialect {}, trimmed));
        return match parsed {
            Ok(mut stmts) if !stmts.is_empty() => {
                if let Statement::CreateIndex(ref mut ci) = stmts[0] {
                    if ci.table_name.0.len() > 1 {
                        if let Some(last) = ci.table_name.0.pop() {
                            ci.table_name.0 = vec![last];
                        }
                    }
                    let tbl = ci
                        .table_name
                        .0
                        .last()
                        .map(|i| i.value.clone())
                        .unwrap_or_default();
                    if is_system_table(&tbl) {
                        return Err(TesseraError::Forbidden(format!(
                            "Cannot import index on reserved system table '{tbl}'"
                        )));
                    }
                    return Ok(Some(format!("{};", Statement::CreateIndex(ci.clone()))));
                }
                Ok(None)
            }
            _ => Ok(None),
        };
    }

    // Pre-clean MySQL & Supabase-specific column/table clauses before sqlparser
    let mut s = trimmed.replace('`', "\"");
    for pat in [
        " ON UPDATE current_timestamp()",
        " on update current_timestamp()",
        " ON UPDATE CURRENT_TIMESTAMP",
        " on update CURRENT_TIMESTAMP",
        " GENERATED ALWAYS AS IDENTITY",
        " GENERATED BY DEFAULT AS IDENTITY",
        " without time zone",
        " with time zone",
        "::character varying",
        "::text[]",
        "::text",
        "::numeric",
        "::integer",
    ] {
        s = s.replace(pat, "");
    }
    s = s.replace("current_timestamp()", "CURRENT_TIMESTAMP");

    // Strip `CHARACTER SET <ident>` and `COLLATE <ident>` tokens outside quotes
    s = strip_keyword_arg_pairs(&s, &["CHARACTER SET", "CHARSET", "COLLATE"]);
    // Replace `enum(...)` with `TEXT`
    s = replace_enum_with_text(&s);
    // Replace `= ANY (ARRAY[...])` with `IN (...)`
    s = replace_pg_any_array(&s);

    // Strip MySQL table trailing options after closing `)` (ENGINE=..., AUTO_INCREMENT=..., DEFAULT CHARSET=...)
    if let Some(last_paren) = s.rfind(')') {
        s.truncate(last_paren + 1);
    }

    // Filter out MySQL-only `KEY "name" (...)`, `FULLTEXT KEY ...`, `SPATIAL KEY ...` inside CREATE TABLE (...)
    s = filter_mysql_non_unique_keys(&s);

    // Strip schema qualifier on `CREATE TABLE [IF NOT EXISTS] schema.table`
    let parsed = Parser::parse_sql(&PostgreSqlDialect {}, &s)
        .or_else(|_| Parser::parse_sql(&MySqlDialect {}, &s));
    let mut stmts = parsed.map_err(|e| {
        TesseraError::InvalidInput(format!("Failed to parse CREATE TABLE DDL: {e}"))
    })?;
    if stmts.is_empty() {
        return Ok(None);
    }
    if let Statement::CreateTable(ref mut ct) = stmts[0] {
        if ct.name.0.len() > 1 {
            if let Some(last) = ct.name.0.pop() {
                ct.name.0 = vec![last];
            }
        }
        let tbl_name = ct
            .name
            .0
            .last()
            .map(|i| i.value.clone())
            .unwrap_or_default();
        if is_system_table(&tbl_name) {
            return Err(TesseraError::Forbidden(format!(
                "Cannot import reserved system table '{tbl_name}'"
            )));
        }
        ct.engine = None;
        ct.default_charset = None;
        ct.collation = None;
        ct.auto_increment_offset = None;
        // Strip schema prefix from any REFERENCES schema.table
        for col in &mut ct.columns {
            for opt in &mut col.options {
                if let datafusion::sql::sqlparser::ast::ColumnOption::ForeignKey {
                    foreign_table,
                    ..
                } = &mut opt.option
                {
                    if foreign_table.0.len() > 1 {
                        if let Some(last) = foreign_table.0.pop() {
                            foreign_table.0 = vec![last];
                        }
                    }
                }
            }
        }
        for c in &mut ct.constraints {
            if let datafusion::sql::sqlparser::ast::TableConstraint::ForeignKey {
                foreign_table,
                ..
            } = c
            {
                if foreign_table.0.len() > 1 {
                    if let Some(last) = foreign_table.0.pop() {
                        foreign_table.0 = vec![last];
                    }
                }
            }
        }
        return Ok(Some(format!("{ct};")));
    }
    Ok(None)
}

fn strip_keyword_arg_pairs(sql: &str, keywords: &[&str]) -> String {
    let mut cur = sql.to_string();
    for kw in keywords {
        let kw_up = kw.to_ascii_uppercase();
        let mut out = String::with_capacity(cur.len());
        let mut rest = cur.as_str();
        while !rest.is_empty() {
            let up = rest.to_ascii_uppercase();
            if let Some(idx) = up.find(&kw_up) {
                let before_ok = idx == 0 || !rest.as_bytes()[idx - 1].is_ascii_alphanumeric();
                let after_idx = idx + kw_up.len();
                let after_ok = after_idx < rest.len()
                    && (rest.as_bytes()[after_idx].is_ascii_whitespace()
                        || rest.as_bytes()[after_idx] == b'=');
                if before_ok && after_ok {
                    out.push_str(&rest[..idx]);
                    let mut tail = &rest[after_idx..];
                    tail = tail.trim_start();
                    if let Some(after_eq) = tail.strip_prefix('=') {
                        tail = after_eq.trim_start();
                    }
                    // Skip one identifier token
                    let end_tok = tail
                        .find(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
                        .unwrap_or(tail.len());
                    rest = &tail[end_tok..];
                    continue;
                }
                out.push_str(&rest[..after_idx]);
                rest = &rest[after_idx..];
            } else {
                out.push_str(rest);
                break;
            }
        }
        cur = out;
    }
    cur
}

fn replace_enum_with_text(sql: &str) -> String {
    let mut out = String::with_capacity(sql.len());
    let bytes = sql.as_bytes();
    let mut i = 0;
    let mut in_single = false;
    while i < bytes.len() {
        if bytes[i] == b'\'' {
            in_single = !in_single;
            out.push('\'');
            i += 1;
            continue;
        }
        if !in_single
            && i + 5 <= bytes.len()
            && sql[i..].to_ascii_lowercase().starts_with("enum(")
            && (i == 0 || bytes[i - 1].is_ascii_whitespace())
        {
            out.push_str("TEXT");
            i += 5;
            let mut depth = 1usize;
            let mut q = false;
            while i < bytes.len() && depth > 0 {
                let b = bytes[i];
                if b == b'\'' {
                    q = !q;
                } else if !q {
                    if b == b'(' {
                        depth += 1;
                    } else if b == b')' {
                        depth -= 1;
                    }
                }
                i += 1;
            }
            continue;
        }
        let ch = sql[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn replace_pg_any_array(sql: &str) -> String {
    let mut cur = sql.to_string();
    loop {
        let up = cur.to_ascii_uppercase();
        let Some(pos) = up.find("= ANY (ARRAY[") else {
            break;
        };
        let start_items = pos + "= ANY (ARRAY[".len();
        let Some(rel_end) = cur[start_items..].find("])") else {
            break;
        };
        let items = &cur[start_items..start_items + rel_end];
        let replacement = format!("IN ({items})");
        cur = format!(
            "{}{}{}",
            &cur[..pos],
            replacement,
            &cur[start_items + rel_end + 2..]
        );
    }
    cur
}

fn filter_mysql_non_unique_keys(sql: &str) -> String {
    let Some(open_p) = sql.find('(') else {
        return sql.to_string();
    };
    let Some(close_p) = sql.rfind(')') else {
        return sql.to_string();
    };
    if close_p <= open_p {
        return sql.to_string();
    }
    let prefix = &sql[..=open_p];
    let body = &sql[open_p + 1..close_p];
    let suffix = &sql[close_p..];

    // Split top-level comma items inside CREATE TABLE (...)
    let mut items: Vec<String> = Vec::new();
    let mut start = 0usize;
    let mut depth = 0usize;
    let mut in_sq = false;
    let mut in_dq = false;
    for (idx, ch) in body.char_indices() {
        match ch {
            '\'' if !in_dq => in_sq = !in_sq,
            '"' if !in_sq => in_dq = !in_dq,
            '(' if !in_sq && !in_dq => depth += 1,
            ')' if !in_sq && !in_dq => depth = depth.saturating_sub(1),
            ',' if !in_sq && !in_dq && depth == 0 => {
                items.push(body[start..idx].trim().to_string());
                start = idx + 1;
            }
            _ => {}
        }
    }
    let last = body[start..].trim();
    if !last.is_empty() {
        items.push(last.to_string());
    }

    let kept: Vec<String> = items
        .into_iter()
        .filter_map(|item| {
            let up = item.to_ascii_uppercase();
            if up.starts_with("KEY ")
                || up.starts_with("INDEX ")
                || up.starts_with("FULLTEXT KEY ")
                || up.starts_with("SPATIAL KEY ")
            {
                None
            } else if up.starts_with("UNIQUE KEY ") {
                // Convert `UNIQUE KEY "name" ("col")` -> `UNIQUE ("col")`
                item.find('(').map(|lp| format!("UNIQUE {}", &item[lp..]))
            } else {
                Some(item)
            }
        })
        .collect();

    format!("{prefix}\n  {}\n{suffix}", kept.join(",\n  "))
}

/// Applies `CREATE TABLE` / `CREATE INDEX` DDLs in dependency order (handling out-of-order FKs).
fn apply_ddls_dependency_ordered(engine: &PlaneAEngine, ddls: &[String]) -> TesseraResult<()> {
    let mut pending: Vec<String> = ddls.to_vec();
    let mut last_err: Option<TesseraError> = None;
    while !pending.is_empty() {
        let mut next_pending: Vec<String> = Vec::new();
        let mut made_progress = false;
        for ddl in pending {
            match engine.schema.apply_ddl(&ddl) {
                Ok(_) => {
                    made_progress = true;
                }
                Err(e) => {
                    last_err = Some(e);
                    next_pending.push(ddl);
                }
            }
        }
        if !made_progress {
            return Err(last_err.unwrap_or_else(|| {
                TesseraError::InvalidInput("Failed to resolve DDL dependencies".into())
            }));
        }
        pending = next_pending;
    }
    Ok(())
}

/// Parses `INSERT [IGNORE] INTO <tbl> [(cols)] VALUES <tuples>` without building a heavy AST.
fn split_fast_insert_values(stmt: &str) -> Option<(String, Vec<String>, &str)> {
    let mut s = stmt.trim().trim_end_matches(';').trim();
    let up = s.get(..24).map(|p| p.to_ascii_uppercase())?;
    if up.starts_with("INSERT IGNORE INTO ") {
        s = s["INSERT IGNORE INTO ".len()..].trim_start();
    } else if up.starts_with("INSERT INTO ") {
        s = s["INSERT INTO ".len()..].trim_start();
    } else {
        return None;
    }

    // Parse table identifier (possibly `schema`.`table`)
    let (raw_tbl, after_tbl) = take_sql_ident_chain(s)?;
    let tbl_name = raw_tbl
        .rsplit('.')
        .next()?
        .trim_matches(|c| c == '`' || c == '"')
        .to_string();
    let mut rest = after_tbl.trim_start();

    let mut cols = Vec::new();
    if rest.starts_with('(') {
        let close = find_matching_paren(rest)?;
        let col_str = &rest[1..close];
        for part in col_str.split(',') {
            let clean = part
                .trim()
                .trim_matches(|c| c == '`' || c == '"')
                .to_string();
            if !clean.is_empty() {
                cols.push(clean);
            }
        }
        rest = rest[close + 1..].trim_start();
    }

    if rest.len() < 7 || !rest[..6].eq_ignore_ascii_case("VALUES") {
        return None;
    }
    let after_kw = &rest[6..];
    if !after_kw
        .chars()
        .next()
        .is_some_and(|c| c.is_whitespace() || c == '(')
    {
        return None;
    }
    Some((tbl_name, cols, after_kw.trim_start()))
}

fn take_sql_ident_chain(s: &str) -> Option<(&str, &str)> {
    let bytes = s.as_bytes();
    let mut i = 0;
    let mut in_q: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = in_q {
            if b == q {
                in_q = None;
            }
            i += 1;
            continue;
        }
        if b == b'`' || b == b'"' {
            in_q = Some(b);
            i += 1;
            continue;
        }
        if b.is_ascii_alphanumeric() || b == b'_' || b == b'.' {
            i += 1;
            continue;
        }
        break;
    }
    if i == 0 {
        None
    } else {
        Some((&s[..i], &s[i..]))
    }
}

fn find_matching_paren(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut depth = 0usize;
    let mut in_sq = false;
    let mut in_dq = false;
    let mut in_bt = false;
    for (i, &b) in bytes.iter().enumerate() {
        if in_sq {
            if b == b'\'' {
                in_sq = false;
            }
            continue;
        }
        if in_dq {
            if b == b'"' {
                in_dq = false;
            }
            continue;
        }
        if in_bt {
            if b == b'`' {
                in_bt = false;
            }
            continue;
        }
        match b {
            b'\'' => in_sq = true,
            b'"' => in_dq = true,
            b'`' => in_bt = true,
            b'(' => depth += 1,
            b')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn count_top_level_tuples(bytes_str: &str) -> usize {
    let mut count = 0usize;
    let mut cur = bytes_str.as_bytes();
    while let Ok(Some((_, rest))) = next_fast_sql_tuple(cur) {
        count += 1;
        cur = rest;
    }
    count
}

fn next_fast_sql_tuple(input: &[u8]) -> TesseraResult<Option<(Vec<JsonValue>, &[u8])>> {
    let mut i = 0;
    while i < input.len() && (input[i].is_ascii_whitespace() || input[i] == b',') {
        i += 1;
    }
    if i >= input.len() {
        return Ok(None);
    }
    if input[i] != b'(' {
        return Err(TesseraError::InvalidInput(
            "Expected '(' in VALUES tuple".into(),
        ));
    }
    i += 1;

    let mut vals = Vec::new();
    loop {
        while i < input.len() && input[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= input.len() {
            return Err(TesseraError::InvalidInput(
                "Unterminated VALUES tuple".into(),
            ));
        }
        if input[i] == b')' {
            i += 1;
            return Ok(Some((vals, &input[i..])));
        }

        if input[i] == b'\'' {
            i += 1;
            let mut s_bytes: Vec<u8> = Vec::new();
            let mut escaped = false;
            while i < input.len() {
                let b = input[i];
                i += 1;
                if escaped {
                    match b {
                        b'n' => s_bytes.push(b'\n'),
                        b'r' => s_bytes.push(b'\r'),
                        b't' => s_bytes.push(b'\t'),
                        b'0' => s_bytes.push(0),
                        other => s_bytes.push(other),
                    }
                    escaped = false;
                } else if b == b'\\' {
                    escaped = true;
                } else if b == b'\'' {
                    if i < input.len() && input[i] == b'\'' {
                        s_bytes.push(b'\'');
                        i += 1;
                    } else {
                        break;
                    }
                } else {
                    s_bytes.push(b);
                }
            }
            vals.push(JsonValue::String(
                String::from_utf8_lossy(&s_bytes).into_owned(),
            ));
        } else {
            let start = i;
            let mut depth = 0usize;
            while i < input.len() {
                let b = input[i];
                if b == b'(' {
                    depth += 1;
                } else if b == b')' {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                } else if b == b',' && depth == 0 {
                    break;
                }
                i += 1;
            }
            let raw_tok = String::from_utf8_lossy(&input[start..i]).trim().to_string();
            let val = if raw_tok.eq_ignore_ascii_case("NULL") {
                JsonValue::Null
            } else if raw_tok.eq_ignore_ascii_case("TRUE") {
                JsonValue::Bool(true)
            } else if raw_tok.eq_ignore_ascii_case("FALSE") {
                JsonValue::Bool(false)
            } else if let Ok(n) = raw_tok.parse::<i64>() {
                JsonValue::from(n)
            } else if let Ok(f) = raw_tok.parse::<f64>() {
                serde_json::Number::from_f64(f)
                    .map(JsonValue::Number)
                    .unwrap_or_else(|| JsonValue::String(raw_tok))
            } else {
                JsonValue::String(raw_tok)
            };
            vals.push(val);
        }

        while i < input.len() && input[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < input.len() && input[i] == b',' {
            i += 1;
        } else if i < input.len() && input[i] == b')' {
            i += 1;
            return Ok(Some((vals, &input[i..])));
        }
    }
}

fn parse_xlsx_rows(data: &[u8]) -> TesseraResult<Vec<RowMap>> {
    use calamine::{open_workbook_auto_from_rs, Data, Reader};
    let cursor = std::io::Cursor::new(data);
    let mut wb = open_workbook_auto_from_rs(cursor)
        .map_err(|e| TesseraError::ImportExport(format!("Failed to parse Excel workbook: {e}")))?;
    let sheet_names = wb.sheet_names();
    let first_sheet = sheet_names.first().cloned().ok_or_else(|| {
        TesseraError::ImportExport("Excel workbook contains no worksheets".into())
    })?;
    let range = wb.worksheet_range(&first_sheet).map_err(|e| {
        TesseraError::ImportExport(format!("Failed to read worksheet '{first_sheet}': {e}"))
    })?;
    let mut iter = range.rows();
    let Some(header_row) = iter.next() else {
        return Ok(Vec::new());
    };
    let headers: Vec<(usize, String)> = header_row
        .iter()
        .enumerate()
        .filter_map(|(idx, cell)| {
            let h = cell.to_string().trim().to_string();
            if h.is_empty() {
                None
            } else {
                Some((idx, h))
            }
        })
        .collect();
    if headers.is_empty() {
        return Err(TesseraError::ImportExport(
            "Excel worksheet first row must contain column headers".into(),
        ));
    }

    let mut out = Vec::new();
    for row in iter {
        let all_empty = headers
            .iter()
            .all(|(idx, _)| matches!(row.get(*idx), None | Some(Data::Empty)));
        if all_empty {
            continue;
        }
        let mut map = RowMap::new();
        for (idx, col_name) in &headers {
            let val = match row.get(*idx) {
                None | Some(Data::Empty) => JsonValue::Null,
                Some(Data::Int(i)) => JsonValue::from(*i),
                Some(Data::Float(f)) => {
                    if f.fract() == 0.0 && *f >= (i64::MIN as f64) && *f <= (i64::MAX as f64) {
                        JsonValue::from(*f as i64)
                    } else {
                        JsonValue::from(*f)
                    }
                }
                Some(Data::String(s)) => JsonValue::String(s.clone()),
                Some(Data::Bool(b)) => JsonValue::Bool(*b),
                Some(Data::DateTime(dt)) => JsonValue::String(dt.to_string()),
                Some(Data::DateTimeIso(s)) | Some(Data::DurationIso(s)) => {
                    JsonValue::String(s.clone())
                }
                Some(Data::Error(e)) => {
                    return Err(TesseraError::ImportExport(format!(
                        "Excel formula error in column '{col_name}': {e:?}"
                    )));
                }
            };
            map.insert(col_name.clone(), val);
        }
        out.push(map);
    }
    Ok(out)
}

fn encode_xlsx(table_name: &str, columns: &[String], rows: &[RowMap]) -> TesseraResult<Vec<u8>> {
    use rust_xlsxwriter::{Format, Workbook};
    let mut wb = Workbook::new();
    let ws = wb.add_worksheet();
    let safe_sheet: String = table_name
        .chars()
        .map(|c| match c {
            '[' | ']' | ':' | '*' | '?' | '/' | '\\' => '_',
            _ => c,
        })
        .take(31)
        .collect();
    if !safe_sheet.is_empty() {
        let _ = ws.set_name(&safe_sheet);
    }
    let header_fmt = Format::new().set_bold();
    for (c_idx, col) in columns.iter().enumerate() {
        ws.write_string_with_format(0, c_idx as u16, col, &header_fmt)
            .map_err(|e| TesseraError::ImportExport(format!("XLSX header write failed: {e}")))?;
    }
    let _ = ws.set_freeze_panes(1, 0);

    for (r_idx, row) in rows.iter().enumerate() {
        let excel_row = (r_idx + 1) as u32;
        for (c_idx, col) in columns.iter().enumerate() {
            let excel_col = c_idx as u16;
            match row.get(col) {
                None | Some(JsonValue::Null) => {}
                Some(JsonValue::Bool(b)) => {
                    ws.write_boolean(excel_row, excel_col, *b).map_err(|e| {
                        TesseraError::ImportExport(format!("XLSX cell write failed: {e}"))
                    })?;
                }
                Some(JsonValue::Number(n)) => {
                    if let Some(f) = n.as_f64() {
                        ws.write_number(excel_row, excel_col, f).map_err(|e| {
                            TesseraError::ImportExport(format!("XLSX cell write failed: {e}"))
                        })?;
                    }
                }
                Some(JsonValue::String(s)) => {
                    ws.write_string(excel_row, excel_col, s).map_err(|e| {
                        TesseraError::ImportExport(format!("XLSX cell write failed: {e}"))
                    })?;
                }
                Some(other) => {
                    ws.write_string(excel_row, excel_col, other.to_string())
                        .map_err(|e| {
                            TesseraError::ImportExport(format!("XLSX cell write failed: {e}"))
                        })?;
                }
            }
        }
    }
    ws.autofit();
    wb.save_to_buffer()
        .map_err(|e| TesseraError::ImportExport(format!("XLSX save failed: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::{PolicyOp, RlsPolicy, Role};
    use datafusion::parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
    use tempfile::tempdir;

    #[tokio::test]
    async fn import_dry_run_acid_rollback_and_rls_scoped_csv_json_parquet_exports() {
        let dir = tempdir().unwrap();
        let engine = Arc::new(PlaneAEngine::open(dir.path().join("io.tsr")).unwrap());
        let io = IoEngine::new(Arc::clone(&engine));

        engine
            .schema
            .apply_ddl(
                r#"
                CREATE TABLE vendors (
                    id TEXT PRIMARY KEY,
                    name TEXT NOT NULL UNIQUE
                );
                CREATE TABLE invoices (
                    id TEXT PRIMARY KEY,
                    vendor_id TEXT NOT NULL REFERENCES vendors(id),
                    owner_id TEXT NOT NULL,
                    amount REAL NOT NULL CHECK (amount > 0)
                );
                "#,
            )
            .unwrap();

        // Import vendors via JSON
        let vendors_json = br#"[
            {"id": "v1", "name": "Alpha"},
            {"id": "v2", "name": "Beta"}
        ]"#;
        let rep = io
            .import_table("vendors", ImportFormat::Json, vendors_json, false)
            .unwrap();
        assert_eq!(rep.rows_committed, 2);
        assert!(rep.errors.is_empty());

        // Dry-run CSV with an invalid row (negative amount on row 2, bad FK on row 3) commits ZERO rows
        let bad_csv = b"id,vendor_id,owner_id,amount\n\
            i1,v1,uA,100.0\n\
            i2,v1,uA,-5.0\n\
            i3,v_missing,uB,50.0\n";
        let dry = io
            .import_table("invoices", ImportFormat::Csv, bad_csv, true)
            .unwrap();
        assert_eq!(dry.rows_processed, 3);
        assert_eq!(dry.rows_committed, 0);
        assert_eq!(dry.errors.len(), 2);
        assert_eq!(dry.errors[0].row_number, 2);
        assert_eq!(dry.errors[0].error_code, "ERR_CHECK_VIOLATION");
        assert_eq!(dry.errors[1].row_number, 3);
        assert_eq!(dry.errors[1].error_code, "ERR_FK_VIOLATION");

        // Even with dry_run == false, atomic rollback commits ZERO rows if any row fails
        let fail_commit = io
            .import_table("invoices", ImportFormat::Csv, bad_csv, false)
            .unwrap();
        assert_eq!(fail_commit.rows_committed, 0);
        assert!(engine.storage.scan_rows("invoices").unwrap().is_empty());

        // Valid NDJSON import commits all rows atomically
        let good_ndjson = concat!(
            "{\"id\":\"i1\",\"vendor_id\":\"v1\",\"owner_id\":\"uA\",\"amount\":150.5}\n",
            "{\"id\":\"i2\",\"vendor_id\":\"v2\",\"owner_id\":\"uB\",\"amount\":900.0}\n"
        );
        let ok_rep = io
            .import_table(
                "invoices",
                ImportFormat::Ndjson,
                good_ndjson.as_bytes(),
                false,
            )
            .unwrap();
        assert_eq!(ok_rep.rows_committed, 2);

        // Configure RLS for non-admin role
        engine
            .rbac
            .create_role(Role {
                id: "rep".into(),
                name: "Rep".into(),
                allowed_tables: vec!["invoices".into()],
                can_write: false,
                can_compile_dblets: false,
                can_use_mcp: false,
            })
            .unwrap();
        engine
            .rbac
            .upsert_policy(RlsPolicy {
                id: "pol_inv".into(),
                table_name: "invoices".into(),
                role_id: "rep".into(),
                operation: PolicyOp::Select,
                using_expr: "owner_id = :auth_uid".into(),
                check_expr: None,
                description: None,
            })
            .unwrap();

        let rep_a = SessionClaims {
            user_id: "uA".into(),
            email: "a@test".into(),
            role_id: "rep".into(),
            is_admin: false,
            custom: HashMap::new(),
        };

        // CSV export as rep_a only includes uA's row!
        let csv_bytes = io
            .export_table("invoices", ExportFormat::Csv, &rep_a)
            .await
            .unwrap();
        let csv_str = String::from_utf8(csv_bytes).unwrap();
        assert!(csv_str.contains("i1"));
        assert!(!csv_str.contains("i2"));

        // JSON export as rep_a only includes uA's row
        let json_bytes = io
            .export_table("invoices", ExportFormat::Json, &rep_a)
            .await
            .unwrap();
        let json_rows: Vec<RowMap> = serde_json::from_slice(&json_bytes).unwrap();
        assert_eq!(json_rows.len(), 1);
        assert_eq!(json_rows[0].get("id"), Some(&json!("i1")));

        // Parquet export round-trip verification via Arrow Parquet reader
        let pq_bytes = io
            .export_table("invoices", ExportFormat::Parquet, &rep_a)
            .await
            .unwrap();
        let pq_path = dir.path().join("invoices.parquet");
        std::fs::write(&pq_path, &pq_bytes).unwrap();
        let pq_file = std::fs::File::open(&pq_path).unwrap();
        let reader = ParquetRecordBatchReaderBuilder::try_new(pq_file)
            .unwrap()
            .build()
            .unwrap();
        let mut pq_row_count = 0;
        for batch in reader {
            pq_row_count += batch.unwrap().num_rows();
        }
        assert_eq!(pq_row_count, 1);

        // Full SQL dump has parent table before child table and never leaks passwords
        let dump = io.export_full_sql(true).unwrap();
        let vendors_pos = dump.find("CREATE TABLE vendors").unwrap();
        let invoices_pos = dump.find("CREATE TABLE invoices").unwrap();
        assert!(vendors_pos < invoices_pos);
        assert!(!dump.contains("password_hash"));

        // Snapshot export creates valid independent .tsr
        let snap_path = dir.path().join("snap.tsr");
        io.export_snapshot(&snap_path).unwrap();
        let reopened = PlaneAEngine::open(&snap_path).unwrap();
        assert_eq!(reopened.storage.scan_rows("invoices").unwrap().len(), 2);
    }

    #[tokio::test]
    async fn sql_file_import_handles_backticks_dry_run_and_acid_rollback() {
        let dir = tempdir().unwrap();
        let engine = Arc::new(PlaneAEngine::open(dir.path().join("sql_imp.tsr")).unwrap());
        let io = IoEngine::new(Arc::clone(&engine));

        let sql_dump = r#"
            /*!40101 SET NAMES utf8mb4 */;
            CREATE TABLE `products` (
                `id` TEXT PRIMARY KEY,
                `name` TEXT NOT NULL,
                `price` REAL NOT NULL CHECK (price > 0)
            );
            INSERT INTO `products` (`id`, `name`, `price`) VALUES
                ('p-1', 'Alpha Widget', 45.0),
                ('p-2', 'Beta Gadget', 120.5);
        "#;

        // 1. Dry-run succeeds without creating tables or committing rows
        let dry = io.import_sql(sql_dump, true).unwrap();
        assert!(dry.dry_run);
        assert!(dry.errors.is_empty());
        assert_eq!(dry.rows_processed, 2);
        assert_eq!(dry.rows_committed, 0);
        assert!(engine.schema.get_table("products").is_err());

        // 2. Real import commits table + rows atomically
        let live = io.import_sql(sql_dump, false).unwrap();
        assert!(!live.dry_run);
        assert!(live.errors.is_empty());
        assert_eq!(live.rows_committed, 2);

        // 3. Admin SQL Console accepts backtick-quoted SELECT cleanly
        let admin = SessionClaims {
            user_id: "adm-1".into(),
            email: "admin@test".into(),
            role_id: "admin".into(),
            is_admin: true,
            custom: HashMap::new(),
        };
        let qres = engine
            .query
            .execute_admin_sql(
                "SELECT `id`, `price` FROM `products` ORDER BY `price` DESC",
                &admin,
            )
            .await
            .unwrap();
        assert_eq!(qres.total_rows, 2);
        assert_eq!(qres.rows[0].get("id"), Some(&json!("p-2")));

        // 4. CHECK constraint violation rolls back the entire SQL insert batch
        let bad_sql = "INSERT INTO `products` (`id`, `name`, `price`) VALUES ('p-3', 'Ok', 10.0), ('p-4', 'Bad', -5.0);";
        let bad_rep = io.import_sql(bad_sql, false).unwrap();
        assert!(!bad_rep.errors.is_empty());
        assert_eq!(bad_rep.rows_committed, 0);
        assert_eq!(engine.storage.scan_rows("products").unwrap().len(), 2);

        // 5. Destructive DROP TABLE is blocked
        let drop_err = io.import_sql("DROP TABLE products;", false).unwrap_err();
        assert_eq!(drop_err.error_code(), "ERR_FORBIDDEN");
    }

    #[test]
    fn import_sql_file_handles_pkless_mysql_tables() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("pkless_import.tsr");
        let sql_path = dir.path().join("dump.sql");
        let dump = "\
CREATE TABLE `inventory_monthly_audit_test` (\n\
  `facility_id` int NOT NULL,\n\
  `item_name` varchar(100) NOT NULL\n\
) ENGINE=InnoDB;\n\
INSERT INTO `inventory_monthly_audit_test` (`facility_id`, `item_name`) VALUES (7, 'Gauze'), (7, 'Syringe'), (7, 'Gloves');\n";
        std::fs::write(&sql_path, dump).unwrap();

        let engine = Arc::new(PlaneAEngine::open(&db_path).unwrap());
        let io = IoEngine::new(Arc::clone(&engine));
        let report = io.import_sql_file(&sql_path, false).unwrap();
        assert_eq!(report.errors.len(), 0);
        assert_eq!(report.rows_committed, 3);
        assert_eq!(
            engine
                .storage
                .table_len("inventory_monthly_audit_test")
                .unwrap(),
            3
        );
    }

    #[tokio::test]
    async fn xlsx_roundtrip_export_and_import() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("xlsx_test.tsr");
        let engine = Arc::new(PlaneAEngine::open(&db_path).unwrap());
        engine
            .schema
            .apply_ddl(
                "CREATE TABLE items (id TEXT PRIMARY KEY, title TEXT NOT NULL, price REAL NOT NULL, in_stock BOOLEAN NOT NULL)",
            )
            .unwrap();
        let io = IoEngine::new(Arc::clone(&engine));
        let seed = "id,title,price,in_stock\ni-1,Widget,12.5,true\ni-2,Gadget,99.0,false\n";
        io.import_table("items", ImportFormat::Csv, seed.as_bytes(), false)
            .unwrap();

        let admin = SessionClaims {
            user_id: "adm-1".into(),
            email: "admin@test".into(),
            role_id: "admin".into(),
            is_admin: true,
            custom: HashMap::new(),
        };
        let xlsx_bytes = io.export_table_xlsx("items", &admin).await.unwrap();
        assert!(xlsx_bytes.starts_with(b"PK"));

        let db_path2 = dir.path().join("xlsx_import.tsr");
        let engine2 = Arc::new(PlaneAEngine::open(&db_path2).unwrap());
        engine2
            .schema
            .apply_ddl(
                "CREATE TABLE items (id TEXT PRIMARY KEY, title TEXT NOT NULL, price REAL NOT NULL, in_stock BOOLEAN NOT NULL)",
            )
            .unwrap();
        let io2 = IoEngine::new(Arc::clone(&engine2));
        let rep = io2.import_table_xlsx("items", &xlsx_bytes, false).unwrap();
        assert_eq!(rep.errors.len(), 0);
        assert_eq!(rep.rows_committed, 2);
        assert_eq!(engine2.storage.table_len("items").unwrap(), 2);
    }
}
