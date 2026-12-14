//! Plane A Virtual PostgreSQL Catalogs (`information_schema.*`, `pg_catalog.*`),
//! Real PostgreSQL Type OIDs, Scalar Shims (`version()`, `current_database()`, `current_schema()`,
//! `current_user`), and `SHOW` Compatibility Layer for `pgwire`.
//!
//! Security invariants:
//! - Strictly RBAC-sliced: non-admins ONLY see user tables in their role's `allowed_tables`.
//! - Reserved `_ai_*` system tables are NEVER exposed in `information_schema` or `pg_catalog`.
//! - Any user table referenced in a query passes through Plane A RBAC + `TableScan` RLS.
//! - Zero Plane B imports (Gate 1.1).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use async_trait::async_trait;
use datafusion::arrow::array::{Array, BooleanBuilder, Int64Builder, StringBuilder};
use datafusion::arrow::datatypes::{DataType as ArrowDataType, Field, Schema};
use datafusion::arrow::record_batch::RecordBatch;
use datafusion::catalog::SchemaProvider;
use datafusion::common::config::ConfigOptions;
use datafusion::common::tree_node::TreeNodeRecursion;
use datafusion::common::ScalarValue;
use datafusion::datasource::{MemTable, TableProvider, ViewTable};
use datafusion::logical_expr::{
    ColumnarValue, LogicalPlan, ScalarUDF, ScalarUDFImpl, Signature, Volatility,
};
use datafusion::optimizer::analyzer::inline_table_scan::InlineTableScan;
use datafusion::optimizer::AnalyzerRule;
use datafusion::prelude::{create_udf, SessionConfig, SessionContext};
use datafusion::sql::sqlparser::dialect::PostgreSqlDialect;
use datafusion::sql::sqlparser::parser::Parser;
use serde_json::Value as JsonValue;

use crate::contracts::{
    is_system_table, DataType, RbacGuard, RlsRewriter, RowMap, SessionClaims, TableSchema,
    TesseraError, TesseraResult,
};
use crate::query::engine::{
    build_arrow_schema, normalize_sql_dialect, record_batches_to_query_result,
};
use crate::query::PlaneAEngine;
use crate::rbac::{
    apply_column_masks_to_row, check_sql_denied_columns, effective_column_masks_for_table,
    masked_table_schema, schema_without_denied_columns, ColumnMaskMode,
};
use crate::schema::ViewDef;

// ============================================================================
// Real PostgreSQL Type OIDs & SQLSTATE Mapping
// ============================================================================

pub const PG_OID_BOOL: i32 = 16;
pub const PG_OID_BYTEA: i32 = 17;
pub const PG_OID_INT8: i32 = 20;
pub const PG_OID_INT4: i32 = 23;
pub const PG_OID_TEXT: i32 = 25;
pub const PG_OID_JSON: i32 = 114;
pub const PG_OID_FLOAT8: i32 = 701;
pub const PG_OID_TIMESTAMPTZ: i32 = 1184;

/// Typed column metadata emitted in PostgreSQL `RowDescription ('T')`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PgColumnMeta {
    pub name: String,
    pub type_oid: i32,
    pub type_len: i16,
}

/// Complete typed result of a `pgwire` query or returning DML statement.
#[derive(Debug, Clone)]
pub struct PgQueryOutput {
    pub columns: Vec<PgColumnMeta>,
    pub rows: Vec<RowMap>,
    pub command_tag: String,
}

/// Maps a Tessera `DataType` to its canonical PostgreSQL Type OID and wire `typlen`.
pub fn data_type_to_pg_oid(dt: &DataType) -> (i32, i16) {
    match dt {
        DataType::Boolean => (PG_OID_BOOL, 1),
        DataType::Blob => (PG_OID_BYTEA, -1),
        DataType::Integer => (PG_OID_INT8, 8),
        DataType::Text => (PG_OID_TEXT, -1),
        DataType::Json => (PG_OID_JSON, -1),
        DataType::Real => (PG_OID_FLOAT8, 8),
        DataType::Timestamp => (PG_OID_TIMESTAMPTZ, 8),
    }
}

/// Maps an Arrow `DataType` to a PostgreSQL Type OID and `typlen`.
pub fn arrow_type_to_pg_oid(dt: &ArrowDataType) -> (i32, i16) {
    match dt {
        ArrowDataType::Boolean => (PG_OID_BOOL, 1),
        ArrowDataType::Int8
        | ArrowDataType::Int16
        | ArrowDataType::Int32
        | ArrowDataType::Int64
        | ArrowDataType::UInt8
        | ArrowDataType::UInt16
        | ArrowDataType::UInt32
        | ArrowDataType::UInt64 => (PG_OID_INT8, 8),
        ArrowDataType::Float16 | ArrowDataType::Float32 | ArrowDataType::Float64 => {
            (PG_OID_FLOAT8, 8)
        }
        ArrowDataType::Binary | ArrowDataType::LargeBinary => (PG_OID_BYTEA, -1),
        ArrowDataType::Timestamp(_, _) | ArrowDataType::Date32 | ArrowDataType::Date64 => {
            (PG_OID_TIMESTAMPTZ, 8)
        }
        _ => (PG_OID_TEXT, -1),
    }
}

/// Maps a Tessera `DataType` to its PostgreSQL `information_schema.columns.data_type` / `udt_name`.
fn data_type_to_pg_names(dt: &DataType) -> (&'static str, &'static str) {
    match dt {
        DataType::Boolean => ("boolean", "bool"),
        DataType::Blob => ("bytea", "bytea"),
        DataType::Integer => ("bigint", "int8"),
        DataType::Text => ("text", "text"),
        DataType::Json => ("json", "json"),
        DataType::Real => ("double precision", "float8"),
        DataType::Timestamp => ("timestamp with time zone", "timestamptz"),
    }
}

/// Maps `TesseraError` variants to accurate PostgreSQL 5-character SQLSTATE codes.
pub fn error_to_pg_sqlstate(err: &TesseraError) -> &'static str {
    match err {
        TesseraError::UniqueViolation { .. } => "23505",
        TesseraError::ForeignKeyViolation { .. } => "23503",
        TesseraError::CheckViolation { .. } => "23514",
        TesseraError::NotNullViolation { .. } => "23502",
        TesseraError::RlsDenied { .. } | TesseraError::Forbidden(_) => "42501",
        TesseraError::Unauthorized(_) => "28000",
        TesseraError::NotFound(_) => "42P01",
        TesseraError::SchemaViolation { .. } => "22P02",
        TesseraError::InvalidInput(_) | TesseraError::QueryError(_) => "42601",
        _ => "XX000",
    }
}

const VIRTUAL_CATALOG_TABLES: &[&str] = &[
    "tables",
    "columns",
    "table_constraints",
    "key_column_usage",
    "views",
    "pg_tables",
    "pg_namespace",
    "pg_class",
    "pg_attribute",
    "pg_type",
    "pg_indexes",
    "pg_constraint",
];

fn is_virtual_catalog_table(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    VIRTUAL_CATALOG_TABLES.contains(&lower.as_str())
}

