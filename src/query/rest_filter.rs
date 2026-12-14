//! Plane A Safe, SQL-Injection-Proof PostgREST Query Parser & SQL Builder.
//!
//! Converts URL query parameters (`?col=eq.val`, `neq`, `gt`, `gte`, `lt`, `lte`, `like`,
//! `ilike`, `in.(a,b,c)`, `is.null`, `is.not_null`, `not.*`), column projections (`?select=`),
//! multi-column ordering (`?order=col1.desc,col2.asc` + legacy `?sort=&dir=`), exact counts
//! (`Prefer: count=exact` / `?count=exact`), and keyset cursor pagination (`?after_pk=`) into
//! strictly schema-validated, typed SQL predicates.
//!
//! Zero raw SQL interpolation. Zero Plane B imports (Gate 1.1).

use crate::contracts::{ColumnDef, DataType, TableSchema, TesseraError, TesseraResult};
use crate::schema::SchemaRegistry;

/// Reserved query parameter names that are NOT treated as column filters.
const RESERVED_PARAMS: &[&str] = &[
    "select",
    "order",
    "limit",
    "offset",
    "sort",
    "dir",
    "count",
    "after_pk",
    "on_conflict",
    "confirm_all",
    "db",
];

/// PostgREST `Prefer` header conflict-resolution mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PreferResolution {
    #[default]
    None,
    MergeDuplicates,
    IgnoreDuplicates,
}

/// Parsed directives from the HTTP `Prefer` header.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PreferDirectives {
    pub count_exact: bool,
    pub resolution: PreferResolution,
}

/// Parses a comma-separated HTTP `Prefer` header (e.g. `count=exact, resolution=merge-duplicates`).
pub fn parse_prefer_header(raw: Option<&str>) -> PreferDirectives {
    let mut out = PreferDirectives::default();
    let Some(text) = raw else {
        return out;
    };
    for part in text.split(',') {
        let token = part.trim().to_ascii_lowercase();
        match token.as_str() {
            "count=exact" => out.count_exact = true,
            "resolution=merge-duplicates" => out.resolution = PreferResolution::MergeDuplicates,
            "resolution=ignore-duplicates" => out.resolution = PreferResolution::IgnoreDuplicates,
            _ => {}
        }
    }
    out
}

/// Validated filter predicate ready to emit as SQL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedFilter {
    pub column: String,
    pub sql_predicate: String,
}

/// Complete, schema-validated PostgREST query plan.
#[derive(Debug, Clone)]
pub struct RestQueryPlan {
    pub select_columns: Option<Vec<String>>,
    pub filters: Vec<ParsedFilter>,
    pub order_by: Vec<(String, bool)>,
    pub limit: usize,
    pub offset: usize,
    pub after_pk_sql: Option<String>,
    pub count_exact: bool,
    pub on_conflict: Vec<String>,
    pub confirm_all: bool,
}

impl RestQueryPlan {
    /// Returns the `WHERE` predicate for user filters ONLY (excluding `after_pk`), suitable for
    /// exact total counts and filtered `PATCH`/`DELETE` statements.
    pub fn filter_where_sql(&self) -> Option<String> {
        if self.filters.is_empty() {
            return None;
        }
        let parts: Vec<&str> = self
            .filters
            .iter()
            .map(|f| f.sql_predicate.as_str())
            .collect();
        Some(parts.join(" AND "))
    }

