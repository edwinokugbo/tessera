//! Plane A Column-Level Security & Dynamic Data Masking (`ITEM-07`).
//!
//! Strictly Plane A: zero Plane B / AI / skills / MCP imports (Gate 1.1).
//! Persisted per `.tsr` database inside `_ai_settings["column_policies"]` (Rule 9).
//!
//! Supported masking modes:
//! - `Deny`: hides column from role DDL, strips from `SELECT *`, rejects explicit SQL references
//!   with `TesseraError::Forbidden` (`ERR_FORBIDDEN`).
//! - `Nullify`: replaces value with `null`.
//! - `Redact`: replaces non-null value with `"[REDACTED]"`.
//! - `MaskLast4`: preserves only last 4 characters (`"***-1234"` / `"****1234"`).
//! - `MaskEmail`: preserves first char & domain (`"a***@domain.com"`).
//! - `HashSha256`: deterministic first 16 hex characters of SHA-256.

use std::collections::{HashMap, HashSet};

use datafusion::sql::sqlparser::ast::{Expr, Query, SelectItem, SetExpr, Statement, TableFactor};
use datafusion::sql::sqlparser::dialect::PostgreSqlDialect;
use datafusion::sql::sqlparser::parser::Parser;
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;
use sha2::{Digest, Sha256};

use crate::contracts::{
    is_system_table, DataType, RowMap, SessionClaims, TableSchema, TesseraError, TesseraResult,
};

/// `_ai_settings` key storing per-DB column-level masking policies (`Vec<ColumnPolicy>`).
pub const COLUMN_POLICIES_KEY: &str = "column_policies";

/// Column masking & denial mode enforced deterministically in Plane A.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColumnMaskMode {
    Deny,
    Nullify,
    Redact,
    MaskLast4,
    MaskEmail,
    HashSha256,
}

impl ColumnMaskMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Deny => "deny",
            Self::Nullify => "nullify",
            Self::Redact => "redact",
            Self::MaskLast4 => "mask_last4",
            Self::MaskEmail => "mask_email",
            Self::HashSha256 => "hash_sha256",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "deny" => Some(Self::Deny),
            "nullify" | "null" => Some(Self::Nullify),
            "redact" => Some(Self::Redact),
            "mask_last4" | "last4" => Some(Self::MaskLast4),
            "mask_email" | "email" => Some(Self::MaskEmail),
            "hash_sha256" | "sha256" | "hash" => Some(Self::HashSha256),
            _ => None,
        }
    }

    /// Strictness rank used when multiple policies match the same `(table, column, role)`:
    /// most restrictive policy ALWAYS wins (`Deny` > `Nullify` > `Redact` > `HashSha256` > `MaskEmail` > `MaskLast4`).
    pub fn restrictiveness(self) -> u8 {
        match self {
            Self::Deny => 6,
            Self::Nullify => 5,
            Self::Redact => 4,
            Self::HashSha256 => 3,
            Self::MaskEmail => 2,
            Self::MaskLast4 => 1,
        }
    }

    /// Returns `true` if masking converts non-null values into a UTF-8 string regardless of the
    /// underlying SQL column data type (e.g., masking an `INTEGER` salary with `Redact` -> `"[REDACTED]"`).
    pub fn outputs_text(self) -> bool {
        matches!(
            self,
            Self::Redact | Self::MaskLast4 | Self::MaskEmail | Self::HashSha256
        )
    }
}

/// Per-DB column security rule targeting a `(table_name, column_name, role_id)` triple.
/// Use `role_id = "*"` to apply to all non-admin roles. Root Admins (`claims.is_admin`) bypass.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ColumnPolicy {
    pub id: String,
    pub table_name: String,
    pub column_name: String,
    pub role_id: String,
    pub mode: ColumnMaskMode,
    #[serde(default)]
    pub created_at: String,
}

/// Resolves the effective `column_lower -> ColumnMaskMode` map for `(table, claims)`.
/// Admins always receive an empty map (unmasked access).
pub fn effective_column_masks_for_table(
    policies: &[ColumnPolicy],
    table_name: &str,
    claims: &SessionClaims,
) -> HashMap<String, ColumnMaskMode> {
    let mut out: HashMap<String, ColumnMaskMode> = HashMap::new();
    if claims.is_admin || is_system_table(table_name) {
        return out;
    }
    for p in policies {
        if !p.table_name.eq_ignore_ascii_case(table_name) {
            continue;
        }
        if p.role_id != "*" && !p.role_id.eq_ignore_ascii_case(&claims.role_id) {
            continue;
        }
        let col_key = p.column_name.to_ascii_lowercase();
        match out.get(&col_key).copied() {
            Some(existing) if existing.restrictiveness() >= p.mode.restrictiveness() => {}
            _ => {
                out.insert(col_key, p.mode);
            }
        }
    }
    out
}