/// Handles `SHOW <param>` statements deterministically for Postgres driver & `psql` compatibility.
pub fn try_handle_show_command(sql: &str) -> Option<PgQueryOutput> {
    let trimmed = sql.trim().trim_end_matches(';').trim();
    let rest = trimmed
        .strip_prefix("SHOW ")
        .or_else(|| trimmed.strip_prefix("show "))
        .or_else(|| {
            if trimmed.len() >= 5 && trimmed[..5].eq_ignore_ascii_case("SHOW ") {
                Some(&trimmed[5..])
            } else {
                None
            }
        })?;

    let param = rest.trim().trim_matches('"').to_ascii_lowercase();
    let (col_name, value) = match param.as_str() {
        "server_version" => ("server_version", "16.0 (Tessera Plane A)"),
        "server_version_num" => ("server_version_num", "160000"),
        "standard_conforming_strings" => ("standard_conforming_strings", "on"),
        "transaction_isolation" | "transaction isolation level" => {
            ("transaction_isolation", "serializable")
        }
        "client_encoding" => ("client_encoding", "UTF8"),
        "server_encoding" => ("server_encoding", "UTF8"),
        "timezone" => ("TimeZone", "UTC"),
        "datestyle" => ("DateStyle", "ISO, MDY"),
        "search_path" => ("search_path", "\"$user\", public"),
        "is_superuser" => ("is_superuser", "off"),
        "integer_datetimes" => ("integer_datetimes", "on"),
        "max_identifier_length" => ("max_identifier_length", "63"),
        _ => return None,
    };

    let mut row = RowMap::new();
    row.insert(col_name.to_string(), JsonValue::String(value.to_string()));
    Some(PgQueryOutput {
        columns: vec![PgColumnMeta {
            name: col_name.to_string(),
            type_oid: PG_OID_TEXT,
            type_len: -1,
        }],
        rows: vec![row],
        command_tag: "SHOW".to_string(),
    })
}

/// Builds a deterministic synthetic OID for a table index so `pg_class.oid` and
/// `pg_attribute.attrelid` join cleanly across catalog queries.
fn table_oid(index: usize) -> i64 {
    16384 + (index as i64)
}

/// Replaces bare PostgreSQL session keywords (`current_user`, `session_user`, `current_catalog`)
/// outside single/double quotes with SQL string literals so DataFusion evaluates them natively.
fn normalize_pg_session_keywords(sql: &str, user_email: &str, db_name: &str) -> String {
    let mut out = String::with_capacity(sql.len() + 32);
    let chars: Vec<char> = sql.chars().collect();
    let len = chars.len();
    let mut i = 0;
    let mut in_single = false;
    let mut in_double = false;

    while i < len {
        let ch = chars[i];
        if ch == '\'' && !in_double {
            in_single = !in_single;
            out.push(ch);
            i += 1;
            continue;
        }
        if ch == '"' && !in_single {
            in_double = !in_double;
            out.push(ch);
            i += 1;
            continue;
        }
        if !in_single && !in_double && (ch.is_ascii_alphabetic() || ch == '_') {
            let start = i;
            while i < len && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            let lower = word.to_ascii_lowercase();
            // Do not replace if followed by '(' (function call syntax)
            let next_non_ws = chars[i..].iter().find(|c| !c.is_whitespace());
            let is_call = next_non_ws == Some(&'(');
            if !is_call {
                match lower.as_str() {
                    "current_user" | "session_user" => {
                        out.push('\'');
                        out.push_str(&user_email.replace('\'', "''"));
                        out.push('\'');
                        continue;
                    }
                    "current_catalog" => {
                        out.push('\'');
                        out.push_str(&db_name.replace('\'', "''"));
                        out.push('\'');
                        continue;
                    }
                    _ => {}
                }
            }
            out.push_str(&word);
            continue;
        }
        out.push(ch);
        i += 1;
    }
    strip_pg_catalog_fn_prefix(&out)
}

fn strip_pg_catalog_fn_prefix(sql: &str) -> String {
    let mut out = sql.to_string();
    for pat in [
        "pg_catalog.version(",
        "PG_CATALOG.VERSION(",
        "pg_catalog.current_schema(",
        "PG_CATALOG.CURRENT_SCHEMA(",
        "pg_catalog.current_database(",
        "PG_CATALOG.CURRENT_DATABASE(",
    ] {
        if let Some(short) = pat
            .strip_prefix("pg_catalog.")
            .or_else(|| pat.strip_prefix("PG_CATALOG."))
        {
            out = out.replace(pat, short);
        }
    }
    out
}