    /// Builds a validated `SELECT` SQL query for `GET /api/v1/data/{table}`.
    ///
    /// When `fetch_plus_one` is true, requests `limit + 1` rows so the caller can determine
    /// deterministically whether a `next_cursor` page exists.
    pub fn build_select_sql(&self, table_schema: &TableSchema, fetch_plus_one: bool) -> String {
        let pk_col = SchemaRegistry::primary_key_column(table_schema)
            .map(|c| c.name.as_str())
            .unwrap_or("id");

        let projection = match &self.select_columns {
            Some(cols) if !cols.is_empty() => cols
                .iter()
                .map(|c| quote_ident(c))
                .collect::<Vec<_>>()
                .join(", "),
            _ => "*".to_string(),
        };

        let mut sql = format!(
            "SELECT {projection} FROM {}",
            quote_ident(&table_schema.name)
        );

        let mut clauses: Vec<String> = self
            .filters
            .iter()
            .map(|f| f.sql_predicate.clone())
            .collect();
        if let Some(ref pk_lit) = self.after_pk_sql {
            clauses.push(format!("{} > {pk_lit}", quote_ident(pk_col)));
        }
        if !clauses.is_empty() {
            sql.push_str(" WHERE ");
            sql.push_str(&clauses.join(" AND "));
        }

        let mut order_terms: Vec<String> = self
            .order_by
            .iter()
            .map(|(col, desc)| {
                format!(
                    "{} {}",
                    quote_ident(col),
                    if *desc { "DESC" } else { "ASC" }
                )
            })
            .collect();

        // Keyset pagination requires deterministic ordering by PK
        if self.after_pk_sql.is_some()
            && !self
                .order_by
                .iter()
                .any(|(c, _)| c.eq_ignore_ascii_case(pk_col))
        {
            order_terms.push(format!("{} ASC", quote_ident(pk_col)));
        }

        if !order_terms.is_empty() {
            sql.push_str(" ORDER BY ");
            sql.push_str(&order_terms.join(", "));
        }

        let effective_limit = if fetch_plus_one {
            self.limit.saturating_add(1)
        } else {
            self.limit
        };
        sql.push_str(&format!(" LIMIT {effective_limit}"));
        if self.offset > 0 && self.after_pk_sql.is_none() {
            sql.push_str(&format!(" OFFSET {}", self.offset));
        }

        sql
    }

    /// Builds a validated `SELECT COUNT(*) AS cnt` SQL query honoring all filters (and Plane A RLS).
    pub fn build_count_sql(&self, table_schema: &TableSchema) -> String {
        let mut sql = format!(
            "SELECT COUNT(*) AS cnt FROM {}",
            quote_ident(&table_schema.name)
        );
        if let Some(where_clause) = self.filter_where_sql() {
            sql.push_str(" WHERE ");
            sql.push_str(&where_clause);
        }
        sql
    }

    /// Builds a validated `SELECT "<pk_col>"` query for locating rows matching filters prior to
    /// RLS-enforced bulk `PATCH` or `DELETE`.
    pub fn build_matching_pk_sql(&self, table_schema: &TableSchema) -> String {
        let pk_col = SchemaRegistry::primary_key_column(table_schema)
            .map(|c| c.name.as_str())
            .unwrap_or("id");
        let mut sql = format!(
            "SELECT {} FROM {}",
            quote_ident(pk_col),
            quote_ident(&table_schema.name)
        );
        if let Some(where_clause) = self.filter_where_sql() {
            sql.push_str(" WHERE ");
            sql.push_str(&where_clause);
        }
        sql
    }
}

/// Quotes a validated canonical identifier safely for PostgreSQL / DataFusion SQL.
pub fn quote_ident(ident: &str) -> String {
    format!("\"{}\"", ident.replace('"', "\"\""))
}