/// Masks a single JSON cell value deterministically according to `mode`.
pub fn mask_json_value(val: &JsonValue, mode: ColumnMaskMode) -> JsonValue {
    if val.is_null() {
        return JsonValue::Null;
    }
    let as_str = match val {
        JsonValue::String(s) => s.clone(),
        other => other.to_string(),
    };

    match mode {
        ColumnMaskMode::Deny | ColumnMaskMode::Nullify => JsonValue::Null,
        ColumnMaskMode::Redact => JsonValue::String("[REDACTED]".to_string()),
        ColumnMaskMode::MaskLast4 => {
            let chars: Vec<char> = as_str.chars().collect();
            if chars.len() <= 4 {
                JsonValue::String("****".to_string())
            } else {
                let tail: String = chars[chars.len() - 4..].iter().collect();
                JsonValue::String(format!("****{tail}"))
            }
        }
        ColumnMaskMode::MaskEmail => {
            if let Some((local, domain)) = as_str.split_once('@') {
                let first = local.chars().next().unwrap_or('*');
                JsonValue::String(format!("{first}***@{domain}"))
            } else {
                JsonValue::String("[REDACTED]".to_string())
            }
        }
        ColumnMaskMode::HashSha256 => {
            let digest = Sha256::digest(as_str.as_bytes());
            let hex_full = hex::encode(digest);
            JsonValue::String(hex_full[..16].to_string())
        }
    }
}

/// Applies active column policies to a mutable `RowMap` in place (used for Realtime SSE,
/// `pgwire` `RETURNING`, and masked `MemTable` construction).
///
/// When `strip_denied == true`, `Deny` columns are removed completely from the map (used for SSE
/// & `RETURNING` payloads); when `strip_denied == false`, `Deny` columns are nullified in place
/// (used inside a masked Arrow `MemTable` so schema indices remain aligned before stripping output).
pub fn apply_column_masks_to_row(
    row: &mut RowMap,
    masks: &HashMap<String, ColumnMaskMode>,
    strip_denied: bool,
) {
    if masks.is_empty() {
        return;
    }
    let keys: Vec<String> = row.keys().cloned().collect();
    for k in keys {
        if let Some(&mode) = masks.get(&k.to_ascii_lowercase()) {
            if mode == ColumnMaskMode::Deny && strip_denied {
                row.remove(&k);
            } else if let Some(val) = row.get(&k) {
                let masked = mask_json_value(val, mode);
                row.insert(k, masked);
            }
        }
    }
}

/// Produces a clone of `TableSchema` whose columns with text-producing masks (`Redact`,
/// `MaskLast4`, `MaskEmail`, `HashSha256`) are widened to `DataType::Text` and marked nullable,
/// allowing DataFusion `MemTable` construction to hold masked values cleanly without type errors.
pub fn masked_table_schema(
    tbl: &TableSchema,
    masks: &HashMap<String, ColumnMaskMode>,
) -> TableSchema {
    if masks.is_empty() {
        return tbl.clone();
    }
    let mut cloned = tbl.clone();
    for col in &mut cloned.columns {
        if let Some(&mode) = masks.get(&col.name.to_ascii_lowercase()) {
            col.nullable = true;
            if mode.outputs_text() {
                col.data_type = DataType::Text;
            }
        }
    }
    cloned
}

/// Produces a `TableSchema` clone with `Deny` columns removed (used by `slice_schema_for_role`
/// so Plane B LLM compilers never even see denied columns!).
pub fn schema_without_denied_columns(
    tbl: &TableSchema,
    masks: &HashMap<String, ColumnMaskMode>,
) -> TableSchema {
    if !masks.values().any(|&m| m == ColumnMaskMode::Deny) {
        return tbl.clone();
    }
    let mut cloned = tbl.clone();
    cloned
        .columns
        .retain(|c| masks.get(&c.name.to_ascii_lowercase()) != Some(&ColumnMaskMode::Deny));
    cloned
        .foreign_keys
        .retain(|fk| masks.get(&fk.column.to_ascii_lowercase()) != Some(&ColumnMaskMode::Deny));
    cloned.check_constraints.retain(|chk| {
        !masks
            .iter()
            .filter(|(_, m)| **m == ColumnMaskMode::Deny)
            .any(|(col, _)| chk.expression.to_ascii_lowercase().contains(col))
    });
    cloned.ddl = crate::schema::synthesize_table_ddl(&cloned);
    cloned
}