/// Executes a read-only `SELECT` / `WITH` / `SHOW` query over `pgwire` with full RBAC-sliced
/// `information_schema` & `pg_catalog` introspection, scalar PG shims, real PostgreSQL Type
/// OIDs, Plane A `TableScan` RLS, and optional uncommitted transaction overlay.
pub async fn execute_pg_select(
    engine: &PlaneAEngine,
    db_name: &str,
    raw_sql: &str,
    claims: &SessionClaims,
    tx_overlay: Option<&HashMap<String, BTreeMap<String, Option<RowMap>>>>,
) -> TesseraResult<PgQueryOutput> {
    if let Some(show_out) = try_handle_show_command(raw_sql) {
        return Ok(show_out);
    }

    let normalized = normalize_sql_dialect(raw_sql);
    let rewritten_kw = normalize_pg_session_keywords(normalized.trim(), &claims.email, db_name);
    let trimmed = rewritten_kw.trim().trim_end_matches(';').trim();
    if trimmed.is_empty() {
        return Err(TesseraError::InvalidInput("Empty SQL query".into()));
    }

    // Validate strictly read-only single SELECT/WITH statement
    let statements = Parser::parse_sql(&PostgreSqlDialect {}, trimmed)
        .map_err(|e| TesseraError::QueryError(format!("SQL syntax error: {e}")))?;
    if statements.len() != 1 {
        return Err(TesseraError::Forbidden(
            "Only a single SELECT statement is permitted here".into(),
        ));
    }
    if !matches!(
        statements[0],
        datafusion::sql::sqlparser::ast::Statement::Query(_)
    ) {
        return Err(TesseraError::Forbidden(
            "Expected read-only SELECT query".into(),
        ));
    }

    // Collect authorized user tables & views ONLY (never _ai_* system tables!)
    let db_schema = engine.schema.get_schema()?;
    let authorized_tables: Vec<TableSchema> = db_schema
        .tables
        .iter()
        .filter(|t| {
            !is_system_table(&t.name) && engine.rbac.authorize_table_read(claims, &t.name).is_ok()
        })
        .cloned()
        .collect();
    let authorized_views: Vec<ViewDef> = engine
        .schema
        .list_views()
        .unwrap_or_default()
        .into_iter()
        .filter(|v| {
            !is_system_table(&v.name)
                && !v.base_tables.is_empty()
                && v.base_tables.iter().all(|bt| {
                    !is_system_table(bt) && engine.rbac.authorize_table_read(claims, bt).is_ok()
                })
        })
        .collect();

    // Build a lightweight SessionContext registering:
    // 1. Authorized user tables (with optional transaction overlay applied) + authorized SQL views
    // 2. RBAC-sliced `information_schema` & `pg_catalog` virtual tables
    // 3. Scalar PostgreSQL shims (`version()`, `current_database()`, `current_schema()`, `pg_table_is_visible()`)
    let ctx = build_pg_session_context(
        engine,
        db_name,
        claims,
        &authorized_tables,
        &authorized_views,
        tx_overlay,
    )
    .await?;

    let df_stmt = ctx
        .state()
        .sql_to_statement(trimmed, "PostgreSQL")
        .map_err(|e| TesseraError::QueryError(format!("SQL parse error: {e}")))?;
    let unoptimized_plan = ctx.state().statement_to_plan(df_stmt).await.map_err(|e| {
        let msg = e.to_string();
        // If a non-admin referenced a real table outside their role's allowed_tables,
        // return ERR_FORBIDDEN (SQLSTATE 42501) instead of leaking table existence.
        if msg.contains("not found") {
            if let Some(denied) = detect_unauthorized_table_ref(engine, trimmed, claims) {
                return denied;
            }
        }
        TesseraError::QueryError(format!("SQL plan error: {msg}"))
    })?;

    // Inline virtual views into underlying `LogicalPlan::TableScan` leaves BEFORE RBAC + RLS!
    let unoptimized_plan = InlineTableScan::new()
        .analyze(unoptimized_plan, &ConfigOptions::default())
        .map_err(|e| TesseraError::QueryError(format!("View expansion error: {e}")))?;

    // Verify every TableScan in the logical plan is either a virtual catalog table OR an authorized user table
    let mut scan_tables: Vec<String> = Vec::new();
    let _ = unoptimized_plan.apply_with_subqueries(|node| {
        if let LogicalPlan::TableScan(scan) = node {
            let schema_qual = scan.table_name.schema().map(|s| s.to_ascii_lowercase());
            let tbl_name = scan.table_name.table().to_string();
            let is_cat = matches!(
                schema_qual.as_deref(),
                Some("information_schema") | Some("pg_catalog")
            ) || is_virtual_catalog_table(&tbl_name);
            if !is_cat {
                scan_tables.push(tbl_name);
            }
        }
        Ok(TreeNodeRecursion::Continue)
    });

    for tbl in &scan_tables {
        engine.rbac.authorize_table_read(claims, tbl)?;
    }

    // ITEM-07: Enforce `Deny` column guards on explicit references (including aliases & subqueries)
    let mut denied_cols: HashSet<String> = HashSet::new();
    if !claims.is_admin {
        let col_policies = engine.rbac.list_column_policies().unwrap_or_default();
        for tbl in &scan_tables {
            for (col, mode) in effective_column_masks_for_table(&col_policies, tbl, claims) {
                if mode == ColumnMaskMode::Deny {
                    denied_cols.insert(col);
                }
            }
        }
        if !denied_cols.is_empty() {
            check_sql_denied_columns(trimmed, &denied_cols, claims)?;
        }
    }

    // Apply Plane A Row-Level Security at every LogicalPlan::TableScan leaf for user tables
    let policies = engine.rbac.get_rls_policies(None)?;
    let rewritten = engine
        .rls
        .rewrite_logical_plan(unoptimized_plan, claims, &policies)?;

    let df = ctx
        .execute_logical_plan(rewritten)
        .await
        .map_err(|e| TesseraError::QueryError(format!("Query execution error: {e}")))?;

    let df_schema = df.schema().clone();
    let mut col_metas = build_pg_column_metas(&df_schema, &scan_tables, &authorized_tables);
    let col_names: Vec<String> = col_metas.iter().map(|c| c.name.clone()).collect();

    let batches = df
        .collect()
        .await
        .map_err(|e| TesseraError::QueryError(format!("Query collection error: {e}")))?;
    let mut qr = record_batches_to_query_result(&col_names, &batches)?;

    if !denied_cols.is_empty() {
        col_metas.retain(|c| !denied_cols.contains(&c.name.to_ascii_lowercase()));
        for row in &mut qr.rows {
            row.retain(|k, _| !denied_cols.contains(&k.to_ascii_lowercase()));
        }
    }

    Ok(PgQueryOutput {
        columns: col_metas,
        command_tag: format!("SELECT {}", qr.rows.len()),
        rows: qr.rows,
    })
}

/// Produces column metadata (`PgColumnMeta`) for `Describe ('D')` without executing the query.
pub async fn describe_pg_select(
    engine: &PlaneAEngine,
    db_name: &str,
    raw_sql: &str,
    claims: &SessionClaims,
) -> TesseraResult<Vec<PgColumnMeta>> {
    if let Some(show_out) = try_handle_show_command(raw_sql) {
        return Ok(show_out.columns);
    }
    let normalized = normalize_sql_dialect(raw_sql);
    let rewritten_kw = normalize_pg_session_keywords(normalized.trim(), &claims.email, db_name);
    let trimmed = rewritten_kw.trim().trim_end_matches(';').trim();

    let db_schema = engine.schema.get_schema()?;
    let authorized_tables: Vec<TableSchema> = db_schema
        .tables
        .iter()
        .filter(|t| {
            !is_system_table(&t.name) && engine.rbac.authorize_table_read(claims, &t.name).is_ok()
        })
        .cloned()
        .collect();
    let authorized_views: Vec<ViewDef> = engine
        .schema
        .list_views()
        .unwrap_or_default()
        .into_iter()
        .filter(|v| {
            !is_system_table(&v.name)
                && !v.base_tables.is_empty()
                && v.base_tables.iter().all(|bt| {
                    !is_system_table(bt) && engine.rbac.authorize_table_read(claims, bt).is_ok()
                })
        })
        .collect();

    let ctx = build_pg_session_context(
        engine,
        db_name,
        claims,
        &authorized_tables,
        &authorized_views,
        None,
    )
    .await?;
    let df_stmt = ctx
        .state()
        .sql_to_statement(trimmed, "PostgreSQL")
        .map_err(|e| TesseraError::QueryError(format!("SQL parse error: {e}")))?;
    let plan = ctx.state().statement_to_plan(df_stmt).await.map_err(|e| {
        if let Some(denied) = detect_unauthorized_table_ref(engine, trimmed, claims) {
            return denied;
        }
        TesseraError::QueryError(format!("SQL plan error: {e}"))
    })?;

    let plan = InlineTableScan::new()
        .analyze(plan, &ConfigOptions::default())
        .map_err(|e| TesseraError::QueryError(format!("View expansion error: {e}")))?;

    let mut scan_tables: Vec<String> = Vec::new();
    let _ = plan.apply_with_subqueries(|node| {
        if let LogicalPlan::TableScan(scan) = node {
            let tbl = scan.table_name.table().to_string();
            if !is_virtual_catalog_table(&tbl) {
                scan_tables.push(tbl);
            }
        }
        Ok(TreeNodeRecursion::Continue)
    });
    for tbl in &scan_tables {
        engine.rbac.authorize_table_read(claims, tbl)?;
    }

    Ok(build_pg_column_metas(
        plan.schema(),
        &scan_tables,
        &authorized_tables,
    ))
}