/// Parses a raw URL query string and optional `Prefer` header into a strictly validated
/// `RestQueryPlan` against `table_schema`.
pub fn parse_rest_query(
    table_schema: &TableSchema,
    raw_query: &str,
    prefer_header: Option<&str>,
) -> TesseraResult<RestQueryPlan> {
    let prefer = parse_prefer_header(prefer_header);

    let pairs = decode_query_pairs(raw_query)?;

    let mut select_columns: Option<Vec<String>> = None;
    let mut order_by: Vec<(String, bool)> = Vec::new();
    let mut legacy_sort: Option<String> = None;
    let mut legacy_dir_desc = false;
    let mut limit: usize = 100;
    let mut offset: usize = 0;
    let mut after_pk_raw: Option<String> = None;
    let mut count_exact = prefer.count_exact;
    let mut on_conflict: Vec<String> = Vec::new();
    let mut confirm_all = false;
    let mut filters: Vec<ParsedFilter> = Vec::new();

    for (key, val) in pairs {
        let key_trimmed = key.trim();
        if key_trimmed.is_empty() {
            continue;
        }
        let key_lower = key_trimmed.to_ascii_lowercase();

        if RESERVED_PARAMS.contains(&key_lower.as_str()) {
            match key_lower.as_str() {
                "select" => {
                    let trimmed = val.trim();
                    if !trimmed.is_empty() && trimmed != "*" {
                        let mut cols = Vec::new();
                        for raw_col in trimmed.split(',') {
                            let c = raw_col.trim();
                            if c.is_empty() {
                                continue;
                            }
                            let col_def = find_column(table_schema, c)?;
                            cols.push(col_def.name.clone());
                        }
                        if cols.is_empty() {
                            return Err(TesseraError::InvalidInput(
                                "select parameter must specify at least one valid column".into(),
                            ));
                        }
                        select_columns = Some(cols);
                    }
                }
                "order" => {
                    for raw_term in val.split(',') {
                        let term = raw_term.trim();
                        if term.is_empty() {
                            continue;
                        }
                        let mut parts = term.split('.');
                        let col_part = parts.next().unwrap_or("").trim();
                        let dir_part = parts.next().map(str::trim);
                        if parts.next().is_some() {
                            return Err(TesseraError::InvalidInput(format!(
                                "Invalid order clause '{term}'; expected 'col' or 'col.asc|desc'"
                            )));
                        }
                        let col_def = find_column(table_schema, col_part)?;
                        let is_desc = match dir_part {
                            None => false,
                            Some(d) if d.eq_ignore_ascii_case("asc") => false,
                            Some(d) if d.eq_ignore_ascii_case("desc") => true,
                            Some(other) => {
                                return Err(TesseraError::InvalidInput(format!(
                                    "Invalid sort direction '{other}' in order clause; expected 'asc' or 'desc'"
                                )));
                            }
                        };
                        order_by.push((col_def.name.clone(), is_desc));
                    }
                }
                "sort" => {
                    let trimmed = val.trim();
                    if !trimmed.is_empty() {
                        let col_def = find_column(table_schema, trimmed)?;
                        legacy_sort = Some(col_def.name.clone());
                    }
                }
                "dir" => {
                    let trimmed = val.trim();
                    if trimmed.eq_ignore_ascii_case("desc") {
                        legacy_dir_desc = true;
                    } else if trimmed.eq_ignore_ascii_case("asc") || trimmed.is_empty() {
                        legacy_dir_desc = false;
                    } else {
                        return Err(TesseraError::InvalidInput(format!(
                            "Invalid dir '{trimmed}'; expected 'asc' or 'desc'"
                        )));
                    }
                }
                "limit" => {
                    let parsed = val.trim().parse::<usize>().map_err(|_| {
                        TesseraError::InvalidInput(format!(
                            "Invalid limit '{val}'; expected positive integer"
                        ))
                    })?;
                    limit = parsed.clamp(1, 1000);
                }
                "offset" => {
                    let parsed = val.trim().parse::<usize>().map_err(|_| {
                        TesseraError::InvalidInput(format!(
                            "Invalid offset '{val}'; expected non-negative integer"
                        ))
                    })?;
                    offset = parsed;
                }
                "after_pk" => {
                    let trimmed = val.trim();
                    if !trimmed.is_empty() {
                        after_pk_raw = Some(trimmed.to_string());
                    }
                }
                "count" => {
                    if val.trim().eq_ignore_ascii_case("exact") {
                        count_exact = true;
                    }
                }
                "on_conflict" => {
                    for raw_col in val.split(',') {
                        let c = raw_col.trim();
                        if c.is_empty() {
                            continue;
                        }
                        let col_def = find_column(table_schema, c)?;
                        on_conflict.push(col_def.name.clone());
                    }
                }
                "confirm_all" => {
                    confirm_all = matches!(
                        val.trim().to_ascii_lowercase().as_str(),
                        "true" | "1" | "yes"
                    );
                }
                _ => {}
            }
            continue;
        }

        // Column filter parameter: `?col=<op>.<val>`
        let col_def = find_column(table_schema, key_trimmed)?;
        let predicate = build_filter_predicate(col_def, &val)?;
        filters.push(ParsedFilter {
            column: col_def.name.clone(),
            sql_predicate: predicate,
        });
    }

    // Legacy ?sort=&dir= fallback when ?order= was not supplied
    if order_by.is_empty() {
        if let Some(col) = legacy_sort {
            order_by.push((col, legacy_dir_desc));
        }
    }

    // Validate and type-format after_pk cursor literal against the table's PK column
    let after_pk_sql = match after_pk_raw {
        Some(raw) => {
            let pk_col = SchemaRegistry::primary_key_column(table_schema).ok_or_else(|| {
                TesseraError::InvalidInput(format!(
                    "Table '{}' has no primary key column for cursor pagination",
                    table_schema.name
                ))
            })?;
            Some(format_typed_sql_literal(pk_col, &raw)?)
        }
        None => None,
    };

    Ok(RestQueryPlan {
        select_columns,
        filters,
        order_by,
        limit,
        offset,
        after_pk_sql,
        count_exact,
        on_conflict,
        confirm_all,
    })
}