/// Inspects a read-only SQL query AST and rejects it with `TesseraError::Forbidden` if it
/// explicitly references ANY column marked `ColumnMaskMode::Deny` (whether in `SELECT`, alias
/// `SELECT ssn AS x`, subquery `SELECT x FROM (SELECT ssn AS x FROM patients) t`, `WHERE`,
/// `GROUP BY`, `HAVING`, `ORDER BY`, or `JOIN ON`).
///
/// Wildcard queries (`SELECT * FROM patients`) without explicit mention of a denied column are
/// permitted here and have the denied columns stripped from the returned `QueryResult`.
pub fn check_sql_denied_columns(
    sql: &str,
    denied_columns_lower: &HashSet<String>,
    claims: &SessionClaims,
) -> TesseraResult<()> {
    if claims.is_admin || denied_columns_lower.is_empty() {
        return Ok(());
    }
    let stmts = Parser::parse_sql(&PostgreSqlDialect {}, sql)
        .map_err(|e| TesseraError::QueryError(format!("SQL parse error: {e}")))?;
    let mut mentioned_idents: HashSet<String> = HashSet::new();
    for stmt in &stmts {
        if let Statement::Query(q) = stmt {
            collect_query_column_idents(q, &mut mentioned_idents);
        }
    }
    for denied in denied_columns_lower {
        if mentioned_idents.contains(denied) {
            return Err(TesseraError::Forbidden(format!(
                "Access to column '{denied}' is denied by column-level security policy for role '{}'",
                claims.role_id
            )));
        }
    }
    Ok(())
}

fn collect_query_column_idents(q: &Query, out: &mut HashSet<String>) {
    if let Some(with) = &q.with {
        for cte in &with.cte_tables {
            collect_query_column_idents(&cte.query, out);
        }
    }
    collect_set_expr_idents(&q.body, out);
    if let Some(order_by) = &q.order_by {
        for ob in &order_by.exprs {
            collect_expr_idents(&ob.expr, out);
        }
    }
}

fn collect_set_expr_idents(body: &SetExpr, out: &mut HashSet<String>) {
    match body {
        SetExpr::Select(sel) => {
            for item in &sel.projection {
                match item {
                    SelectItem::UnnamedExpr(e) | SelectItem::ExprWithAlias { expr: e, .. } => {
                        collect_expr_idents(e, out);
                    }
                    _ => {}
                }
            }
            for twj in &sel.from {
                collect_factor_idents(&twj.relation, out);
                for j in &twj.joins {
                    collect_factor_idents(&j.relation, out);
                    if let datafusion::sql::sqlparser::ast::JoinOperator::Inner(c)
                    | datafusion::sql::sqlparser::ast::JoinOperator::LeftOuter(c)
                    | datafusion::sql::sqlparser::ast::JoinOperator::RightOuter(c)
                    | datafusion::sql::sqlparser::ast::JoinOperator::FullOuter(c) =
                        &j.join_operator
                    {
                        if let datafusion::sql::sqlparser::ast::JoinConstraint::On(e) = c {
                            collect_expr_idents(e, out);
                        }
                    }
                }
            }
            if let Some(w) = &sel.selection {
                collect_expr_idents(w, out);
            }
            if let datafusion::sql::sqlparser::ast::GroupByExpr::Expressions(exprs, _) =
                &sel.group_by
            {
                for e in exprs {
                    collect_expr_idents(e, out);
                }
            }
            if let Some(h) = &sel.having {
                collect_expr_idents(h, out);
            }
        }
        SetExpr::Query(sub) => collect_query_column_idents(sub, out),
        SetExpr::SetOperation { left, right, .. } => {
            collect_set_expr_idents(left, out);
            collect_set_expr_idents(right, out);
        }
        _ => {}
    }
}

fn collect_factor_idents(factor: &TableFactor, out: &mut HashSet<String>) {
    match factor {
        TableFactor::Derived { subquery, .. } => collect_query_column_idents(subquery, out),
        TableFactor::NestedJoin {
            table_with_joins, ..
        } => {
            collect_factor_idents(&table_with_joins.relation, out);
            for j in &table_with_joins.joins {
                collect_factor_idents(&j.relation, out);
            }
        }
        _ => {}
    }
}