fn detect_unauthorized_table_ref(
    engine: &PlaneAEngine,
    sql: &str,
    claims: &SessionClaims,
) -> Option<TesseraError> {
    let lower = sql.to_ascii_lowercase();
    if lower.contains("_ai_") && !claims.is_admin {
        return Some(TesseraError::RlsDenied {
            table: "_ai_*".into(),
            role_id: claims.role_id.clone(),
            reason: "Access to internal system tables is prohibited".into(),
        });
    }
    if let Ok(schema) = engine.schema.get_schema() {
        for tbl in &schema.tables {
            if lower.contains(&tbl.name.to_ascii_lowercase()) {
                if let Err(err) = engine.rbac.authorize_table_read(claims, &tbl.name) {
                    return Some(err);
                }
            }
        }
    }
    if let Ok(views) = engine.schema.list_views() {
        for view in &views {
            if lower.contains(&view.name.to_ascii_lowercase()) {
                for bt in &view.base_tables {
                    if let Err(err) = engine.rbac.authorize_table_read(claims, bt) {
                        return Some(err);
                    }
                }
            }
        }
    }
    None
}

fn build_pg_column_metas(
    df_schema: &datafusion::common::DFSchema,
    scan_tables: &[String],
    authorized_tables: &[TableSchema],
) -> Vec<PgColumnMeta> {
    let mut metas = Vec::with_capacity(df_schema.fields().len());
    for (idx, field) in df_schema.fields().iter().enumerate() {
        let name = field.name().clone();
        // Prefer exact TableSchema column DataType (preserves TIMESTAMPTZ, JSON, BYTEA!)
        let qualifier_tbl = df_schema
            .qualified_field(idx)
            .0
            .map(|q| q.table().to_string());
        let schema_match = if let Some(ref qtbl) = qualifier_tbl {
            authorized_tables
                .iter()
                .find(|t| t.name.eq_ignore_ascii_case(qtbl))
                .and_then(|t| {
                    t.columns
                        .iter()
                        .find(|c| c.name.eq_ignore_ascii_case(&name))
                })
        } else if scan_tables.len() == 1 {
            authorized_tables
                .iter()
                .find(|t| t.name.eq_ignore_ascii_case(&scan_tables[0]))
                .and_then(|t| {
                    t.columns
                        .iter()
                        .find(|c| c.name.eq_ignore_ascii_case(&name))
                })
        } else {
            None
        };

        let (type_oid, type_len) = match schema_match {
            Some(col_def) => data_type_to_pg_oid(&col_def.data_type),
            None => arrow_type_to_pg_oid(field.data_type()),
        };

        metas.push(PgColumnMeta {
            name,
            type_oid,
            type_len,
        });
    }
    metas
}

async fn build_pg_session_context(
    engine: &PlaneAEngine,
    db_name: &str,
    claims: &SessionClaims,
    authorized_tables: &[TableSchema],
    authorized_views: &[ViewDef],
    tx_overlay: Option<&HashMap<String, BTreeMap<String, Option<RowMap>>>>,
) -> TesseraResult<SessionContext> {
    let config = SessionConfig::new().with_target_partitions(1);
    let ctx = SessionContext::new_with_config(config);

    // Register scalar PostgreSQL compatibility UDFs
    register_pg_scalar_udfs(&ctx, db_name);

    let col_policies = if claims.is_admin {
        Vec::new()
    } else {
        engine.rbac.list_column_policies().unwrap_or_default()
    };

    // Register ONLY authorized user tables into default `public` schema, masking protected columns
    // at the source MemTable boundary BEFORE DataFusion plans any aliases/views/expressions!
    let mut catalog_visible_tables: Vec<TableSchema> = Vec::with_capacity(authorized_tables.len());
    for tbl in authorized_tables {
        let tkey = tbl.name.to_ascii_lowercase();
        let maybe_overlay = tx_overlay.and_then(|m| m.get(&tkey));

        let mut rows: Vec<RowMap> = if let Some(ov) = maybe_overlay {
            let mut merged: BTreeMap<String, RowMap> =
                engine.storage.scan_rows(&tbl.name)?.into_iter().collect();
            for (pk, maybe_row) in ov {
                match maybe_row {
                    Some(r) => {
                        merged.insert(pk.clone(), r.clone());
                    }
                    None => {
                        merged.remove(pk);
                    }
                }
            }
            merged.into_values().collect()
        } else {
            engine
                .storage
                .scan_rows(&tbl.name)?
                .into_iter()
                .map(|(_, r)| r)
                .collect()
        };

        let masks = effective_column_masks_for_table(&col_policies, &tbl.name, claims);
        let effective_tbl = if masks.is_empty() {
            tbl.clone()
        } else {
            for r in &mut rows {
                apply_column_masks_to_row(r, &masks, false);
            }
            masked_table_schema(tbl, &masks)
        };
        catalog_visible_tables.push(schema_without_denied_columns(tbl, &masks));

        let mem = build_user_memtable(&effective_tbl, &rows)?;
        ctx.register_table(&tbl.name, mem)
            .map_err(|e| TesseraError::QueryError(e.to_string()))?;
    }

    // Register ONLY RBAC-authorized virtual SQL views as DataFusion ViewTables
    if !authorized_views.is_empty() {
        let mut pending: Vec<&ViewDef> = authorized_views.iter().collect();
        for _pass in 0..4 {
            if pending.is_empty() {
                break;
            }
            let mut next_pending = Vec::new();
            for v in pending {
                let view_sql = normalize_sql_dialect(&v.sql);
                if let Ok(stmt) = ctx.state().sql_to_statement(view_sql.trim(), "PostgreSQL") {
                    if let Ok(plan) = ctx.state().statement_to_plan(stmt).await {
                        if let Ok(inlined) =
                            InlineTableScan::new().analyze(plan, &ConfigOptions::default())
                        {
                            if let Ok(vt) = ViewTable::try_new(inlined, Some(v.sql.clone())) {
                                let _ = ctx.register_table(&v.name, Arc::new(vt));
                                continue;
                            }
                        }
                    }
                }
                next_pending.push(v);
            }
            pending = next_pending;
        }
    }

    // Build and register RBAC-sliced `information_schema` & `pg_catalog` schemas
    let catalog = ctx
        .catalog("datafusion")
        .ok_or_else(|| TesseraError::Internal("Default DataFusion catalog missing".into()))?;

    let mut info_tables: HashMap<String, Arc<dyn TableProvider>> = HashMap::new();
    info_tables.insert(
        "tables".into(),
        build_info_schema_tables(db_name, authorized_tables)?,
    );
    info_tables.insert(
        "columns".into(),
        build_info_schema_columns(db_name, &catalog_visible_tables)?,
    );
    info_tables.insert(
        "table_constraints".into(),
        build_info_schema_constraints(db_name, authorized_tables)?,
    );
    info_tables.insert(
        "key_column_usage".into(),
        build_info_schema_key_column_usage(db_name, authorized_tables)?,
    );
    info_tables.insert(
        "views".into(),
        build_info_schema_views(db_name, authorized_views)?,
    );
    let _ = catalog.register_schema(
        "information_schema",
        Arc::new(StaticSchemaProvider {
            tables: info_tables,
        }),
    );

    let pg_tables = build_pg_tables(engine, authorized_tables)?;
    let pg_namespace = build_pg_namespace()?;
    let pg_class = build_pg_class(engine, authorized_tables, authorized_views)?;
    let pg_attribute = build_pg_attribute(&catalog_visible_tables)?;
    let pg_type = build_pg_type()?;
    let pg_indexes = build_pg_indexes(engine, authorized_tables)?;
    let pg_constraint = build_pg_constraint(authorized_tables)?;

    let mut pg_cat_tables: HashMap<String, Arc<dyn TableProvider>> = HashMap::new();
    for (name, provider) in [
        ("pg_tables", Arc::clone(&pg_tables)),
        ("pg_namespace", Arc::clone(&pg_namespace)),
        ("pg_class", Arc::clone(&pg_class)),
        ("pg_attribute", Arc::clone(&pg_attribute)),
        ("pg_type", Arc::clone(&pg_type)),
        ("pg_indexes", Arc::clone(&pg_indexes)),
        ("pg_constraint", Arc::clone(&pg_constraint)),
    ] {
        pg_cat_tables.insert(name.into(), Arc::clone(&provider));
        // Also expose pg_* catalog views unqualified (matching PostgreSQL implicit search_path!)
        let _ = ctx.register_table(name, provider);
    }
    let _ = catalog.register_schema(
        "pg_catalog",
        Arc::new(StaticSchemaProvider {
            tables: pg_cat_tables,
        }),
    );

    Ok(ctx)
}