fn decode_query_pairs(raw_query: &str) -> TesseraResult<Vec<(String, String)>> {
    let mut pairs = Vec::new();
    let trimmed = raw_query.trim().trim_start_matches('?');
    if trimmed.is_empty() {
        return Ok(pairs);
    }
    for segment in trimmed.split('&') {
        if segment.is_empty() {
            continue;
        }
        let mut parts = segment.splitn(2, '=');
        let raw_k = parts.next().unwrap_or("");
        let raw_v = parts.next().unwrap_or("");
        let k = urlencoding::decode(&raw_k.replace('+', " "))
            .map_err(|e| TesseraError::InvalidInput(format!("Invalid URL encoding in key: {e}")))?
            .into_owned();
        let v = urlencoding::decode(&raw_v.replace('+', " "))
            .map_err(|e| TesseraError::InvalidInput(format!("Invalid URL encoding in value: {e}")))?
            .into_owned();
        pairs.push((k, v));
    }
    Ok(pairs)
}

fn find_column<'a>(table_schema: &'a TableSchema, raw_col: &str) -> TesseraResult<&'a ColumnDef> {
    let clean = raw_col.trim();
    if clean.is_empty() || !clean.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(TesseraError::InvalidInput(format!(
            "Invalid column identifier '{raw_col}'"
        )));
    }
    table_schema
        .columns
        .iter()
        .find(|c| c.name.eq_ignore_ascii_case(clean))
        .ok_or_else(|| {
            TesseraError::InvalidInput(format!(
                "Unknown column '{clean}' on table '{}'",
                table_schema.name
            ))
        })
}