fn collect_expr_idents(expr: &Expr, out: &mut HashSet<String>) {
    match expr {
        Expr::Identifier(id) => {
            out.insert(id.value.to_ascii_lowercase());
        }
        Expr::CompoundIdentifier(parts) => {
            if let Some(last) = parts.last() {
                out.insert(last.value.to_ascii_lowercase());
            }
        }
        Expr::BinaryOp { left, right, .. } => {
            collect_expr_idents(left, out);
            collect_expr_idents(right, out);
        }
        Expr::UnaryOp { expr, .. }
        | Expr::Nested(expr)
        | Expr::Cast { expr, .. }
        | Expr::IsNull(expr)
        | Expr::IsNotNull(expr) => {
            collect_expr_idents(expr, out);
        }
        Expr::Between {
            expr, low, high, ..
        } => {
            collect_expr_idents(expr, out);
            collect_expr_idents(low, out);
            collect_expr_idents(high, out);
        }
        Expr::InList { expr, list, .. } => {
            collect_expr_idents(expr, out);
            for e in list {
                collect_expr_idents(e, out);
            }
        }
        Expr::InSubquery { expr, subquery, .. } => {
            collect_expr_idents(expr, out);
            collect_query_column_idents(subquery, out);
        }
        Expr::Subquery(q) | Expr::Exists { subquery: q, .. } => {
            collect_query_column_idents(q, out);
        }
        Expr::Like { expr, pattern, .. } | Expr::ILike { expr, pattern, .. } => {
            collect_expr_idents(expr, out);
            collect_expr_idents(pattern, out);
        }
        Expr::Function(func) => {
            if let datafusion::sql::sqlparser::ast::FunctionArguments::List(arg_list) = &func.args {
                for arg in &arg_list.args {
                    if let datafusion::sql::sqlparser::ast::FunctionArg::Unnamed(
                        datafusion::sql::sqlparser::ast::FunctionArgExpr::Expr(e),
                    )
                    | datafusion::sql::sqlparser::ast::FunctionArg::Named {
                        arg: datafusion::sql::sqlparser::ast::FunctionArgExpr::Expr(e),
                        ..
                    } = arg
                    {
                        collect_expr_idents(e, out);
                    }
                }
            }
        }
        Expr::Case {
            operand,
            conditions,
            results,
            else_result,
        } => {
            if let Some(op) = operand {
                collect_expr_idents(op, out);
            }
            for c in conditions {
                collect_expr_idents(c, out);
            }
            for r in results {
                collect_expr_idents(r, out);
            }
            if let Some(er) = else_result {
                collect_expr_idents(er, out);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn all_six_masking_modes_transform_values_deterministically() {
        assert_eq!(
            mask_json_value(&json!("123-45-6789"), ColumnMaskMode::Deny),
            JsonValue::Null
        );
        assert_eq!(
            mask_json_value(&json!("123-45-6789"), ColumnMaskMode::Nullify),
            JsonValue::Null
        );
        assert_eq!(
            mask_json_value(&json!("123-45-6789"), ColumnMaskMode::Redact),
            json!("[REDACTED]")
        );
        assert_eq!(
            mask_json_value(&json!("123-45-6789"), ColumnMaskMode::MaskLast4),
            json!("****6789")
        );
        assert_eq!(
            mask_json_value(&json!("alice@acme.com"), ColumnMaskMode::MaskEmail),
            json!("a***@acme.com")
        );
        let h1 = mask_json_value(&json!("123-45-6789"), ColumnMaskMode::HashSha256);
        let h2 = mask_json_value(&json!("123-45-6789"), ColumnMaskMode::HashSha256);
        assert_eq!(h1, h2);
        assert_eq!(h1.as_str().unwrap().len(), 16);
        assert_ne!(h1.as_str().unwrap(), "123-45-6789");
    }

    #[test]
    fn denied_column_detector_catches_aliases_subqueries_and_where_clauses() {
        let claims = SessionClaims {
            user_id: "u1".into(),
            email: "u1@acme.test".into(),
            role_id: "analyst".into(),
            is_admin: false,
            custom: HashMap::new(),
        };
        let denied: HashSet<String> = ["ssn".to_string()].into_iter().collect();

        // Explicit alias & subquery alias MUST be caught
        assert!(
            check_sql_denied_columns("SELECT ssn AS x FROM patients", &denied, &claims).is_err()
        );
        assert!(check_sql_denied_columns(
            "SELECT x FROM (SELECT ssn AS x FROM patients) t",
            &denied,
            &claims
        )
        .is_err());
        assert!(check_sql_denied_columns(
            "SELECT id FROM patients WHERE ssn = '123-45-6789'",
            &denied,
            &claims
        )
        .is_err());
        // Wildcard without explicit mention passes here (column stripped from QueryResult)
        assert!(check_sql_denied_columns("SELECT * FROM patients", &denied, &claims).is_ok());
        assert!(
            check_sql_denied_columns("SELECT id, name FROM patients", &denied, &claims).is_ok()
        );
    }
}