#[derive(Debug)]
struct StaticSchemaProvider {
    tables: HashMap<String, Arc<dyn TableProvider>>,
}

#[async_trait]
impl SchemaProvider for StaticSchemaProvider {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn table_names(&self) -> Vec<String> {
        self.tables.keys().cloned().collect()
    }

    async fn table(&self, name: &str) -> datafusion::error::Result<Option<Arc<dyn TableProvider>>> {
        Ok(self.tables.get(&name.to_ascii_lowercase()).cloned())
    }

    fn table_exist(&self, name: &str) -> bool {
        self.tables.contains_key(&name.to_ascii_lowercase())
    }
}

#[derive(Debug)]
struct NullaryTextUdf {
    name: String,
    value: String,
    signature: Signature,
}

impl NullaryTextUdf {
    fn new(name: impl Into<String>, value: impl Into<String>, volatility: Volatility) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
            signature: Signature::exact(vec![], volatility),
        }
    }
}

impl ScalarUDFImpl for NullaryTextUdf {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn name(&self) -> &str {
        &self.name
    }

    fn signature(&self) -> &Signature {
        &self.signature
    }

    fn return_type(
        &self,
        _arg_types: &[ArrowDataType],
    ) -> datafusion::error::Result<ArrowDataType> {
        Ok(ArrowDataType::Utf8)
    }

    fn invoke(&self, _args: &[ColumnarValue]) -> datafusion::error::Result<ColumnarValue> {
        Ok(ColumnarValue::Scalar(ScalarValue::Utf8(Some(
            self.value.clone(),
        ))))
    }

    fn invoke_no_args(&self, _number_rows: usize) -> datafusion::error::Result<ColumnarValue> {
        Ok(ColumnarValue::Scalar(ScalarValue::Utf8(Some(
            self.value.clone(),
        ))))
    }
}

fn register_pg_scalar_udfs(ctx: &SessionContext, db_name: &str) {
    ctx.register_udf(ScalarUDF::new_from_impl(NullaryTextUdf::new(
        "version",
        "PostgreSQL 16.0 (Tessera Plane A)",
        Volatility::Immutable,
    )));
    ctx.register_udf(ScalarUDF::new_from_impl(NullaryTextUdf::new(
        "current_database",
        db_name,
        Volatility::Stable,
    )));
    ctx.register_udf(ScalarUDF::new_from_impl(NullaryTextUdf::new(
        "current_schema",
        "public",
        Volatility::Stable,
    )));

    let visible_udf = create_udf(
        "pg_table_is_visible",
        vec![ArrowDataType::Int64],
        ArrowDataType::Boolean,
        Volatility::Stable,
        Arc::new(|args: &[ColumnarValue]| match args.first() {
            Some(ColumnarValue::Array(a)) => {
                let mut b = BooleanBuilder::with_capacity(a.len());
                for _ in 0..a.len() {
                    b.append_value(true);
                }
                Ok(ColumnarValue::Array(Arc::new(b.finish())))
            }
            _ => Ok(ColumnarValue::Scalar(ScalarValue::Boolean(Some(true)))),
        }),
    );
    ctx.register_udf(visible_udf);
}

fn build_user_memtable(
    tbl: &TableSchema,
    rows: &[RowMap],
) -> TesseraResult<Arc<dyn TableProvider>> {
    let arrow_schema = build_arrow_schema(tbl);
    if rows.is_empty() {
        let mem = MemTable::try_new(arrow_schema, vec![vec![]])
            .map_err(|e| TesseraError::QueryError(e.to_string()))?;
        return Ok(Arc::new(mem));
    }
    let (_, maybe_batch) = crate::query::engine::query_result_to_record_batch(
        Some(tbl),
        &crate::contracts::QueryResult {
            columns: tbl.columns.iter().map(|c| c.name.clone()).collect(),
            rows: rows.to_vec(),
            total_rows: rows.len(),
        },
    )?;
    let partitions = match maybe_batch {
        Some(b) => vec![vec![b]],
        None => vec![vec![]],
    };
    let mem = MemTable::try_new(arrow_schema, partitions)
        .map_err(|e| TesseraError::QueryError(e.to_string()))?;
    Ok(Arc::new(mem))
}

fn str_col(vals: &[Option<String>]) -> Arc<dyn Array> {
    let mut b = StringBuilder::new();
    for v in vals {
        match v {
            Some(s) => b.append_value(s),
            None => b.append_null(),
        }
    }
    Arc::new(b.finish())
}

fn i64_col(vals: &[i64]) -> Arc<dyn Array> {
    let mut b = Int64Builder::with_capacity(vals.len());
    for v in vals {
        b.append_value(*v);
    }
    Arc::new(b.finish())
}

fn bool_col(vals: &[bool]) -> Arc<dyn Array> {
    let mut b = BooleanBuilder::with_capacity(vals.len());
    for v in vals {
        b.append_value(*v);
    }
    Arc::new(b.finish())
}

fn make_memtable(
    fields: Vec<Field>,
    arrays: Vec<Arc<dyn Array>>,
    row_count: usize,
) -> TesseraResult<Arc<dyn TableProvider>> {
    let schema = Arc::new(Schema::new(fields));
    let partitions = if row_count == 0 {
        vec![vec![]]
    } else {
        let batch = RecordBatch::try_new(Arc::clone(&schema), arrays)
            .map_err(|e| TesseraError::QueryError(e.to_string()))?;
        vec![vec![batch]]
    };
    let mem = MemTable::try_new(schema, partitions)
        .map_err(|e| TesseraError::QueryError(e.to_string()))?;
    Ok(Arc::new(mem))
}

fn build_info_schema_tables(
    db_name: &str,
    tables: &[TableSchema],
) -> TesseraResult<Arc<dyn TableProvider>> {
    let mut cat = Vec::new();
    let mut sch = Vec::new();
    let mut name = Vec::new();
    let mut ty = Vec::new();
    for t in tables {
        cat.push(Some(db_name.to_string()));
        sch.push(Some("public".to_string()));
        name.push(Some(t.name.clone()));
        ty.push(Some("BASE TABLE".to_string()));
    }
    make_memtable(
        vec![
            Field::new("table_catalog", ArrowDataType::Utf8, true),
            Field::new("table_schema", ArrowDataType::Utf8, true),
            Field::new("table_name", ArrowDataType::Utf8, true),
            Field::new("table_type", ArrowDataType::Utf8, true),
        ],
        vec![str_col(&cat), str_col(&sch), str_col(&name), str_col(&ty)],
        tables.len(),
    )
}