fn build_filter_predicate(col: &ColumnDef, raw_expr: &str) -> TesseraResult<String> {
    let expr = raw_expr.trim();
    if expr.is_empty() {
        return Err(TesseraError::InvalidInput(format!(
            "Empty filter expression for column '{}'",
            col.name
        )));
    }

    // Handle optional `not.` negation prefix (e.g., `not.eq.paid`, `not.in.(a,b)`, `not.is.null`)
    let (negated, rest) = if let Some(after_not) = expr.strip_prefix("not.") {
        (true, after_not)
    } else if let Some(after_not) = expr.strip_prefix("NOT.") {
        (true, after_not)
    } else {
        (false, expr)
    };

    let Some((op_raw, operand)) = rest.split_once('.') else {
        return Err(TesseraError::InvalidInput(format!(
            "Malformed filter '{raw_expr}' on column '{}'; expected '<op>.<value>' (e.g. eq.paid, gt.100, is.null, in.(a,b))",
            col.name
        )));
    };

    let op = op_raw.trim().to_ascii_lowercase();
    let col_ident = quote_ident(&col.name);

    let inner = match op.as_str() {
        "eq" => {
            let lit = format_typed_sql_literal(col, operand)?;
            format!("{col_ident} = {lit}")
        }
        "neq" => {
            let lit = format_typed_sql_literal(col, operand)?;
            format!("{col_ident} != {lit}")
        }
        "gt" => {
            let lit = format_typed_sql_literal(col, operand)?;
            format!("{col_ident} > {lit}")
        }
        "gte" => {
            let lit = format_typed_sql_literal(col, operand)?;
            format!("{col_ident} >= {lit}")
        }
        "lt" => {
            let lit = format_typed_sql_literal(col, operand)?;
            format!("{col_ident} < {lit}")
        }
        "lte" => {
            let lit = format_typed_sql_literal(col, operand)?;
            format!("{col_ident} <= {lit}")
        }
        "like" => {
            if !matches!(
                col.data_type,
                DataType::Text | DataType::Timestamp | DataType::Json
            ) {
                return Err(TesseraError::InvalidInput(format!(
                    "Operator 'like' is only supported on text/timestamp columns (column '{}')",
                    col.name
                )));
            }
            let pat = operand.replace('*', "%");
            let lit = escape_sql_string(&pat)?;
            format!("{col_ident} LIKE {lit}")
        }
        "ilike" => {
            if !matches!(
                col.data_type,
                DataType::Text | DataType::Timestamp | DataType::Json
            ) {
                return Err(TesseraError::InvalidInput(format!(
                    "Operator 'ilike' is only supported on text/timestamp columns (column '{}')",
                    col.name
                )));
            }
            let pat = operand.replace('*', "%");
            let lit = escape_sql_string(&pat)?;
            format!("{col_ident} ILIKE {lit}")
        }
        "is" => match operand.trim().to_ascii_lowercase().as_str() {
            "null" => format!("{col_ident} IS NULL"),
            "not_null" | "notnull" => format!("{col_ident} IS NOT NULL"),
            "true" => {
                if col.data_type != DataType::Boolean {
                    return Err(TesseraError::InvalidInput(format!(
                        "Operator 'is.true' requires a BOOLEAN column (column '{}')",
                        col.name
                    )));
                }
                format!("{col_ident} = TRUE")
            }
            "false" => {
                if col.data_type != DataType::Boolean {
                    return Err(TesseraError::InvalidInput(format!(
                        "Operator 'is.false' requires a BOOLEAN column (column '{}')",
                        col.name
                    )));
                }
                format!("{col_ident} = FALSE")
            }
            other => {
                return Err(TesseraError::InvalidInput(format!(
                    "Invalid 'is' operand '{other}' on column '{}'; expected null, not_null, true, or false",
                    col.name
                )));
            }
        },
        "in" => {
            let items = parse_in_list(operand)?;
            if items.is_empty() {
                return Err(TesseraError::InvalidInput(format!(
                    "Operator 'in' requires at least one item on column '{}'",
                    col.name
                )));
            }
            let mut lits = Vec::with_capacity(items.len());
            for item in items {
                lits.push(format_typed_sql_literal(col, &item)?);
            }
            format!("{col_ident} IN ({})", lits.join(", "))
        }
        other => {
            return Err(TesseraError::InvalidInput(format!(
                "Unsupported filter operator '{other}' on column '{}'",
                col.name
            )));
        }
    };

    if negated {
        Ok(format!("NOT ({inner})"))
    } else {
        Ok(inner)
    }
}

