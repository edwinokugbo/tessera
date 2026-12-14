//! Plane A Deterministic SQL DML Executor (`INSERT`, `UPDATE`, `DELETE`, `RETURNING`),
//! Safe `$1..$N` Extended Query Parameter Binder, and Per-Connection ACID Transaction Buffer
//! (`PgTxState` for real `BEGIN` / `COMMIT` / `ROLLBACK`).
//!
//! Every DML operation passes strictly through Plane A RBAC (`authorize_mutation`),
//! Row-Level Security (`USING` + `WITH CHECK`), fixed schema constraints (`NOT NULL`, `UNIQUE`,
//! `CHECK`, `FOREIGN KEY`, reverse `FK`), and `ITEM-01` atomic B-Tree index maintenance.
//! Zero Plane B imports (Gate 1.1).

use std::collections::{BTreeMap, HashMap};

use datafusion::sql::sqlparser::ast::{
    Assignment, AssignmentTarget, Expr, FromTable, OnConflictAction, OnInsert, SelectItem, SetExpr,
    Statement, TableFactor, UnaryOperator, Value,
};
use datafusion::sql::sqlparser::dialect::PostgreSqlDialect;
use datafusion::sql::sqlparser::parser::Parser;
use serde_json::Value as JsonValue;

use crate::contracts::{
    is_system_table, MutationOp, PolicyOp, RbacGuard, RlsRewriter, RowMap, SessionClaims,
    TableSchema, TesseraError, TesseraResult,
};
use crate::query::engine::normalize_sql_dialect;
use crate::query::pg_catalog::{
    data_type_to_pg_oid, describe_pg_select, execute_pg_select, try_handle_show_command,
    PgColumnMeta, PgQueryOutput, PG_OID_BOOL, PG_OID_FLOAT8, PG_OID_INT4, PG_OID_INT8,
};
use crate::query::plane_a::{BatchOp, BatchOpKind, ConflictResolution, PlaneAEngine};
use crate::schema::{json_values_equal, pk_value_to_string, SchemaRegistry};

// ============================================================================
// Per-Connection Real ACID Transaction State (`BEGIN` / `COMMIT` / `ROLLBACK`)
// ============================================================================

/// Per-connection PostgreSQL transaction buffer (`BEGIN` / `COMMIT` / `ROLLBACK`).
///
/// While `in_tx == true`, validated DML operations are buffered in `staged_ops` and reflected in
/// the private per-connection `overlay` with **zero disk writes** until `COMMIT` atomically
/// commits all staged operations inside a single `redb::WriteTransaction`. On `ROLLBACK` or
/// abrupt TCP disconnect (`Drop`), all uncommitted changes are discarded completely.
#[derive(Debug, Default)]
pub struct PgTxState {
    pub in_tx: bool,
    pub failed: bool,
    pub staged_ops: Vec<BatchOp>,
    /// Per-table uncommitted overlay: `table_lower -> { pk -> Some(row) | None (deleted) }`.
    pub overlay: HashMap<String, BTreeMap<String, Option<RowMap>>>,
}

impl PgTxState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn begin(&mut self) {
        self.in_tx = true;
        self.failed = false;
        self.staged_ops.clear();
        self.overlay.clear();
    }

    pub fn rollback(&mut self) {
        self.in_tx = false;
        self.failed = false;
        self.staged_ops.clear();
        self.overlay.clear();
    }

    /// PostgreSQL `ReadyForQuery ('Z')` status byte: `'I'` idle, `'T'` in tx, `'E'` failed tx.
    pub fn status_byte(&self) -> u8 {
        if self.failed {
            b'E'
        } else if self.in_tx {
            b'T'
        } else {
            b'I'
        }
    }

    fn overlay_opt(&self) -> Option<&HashMap<String, BTreeMap<String, Option<RowMap>>>> {
        if self.in_tx && !self.overlay.is_empty() {
            Some(&self.overlay)
        } else {
            None
        }
    }
}

/// Outcome of executing a single PostgreSQL wire statement.
#[derive(Debug, Clone)]
pub enum PgStatementOutcome {
    Empty,
    Command(String),
    Rows(PgQueryOutput),
}

// ============================================================================
// Lexer-Aware `$1..$N` Placeholder Counter & Safe Binder (Extended Query)
// ============================================================================

/// If `bytes[i..]` starts a PostgreSQL dollar-quoted string (`$$...$$` or `$tag$...$tag$`),
/// returns the byte index immediately after the closing tag (or `bytes.len()` if unclosed).
fn skip_dollar_quoted_literal(bytes: &[u8], i: usize) -> Option<usize> {
    let len = bytes.len();
    if i >= len || bytes[i] != b'$' {
        return None;
    }
    let tag_end = if i + 1 < len && bytes[i + 1] == b'$' {
        i + 1
    } else if i + 1 < len && (bytes[i + 1].is_ascii_alphabetic() || bytes[i + 1] == b'_') {
        let mut j = i + 2;
        while j < len && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
            j += 1;
        }
        if j < len && bytes[j] == b'$' {
            j
        } else {
            return None;
        }
    } else {
        return None;
    };
    let tag = &bytes[i..=tag_end];
    let search_from = tag_end + 1;
    if let Some(rel_pos) = bytes[search_from..]
        .windows(tag.len())
        .position(|w| w == tag)
    {
        Some(search_from + rel_pos + tag.len())
    } else {
        Some(len)
    }
}