fn build_info_schema_columns(
    db_name: &str,
    tables: &[TableSchema],
) -> TesseraResult<Arc<dyn TableProvider>> {
    let mut cat = Vec::new();
    let mut sch = Vec::new();
    let mut tname = Vec::new();
    let mut cname = Vec::new();
    let mut pos = Vec::new();
    let mut def = Vec::new();
    let mut nullable = Vec::new();
    let mut dtype = Vec::new();
    let mut udt = Vec::new();

    for t in tables {
        for (i, c) in t.columns.iter().enumerate() {
            let (pg_ty, pg_udt) = data_type_to_pg_names(&c.data_type);
            cat.push(Some(db_name.to_string()));
            sch.push(Some("public".to_string()));
            tname.push(Some(t.name.clone()));
            cname.push(Some(c.name.clone()));
            pos.push((i + 1) as i64);
            def.push(c.default_expr.clone());
            nullable.push(Some(if c.nullable { "YES" } else { "NO" }.to_string()));
            dtype.push(Some(pg_ty.to_string()));
            udt.push(Some(pg_udt.to_string()));
        }
    }
    let n = cname.len();
    make_memtable(
        vec![
            Field::new("table_catalog", ArrowDataType::Utf8, true),
            Field::new("table_schema", ArrowDataType::Utf8, true),
            Field::new("table_name", ArrowDataType::Utf8, true),
            Field::new("column_name", ArrowDataType::Utf8, true),
            Field::new("ordinal_position", ArrowDataType::Int64, false),
            Field::new("column_default", ArrowDataType::Utf8, true),
            Field::new("is_nullable", ArrowDataType::Utf8, true),
            Field::new("data_type", ArrowDataType::Utf8, true),
            Field::new("udt_name", ArrowDataType::Utf8, true),
        ],
        vec![
            str_col(&cat),
            str_col(&sch),
            str_col(&tname),
            str_col(&cname),
            i64_col(&pos),
            str_col(&def),
            str_col(&nullable),
            str_col(&dtype),
            str_col(&udt),
        ],
        n,
    )
}

fn build_info_schema_constraints(
    db_name: &str,
    tables: &[TableSchema],
) -> TesseraResult<Arc<dyn TableProvider>> {
    let mut ccat = Vec::new();
    let mut csch = Vec::new();
    let mut cname = Vec::new();
    let mut tcat = Vec::new();
    let mut tsch = Vec::new();
    let mut tname = Vec::new();
    let mut ctype = Vec::new();

    for t in tables {
        for c in &t.columns {
            if c.primary_key {
                ccat.push(Some(db_name.to_string()));
                csch.push(Some("public".to_string()));
                cname.push(Some(format!("{}_pkey", t.name)));
                tcat.push(Some(db_name.to_string()));
                tsch.push(Some("public".to_string()));
                tname.push(Some(t.name.clone()));
                ctype.push(Some("PRIMARY KEY".to_string()));
            } else if c.unique {
                ccat.push(Some(db_name.to_string()));
                csch.push(Some("public".to_string()));
                cname.push(Some(format!("{}_{}_key", t.name, c.name)));
                tcat.push(Some(db_name.to_string()));
                tsch.push(Some("public".to_string()));
                tname.push(Some(t.name.clone()));
                ctype.push(Some("UNIQUE".to_string()));
            }
        }
        for fk in &t.foreign_keys {
            ccat.push(Some(db_name.to_string()));
            csch.push(Some("public".to_string()));
            cname.push(Some(format!("{}_{}_fkey", t.name, fk.column)));
            tcat.push(Some(db_name.to_string()));
            tsch.push(Some("public".to_string()));
            tname.push(Some(t.name.clone()));
            ctype.push(Some("FOREIGN KEY".to_string()));
        }
        for chk in &t.check_constraints {
            ccat.push(Some(db_name.to_string()));
            csch.push(Some("public".to_string()));
            cname.push(Some(chk.name.clone()));
            tcat.push(Some(db_name.to_string()));
            tsch.push(Some("public".to_string()));
            tname.push(Some(t.name.clone()));
            ctype.push(Some("CHECK".to_string()));
        }
    }
    let n = cname.len();
    make_memtable(
        vec![
            Field::new("constraint_catalog", ArrowDataType::Utf8, true),
            Field::new("constraint_schema", ArrowDataType::Utf8, true),
            Field::new("constraint_name", ArrowDataType::Utf8, true),
            Field::new("table_catalog", ArrowDataType::Utf8, true),
            Field::new("table_schema", ArrowDataType::Utf8, true),
            Field::new("table_name", ArrowDataType::Utf8, true),
            Field::new("constraint_type", ArrowDataType::Utf8, true),
        ],
        vec![
            str_col(&ccat),
            str_col(&csch),
            str_col(&cname),
            str_col(&tcat),
            str_col(&tsch),
            str_col(&tname),
            str_col(&ctype),
        ],
        n,
    )
}

fn build_info_schema_key_column_usage(
    db_name: &str,
    tables: &[TableSchema],
) -> TesseraResult<Arc<dyn TableProvider>> {
    let mut ccat = Vec::new();
    let mut csch = Vec::new();
    let mut cname = Vec::new();
    let mut tcat = Vec::new();
    let mut tsch = Vec::new();
    let mut tname = Vec::new();
    let mut col = Vec::new();
    let mut pos = Vec::new();

    for t in tables {
        for c in &t.columns {
            if c.primary_key || c.unique {
                ccat.push(Some(db_name.to_string()));
                csch.push(Some("public".to_string()));
                cname.push(Some(if c.primary_key {
                    format!("{}_pkey", t.name)
                } else {
                    format!("{}_{}_key", t.name, c.name)
                }));
                tcat.push(Some(db_name.to_string()));
                tsch.push(Some("public".to_string()));
                tname.push(Some(t.name.clone()));
                col.push(Some(c.name.clone()));
                pos.push(1);
            }
        }
        for fk in &t.foreign_keys {
            ccat.push(Some(db_name.to_string()));
            csch.push(Some("public".to_string()));
            cname.push(Some(format!("{}_{}_fkey", t.name, fk.column)));
            tcat.push(Some(db_name.to_string()));
            tsch.push(Some("public".to_string()));
            tname.push(Some(t.name.clone()));
            col.push(Some(fk.column.clone()));
            pos.push(1);
        }
    }
    let n = cname.len();
    make_memtable(
        vec![
            Field::new("constraint_catalog", ArrowDataType::Utf8, true),
            Field::new("constraint_schema", ArrowDataType::Utf8, true),
            Field::new("constraint_name", ArrowDataType::Utf8, true),
            Field::new("table_catalog", ArrowDataType::Utf8, true),
            Field::new("table_schema", ArrowDataType::Utf8, true),
            Field::new("table_name", ArrowDataType::Utf8, true),
            Field::new("column_name", ArrowDataType::Utf8, true),
            Field::new("ordinal_position", ArrowDataType::Int64, false),
        ],
        vec![
            str_col(&ccat),
            str_col(&csch),
            str_col(&cname),
            str_col(&tcat),
            str_col(&tsch),
            str_col(&tname),
            str_col(&col),
            i64_col(&pos),
        ],
        n,
    )
}