fn parse_in_list(raw: &str) -> TesseraResult<Vec<String>> {
    let trimmed = raw.trim();
    let Some(inner) = trimmed.strip_prefix('(').and_then(|s| s.strip_suffix(')')) else {
        return Err(TesseraError::InvalidInput(format!(
            "Invalid 'in' list '{raw}'; expected 'in.(val1,val2,...)'"
        )));
    };
    if inner.trim().is_empty() {
        return Ok(Vec::new());
    }

    let mut items = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut chars = inner.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    current.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                current.push(ch);
            }
        } else {
            match ch {
                '"' => in_quotes = true,
                ',' => {
                    items.push(current.trim().to_string());
                    current.clear();
                }
                other => current.push(other),
            }
        }
    }
    if in_quotes {
        return Err(TesseraError::InvalidInput(
            "Unterminated quote inside 'in.(...)' filter list".into(),
        ));
    }
    items.push(current.trim().to_string());
    Ok(items)
}

fn escape_sql_string(raw: &str) -> TesseraResult<String> {
    if raw.contains('\0') {
        return Err(TesseraError::InvalidInput(
            "NUL bytes are not permitted in filter values".into(),
        ));
    }
    Ok(format!("'{}'", raw.replace('\'', "''")))
}

fn format_typed_sql_literal(col: &ColumnDef, raw: &str) -> TesseraResult<String> {
    match col.data_type {
        DataType::Integer => {
            let parsed = raw.trim().parse::<i64>().map_err(|_| {
                TesseraError::InvalidInput(format!(
                    "Column '{}' expects INTEGER filter value, got '{raw}'",
                    col.name
                ))
            })?;
            Ok(parsed.to_string())
        }
        DataType::Real => {
            let parsed = raw.trim().parse::<f64>().map_err(|_| {
                TesseraError::InvalidInput(format!(
                    "Column '{}' expects REAL filter value, got '{raw}'",
                    col.name
                ))
            })?;
            if !parsed.is_finite() {
                return Err(TesseraError::InvalidInput(format!(
                    "Column '{}' expects finite REAL filter value",
                    col.name
                )));
            }
            Ok(parsed.to_string())
        }
        DataType::Boolean => match raw.trim().to_ascii_lowercase().as_str() {
            "true" | "1" => Ok("TRUE".to_string()),
            "false" | "0" => Ok("FALSE".to_string()),
            _ => Err(TesseraError::InvalidInput(format!(
                "Column '{}' expects BOOLEAN filter value (true/false), got '{raw}'",
                col.name
            ))),
        },
        DataType::Text | DataType::Timestamp | DataType::Json | DataType::Blob => {
            escape_sql_string(raw)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn invoices_schema() -> TableSchema {
        TableSchema {
            name: "invoices".into(),
            columns: vec![
                ColumnDef {
                    name: "id".into(),
                    data_type: DataType::Text,
                    nullable: false,
                    primary_key: true,
                    unique: true,
                    default_expr: None,
                },
                ColumnDef {
                    name: "vendor_id".into(),
                    data_type: DataType::Text,
                    nullable: false,
                    primary_key: false,
                    unique: false,
                    default_expr: None,
                },
                ColumnDef {
                    name: "amount".into(),
                    data_type: DataType::Real,
                    nullable: false,
                    primary_key: false,
                    unique: false,
                    default_expr: None,
                },
                ColumnDef {
                    name: "qty".into(),
                    data_type: DataType::Integer,
                    nullable: true,
                    primary_key: false,
                    unique: false,
                    default_expr: None,
                },
                ColumnDef {
                    name: "status".into(),
                    data_type: DataType::Text,
                    nullable: true,
                    primary_key: false,
                    unique: false,
                    default_expr: None,
                },
                ColumnDef {
                    name: "paid".into(),
                    data_type: DataType::Boolean,
                    nullable: true,
                    primary_key: false,
                    unique: false,
                    default_expr: None,
                },
            ],
            foreign_keys: vec![],
            check_constraints: vec![],
            ddl: String::new(),
        }
    }

    #[test]
    fn parses_all_12_postgrest_operators_projection_order_cursor_and_prefer() {
        let tbl = invoices_schema();
        let q = "select=id,status,amount&status=eq.pending&vendor_id=neq.v9&amount=gt.10.5&amount=gte.10&amount=lt.500&amount=lte.499.5&qty=in.(1,2,3)&status=like.*pend*&status=ilike.*PEND*&qty=is.not_null&paid=is.null&status=not.eq.void&vendor_id=not.in.(v7,v8)&order=amount.desc,id.asc&after_pk=inv-100&limit=25";
        let plan = parse_rest_query(&tbl, q, Some("count=exact")).unwrap();

        assert_eq!(
            plan.select_columns,
            Some(vec!["id".into(), "status".into(), "amount".into()])
        );
        assert!(plan.count_exact);
        assert_eq!(plan.limit, 25);
        assert_eq!(
            plan.order_by,
            vec![("amount".into(), true), ("id".into(), false)]
        );
        assert_eq!(plan.filters.len(), 13);

        let sql = plan.build_select_sql(&tbl, true);
        assert!(sql.starts_with(r#"SELECT "id", "status", "amount" FROM "invoices" WHERE "#));
        assert!(sql.contains(r#""status" = 'pending'"#));
        assert!(sql.contains(r#""vendor_id" != 'v9'"#));
        assert!(sql.contains(r#""amount" > 10.5"#));
        assert!(sql.contains(r#""amount" >= 10"#));
        assert!(sql.contains(r#""amount" < 500"#));
        assert!(sql.contains(r#""amount" <= 499.5"#));
        assert!(sql.contains(r#""qty" IN (1, 2, 3)"#));
        assert!(sql.contains(r#""status" LIKE '%pend%'"#));
        assert!(sql.contains(r#""status" ILIKE '%PEND%'"#));
        assert!(sql.contains(r#""qty" IS NOT NULL"#));
        assert!(sql.contains(r#""paid" IS NULL"#));
        assert!(sql.contains(r#"NOT ("status" = 'void')"#));
        assert!(sql.contains(r#"NOT ("vendor_id" IN ('v7', 'v8'))"#));
        assert!(sql.contains(r#""id" > 'inv-100'"#));
        assert!(sql.contains(r#"ORDER BY "amount" DESC, "id" ASC"#));
        assert!(sql.ends_with("LIMIT 26"));
    }

    #[test]
    fn rejects_sql_injection_payloads_in_columns_numeric_values_order_and_select() {
        let tbl = invoices_schema();

        // 1. SQL injection in column name
        assert!(parse_rest_query(&tbl, "id;DROP TABLE invoices=eq.1", None).is_err());
        assert!(parse_rest_query(&tbl, "1=1 OR status=eq.paid", None).is_err());

        // 2. SQL injection in INTEGER / REAL filter values
        assert!(parse_rest_query(&tbl, "qty=eq.1 OR 1=1", None).is_err());
        assert!(parse_rest_query(&tbl, "amount=gt.10; DROP TABLE invoices;--", None).is_err());
        assert!(parse_rest_query(&tbl, "qty=in.(1,2 OR 1=1)", None).is_err());

        // 3. SQL injection in select / order / on_conflict
        assert!(parse_rest_query(&tbl, "select=id,(SELECT 1)", None).is_err());
        assert!(parse_rest_query(&tbl, "order=id.asc;DROP TABLE invoices", None).is_err());
        assert!(parse_rest_query(&tbl, "on_conflict=id;DROP TABLE invoices", None).is_err());

        // 4. Single-quote injection inside TEXT value is safely doubled (inert string literal)
        let safe = parse_rest_query(
            &tbl,
            "status=eq.%27%3B%20DROP%20TABLE%20invoices%3B--",
            None,
        )
        .unwrap();
        let sql = safe.build_select_sql(&tbl, false);
        assert!(sql.contains(r#""status" = '''; DROP TABLE invoices;--'"#));
    }
}