/// Counts the highest `$N` placeholder index occurring outside quotes and SQL comments.
pub fn count_pg_placeholders(sql: &str) -> usize {
    let bytes = sql.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut max_idx = 0usize;
    let mut in_single = false;
    let mut in_double = false;

    while i < len {
        let b = bytes[i];
        if !in_single && !in_double && b == b'-' && i + 1 < len && bytes[i + 1] == b'-' {
            i += 2;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if !in_single && !in_double && b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(len);
            continue;
        }
        if b == b'\'' && !in_double {
            if in_single && i + 1 < len && bytes[i + 1] == b'\'' {
                i += 2;
                continue;
            }
            in_single = !in_single;
            i += 1;
            continue;
        }
        if b == b'"' && !in_single {
            in_double = !in_double;
            i += 1;
            continue;
        }
        if !in_single && !in_double && b == b'$' {
            if let Some(end_pos) = skip_dollar_quoted_literal(bytes, i) {
                i = end_pos;
                continue;
            }
            let start = i + 1;
            let mut end = start;
            while end < len && bytes[end].is_ascii_digit() {
                end += 1;
            }
            if end > start {
                if let Ok(n) = sql[start..end].parse::<usize>() {
                    if n > max_idx {
                        max_idx = n;
                    }
                }
                i = end;
                continue;
            }
        }
        i += 1;
    }
    max_idx
}