fn build_info_schema_views(
    db_name: &str,
    views: &[ViewDef],
) -> TesseraResult<Arc<dyn TableProvider>> {
    let mut tcat = Vec::with_capacity(views.len());
    let mut tsch = Vec::with_capacity(views.len());
    let mut tname = Vec::with_capacity(views.len());
    let mut vdef = Vec::with_capacity(views.len());
    for v in views {
        tcat.push(Some(db_name.to_string()));
        tsch.push(Some("public".to_string()));
        tname.push(Some(v.name.clone()));
        vdef.push(Some(v.sql.clone()));
    }
    make_memtable(
        vec![
            Field::new("table_catalog", ArrowDataType::Utf8, true),
            Field::new("table_schema", ArrowDataType::Utf8, true),
            Field::new("table_name", ArrowDataType::Utf8, true),
            Field::new("view_definition", ArrowDataType::Utf8, true),
        ],
        vec![
            str_col(&tcat),
            str_col(&tsch),
            str_col(&tname),
            str_col(&vdef),
        ],
        views.len(),
    )
}

fn build_pg_tables(
    engine: &PlaneAEngine,
    tables: &[TableSchema],
) -> TesseraResult<Arc<dyn TableProvider>> {
    let all_policies = engine.rbac.get_rls_policies(None).unwrap_or_default();
    let rls_tables: HashSet<String> = all_policies
        .iter()
        .map(|p| p.table_name.to_ascii_lowercase())
        .collect();

    let mut sch = Vec::new();
    let mut name = Vec::new();
    let mut owner = Vec::new();
    let mut ts = Vec::new();
    let mut has_idx = Vec::new();
    let mut has_rules = Vec::new();
    let mut has_trig = Vec::new();
    let mut rowsec = Vec::new();

    for t in tables {
        let idxs = engine
            .indexes
            .list_indexes_for_table(&t.name)
            .unwrap_or_default();
        sch.push(Some("public".to_string()));
        name.push(Some(t.name.clone()));
        owner.push(Some("tessera".to_string()));
        ts.push(None);
        has_idx.push(!idxs.is_empty());
        has_rules.push(false);
        has_trig.push(false);
        rowsec.push(rls_tables.contains(&t.name.to_ascii_lowercase()));
    }
    make_memtable(
        vec![
            Field::new("schemaname", ArrowDataType::Utf8, true),
            Field::new("tablename", ArrowDataType::Utf8, true),
            Field::new("tableowner", ArrowDataType::Utf8, true),
            Field::new("tablespace", ArrowDataType::Utf8, true),
            Field::new("hasindexes", ArrowDataType::Boolean, false),
            Field::new("hasrules", ArrowDataType::Boolean, false),
            Field::new("hastriggers", ArrowDataType::Boolean, false),
            Field::new("rowsecurity", ArrowDataType::Boolean, false),
        ],
        vec![
            str_col(&sch),
            str_col(&name),
            str_col(&owner),
            str_col(&ts),
            bool_col(&has_idx),
            bool_col(&has_rules),
            bool_col(&has_trig),
            bool_col(&rowsec),
        ],
        tables.len(),
    )
}

fn build_pg_namespace() -> TesseraResult<Arc<dyn TableProvider>> {
    make_memtable(
        vec![
            Field::new("oid", ArrowDataType::Int64, false),
            Field::new("nspname", ArrowDataType::Utf8, true),
            Field::new("nspowner", ArrowDataType::Int64, false),
        ],
        vec![
            i64_col(&[11, 2200, 13000]),
            str_col(&[
                Some("pg_catalog".into()),
                Some("public".into()),
                Some("information_schema".into()),
            ]),
            i64_col(&[10, 10, 10]),
        ],
        3,
    )
}

fn build_pg_class(
    engine: &PlaneAEngine,
    tables: &[TableSchema],
    views: &[ViewDef],
) -> TesseraResult<Arc<dyn TableProvider>> {
    let all_policies = engine.rbac.get_rls_policies(None).unwrap_or_default();
    let rls_tables: HashSet<String> = all_policies
        .iter()
        .map(|p| p.table_name.to_ascii_lowercase())
        .collect();

    let mut oids = Vec::new();
    let mut names = Vec::new();
    let mut ns = Vec::new();
    let mut kinds = Vec::new();
    let mut owners = Vec::new();
    let mut tuples = Vec::new();
    let mut has_idx = Vec::new();
    let mut rowsec = Vec::new();

    for (i, t) in tables.iter().enumerate() {
        let idxs = engine
            .indexes
            .list_indexes_for_table(&t.name)
            .unwrap_or_default();
        let count = engine.storage.count_entries(&t.name).unwrap_or(0) as i64;
        oids.push(table_oid(i));
        names.push(Some(t.name.clone()));
        ns.push(2200i64); // public
        kinds.push(Some("r".to_string()));
        owners.push(10i64);
        tuples.push(count);
        has_idx.push(!idxs.is_empty());
        rowsec.push(rls_tables.contains(&t.name.to_ascii_lowercase()));
    }

    for (vi, v) in views.iter().enumerate() {
        oids.push(32000 + vi as i64);
        names.push(Some(v.name.clone()));
        ns.push(2200i64); // public
        kinds.push(Some("v".to_string()));
        owners.push(10i64);
        tuples.push(0);
        has_idx.push(false);
        rowsec.push(
            v.base_tables
                .iter()
                .any(|bt| rls_tables.contains(&bt.to_ascii_lowercase())),
        );
    }

    let total = tables.len() + views.len();
    make_memtable(
        vec![
            Field::new("oid", ArrowDataType::Int64, false),
            Field::new("relname", ArrowDataType::Utf8, true),
            Field::new("relnamespace", ArrowDataType::Int64, false),
            Field::new("relkind", ArrowDataType::Utf8, true),
            Field::new("relowner", ArrowDataType::Int64, false),
            Field::new("reltuples", ArrowDataType::Int64, false),
            Field::new("relhasindex", ArrowDataType::Boolean, false),
            Field::new("relrowsecurity", ArrowDataType::Boolean, false),
        ],
        vec![
            i64_col(&oids),
            str_col(&names),
            i64_col(&ns),
            str_col(&kinds),
            i64_col(&owners),
            i64_col(&tuples),
            bool_col(&has_idx),
            bool_col(&rowsec),
        ],
        total,
    )
}

fn build_pg_attribute(tables: &[TableSchema]) -> TesseraResult<Arc<dyn TableProvider>> {
    let mut relids = Vec::new();
    let mut names = Vec::new();
    let mut typids = Vec::new();
    let mut nums = Vec::new();
    let mut notnull = Vec::new();
    let mut dropped = Vec::new();

    for (ti, t) in tables.iter().enumerate() {
        let oid = table_oid(ti);
        for (ci, c) in t.columns.iter().enumerate() {
            let (pg_oid, _) = data_type_to_pg_oid(&c.data_type);
            relids.push(oid);
            names.push(Some(c.name.clone()));
            typids.push(pg_oid as i64);
            nums.push((ci + 1) as i64);
            notnull.push(!c.nullable);
            dropped.push(false);
        }
    }
    let n = names.len();
    make_memtable(
        vec![
            Field::new("attrelid", ArrowDataType::Int64, false),
            Field::new("attname", ArrowDataType::Utf8, true),
            Field::new("atttypid", ArrowDataType::Int64, false),
            Field::new("attnum", ArrowDataType::Int64, false),
            Field::new("attnotnull", ArrowDataType::Boolean, false),
            Field::new("attisdropped", ArrowDataType::Boolean, false),
        ],
        vec![
            i64_col(&relids),
            str_col(&names),
            i64_col(&typids),
            i64_col(&nums),
            bool_col(&notnull),
            bool_col(&dropped),
        ],
        n,
    )
}

fn build_pg_type() -> TesseraResult<Arc<dyn TableProvider>> {
    let rows: &[(i64, &str, i64, i64)] = &[
        (PG_OID_BOOL as i64, "bool", 1, 1000),
        (PG_OID_BYTEA as i64, "bytea", -1, 1001),
        (PG_OID_INT8 as i64, "int8", 8, 1016),
        (PG_OID_INT4 as i64, "int4", 4, 1007),
        (PG_OID_TEXT as i64, "text", -1, 1009),
        (PG_OID_JSON as i64, "json", -1, 199),
        (PG_OID_FLOAT8 as i64, "float8", 8, 1022),
        (PG_OID_TIMESTAMPTZ as i64, "timestamptz", 8, 1185),
    ];
    let oids: Vec<i64> = rows.iter().map(|r| r.0).collect();
    let names: Vec<Option<String>> = rows.iter().map(|r| Some(r.1.to_string())).collect();
    let ns: Vec<i64> = vec![11; rows.len()];
    let lens: Vec<i64> = rows.iter().map(|r| r.2).collect();
    let tys: Vec<Option<String>> = vec![Some("b".to_string()); rows.len()];
    let typarrays: Vec<i64> = rows.iter().map(|r| r.3).collect();
    let zeros: Vec<i64> = vec![0; rows.len()];
    let not_nulls: Vec<bool> = vec![false; rows.len()];
    let delims: Vec<Option<String>> = vec![Some(",".to_string()); rows.len()];

    make_memtable(
        vec![
            Field::new("oid", ArrowDataType::Int64, false),
            Field::new("typname", ArrowDataType::Utf8, true),
            Field::new("typnamespace", ArrowDataType::Int64, false),
            Field::new("typlen", ArrowDataType::Int64, false),
            Field::new("typtype", ArrowDataType::Utf8, true),
            Field::new("typarray", ArrowDataType::Int64, false),
            Field::new("typbasetype", ArrowDataType::Int64, false),
            Field::new("typelem", ArrowDataType::Int64, false),
            Field::new("typrelid", ArrowDataType::Int64, false),
            Field::new("typndims", ArrowDataType::Int64, false),
            Field::new("typcollation", ArrowDataType::Int64, false),
            Field::new("typnotnull", ArrowDataType::Boolean, false),
            Field::new("typdelim", ArrowDataType::Utf8, true),
        ],
        vec![
            i64_col(&oids),
            str_col(&names),
            i64_col(&ns),
            i64_col(&lens),
            str_col(&tys),
            i64_col(&typarrays),
            i64_col(&zeros),
            i64_col(&zeros),
            i64_col(&zeros),
            i64_col(&zeros),
            i64_col(&zeros),
            bool_col(&not_nulls),
            str_col(&delims),
        ],
        rows.len(),
    )
}

fn build_pg_indexes(
    engine: &PlaneAEngine,
    tables: &[TableSchema],
) -> TesseraResult<Arc<dyn TableProvider>> {
    let mut sch = Vec::new();
    let mut tname = Vec::new();
    let mut iname = Vec::new();
    let mut ts = Vec::new();
    let mut def = Vec::new();

    for t in tables {
        let idxs = engine
            .indexes
            .list_indexes_for_table(&t.name)
            .unwrap_or_default();
        for idx in idxs {
            let uniq = if idx.unique { "UNIQUE " } else { "" };
            sch.push(Some("public".to_string()));
            tname.push(Some(t.name.clone()));
            iname.push(Some(idx.name.clone()));
            ts.push(None);
            def.push(Some(format!(
                "CREATE {uniq}INDEX {} ON public.{} USING btree ({})",
                idx.name,
                t.name,
                idx.columns.join(", ")
            )));
        }
    }
    let n = iname.len();
    make_memtable(
        vec![
            Field::new("schemaname", ArrowDataType::Utf8, true),
            Field::new("tablename", ArrowDataType::Utf8, true),
            Field::new("indexname", ArrowDataType::Utf8, true),
            Field::new("tablespace", ArrowDataType::Utf8, true),
            Field::new("indexdef", ArrowDataType::Utf8, true),
        ],
        vec![
            str_col(&sch),
            str_col(&tname),
            str_col(&iname),
            str_col(&ts),
            str_col(&def),
        ],
        n,
    )
}

fn build_pg_constraint(tables: &[TableSchema]) -> TesseraResult<Arc<dyn TableProvider>> {
    let oid_by_name: HashMap<String, i64> = tables
        .iter()
        .enumerate()
        .map(|(i, t)| (t.name.to_ascii_lowercase(), table_oid(i)))
        .collect();

    let mut oids = Vec::new();
    let mut names = Vec::new();
    let mut ns = Vec::new();
    let mut types = Vec::new();
    let mut relids = Vec::new();
    let mut frelids = Vec::new();
    let mut next_oid = 32768i64;

    for (ti, t) in tables.iter().enumerate() {
        let relid = table_oid(ti);
        for c in &t.columns {
            if c.primary_key {
                oids.push(next_oid);
                next_oid += 1;
                names.push(Some(format!("{}_pkey", t.name)));
                ns.push(2200);
                types.push(Some("p".to_string()));
                relids.push(relid);
                frelids.push(0);
            } else if c.unique {
                oids.push(next_oid);
                next_oid += 1;
                names.push(Some(format!("{}_{}_key", t.name, c.name)));
                ns.push(2200);
                types.push(Some("u".to_string()));
                relids.push(relid);
                frelids.push(0);
            }
        }
        for fk in &t.foreign_keys {
            oids.push(next_oid);
            next_oid += 1;
            names.push(Some(format!("{}_{}_fkey", t.name, fk.column)));
            ns.push(2200);
            types.push(Some("f".to_string()));
            relids.push(relid);
            frelids.push(
                *oid_by_name
                    .get(&fk.ref_table.to_ascii_lowercase())
                    .unwrap_or(&0),
            );
        }
        for chk in &t.check_constraints {
            oids.push(next_oid);
            next_oid += 1;
            names.push(Some(chk.name.clone()));
            ns.push(2200);
            types.push(Some("c".to_string()));
            relids.push(relid);
            frelids.push(0);
        }
    }

    let n = names.len();
    make_memtable(
        vec![
            Field::new("oid", ArrowDataType::Int64, false),
            Field::new("conname", ArrowDataType::Utf8, true),
            Field::new("connamespace", ArrowDataType::Int64, false),
            Field::new("contype", ArrowDataType::Utf8, true),
            Field::new("conrelid", ArrowDataType::Int64, false),
            Field::new("confrelid", ArrowDataType::Int64, false),
        ],
        vec![
            i64_col(&oids),
            str_col(&names),
            i64_col(&ns),
            str_col(&types),
            i64_col(&relids),
            i64_col(&frelids),
        ],
        n,
    )
}