/// Replaces `$1, $2, ...` placeholders outside string literals, identifiers, and comments with
/// strictly validated, safely escaped SQL literals matching `param_oids`.
pub fn bind_pg_parameters(
    sql: &str,
    params: &[Option<String>],
    param_oids: &[i32],
) -> TesseraResult<String> {
    let bytes = sql.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(sql.len() + params.len() * 16);
    let mut i = 0;
    let mut in_single = false;
    let mut in_double = false;

    while i < len {
        let b = bytes[i];
        if !in_single && !in_double && b == b'-' && i + 1 < len && bytes[i + 1] == b'-' {
            let start = i;
            i += 2;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            out.push_str(&sql[start..i]);
            continue;
        }
        if !in_single && !in_double && b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            let start = i;
            i += 2;
            while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(len);
            out.push_str(&sql[start..i]);
            continue;
        }
        if b == b'\'' && !in_double {
            out.push('\'');
            if in_single && i + 1 < len && bytes[i + 1] == b'\'' {
                out.push('\'');
                i += 2;
                continue;
            }
            in_single = !in_single;
            i += 1;
            continue;
        }
        if b == b'"' && !in_single {
            in_double = !in_double;
            out.push('"');
            i += 1;
            continue;
        }
        if !in_single && !in_double && b == b'$' {
            if let Some(end_pos) = skip_dollar_quoted_literal(bytes, i) {
                out.push_str(&sql[i..end_pos]);
                i = end_pos;
                continue;
            }
            let start = i + 1;
            let mut end = start;
            while end < len && bytes[end].is_ascii_digit() {
                end += 1;
            }
            if end > start {
                let idx_1based = sql[start..end].parse::<usize>().map_err(|_| {
                    TesseraError::InvalidInput(format!(
                        "Invalid parameter placeholder '${}'",
                        &sql[start..end]
                    ))
                })?;
                if idx_1based == 0 || idx_1based > params.len() {
                    return Err(TesseraError::InvalidInput(format!(
                        "Parameter ${idx_1based} out of range (bound {} parameter(s))",
                        params.len()
                    )));
                }
                let oid = param_oids.get(idx_1based - 1).copied().unwrap_or(0);
                let lit = format_bound_param(params[idx_1based - 1].as_deref(), oid)?;
                out.push_str(&lit);
                i = end;
                continue;
            }
        }
        // Preserve multi-byte UTF-8 characters safely
        let ch = sql[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    Ok(out)
}

fn format_bound_param(val: Option<&str>, oid: i32) -> TesseraResult<String> {
    let Some(raw) = val else {
        return Ok("NULL".to_string());
    };
    if raw.contains('\0') {
        return Err(TesseraError::InvalidInput(
            "NUL byte not permitted in bound parameter".into(),
        ));
    }
    match oid {
        PG_OID_BOOL => match raw.trim().to_ascii_lowercase().as_str() {
            "true" | "t" | "1" => Ok("TRUE".to_string()),
            "false" | "f" | "0" => Ok("FALSE".to_string()),
            _ => Err(TesseraError::InvalidInput(format!(
                "Invalid boolean parameter '{raw}'"
            ))),
        },
        PG_OID_INT8 | PG_OID_INT4 | 21 => {
            let n = raw.trim().parse::<i64>().map_err(|_| {
                TesseraError::InvalidInput(format!("Invalid integer parameter '{raw}'"))
            })?;
            Ok(n.to_string())
        }
        PG_OID_FLOAT8 | 700 | 1700 => {
            let f = raw.trim().parse::<f64>().map_err(|_| {
                TesseraError::InvalidInput(format!("Invalid float parameter '{raw}'"))
            })?;
            if !f.is_finite() {
                return Err(TesseraError::InvalidInput(
                    "Non-finite float parameter not permitted".into(),
                ));
            }
            Ok(f.to_string())
        }
        _ => Ok(format!("'{}'", raw.replace('\'', "''"))),
    }
}

// ============================================================================
// Describe & Execute Entrypoints for `pgwire`
// ============================================================================

/// Describes output columns for `Describe ('D')` without executing DML side effects.
/// Returns `Ok(None)` for non-returning statements (`NoData ('n')`), or `Ok(Some(cols))` for
/// `SELECT`, `SHOW`, and `INSERT`/`UPDATE`/`DELETE ... RETURNING`.
pub async fn describe_pg_statement(
    engine: &PlaneAEngine,
    db_name: &str,
    raw_sql: &str,
    claims: &SessionClaims,
) -> TesseraResult<Option<Vec<PgColumnMeta>>> {
    let trimmed = raw_sql.trim().trim_end_matches(';').trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if let Some(show) = try_handle_show_command(trimmed) {
        return Ok(Some(show.columns));
    }
    let upper = trimmed.to_ascii_uppercase();
    if is_tx_or_session_control(&upper) {
        return Ok(None);
    }

    // Substitute dummy NULLs for unbound `$1..$N` placeholders so sqlparser/DataFusion can describe!
    let placeholder_count = count_pg_placeholders(trimmed);
    let eval_sql = if placeholder_count > 0 {
        let nulls = vec![None; placeholder_count];
        bind_pg_parameters(trimmed, &nulls, &[])?
    } else {
        trimmed.to_string()
    };

    let normalized = normalize_sql_dialect(&eval_sql);
    let stmts = Parser::parse_sql(&PostgreSqlDialect {}, normalized.trim())
        .map_err(|e| TesseraError::QueryError(format!("SQL parse error: {e}")))?;
    let Some(stmt) = stmts.into_iter().next() else {
        return Ok(None);
    };

    match stmt {
        Statement::Query(_) => {
            let cols = describe_pg_select(engine, db_name, &eval_sql, claims).await?;
            Ok(Some(cols))
        }
        Statement::Insert(ins) => {
            let Some(ret) = ins.returning else {
                return Ok(None);
            };
            let tbl_name = ins
                .table_name
                .0
                .last()
                .map(|i| i.value.clone())
                .unwrap_or_default();
            if is_system_table(&tbl_name) {
                return Err(TesseraError::Forbidden(format!(
                    "Cannot mutate reserved system table '{tbl_name}'"
                )));
            }
            engine
                .rbac
                .authorize_mutation(claims, &tbl_name, MutationOp::Insert)?;
            let tbl = engine.schema.get_table(&tbl_name)?;
            Ok(Some(resolve_returning_columns(&tbl, &ret)?))
        }
        Statement::Update {
            table, returning, ..
        } => {
            let Some(ret) = returning else {
                return Ok(None);
            };
            let tbl_name = extract_table_factor_name(&table.relation)?;
            if is_system_table(&tbl_name) {
                return Err(TesseraError::Forbidden(format!(
                    "Cannot mutate reserved system table '{tbl_name}'"
                )));
            }
            engine
                .rbac
                .authorize_mutation(claims, &tbl_name, MutationOp::Update)?;
            let tbl = engine.schema.get_table(&tbl_name)?;
            Ok(Some(resolve_returning_columns(&tbl, &ret)?))
        }
        Statement::Delete(del) => {
            let Some(ret) = del.returning else {
                return Ok(None);
            };
            let tbl_name = extract_delete_table_name(&del.from)?;
            if is_system_table(&tbl_name) {
                return Err(TesseraError::Forbidden(format!(
                    "Cannot mutate reserved system table '{tbl_name}'"
                )));
            }
            engine
                .rbac
                .authorize_mutation(claims, &tbl_name, MutationOp::Delete)?;
            let tbl = engine.schema.get_table(&tbl_name)?;
            Ok(Some(resolve_returning_columns(&tbl, &ret)?))
        }
        _ => Ok(None),
    }
}

/// Executes one PostgreSQL wire statement (Simple Query or Extended Query `Execute`) with full
/// Plane A RBAC, RLS (`USING` + `WITH CHECK`), fixed schema constraints, `ITEM-01` B-Tree indexes,
/// and real per-connection `BEGIN` / `COMMIT` / `ROLLBACK` transaction semantics.
pub async fn execute_pg_statement(
    engine: &PlaneAEngine,
    db_name: &str,
    raw_sql: &str,
    claims: &SessionClaims,
    tx_state: &mut PgTxState,
) -> TesseraResult<PgStatementOutcome> {
    let trimmed = raw_sql.trim().trim_end_matches(';').trim();
    if trimmed.is_empty() {
        return Ok(PgStatementOutcome::Empty);
    }

    let upper = trimmed.to_ascii_uppercase();

    // Handle transaction control commands FIRST (even when tx_state.failed == true!)
    if upper == "ROLLBACK"
        || upper == "ABORT"
        || upper.starts_with("ROLLBACK ")
        || upper.starts_with("ABORT ")
    {
        tx_state.rollback();
        return Ok(PgStatementOutcome::Command("ROLLBACK".into()));
    }

    if upper == "COMMIT"
        || upper == "END"
        || upper.starts_with("COMMIT ")
        || upper.starts_with("END ")
    {
        if !tx_state.in_tx {
            return Ok(PgStatementOutcome::Command("COMMIT".into()));
        }
        if tx_state.failed {
            tx_state.rollback();
            return Ok(PgStatementOutcome::Command("ROLLBACK".into()));
        }
        let ops = std::mem::take(&mut tx_state.staged_ops);
        tx_state.rollback();
        if !ops.is_empty() {
            engine
                .mutate_batch_atomic(claims, ops)
                .map_err(|be| be.error)?;
        }
        return Ok(PgStatementOutcome::Command("COMMIT".into()));
    }

    if upper == "BEGIN"
        || upper.starts_with("BEGIN ")
        || upper == "START TRANSACTION"
        || upper.starts_with("START TRANSACTION ")
    {
        if tx_state.failed {
            return Err(TesseraError::InvalidInput(
                "current transaction is aborted, commands ignored until end of transaction block"
                    .into(),
            ));
        }
        tx_state.begin();
        return Ok(PgStatementOutcome::Command("BEGIN".into()));
    }

    // PostgreSQL aborted-transaction state: reject every non-ROLLBACK/COMMIT command
    if tx_state.in_tx && tx_state.failed {
        return Err(TesseraError::InvalidInput(
            "current transaction is aborted, commands ignored until end of transaction block"
                .into(),
        ));
    }

    if is_session_noop(&upper) {
        let tag = upper.split_whitespace().next().unwrap_or("SET");
        return Ok(PgStatementOutcome::Command(tag.to_string()));
    }

    if let Some(show) = try_handle_show_command(trimmed) {
        return Ok(PgStatementOutcome::Rows(show));
    }

    let normalized = normalize_sql_dialect(trimmed);
    let stmts = Parser::parse_sql(&PostgreSqlDialect {}, normalized.trim())
        .map_err(|e| TesseraError::QueryError(format!("SQL syntax error: {e}")))?;
    if stmts.is_empty() {
        return Ok(PgStatementOutcome::Empty);
    }

    let exec_result: TesseraResult<PgStatementOutcome> = match stmts.into_iter().next().unwrap() {
        Statement::Query(_) => {
            let out =
                execute_pg_select(engine, db_name, trimmed, claims, tx_state.overlay_opt()).await?;
            Ok(PgStatementOutcome::Rows(out))
        }
        Statement::Insert(ins) => execute_pg_insert(engine, claims, ins, tx_state),
        Statement::Update {
            table,
            assignments,
            selection,
            returning,
            ..
        } => {
            execute_pg_update(
                engine,
                db_name,
                claims,
                table,
                assignments,
                selection,
                returning,
                tx_state,
            )
            .await
        }
        Statement::Delete(del) => execute_pg_delete(engine, db_name, claims, del, tx_state).await,
        Statement::StartTransaction { .. } => {
            tx_state.begin();
            Ok(PgStatementOutcome::Command("BEGIN".into()))
        }
        Statement::Commit { .. } => {
            let ops = std::mem::take(&mut tx_state.staged_ops);
            tx_state.rollback();
            if !ops.is_empty() {
                engine
                    .mutate_batch_atomic(claims, ops)
                    .map_err(|be| be.error)?;
            }
            Ok(PgStatementOutcome::Command("COMMIT".into()))
        }
        Statement::Rollback { .. } => {
            tx_state.rollback();
            Ok(PgStatementOutcome::Command("ROLLBACK".into()))
        }
        Statement::SetVariable { .. } => Ok(PgStatementOutcome::Command("SET".into())),
        other => Err(TesseraError::Forbidden(format!(
            "Unsupported SQL statement over pgwire: '{}'",
            other.to_string().chars().take(60).collect::<String>()
        ))),
    };

    if exec_result.is_err() && tx_state.in_tx {
        tx_state.failed = true;
    }

    exec_result
}

/// Splits a Simple Query string into individual statements outside quotes/comments so clients
/// sending `"BEGIN; INSERT ...; COMMIT;"` in one `'Q'` packet execute each statement in order.
pub fn split_pg_simple_statements(raw_sql: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let bytes = raw_sql.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut in_single = false;
    let mut in_double = false;

    while i < len {
        let b = bytes[i];
        if !in_single && !in_double && b == b'-' && i + 1 < len && bytes[i + 1] == b'-' {
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b == b'\'' && !in_double {
            current.push('\'');
            if in_single && i + 1 < len && bytes[i + 1] == b'\'' {
                current.push('\'');
                i += 2;
                continue;
            }
            in_single = !in_single;
            i += 1;
            continue;
        }
        if b == b'"' && !in_single {
            in_double = !in_double;
            current.push('"');
            i += 1;
            continue;
        }
        if !in_single && !in_double && b == b';' {
            let trimmed = current.trim();
            if !trimmed.is_empty() {
                out.push(trimmed.to_string());
            }
            current.clear();
            i += 1;
            continue;
        }
        let ch = raw_sql[i..].chars().next().unwrap();
        current.push(ch);
        i += ch.len_utf8();
    }
    let trimmed = current.trim();
    if !trimmed.is_empty() {
        out.push(trimmed.to_string());
    }
    out
}

fn is_tx_or_session_control(upper: &str) -> bool {
    upper == "BEGIN"
        || upper.starts_with("BEGIN ")
        || upper == "START TRANSACTION"
        || upper.starts_with("START TRANSACTION ")
        || upper == "COMMIT"
        || upper.starts_with("COMMIT ")
        || upper == "END"
        || upper == "ROLLBACK"
        || upper.starts_with("ROLLBACK ")
        || upper == "ABORT"
        || is_session_noop(upper)
}

fn is_session_noop(upper: &str) -> bool {
    upper.starts_with("SET ")
        || upper.starts_with("RESET ")
        || upper.starts_with("DISCARD ")
        || upper.starts_with("DEALLOCATE ")
        || upper == "RESET ALL"
}

// ============================================================================
// INSERT / UPDATE / DELETE Execution (Autocommit & Buffered Transaction)
// ============================================================================

fn execute_pg_insert(
    engine: &PlaneAEngine,
    claims: &SessionClaims,
    ins: datafusion::sql::sqlparser::ast::Insert,
    tx_state: &mut PgTxState,
) -> TesseraResult<PgStatementOutcome> {
    let tbl_name = ins
        .table_name
        .0
        .last()
        .map(|i| i.value.clone())
        .ok_or_else(|| TesseraError::InvalidInput("Missing table name in INSERT".into()))?;
    if is_system_table(&tbl_name) {
        return Err(TesseraError::Forbidden(format!(
            "Cannot insert into reserved system table '{tbl_name}'"
        )));
    }

    engine
        .rbac
        .authorize_mutation(claims, &tbl_name, MutationOp::Insert)?;
    let table_schema = engine.schema.get_table(&tbl_name)?;

    let col_names: Vec<String> = if ins.columns.is_empty() {
        table_schema
            .columns
            .iter()
            .map(|c| c.name.clone())
            .collect()
    } else {
        ins.columns.iter().map(|i| i.value.clone()).collect()
    };

    let Some(source) = ins.source else {
        return Err(TesseraError::InvalidInput(
            "INSERT requires VALUES (...)".into(),
        ));
    };
    let SetExpr::Values(values) = *source.body else {
        return Err(TesseraError::InvalidInput(
            "Only INSERT ... VALUES (...) is supported over pgwire".into(),
        ));
    };

    let (conflict_cols, resolution) = match ins.on {
        Some(OnInsert::OnConflict(oc)) => {
            let cols = match oc.conflict_target {
                Some(datafusion::sql::sqlparser::ast::ConflictTarget::Columns(idents)) => {
                    idents.into_iter().map(|i| i.value).collect()
                }
                _ => Vec::new(),
            };
            let res = match oc.action {
                OnConflictAction::DoNothing => ConflictResolution::IgnoreDuplicates,
                OnConflictAction::DoUpdate(_) => {
                    engine
                        .rbac
                        .authorize_mutation(claims, &tbl_name, MutationOp::Update)?;
                    ConflictResolution::MergeDuplicates
                }
            };
            (cols, res)
        }
        _ => (Vec::new(), ConflictResolution::Error),
    };

    let mut ops = Vec::with_capacity(values.rows.len());
    for val_row in values.rows {
        if val_row.len() != col_names.len() {
            return Err(TesseraError::InvalidInput(format!(
                "INSERT has {} target columns but {} values",
                col_names.len(),
                val_row.len()
            )));
        }
        let mut row = RowMap::new();
        for (col, expr) in col_names.iter().zip(val_row.iter()) {
            // Skip explicit DEFAULT keyword so SchemaRegistry applies the column's default
            if matches!(expr, Expr::Identifier(id) if id.value.eq_ignore_ascii_case("DEFAULT")) {
                continue;
            }
            row.insert(col.clone(), sql_expr_to_json(expr)?);
        }
        if resolution == ConflictResolution::Error {
            ops.push(BatchOp {
                op: BatchOpKind::Insert,
                table: table_schema.name.clone(),
                row: Some(row),
                primary_key: None,
                on_conflict: None,
                resolution: None,
            });
        } else {
            ops.push(BatchOp {
                op: BatchOpKind::Upsert,
                table: table_schema.name.clone(),
                row: Some(row),
                primary_key: None,
                on_conflict: if conflict_cols.is_empty() {
                    None
                } else {
                    Some(conflict_cols.clone())
                },
                resolution: Some(resolution),
            });
        }
    }

    let returned_rows = if tx_state.in_tx {
        stage_ops_in_tx_buffer(engine, claims, &table_schema, ops, tx_state)?
    } else {
        let batch_res = engine
            .mutate_batch_atomic(claims, ops)
            .map_err(|be| be.error)?;
        batch_res
            .results
            .into_iter()
            .filter_map(|s| s.returned_row)
            .collect()
    };

    let count = returned_rows.len();
    let tag = format!("INSERT 0 {count}");
    build_dml_outcome(
        engine,
        claims,
        &table_schema,
        ins.returning,
        returned_rows,
        tag,
    )
}

#[allow(clippy::too_many_arguments)]
async fn execute_pg_update(
    engine: &PlaneAEngine,
    db_name: &str,
    claims: &SessionClaims,
    table: datafusion::sql::sqlparser::ast::TableWithJoins,
    assignments: Vec<Assignment>,
    selection: Option<Expr>,
    returning: Option<Vec<SelectItem>>,
    tx_state: &mut PgTxState,
) -> TesseraResult<PgStatementOutcome> {
    let tbl_name = extract_table_factor_name(&table.relation)?;
    if is_system_table(&tbl_name) {
        return Err(TesseraError::Forbidden(format!(
            "Cannot update reserved system table '{tbl_name}'"
        )));
    }
    engine
        .rbac
        .authorize_mutation(claims, &tbl_name, MutationOp::Update)?;
    let table_schema = engine.schema.get_table(&tbl_name)?;

    let mut patch = RowMap::new();
    for assign in assignments {
        let col_name = match assign.target {
            AssignmentTarget::ColumnName(obj) => obj
                .0
                .last()
                .map(|i| i.value.clone())
                .ok_or_else(|| TesseraError::InvalidInput("Missing column in SET".into()))?,
            AssignmentTarget::Tuple(_) => {
                return Err(TesseraError::InvalidInput(
                    "Tuple assignments in UPDATE SET are not supported".into(),
                ));
            }
        };
        patch.insert(col_name, sql_expr_to_json(&assign.value)?);
    }

    let pk_col = SchemaRegistry::primary_key_column(&table_schema)
        .map(|c| c.name.clone())
        .unwrap_or_else(|| "id".to_string());
    let matched_pks = find_matching_pks(
        engine,
        db_name,
        &table_schema,
        &pk_col,
        selection,
        claims,
        tx_state,
    )
    .await?;

    if matched_pks.is_empty() {
        return build_dml_outcome(
            engine,
            claims,
            &table_schema,
            returning,
            Vec::new(),
            "UPDATE 0".into(),
        );
    }

    let ops: Vec<BatchOp> = matched_pks
        .into_iter()
        .map(|pk| BatchOp {
            op: BatchOpKind::Update,
            table: table_schema.name.clone(),
            row: Some(patch.clone()),
            primary_key: Some(JsonValue::String(pk)),
            on_conflict: None,
            resolution: None,
        })
        .collect();

    let returned_rows = if tx_state.in_tx {
        stage_ops_in_tx_buffer(engine, claims, &table_schema, ops, tx_state)?
    } else {
        let batch_res = engine
            .mutate_batch_atomic(claims, ops)
            .map_err(|be| be.error)?;
        batch_res
            .results
            .into_iter()
            .filter_map(|s| s.returned_row)
            .collect()
    };

    let count = returned_rows.len();
    build_dml_outcome(
        engine,
        claims,
        &table_schema,
        returning,
        returned_rows,
        format!("UPDATE {count}"),
    )
}

async fn execute_pg_delete(
    engine: &PlaneAEngine,
    db_name: &str,
    claims: &SessionClaims,
    del: datafusion::sql::sqlparser::ast::Delete,
    tx_state: &mut PgTxState,
) -> TesseraResult<PgStatementOutcome> {
    let tbl_name = extract_delete_table_name(&del.from)?;
    if is_system_table(&tbl_name) {
        return Err(TesseraError::Forbidden(format!(
            "Cannot delete from reserved system table '{tbl_name}'"
        )));
    }
    engine
        .rbac
        .authorize_mutation(claims, &tbl_name, MutationOp::Delete)?;
    let table_schema = engine.schema.get_table(&tbl_name)?;

    let pk_col = SchemaRegistry::primary_key_column(&table_schema)
        .map(|c| c.name.clone())
        .unwrap_or_else(|| "id".to_string());
    let matched_pks = find_matching_pks(
        engine,
        db_name,
        &table_schema,
        &pk_col,
        del.selection,
        claims,
        tx_state,
    )
    .await?;

    if matched_pks.is_empty() {
        return build_dml_outcome(
            engine,
            claims,
            &table_schema,
            del.returning,
            Vec::new(),
            "DELETE 0".into(),
        );
    }

    let ops: Vec<BatchOp> = matched_pks
        .into_iter()
        .map(|pk| BatchOp {
            op: BatchOpKind::Delete,
            table: table_schema.name.clone(),
            row: None,
            primary_key: Some(JsonValue::String(pk)),
            on_conflict: None,
            resolution: None,
        })
        .collect();

    let returned_rows = if tx_state.in_tx {
        stage_ops_in_tx_buffer(engine, claims, &table_schema, ops, tx_state)?
    } else {
        let batch_res = engine
            .mutate_batch_atomic(claims, ops)
            .map_err(|be| be.error)?;
        batch_res
            .results
            .into_iter()
            .filter_map(|s| s.returned_row)
            .collect()
    };

    let count = returned_rows.len();
    build_dml_outcome(
        engine,
        claims,
        &table_schema,
        del.returning,
        returned_rows,
        format!("DELETE {count}"),
    )
}

async fn find_matching_pks(
    engine: &PlaneAEngine,
    db_name: &str,
    table_schema: &TableSchema,
    pk_col: &str,
    selection: Option<Expr>,
    claims: &SessionClaims,
    tx_state: &PgTxState,
) -> TesseraResult<Vec<String>> {
    let quoted_pk = format!("\"{}\"", pk_col.replace('"', "\"\""));
    let quoted_tbl = format!("\"{}\"", table_schema.name.replace('"', "\"\""));
    let select_sql = match selection {
        Some(where_expr) => format!("SELECT {quoted_pk} FROM {quoted_tbl} WHERE {where_expr}"),
        None => format!("SELECT {quoted_pk} FROM {quoted_tbl}"),
    };
    let out =
        execute_pg_select(engine, db_name, &select_sql, claims, tx_state.overlay_opt()).await?;
    Ok(out
        .rows
        .iter()
        .filter_map(|r| r.get(pk_col).map(pk_value_to_string))
        .collect())
}

/// Validates and stages DML ops inside `tx_state` (zero disk writes until `COMMIT`!),
/// enforcing full Plane A RLS (`USING` + `WITH CHECK`), schema constraints, and read-your-own-writes
/// via `tx_state.overlay`.
fn stage_ops_in_tx_buffer(
    engine: &PlaneAEngine,
    claims: &SessionClaims,
    table_schema: &TableSchema,
    ops: Vec<BatchOp>,
    tx_state: &mut PgTxState,
) -> TesseraResult<Vec<RowMap>> {
    let tbl_lower = table_schema.name.to_ascii_lowercase();
    let policies = engine.rbac.get_rls_policies(Some(&table_schema.name))?;
    let pk_col = SchemaRegistry::primary_key_column(table_schema)
        .map(|c| c.name.clone())
        .unwrap_or_else(|| "id".to_string());

    let mut candidate_overlay = tx_state.overlay.clone();
    let mut candidate_staged = tx_state.staged_ops.clone();
    let mut returned = Vec::with_capacity(ops.len());

    let load_with_overlay = |overlay_map: &HashMap<String, BTreeMap<String, Option<RowMap>>>,
                             t: &str|
     -> TesseraResult<Vec<RowMap>> {
        let mut merged: BTreeMap<String, RowMap> =
            engine.storage.scan_rows(t)?.into_iter().collect();
        if let Some(ov) = overlay_map.get(&t.to_ascii_lowercase()) {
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
        }
        Ok(merged.into_values().collect())
    };

    for mut op in ops {
        match op.op {
            BatchOpKind::Insert | BatchOpKind::Upsert => {
                let mut row = op.row.clone().unwrap_or_default();
                let is_upsert = op.op == BatchOpKind::Upsert;
                let resolution = op.resolution.unwrap_or(ConflictResolution::Error);

                // Check for conflict if upsert
                if is_upsert && resolution != ConflictResolution::Error {
                    engine.schema.coerce_row(&table_schema.name, &mut row)?;
                    let conflict_cols = op
                        .on_conflict
                        .clone()
                        .unwrap_or_else(|| vec![pk_col.clone()]);
                    let current_rows = load_with_overlay(&candidate_overlay, &table_schema.name)?;
                    let existing = current_rows.into_iter().find(|r| {
                        conflict_cols.iter().all(|c| match (r.get(c), row.get(c)) {
                            (Some(a), Some(b)) if !a.is_null() && !b.is_null() => {
                                json_values_equal(a, b)
                            }
                            _ => false,
                        })
                    });
                    if let Some(existing_row) = existing {
                        if resolution == ConflictResolution::IgnoreDuplicates {
                            engine.rls.evaluate_with_check(
                                claims,
                                &policies,
                                &table_schema.name,
                                PolicyOp::Insert,
                                None,
                                Some(&row),
                            )?;
                            candidate_staged.push(op);
                            continue;
                        }
                        let existing_pk = existing_row
                            .get(&pk_col)
                            .map(pk_value_to_string)
                            .unwrap_or_default();
                        let mut merged = existing_row.clone();
                        for (k, v) in &row {
                            merged.insert(k.clone(), v.clone());
                        }
                        if let Some(orig_pk) = existing_row.get(&pk_col).cloned() {
                            merged.insert(pk_col.clone(), orig_pk);
                        }
                        engine.rls.evaluate_with_check(
                            claims,
                            &policies,
                            &table_schema.name,
                            PolicyOp::Update,
                            Some(&existing_row),
                            Some(&merged),
                        )?;
                        engine.schema.coerce_row(&table_schema.name, &mut merged)?;
                        let ov_snap = candidate_overlay.clone();
                        engine.schema.validate_update(
                            &table_schema.name,
                            &existing_pk,
                            &merged,
                            &|t| load_with_overlay(&ov_snap, t),
                        )?;
                        candidate_overlay
                            .entry(tbl_lower.clone())
                            .or_default()
                            .insert(existing_pk, Some(merged.clone()));
                        candidate_staged.push(op);
                        returned.push(merged);
                        continue;
                    }
                }

                engine.rls.evaluate_with_check(
                    claims,
                    &policies,
                    &table_schema.name,
                    PolicyOp::Insert,
                    None,
                    Some(&row),
                )?;
                let ov_snap = candidate_overlay.clone();
                let pk = engine
                    .schema
                    .validate_insert(&table_schema.name, &mut row, &|t| {
                        load_with_overlay(&ov_snap, t)
                    })?;
                engine.rls.evaluate_with_check(
                    claims,
                    &policies,
                    &table_schema.name,
                    PolicyOp::Insert,
                    None,
                    Some(&row),
                )?;
                op.row = Some(row.clone());
                candidate_overlay
                    .entry(tbl_lower.clone())
                    .or_default()
                    .insert(pk, Some(row.clone()));
                candidate_staged.push(op);
                returned.push(row);
            }
            BatchOpKind::Update => {
                let pk = op
                    .primary_key
                    .as_ref()
                    .map(pk_value_to_string)
                    .unwrap_or_default();
                let existing_row =
                    get_row_with_overlay(engine, &candidate_overlay, &table_schema.name, &pk)?
                        .ok_or_else(|| {
                            TesseraError::NotFound(format!(
                                "Record '{pk}' not found in '{}'",
                                table_schema.name
                            ))
                        })?;
                let mut merged = existing_row.clone();
                for (k, v) in op.row.clone().unwrap_or_default() {
                    merged.insert(k, v);
                }
                engine.rls.evaluate_with_check(
                    claims,
                    &policies,
                    &table_schema.name,
                    PolicyOp::Update,
                    Some(&existing_row),
                    Some(&merged),
                )?;
                engine.schema.coerce_row(&table_schema.name, &mut merged)?;
                let ov_snap = candidate_overlay.clone();
                engine
                    .schema
                    .validate_update(&table_schema.name, &pk, &merged, &|t| {
                        load_with_overlay(&ov_snap, t)
                    })?;
                engine.rls.evaluate_with_check(
                    claims,
                    &policies,
                    &table_schema.name,
                    PolicyOp::Update,
                    Some(&existing_row),
                    Some(&merged),
                )?;
                candidate_overlay
                    .entry(tbl_lower.clone())
                    .or_default()
                    .insert(pk, Some(merged.clone()));
                candidate_staged.push(op);
                returned.push(merged);
            }
            BatchOpKind::Delete => {
                let pk = op
                    .primary_key
                    .as_ref()
                    .map(pk_value_to_string)
                    .unwrap_or_default();
                let existing_row =
                    get_row_with_overlay(engine, &candidate_overlay, &table_schema.name, &pk)?
                        .ok_or_else(|| {
                            TesseraError::NotFound(format!(
                                "Record '{pk}' not found in '{}'",
                                table_schema.name
                            ))
                        })?;
                engine.rls.evaluate_with_check(
                    claims,
                    &policies,
                    &table_schema.name,
                    PolicyOp::Delete,
                    Some(&existing_row),
                    None,
                )?;
                let ov_snap = candidate_overlay.clone();
                engine
                    .schema
                    .validate_delete(&table_schema.name, &pk, &existing_row, &|t| {
                        load_with_overlay(&ov_snap, t)
                    })?;
                candidate_overlay
                    .entry(tbl_lower.clone())
                    .or_default()
                    .insert(pk, None);
                candidate_staged.push(op);
                returned.push(existing_row);
            }
        }
    }

    tx_state.overlay = candidate_overlay;
    tx_state.staged_ops = candidate_staged;
    Ok(returned)
}

fn get_row_with_overlay(
    engine: &PlaneAEngine,
    overlay: &HashMap<String, BTreeMap<String, Option<RowMap>>>,
    table: &str,
    pk: &str,
) -> TesseraResult<Option<RowMap>> {
    if let Some(tbl_ov) = overlay.get(&table.to_ascii_lowercase()) {
        if let Some(entry) = tbl_ov.get(pk) {
            return Ok(entry.clone());
        }
    }
    engine.storage.get_json::<RowMap>(table, pk)
}

fn resolve_returning_columns(
    table_schema: &TableSchema,
    items: &[SelectItem],
) -> TesseraResult<Vec<PgColumnMeta>> {
    let mut cols = Vec::new();
    for item in items {
        match item {
            SelectItem::Wildcard(_) | SelectItem::QualifiedWildcard(_, _) => {
                for c in &table_schema.columns {
                    let (oid, typlen) = data_type_to_pg_oid(&c.data_type);
                    cols.push(PgColumnMeta {
                        name: c.name.clone(),
                        type_oid: oid,
                        type_len: typlen,
                    });
                }
            }
            SelectItem::UnnamedExpr(Expr::Identifier(ident)) => {
                let c = table_schema
                    .columns
                    .iter()
                    .find(|col| col.name.eq_ignore_ascii_case(&ident.value))
                    .ok_or_else(|| {
                        TesseraError::InvalidInput(format!(
                            "Column '{}' not found on '{}'",
                            ident.value, table_schema.name
                        ))
                    })?;
                let (oid, typlen) = data_type_to_pg_oid(&c.data_type);
                cols.push(PgColumnMeta {
                    name: c.name.clone(),
                    type_oid: oid,
                    type_len: typlen,
                });
            }
            SelectItem::ExprWithAlias {
                expr: Expr::Identifier(ident),
                alias,
            } => {
                let c = table_schema
                    .columns
                    .iter()
                    .find(|col| col.name.eq_ignore_ascii_case(&ident.value))
                    .ok_or_else(|| {
                        TesseraError::InvalidInput(format!(
                            "Column '{}' not found on '{}'",
                            ident.value, table_schema.name
                        ))
                    })?;
                let (oid, typlen) = data_type_to_pg_oid(&c.data_type);
                cols.push(PgColumnMeta {
                    name: alias.value.clone(),
                    type_oid: oid,
                    type_len: typlen,
                });
            }
            other => {
                return Err(TesseraError::InvalidInput(format!(
                    "Unsupported RETURNING item '{other}'; use * or column names"
                )));
            }
        }
    }
    Ok(cols)
}

fn build_dml_outcome(
    engine: &PlaneAEngine,
    claims: &SessionClaims,
    table_schema: &TableSchema,
    returning: Option<Vec<SelectItem>>,
    rows: Vec<RowMap>,
    command_tag: String,
) -> TesseraResult<PgStatementOutcome> {
    let Some(ret_items) = returning else {
        return Ok(PgStatementOutcome::Command(command_tag));
    };
    let masks = engine
        .rbac
        .effective_column_masks(&table_schema.name, claims)
        .unwrap_or_default();
    let mut columns = resolve_returning_columns(table_schema, &ret_items)?;
    if !masks.is_empty() {
        columns.retain(|c| {
            masks.get(&c.name.to_ascii_lowercase()) != Some(&crate::rbac::ColumnMaskMode::Deny)
        });
    }
    let projected: Vec<RowMap> = rows
        .into_iter()
        .map(|mut row| {
            if !masks.is_empty() {
                crate::rbac::apply_column_masks_to_row(&mut row, &masks, true);
            }
            let mut out = RowMap::new();
            for col in &columns {
                let val = row
                    .get(&col.name)
                    .cloned()
                    .or_else(|| {
                        // Support aliased returning item by looking up original column case-insensitively
                        row.iter()
                            .find(|(k, _)| k.eq_ignore_ascii_case(&col.name))
                            .map(|(_, v)| v.clone())
                    })
                    .unwrap_or(JsonValue::Null);
                out.insert(col.name.clone(), val);
            }
            out
        })
        .collect();

    Ok(PgStatementOutcome::Rows(PgQueryOutput {
        columns,
        rows: projected,
        command_tag,
    }))
}

fn extract_table_factor_name(factor: &TableFactor) -> TesseraResult<String> {
    match factor {
        TableFactor::Table { name, .. } => name
            .0
            .last()
            .map(|i| i.value.clone())
            .ok_or_else(|| TesseraError::InvalidInput("Missing table name".into())),
        other => Err(TesseraError::InvalidInput(format!(
            "Unsupported table target '{other}'"
        ))),
    }
}

fn extract_delete_table_name(from: &FromTable) -> TesseraResult<String> {
    let tables = match from {
        FromTable::WithFromKeyword(t) | FromTable::WithoutKeyword(t) => t,
    };
    let first = tables
        .first()
        .ok_or_else(|| TesseraError::InvalidInput("Missing table name in DELETE".into()))?;
    extract_table_factor_name(&first.relation)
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
            "Unsupported DML value expression: {other}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholder_counting_and_safe_binding_ignores_quotes_and_escapes_sqli() {
        let sql =
            "SELECT '$99', id FROM invoices WHERE vendor_id = $1 AND amount >= $2 AND active = $3";
        assert_eq!(count_pg_placeholders(sql), 3);

        let bound = bind_pg_parameters(
            sql,
            &[
                Some("v1'; DROP TABLE invoices;--".into()),
                Some("125.5".into()),
                Some("true".into()),
            ],
            &[25, PG_OID_FLOAT8, PG_OID_BOOL],
        )
        .unwrap();

        assert!(bound.contains("'$99'"));
        assert!(bound.contains("'v1''; DROP TABLE invoices;--'"));
        assert!(bound.contains("amount >= 125.5"));
        assert!(bound.contains("active = TRUE"));

        // Reject invalid numeric injection on typed INT8 placeholder
        assert!(bind_pg_parameters(
            "SELECT * FROM t WHERE id = $1",
            &[Some("1 OR 1=1".into())],
            &[PG_OID_INT8]
        )
        .is_err());
    }
}
