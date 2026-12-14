//! Plane A Safe Schema Evolution (`ALTER TABLE`, `DROP TABLE`), RLS-Enforced Virtual SQL Views
//! (`CREATE [OR REPLACE] VIEW`, `DROP VIEW`), Dry-Run Schema Diff Preview, and Versioned
//! Checksum-Verified Migration Ledger (`_ai_meta["migrations"]` & `_ai_meta["views"]`).
//!
//! Strictly Plane A: zero Plane B / AI / skills / MCP imports (Gate 1.1).
//! Every migration executes all validation, data rewrites, index updates, metadata persistence,
//! and audit logging inside ONE SINGLE `redb` ACID `WriteTransaction` (`Durability::Immediate`).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use chrono::Utc;
use datafusion::sql::sqlparser::ast::{
    AlterColumnOperation, AlterTableOperation, ColumnDef as SqlColumnDef, ColumnOption, Expr,
    ObjectType, Query as SqlQuery, SelectItem, SetExpr, Statement, TableConstraint, TableFactor,
};
use datafusion::sql::sqlparser::dialect::PostgreSqlDialect;
use datafusion::sql::sqlparser::parser::Parser;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as JsonValue};
use sha2::{Digest, Sha256};

use crate::contracts::{
    generate_trace_id, is_system_table, AuditActionType, AuditEvent, CheckConstraintDef, ColumnDef,
    DataType, DatabaseSchema, ForeignKeyDef, RlsPolicy, RowMap, TableSchema, TesseraError,
    TesseraResult,
};
use crate::schema::check_eval::evaluate_check_expr;
use crate::schema::registry::{
    evaluate_default_expr, json_values_equal, map_sql_data_type, pk_value_to_string, SchemaRegistry,
};
use crate::storage::{
    encode_row_index_key, IndexDef, META_INDEXES_KEY, META_SCHEMA_KEY, META_TABLE,
};

/// `_ai_meta` key storing persisted virtual SQL views (`Vec<ViewDef>`).
pub const META_VIEWS_KEY: &str = "views";

/// `_ai_meta` key storing the immutable applied migrations ledger (`Vec<MigrationRecord>`).
pub const META_MIGRATIONS_KEY: &str = "migrations";

/// Persisted virtual SQL view definition (stored per-DB in `_ai_meta["views"]`, Rule 9).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ViewDef {
    pub name: String,
    pub sql: String,
    /// Transitive underlying physical user tables referenced by this view (used for RBAC + RLS).
    #[serde(default)]
    pub base_tables: Vec<String>,
    pub created_at: String,
}

/// Immutable record appended to `_ai_meta["migrations"]` whenever `apply_migration` commits.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MigrationRecord {
    pub version: u64,
    pub id: String,
    pub name: String,
    pub sql_sha256: String,
    pub sql: String,
    pub applied_at: String,
    pub summary: String,
}

/// Structural diff & destructive impact summary computed by `preview_ddl_diff` / `preview_migration`
/// without mutating disk.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SchemaDiffPreview {
    pub tables_added: Vec<String>,
    pub tables_dropped: Vec<String>,
    pub tables_renamed: Vec<(String, String)>,
    pub columns_added: Vec<String>,
    pub columns_dropped: Vec<String>,
    pub columns_renamed: Vec<String>,
    pub columns_altered: Vec<String>,
    pub constraints_added: Vec<String>,
    pub constraints_dropped: Vec<String>,
    pub indexes_added: Vec<String>,
    pub indexes_dropped: Vec<String>,
    pub views_added: Vec<String>,
    pub views_dropped: Vec<String>,
    pub destructive_warnings: Vec<String>,
    pub sql_sha256: String,
    pub already_applied: bool,
}

impl SchemaDiffPreview {
    pub fn summary_line(&self) -> String {
        let mut parts = Vec::new();
        if !self.tables_added.is_empty() {
            parts.push(format!("+tables({})", self.tables_added.join(",")));
        }
        if !self.tables_dropped.is_empty() {
            parts.push(format!("-tables({})", self.tables_dropped.join(",")));
        }
        if !self.tables_renamed.is_empty() {
            let rs: Vec<String> = self
                .tables_renamed
                .iter()
                .map(|(a, b)| format!("{a}->{b}"))
                .collect();
            parts.push(format!("~tables({})", rs.join(",")));
        }
        if !self.columns_added.is_empty() {
            parts.push(format!("+cols({})", self.columns_added.join(",")));
        }
        if !self.columns_dropped.is_empty() {
            parts.push(format!("-cols({})", self.columns_dropped.join(",")));
        }
        if !self.columns_renamed.is_empty() {
            parts.push(format!("~cols({})", self.columns_renamed.join(",")));
        }
        if !self.columns_altered.is_empty() {
            parts.push(format!("!cols({})", self.columns_altered.join(",")));
        }
        if !self.constraints_added.is_empty() {
            parts.push(format!(
                "+constraints({})",
                self.constraints_added.join(",")
            ));
        }
        if !self.indexes_added.is_empty() {
            parts.push(format!("+idx({})", self.indexes_added.join(",")));
        }
        if !self.indexes_dropped.is_empty() {
            parts.push(format!("-idx({})", self.indexes_dropped.join(",")));
        }
        if !self.views_added.is_empty() {
            parts.push(format!("+views({})", self.views_added.join(",")));
        }
        if !self.views_dropped.is_empty() {
            parts.push(format!("-views({})", self.views_dropped.join(",")));
        }
        if parts.is_empty() {
            "no-op".to_string()
        } else {
            parts.join("; ")
        }
    }
}

/// Result returned by `SchemaRegistry::apply_migration`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MigrationApplyOutcome {
    pub record: MigrationRecord,
    pub diff: SchemaDiffPreview,
    pub already_applied: bool,
}

/// Computes canonical SHA-256 hex checksum of migration SQL (trimmed, LF-normalized).
pub fn migration_sql_sha256(sql: &str) -> String {
    let normalized = sql.replace("\r\n", "\n");
    let trimmed = normalized.trim();
    let mut hasher = Sha256::new();
    hasher.update(trimmed.as_bytes());
    hex::encode(hasher.finalize())
}

/// Synthesizes a clean portable `CREATE TABLE ...` DDL string from a `TableSchema`.
pub fn synthesize_table_ddl(tbl: &TableSchema) -> String {
    let mut parts: Vec<String> = Vec::new();
    for col in &tbl.columns {
        let sql_ty = match col.data_type {
            DataType::Integer => "INTEGER",
            DataType::Real => "REAL",
            DataType::Text => "TEXT",
            DataType::Boolean => "BOOLEAN",
            DataType::Timestamp => "TIMESTAMP",
            DataType::Json => "JSON",
            DataType::Blob => "BLOB",
        };
        let mut s = format!("{} {}", col.name, sql_ty);
        if col.primary_key {
            s.push_str(" PRIMARY KEY");
        } else {
            if !col.nullable {
                s.push_str(" NOT NULL");
            }
            if col.unique {
                s.push_str(" UNIQUE");
            }
        }
        if let Some(ref def) = col.default_expr {
            s.push_str(&format!(" DEFAULT {def}"));
        }
        parts.push(s);
    }
    for fk in &tbl.foreign_keys {
        let mut s = format!(
            "FOREIGN KEY ({}) REFERENCES {} ({})",
            fk.column, fk.ref_table, fk.ref_column
        );
        if let Some(ref act) = fk.on_delete {
            s.push_str(&format!(" ON DELETE {act}"));
        }
        parts.push(s);
    }
    for chk in &tbl.check_constraints {
        parts.push(format!(
            "CONSTRAINT {} CHECK ({})",
            chk.name, chk.expression
        ));
    }
    format!("CREATE TABLE {} ({})", tbl.name, parts.join(", "))
}

// ============================================================================
// Internal Staged ACID Evolution State
// ============================================================================

struct StagedEvolution {
    schema: DatabaseSchema,
    indexes: Vec<IndexDef>,
    views: Vec<ViewDef>,
    /// Lazy-loaded & mutated rows per table (`lowercase_table -> BTreeMap<pk, RowMap>`).
    rows: HashMap<String, BTreeMap<String, RowMap>>,
    /// Tables whose rows were modified or created and must be rewritten to `redb`.
    dirty_row_tables: BTreeSet<String>,
    /// Tables that must be physically dropped in `redb`.
    drop_physical_tables: BTreeSet<String>,
    /// Tables that must be ensured in `redb`.
    ensure_physical_tables: BTreeSet<String>,
    /// Index names whose physical B-Tree table must be freshly backfilled on commit.
    rebuild_indexes: BTreeSet<String>,
    /// Physical `_ai_idx__*` table names to drop on commit.
    drop_index_tables: BTreeSet<String>,
    diff: SchemaDiffPreview,
    rls_policies: Vec<RlsPolicy>,
}

impl StagedEvolution {
    fn load_rows_for_table(
        &mut self,
        registry: &SchemaRegistry,
        table_name: &str,
    ) -> TesseraResult<&BTreeMap<String, RowMap>> {
        let key = table_name.to_ascii_lowercase();
        if !self.rows.contains_key(&key) {
            let scanned: BTreeMap<String, RowMap> = registry
                .storage_provider()
                .scan_rows(table_name)?
                .into_iter()
                .collect();
            self.rows.insert(key.clone(), scanned);
        }
        Ok(self.rows.get(&key).expect("just inserted"))
    }

    fn load_rows_for_table_mut(
        &mut self,
        registry: &SchemaRegistry,
        table_name: &str,
    ) -> TesseraResult<&mut BTreeMap<String, RowMap>> {
        let key = table_name.to_ascii_lowercase();
        if !self.rows.contains_key(&key) {
            let scanned: BTreeMap<String, RowMap> = registry
                .storage_provider()
                .scan_rows(table_name)?
                .into_iter()
                .collect();
            self.rows.insert(key.clone(), scanned);
        }
        Ok(self.rows.get_mut(&key).expect("just inserted"))
    }

    fn find_table_idx(&self, name: &str) -> Option<usize> {
        self.schema
            .tables
            .iter()
            .position(|t| t.name.eq_ignore_ascii_case(name))
    }

    fn ensure_auto_indexes_for_table(&mut self, tbl_name: &str, composite_uniques: &[Vec<String>]) {
        let Some(tidx) = self.find_table_idx(tbl_name) else {
            return;
        };
        let tbl = self.schema.tables[tidx].clone();
        let t_low = tbl.name.to_ascii_lowercase();

        let mut desired: Vec<IndexDef> = Vec::new();
        let mut indexed_single_cols: HashSet<String> = HashSet::new();
        for col in &tbl.columns {
            if col.primary_key && col.data_type == DataType::Integer {
                let c_low = col.name.to_ascii_lowercase();
                desired.push(IndexDef {
                    name: format!("auto_pk_{t_low}_{c_low}"),
                    table: tbl.name.clone(),
                    columns: vec![col.name.clone()],
                    unique: true,
                    auto: true,
                });
                indexed_single_cols.insert(c_low);
            } else if col.unique && !col.primary_key {
                let c_low = col.name.to_ascii_lowercase();
                desired.push(IndexDef {
                    name: format!("auto_uniq_{t_low}_{c_low}"),
                    table: tbl.name.clone(),
                    columns: vec![col.name.clone()],
                    unique: true,
                    auto: true,
                });
                indexed_single_cols.insert(c_low);
            }
        }
        for fk in &tbl.foreign_keys {
            let c_low = fk.column.to_ascii_lowercase();
            if indexed_single_cols.insert(c_low.clone()) {
                desired.push(IndexDef {
                    name: format!("auto_fk_{t_low}_{c_low}"),
                    table: tbl.name.clone(),
                    columns: vec![fk.column.clone()],
                    unique: false,
                    auto: true,
                });
            }
        }
        for cols in composite_uniques {
            let suffix = cols
                .iter()
                .map(|c| c.to_ascii_lowercase())
                .collect::<Vec<_>>()
                .join("_");
            desired.push(IndexDef {
                name: format!("auto_uniq_{t_low}_{suffix}"),
                table: tbl.name.clone(),
                columns: cols.clone(),
                unique: true,
                auto: true,
            });
        }

        for def in desired {
            let already = self
                .indexes
                .iter()
                .any(|i| i.name.eq_ignore_ascii_case(&def.name));
            if !already {
                self.rebuild_indexes.insert(def.name.to_ascii_lowercase());
                self.indexes.push(def);
            }
        }
    }
}

/// Token-boundary case-insensitive identifier check (used to detect column usage in CHECK,
/// RLS `USING`/`WITH CHECK`, and View SQL without false substring matches).
fn sql_contains_ident(sql: &str, ident: &str) -> bool {
    let target = ident.to_ascii_lowercase();
    let mut cur = String::new();
    let mut in_single = false;
    let chars: Vec<char> = sql.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '\'' {
            if in_single && i + 1 < chars.len() && chars[i + 1] == '\'' {
                i += 2;
                continue;
            }
            in_single = !in_single;
            cur.clear();
            i += 1;
            continue;
        }
        if in_single {
            i += 1;
            continue;
        }
        if ch.is_ascii_alphanumeric() || ch == '_' {
            cur.push(ch.to_ascii_lowercase());
        } else {
            if cur == target {
                return true;
            }
            cur.clear();
        }
        i += 1;
    }
    cur == target
}

fn parse_sql_column_def(
    table_name: &str,
    col: &SqlColumnDef,
) -> (ColumnDef, Vec<ForeignKeyDef>, Vec<CheckConstraintDef>) {
    let col_name = col.name.value.clone();
    let data_type = map_sql_data_type(&col.data_type);
    let mut nullable = true;
    let mut primary_key = false;
    let mut unique = false;
    let mut default_expr = None;
    let mut fks = Vec::new();
    let mut checks = Vec::new();

    for opt_def in &col.options {
        match &opt_def.option {
            ColumnOption::NotNull => nullable = false,
            ColumnOption::Null => nullable = true,
            ColumnOption::Unique { is_primary, .. } => {
                if *is_primary {
                    primary_key = true;
                    nullable = false;
                    unique = true;
                } else {
                    unique = true;
                }
            }
            ColumnOption::Default(expr) => {
                default_expr = Some(expr.to_string());
            }
            ColumnOption::Check(expr) => {
                let name = opt_def
                    .name
                    .as_ref()
                    .map(|n| n.value.clone())
                    .unwrap_or_else(|| format!("chk_{table_name}_{col_name}"));
                checks.push(CheckConstraintDef {
                    name,
                    expression: expr.to_string(),
                });
            }
            ColumnOption::ForeignKey {
                foreign_table,
                referred_columns,
                on_delete,
                ..
            } => {
                let ref_table = foreign_table
                    .0
                    .last()
                    .map(|i| i.value.clone())
                    .unwrap_or_default();
                let ref_column = referred_columns
                    .first()
                    .map(|i| i.value.clone())
                    .unwrap_or_else(|| "id".to_string());
                fks.push(ForeignKeyDef {
                    column: col_name.clone(),
                    ref_table,
                    ref_column,
                    on_delete: on_delete.as_ref().map(|a| a.to_string()),
                });
            }
            _ => {}
        }
    }

    (
        ColumnDef {
            name: col_name,
            data_type,
            nullable,
            primary_key,
            unique,
            default_expr,
        },
        fks,
        checks,
    )
}

fn collect_view_referenced_tables(query: &SqlQuery) -> Vec<String> {
    let mut cte_names: HashSet<String> = HashSet::new();
    let mut tables: Vec<String> = Vec::new();
    if let Some(with) = &query.with {
        for cte in &with.cte_tables {
            cte_names.insert(cte.alias.name.value.to_ascii_lowercase());
            collect_from_set_expr(&cte.query.body, &cte_names, &mut tables);
        }
    }
    collect_from_set_expr(&query.body, &cte_names, &mut tables);
    let mut seen = HashSet::new();
    tables.retain(|t| {
        let low = t.to_ascii_lowercase();
        !cte_names.contains(&low) && seen.insert(low)
    });
    tables
}

fn collect_from_set_expr(body: &SetExpr, cte_names: &HashSet<String>, out: &mut Vec<String>) {
    match body {
        SetExpr::Select(sel) => {
            for twj in &sel.from {
                collect_from_factor(&twj.relation, cte_names, out);
                for j in &twj.joins {
                    collect_from_factor(&j.relation, cte_names, out);
                }
            }
            for item in &sel.projection {
                match item {
                    SelectItem::UnnamedExpr(e) | SelectItem::ExprWithAlias { expr: e, .. } => {
                        collect_from_expr(e, out);
                    }
                    _ => {}
                }
            }
            if let Some(sel_where) = &sel.selection {
                collect_from_expr(sel_where, out);
            }
            if let Some(having) = &sel.having {
                collect_from_expr(having, out);
            }
        }
        SetExpr::Query(q) => {
            let sub = collect_view_referenced_tables(q);
            out.extend(sub);
        }
        SetExpr::SetOperation { left, right, .. } => {
            collect_from_set_expr(left, cte_names, out);
            collect_from_set_expr(right, cte_names, out);
        }
        _ => {}
    }
}

fn collect_from_factor(factor: &TableFactor, cte_names: &HashSet<String>, out: &mut Vec<String>) {
    match factor {
        TableFactor::Table { name, .. } => {
            if let Some(ident) = name.0.last() {
                let low = ident.value.to_ascii_lowercase();
                if !cte_names.contains(&low) {
                    out.push(ident.value.clone());
                }
            }
        }
        TableFactor::Derived { subquery, .. } => {
            out.extend(collect_view_referenced_tables(subquery));
        }
        TableFactor::NestedJoin {
            table_with_joins, ..
        } => {
            collect_from_factor(&table_with_joins.relation, cte_names, out);
            for j in &table_with_joins.joins {
                collect_from_factor(&j.relation, cte_names, out);
            }
        }
        _ => {}
    }
}

fn collect_from_expr(expr: &Expr, out: &mut Vec<String>) {
    match expr {
        Expr::Subquery(q) | Expr::Exists { subquery: q, .. } => {
            out.extend(collect_view_referenced_tables(q));
        }
        Expr::InSubquery { expr, subquery, .. } => {
            collect_from_expr(expr, out);
            out.extend(collect_view_referenced_tables(subquery));
        }
        Expr::BinaryOp { left, right, .. } => {
            collect_from_expr(left, out);
            collect_from_expr(right, out);
        }
        Expr::UnaryOp { expr, .. } | Expr::Nested(expr) => {
            collect_from_expr(expr, out);
        }
        Expr::Case {
            operand,
            conditions,
            results,
            else_result,
        } => {
            if let Some(op) = operand {
                collect_from_expr(op, out);
            }
            for c in conditions {
                collect_from_expr(c, out);
            }
            for r in results {
                collect_from_expr(r, out);
            }
            if let Some(er) = else_result {
                collect_from_expr(er, out);
            }
        }
        _ => {}
    }
}

fn resolve_view_base_tables(
    direct_refs: &[String],
    tables: &[TableSchema],
    views: &[ViewDef],
    new_view_name: &str,
) -> TesseraResult<Vec<String>> {
    let mut base_tables = Vec::new();
    let mut seen_base = HashSet::new();

    for raw_ref in direct_refs {
        if is_system_table(raw_ref) {
            return Err(TesseraError::Forbidden(format!(
                "Views cannot reference reserved system table '{raw_ref}'"
            )));
        }
        if raw_ref.eq_ignore_ascii_case(new_view_name) {
            return Err(TesseraError::InvalidInput(format!(
                "View '{new_view_name}' cannot recursively reference itself"
            )));
        }
        if let Some(tbl) = tables.iter().find(|t| t.name.eq_ignore_ascii_case(raw_ref)) {
            if seen_base.insert(tbl.name.to_ascii_lowercase()) {
                base_tables.push(tbl.name.clone());
            }
        } else if let Some(v) = views.iter().find(|v| v.name.eq_ignore_ascii_case(raw_ref)) {
            for bt in &v.base_tables {
                if seen_base.insert(bt.to_ascii_lowercase()) {
                    base_tables.push(bt.clone());
                }
            }
        } else {
            return Err(TesseraError::NotFound(format!(
                "View '{new_view_name}' references unknown table or view '{raw_ref}'"
            )));
        }
    }

    if base_tables.is_empty() {
        return Err(TesseraError::InvalidInput(format!(
            "View '{new_view_name}' must select from at least one user table"
        )));
    }
    Ok(base_tables)
}

/// Stages and validates one or more DDL statements (CREATE TABLE, ALTER TABLE, DROP TABLE,
/// CREATE/DROP INDEX, CREATE/DROP VIEW) against a read-only copy of the current database state.
fn stage_ddl_evolution(registry: &SchemaRegistry, ddl_sql: &str) -> TesseraResult<StagedEvolution> {
    let schema = registry.get_schema()?;
    let indexes = registry.indexes().list_indexes()?;
    let views = registry.list_views()?;
    let rls_policies: Vec<RlsPolicy> = registry
        .storage_provider()
        .scan_json::<RlsPolicy>("_ai_policies", "")?
        .into_iter()
        .map(|(_, p)| p)
        .collect();

    let sql_sha256 = migration_sql_sha256(ddl_sql);
    let normalized_ddl = crate::query::normalize_sql_dialect(ddl_sql);
    let statements = Parser::parse_sql(&PostgreSqlDialect {}, &normalized_ddl)
        .map_err(|e| TesseraError::InvalidInput(format!("Failed to parse DDL SQL: {e}")))?;

    if statements.is_empty() {
        return Err(TesseraError::InvalidInput(
            "No SQL statements found in DDL".into(),
        ));
    }

    let mut st = StagedEvolution {
        schema,
        indexes,
        views,
        rows: HashMap::new(),
        dirty_row_tables: BTreeSet::new(),
        drop_physical_tables: BTreeSet::new(),
        ensure_physical_tables: BTreeSet::new(),
        rebuild_indexes: BTreeSet::new(),
        drop_index_tables: BTreeSet::new(),
        diff: SchemaDiffPreview {
            sql_sha256,
            ..Default::default()
        },
        rls_policies,
    };

    for stmt in statements {
        apply_staged_statement(registry, &mut st, stmt)?;
    }

    Ok(st)
}

fn apply_staged_statement(
    registry: &SchemaRegistry,
    st: &mut StagedEvolution,
    stmt: Statement,
) -> TesseraResult<()> {
    match stmt {
        Statement::CreateTable(ct) => {
            let table_name = ct
                .name
                .0
                .last()
                .map(|i| i.value.clone())
                .ok_or_else(|| TesseraError::InvalidInput("Missing table name".into()))?;
            if is_system_table(&table_name) {
                return Err(TesseraError::Forbidden(format!(
                    "Cannot create or alter reserved system table '{table_name}'"
                )));
            }
            if st
                .views
                .iter()
                .any(|v| v.name.eq_ignore_ascii_case(&table_name))
            {
                return Err(TesseraError::InvalidInput(format!(
                    "Cannot create table '{table_name}': a view with that name already exists"
                )));
            }

            let mut columns = Vec::new();
            let mut foreign_keys = Vec::new();
            let mut check_constraints = Vec::new();
            let mut composite_uniques: Vec<Vec<String>> = Vec::new();

            for col in &ct.columns {
                let (cdef, fks, chks) = parse_sql_column_def(&table_name, col);
                columns.push(cdef);
                foreign_keys.extend(fks);
                check_constraints.extend(chks);
            }

            for (idx, constraint) in ct.constraints.iter().enumerate() {
                match constraint {
                    TableConstraint::PrimaryKey {
                        columns: pk_cols, ..
                    } => {
                        for ident in pk_cols {
                            if let Some(c) = columns
                                .iter_mut()
                                .find(|c| c.name.eq_ignore_ascii_case(&ident.value))
                            {
                                c.primary_key = true;
                                c.nullable = false;
                                c.unique = true;
                            }
                        }
                    }
                    TableConstraint::Unique { columns: ucols, .. } => {
                        if ucols.len() == 1 {
                            if let Some(ident) = ucols.first() {
                                if let Some(c) = columns
                                    .iter_mut()
                                    .find(|c| c.name.eq_ignore_ascii_case(&ident.value))
                                {
                                    c.unique = true;
                                }
                            }
                        } else if ucols.len() > 1 {
                            composite_uniques.push(ucols.iter().map(|i| i.value.clone()).collect());
                        }
                    }
                    TableConstraint::ForeignKey {
                        columns: fk_cols,
                        foreign_table,
                        referred_columns,
                        on_delete,
                        ..
                    } => {
                        let ref_table = foreign_table
                            .0
                            .last()
                            .map(|i| i.value.clone())
                            .unwrap_or_default();
                        for (i, col_ident) in fk_cols.iter().enumerate() {
                            let ref_column = referred_columns
                                .get(i)
                                .map(|c| c.value.clone())
                                .unwrap_or_else(|| "id".to_string());
                            foreign_keys.push(ForeignKeyDef {
                                column: col_ident.value.clone(),
                                ref_table: ref_table.clone(),
                                ref_column,
                                on_delete: on_delete.as_ref().map(|a| a.to_string()),
                            });
                        }
                    }
                    TableConstraint::Check { name, expr } => {
                        let cname = name
                            .as_ref()
                            .map(|n| n.value.clone())
                            .unwrap_or_else(|| format!("chk_{table_name}_{idx}"));
                        check_constraints.push(CheckConstraintDef {
                            name: cname,
                            expression: expr.to_string(),
                        });
                    }
                    _ => {}
                }
            }

            let if_not_exists = ct.if_not_exists;
            let ddl_text = Statement::CreateTable(ct).to_string();
            let new_tbl = TableSchema {
                name: table_name.clone(),
                columns,
                foreign_keys,
                check_constraints,
                ddl: ddl_text,
            };

            if let Some(existing_idx) = st.find_table_idx(&table_name) {
                if !if_not_exists {
                    st.schema.tables[existing_idx] = new_tbl;
                }
            } else {
                st.schema.tables.push(new_tbl);
                st.diff.tables_added.push(table_name.clone());
            }
            st.ensure_physical_tables.insert(table_name.clone());
            st.ensure_auto_indexes_for_table(&table_name, &composite_uniques);
            Ok(())
        }
        Statement::CreateIndex(ci) => {
            let table_name = ci
                .table_name
                .0
                .last()
                .map(|i| i.value.clone())
                .ok_or_else(|| {
                    TesseraError::InvalidInput("Missing table name in CREATE INDEX".into())
                })?;
            if is_system_table(&table_name) {
                return Err(TesseraError::Forbidden(format!(
                    "Cannot create index on reserved system table '{table_name}'"
                )));
            }
            let Some(tidx) = st.find_table_idx(&table_name) else {
                return Err(TesseraError::NotFound(format!(
                    "Cannot create index: table '{table_name}' does not exist"
                )));
            };
            let tbl = st.schema.tables[tidx].clone();

            let mut idx_cols = Vec::with_capacity(ci.columns.len());
            for order_col in &ci.columns {
                let col_name = match &order_col.expr {
                    Expr::Identifier(ident) => ident.value.clone(),
                    Expr::CompoundIdentifier(parts) => {
                        parts.last().map(|i| i.value.clone()).unwrap_or_default()
                    }
                    other => {
                        return Err(TesseraError::InvalidInput(format!(
                            "Expression indexes are not supported (got '{other}'); specify column names"
                        )));
                    }
                };
                let found = tbl
                    .columns
                    .iter()
                    .find(|c| c.name.eq_ignore_ascii_case(&col_name))
                    .ok_or_else(|| {
                        TesseraError::InvalidInput(format!(
                            "Cannot create index: column '{col_name}' does not exist on table '{}'",
                            tbl.name
                        ))
                    })?;
                idx_cols.push(found.name.clone());
            }
            if idx_cols.is_empty() {
                return Err(TesseraError::InvalidInput(
                    "CREATE INDEX requires at least one column".into(),
                ));
            }
            let idx_name = ci
                .name
                .as_ref()
                .and_then(|n| n.0.last())
                .map(|i| i.value.clone())
                .unwrap_or_else(|| {
                    format!(
                        "idx_{}_{}",
                        tbl.name.to_ascii_lowercase(),
                        idx_cols
                            .iter()
                            .map(|c| c.to_ascii_lowercase())
                            .collect::<Vec<_>>()
                            .join("_")
                    )
                });
            if is_system_table(&idx_name) {
                return Err(TesseraError::Forbidden(format!(
                    "Index name '{idx_name}' cannot use reserved '_ai_' prefix"
                )));
            }

            if st
                .indexes
                .iter()
                .any(|i| i.name.eq_ignore_ascii_case(&idx_name))
            {
                if ci.if_not_exists {
                    return Ok(());
                }
                return Err(TesseraError::InvalidInput(format!(
                    "Index '{idx_name}' already exists"
                )));
            }

            let def = IndexDef {
                name: idx_name.clone(),
                table: tbl.name.clone(),
                columns: idx_cols,
                unique: ci.unique,
                auto: false,
            };
            // Pre-validate uniqueness against staged rows immediately
            if def.unique {
                validate_unique_index_on_staged_rows(registry, st, &tbl, &def)?;
            }
            st.rebuild_indexes.insert(def.name.to_ascii_lowercase());
            st.diff.indexes_added.push(idx_name);
            st.indexes.push(def);
            Ok(())
        }
        Statement::Drop {
            object_type: ObjectType::Index,
            if_exists,
            names,
            ..
        } => {
            for obj in names {
                let idx_name = obj.0.last().map(|i| i.value.clone()).ok_or_else(|| {
                    TesseraError::InvalidInput("Missing index name in DROP INDEX".into())
                })?;
                if is_system_table(&idx_name) {
                    return Err(TesseraError::Forbidden(format!(
                        "Cannot drop reserved system index '{idx_name}'"
                    )));
                }
                let Some(pos) = st
                    .indexes
                    .iter()
                    .position(|i| i.name.eq_ignore_ascii_case(&idx_name))
                else {
                    if if_exists {
                        continue;
                    }
                    return Err(TesseraError::NotFound(format!(
                        "Index '{idx_name}' does not exist"
                    )));
                };
                let removed = st.indexes.remove(pos);
                st.drop_index_tables.insert(removed.storage_table());
                st.rebuild_indexes
                    .remove(&removed.name.to_ascii_lowercase());
                st.diff.indexes_dropped.push(removed.name);
            }
            Ok(())
        }
        Statement::Drop {
            object_type: ObjectType::Table,
            if_exists,
            names,
            cascade,
            ..
        } => {
            for obj in names {
                let tbl_name = obj.0.last().map(|i| i.value.clone()).ok_or_else(|| {
                    TesseraError::InvalidInput("Missing table name in DROP TABLE".into())
                })?;
                if is_system_table(&tbl_name) {
                    return Err(TesseraError::Forbidden(format!(
                        "Cannot drop reserved system table '{tbl_name}'"
                    )));
                }
                let Some(tidx) = st.find_table_idx(&tbl_name) else {
                    if if_exists {
                        continue;
                    }
                    return Err(TesseraError::NotFound(format!(
                        "Table '{tbl_name}' does not exist"
                    )));
                };
                let canonical = st.schema.tables[tidx].name.clone();

                // Check inbound foreign keys from other tables
                let mut ref_children: Vec<(String, String)> = Vec::new();
                for other in &st.schema.tables {
                    if other.name.eq_ignore_ascii_case(&canonical) {
                        continue;
                    }
                    for fk in &other.foreign_keys {
                        if fk.ref_table.eq_ignore_ascii_case(&canonical) {
                            ref_children.push((other.name.clone(), fk.column.clone()));
                        }
                    }
                }
                if !ref_children.is_empty() && !cascade {
                    let (child_tbl, child_col) = &ref_children[0];
                    return Err(TesseraError::ForeignKeyViolation {
                        table: child_tbl.clone(),
                        column: child_col.clone(),
                        referenced_table: canonical.clone(),
                        detail: format!(
                            "Cannot DROP TABLE '{canonical}': referenced by FOREIGN KEY on '{child_tbl}.{child_col}' (use CASCADE or drop referencing table first)"
                        ),
                    });
                }

                // Check dependent views
                let dep_views: Vec<String> = st
                    .views
                    .iter()
                    .filter(|v| {
                        v.base_tables
                            .iter()
                            .any(|bt| bt.eq_ignore_ascii_case(&canonical))
                    })
                    .map(|v| v.name.clone())
                    .collect();
                if !dep_views.is_empty() && !cascade {
                    return Err(TesseraError::SchemaViolation {
                        table: canonical.clone(),
                        constraint: "VIEW_DEPENDENCY".into(),
                        detail: format!(
                            "Cannot DROP TABLE '{canonical}': depended on by view(s) {}",
                            dep_views.join(", ")
                        ),
                    });
                }

                if cascade {
                    for other in &mut st.schema.tables {
                        let before = other.foreign_keys.len();
                        other
                            .foreign_keys
                            .retain(|fk| !fk.ref_table.eq_ignore_ascii_case(&canonical));
                        if other.foreign_keys.len() < before {
                            other.ddl = synthesize_table_ddl(other);
                        }
                    }
                    for dv in dep_views {
                        st.views.retain(|v| !v.name.eq_ignore_ascii_case(&dv));
                        st.diff.views_dropped.push(dv);
                    }
                }

                let existing_count = st.load_rows_for_table(registry, &canonical)?.len();
                st.schema.tables.remove(tidx);
                st.rows.remove(&canonical.to_ascii_lowercase());
                st.dirty_row_tables.remove(&canonical.to_ascii_lowercase());
                st.drop_physical_tables.insert(canonical.clone());

                // Drop all secondary B-Tree indexes belonging to this table
                let mut i = 0;
                while i < st.indexes.len() {
                    if st.indexes[i].table.eq_ignore_ascii_case(&canonical) {
                        let rem = st.indexes.remove(i);
                        st.drop_index_tables.insert(rem.storage_table());
                        st.rebuild_indexes.remove(&rem.name.to_ascii_lowercase());
                        st.diff.indexes_dropped.push(rem.name);
                    } else {
                        i += 1;
                    }
                }

                st.diff.tables_dropped.push(canonical.clone());
                st.diff.destructive_warnings.push(format!(
                    "DROP TABLE '{canonical}' permanently deletes {existing_count} row(s) and its indexes"
                ));
            }
            Ok(())
        }
        Statement::CreateView {
            or_replace,
            name,
            query,
            ..
        } => {
            let view_name = name
                .0
                .last()
                .map(|i| i.value.clone())
                .ok_or_else(|| TesseraError::InvalidInput("Missing view name".into()))?;
            if is_system_table(&view_name) {
                return Err(TesseraError::Forbidden(format!(
                    "Cannot create reserved system view '{view_name}'"
                )));
            }
            if st.find_table_idx(&view_name).is_some() {
                return Err(TesseraError::InvalidInput(format!(
                    "Cannot create view '{view_name}': a table with that name already exists"
                )));
            }

            let direct_refs = collect_view_referenced_tables(&query);
            let base_tables =
                resolve_view_base_tables(&direct_refs, &st.schema.tables, &st.views, &view_name)?;
            let view_sql = query.to_string();

            if let Some(existing) = st
                .views
                .iter_mut()
                .find(|v| v.name.eq_ignore_ascii_case(&view_name))
            {
                if !or_replace {
                    return Err(TesseraError::InvalidInput(format!(
                        "View '{view_name}' already exists (use CREATE OR REPLACE VIEW)"
                    )));
                }
                existing.sql = view_sql;
                existing.base_tables = base_tables;
                existing.created_at = Utc::now().to_rfc3339();
            } else {
                st.views.push(ViewDef {
                    name: view_name.clone(),
                    sql: view_sql,
                    base_tables,
                    created_at: Utc::now().to_rfc3339(),
                });
            }
            st.diff.views_added.push(view_name);
            Ok(())
        }
        Statement::Drop {
            object_type: ObjectType::View,
            if_exists,
            names,
            ..
        } => {
            for obj in names {
                let view_name = obj.0.last().map(|i| i.value.clone()).ok_or_else(|| {
                    TesseraError::InvalidInput("Missing view name in DROP VIEW".into())
                })?;
                if is_system_table(&view_name) {
                    return Err(TesseraError::Forbidden(format!(
                        "Cannot drop reserved system view '{view_name}'"
                    )));
                }
                let Some(pos) = st
                    .views
                    .iter()
                    .position(|v| v.name.eq_ignore_ascii_case(&view_name))
                else {
                    if if_exists {
                        continue;
                    }
                    return Err(TesseraError::NotFound(format!(
                        "View '{view_name}' does not exist"
                    )));
                };
                let removed = st.views.remove(pos);
                st.diff.views_dropped.push(removed.name);
            }
            Ok(())
        }
        Statement::AlterTable {
            name, operations, ..
        } => {
            let mut current_table = name.0.last().map(|i| i.value.clone()).ok_or_else(|| {
                TesseraError::InvalidInput("Missing table name in ALTER TABLE".into())
            })?;
            if is_system_table(&current_table) {
                return Err(TesseraError::Forbidden(format!(
                    "Cannot alter reserved system table '{current_table}'"
                )));
            }
            for op in operations {
                current_table = apply_alter_operation(registry, st, &current_table, op)?;
            }
            Ok(())
        }
        other => Err(TesseraError::InvalidInput(format!(
            "Unsupported DDL statement in migration: '{other}'"
        ))),
    }
}

fn apply_alter_operation(
    registry: &SchemaRegistry,
    st: &mut StagedEvolution,
    table_name: &str,
    op: AlterTableOperation,
) -> TesseraResult<String> {
    let Some(tidx) = st.find_table_idx(table_name) else {
        return Err(TesseraError::NotFound(format!(
            "Table '{table_name}' does not exist"
        )));
    };
    let canonical = st.schema.tables[tidx].name.clone();

    match op {
        AlterTableOperation::AddColumn {
            if_not_exists,
            column_def,
            ..
        } => {
            let (col_def, fks, checks) = parse_sql_column_def(&canonical, &column_def);
            if st.schema.tables[tidx]
                .columns
                .iter()
                .any(|c| c.name.eq_ignore_ascii_case(&col_def.name))
            {
                if if_not_exists {
                    return Ok(canonical);
                }
                return Err(TesseraError::InvalidInput(format!(
                    "Column '{}' already exists on table '{canonical}'",
                    col_def.name
                )));
            }
            if col_def.primary_key {
                return Err(TesseraError::InvalidInput(
                    "Cannot add a new PRIMARY KEY column via ALTER TABLE ADD COLUMN".into(),
                ));
            }

            let existing_rows = st.load_rows_for_table(registry, &canonical)?;
            let row_count = existing_rows.len();

            if !col_def.nullable && col_def.default_expr.is_none() && row_count > 0 {
                return Err(TesseraError::NotNullViolation {
                    table: canonical.clone(),
                    column: col_def.name.clone(),
                });
            }

            // Compute backfill value (default or NULL)
            let backfill_val = if let Some(ref def_expr) = col_def.default_expr {
                evaluate_default_expr(def_expr, &col_def.data_type)?
            } else {
                JsonValue::Null
            };

            // Backfill onto all staged rows
            if row_count > 0 {
                let rows_mut = st.load_rows_for_table_mut(registry, &canonical)?;
                for row in rows_mut.values_mut() {
                    row.insert(col_def.name.clone(), backfill_val.clone());
                }
                st.dirty_row_tables.insert(canonical.to_ascii_lowercase());
            }

            // Validate inline CHECK & FK constraints on backfilled rows
            for chk in &checks {
                let rows = st.load_rows_for_table(registry, &canonical)?;
                for row in rows.values() {
                    if !evaluate_check_expr(&chk.expression, row)? {
                        return Err(TesseraError::CheckViolation {
                            table: canonical.clone(),
                            constraint: chk.name.clone(),
                            detail: format!(
                                "Existing row fails CHECK ({}) after ADD COLUMN backfill",
                                chk.expression
                            ),
                        });
                    }
                }
            }
            for fk in &fks {
                validate_fk_on_staged_rows(registry, st, &canonical, fk)?;
            }

            let col_name_added = col_def.name.clone();
            let is_uniq = col_def.unique;
            st.schema.tables[tidx].columns.push(col_def);
            st.schema.tables[tidx].foreign_keys.extend(fks);
            st.schema.tables[tidx].check_constraints.extend(checks);
            st.schema.tables[tidx].ddl = synthesize_table_ddl(&st.schema.tables[tidx]);

            // Validate UNIQUE backfill if unique
            if is_uniq {
                let tbl_clone = st.schema.tables[tidx].clone();
                let udef = IndexDef {
                    name: format!(
                        "auto_uniq_{}_{}",
                        canonical.to_ascii_lowercase(),
                        col_name_added.to_ascii_lowercase()
                    ),
                    table: canonical.clone(),
                    columns: vec![col_name_added.clone()],
                    unique: true,
                    auto: true,
                };
                validate_unique_index_on_staged_rows(registry, st, &tbl_clone, &udef)?;
            }

            st.ensure_auto_indexes_for_table(&canonical, &[]);
            st.diff
                .columns_added
                .push(format!("{canonical}.{col_name_added}"));
            Ok(canonical)
        }
        AlterTableOperation::DropColumn {
            column_name,
            if_exists,
            cascade,
        } => {
            let target_col = column_name.value;
            let Some(cidx) = st.schema.tables[tidx]
                .columns
                .iter()
                .position(|c| c.name.eq_ignore_ascii_case(&target_col))
            else {
                if if_exists {
                    return Ok(canonical);
                }
                return Err(TesseraError::NotFound(format!(
                    "Column '{target_col}' does not exist on table '{canonical}'"
                )));
            };

            let col_canonical = st.schema.tables[tidx].columns[cidx].name.clone();
            if st.schema.tables[tidx].columns[cidx].primary_key {
                return Err(TesseraError::SchemaViolation {
                    table: canonical.clone(),
                    constraint: "PRIMARY_KEY".into(),
                    detail: format!("Cannot DROP PRIMARY KEY column '{canonical}.{col_canonical}'"),
                });
            }

            // Refuse if referenced by ANY other table's FOREIGN KEY
            for other in &st.schema.tables {
                for fk in &other.foreign_keys {
                    if fk.ref_table.eq_ignore_ascii_case(&canonical)
                        && fk.ref_column.eq_ignore_ascii_case(&col_canonical)
                    {
                        return Err(TesseraError::ForeignKeyViolation {
                            table: other.name.clone(),
                            column: fk.column.clone(),
                            referenced_table: canonical.clone(),
                            detail: format!(
                                "Cannot DROP COLUMN '{canonical}.{col_canonical}': referenced by FOREIGN KEY on '{}.{}'",
                                other.name, fk.column
                            ),
                        });
                    }
                }
            }

            // Refuse if column itself holds a FOREIGN KEY unless CASCADE
            let has_own_fk = st.schema.tables[tidx]
                .foreign_keys
                .iter()
                .any(|fk| fk.column.eq_ignore_ascii_case(&col_canonical));
            if has_own_fk && !cascade {
                return Err(TesseraError::ForeignKeyViolation {
                    table: canonical.clone(),
                    column: col_canonical.clone(),
                    referenced_table: canonical.clone(),
                    detail: format!(
                        "Cannot DROP COLUMN '{canonical}.{col_canonical}': column has an active FOREIGN KEY constraint (use CASCADE)"
                    ),
                });
            }

            // Refuse if referenced by a CHECK constraint on this table unless CASCADE
            let dep_check = st.schema.tables[tidx]
                .check_constraints
                .iter()
                .find(|chk| sql_contains_ident(&chk.expression, &col_canonical))
                .map(|c| c.name.clone());
            if let Some(chk_name) = dep_check {
                if !cascade {
                    return Err(TesseraError::SchemaViolation {
                        table: canonical.clone(),
                        constraint: chk_name.clone(),
                        detail: format!(
                            "Cannot DROP COLUMN '{canonical}.{col_canonical}': referenced by CHECK constraint '{chk_name}' (use CASCADE)"
                        ),
                    });
                }
            }

            // Refuse if referenced by any active RLS policy on this table (security invariant!)
            for pol in &st.rls_policies {
                if pol.table_name.eq_ignore_ascii_case(&canonical)
                    && (sql_contains_ident(&pol.using_expr, &col_canonical)
                        || pol
                            .check_expr
                            .as_deref()
                            .is_some_and(|e| sql_contains_ident(e, &col_canonical)))
                {
                    return Err(TesseraError::SchemaViolation {
                        table: canonical.clone(),
                        constraint: "RLS_POLICY_DEPENDENCY".into(),
                        detail: format!(
                            "Cannot DROP COLUMN '{canonical}.{col_canonical}': referenced by active RLS policy '{}'",
                            pol.id
                        ),
                    });
                }
            }

            // Refuse if referenced by any active View on this table unless CASCADE
            for view in &st.views {
                let uses_table = view
                    .base_tables
                    .iter()
                    .any(|bt| bt.eq_ignore_ascii_case(&canonical));
                if uses_table
                    && (sql_contains_ident(&view.sql, &col_canonical) || view.sql.contains('*'))
                    && !cascade
                {
                    return Err(TesseraError::SchemaViolation {
                        table: canonical.clone(),
                        constraint: "VIEW_DEPENDENCY".into(),
                        detail: format!(
                            "Cannot DROP COLUMN '{canonical}.{col_canonical}': depended on by view '{}' (drop view first or use CASCADE)",
                            view.name
                        ),
                    });
                }
            }

            // Strip column from schema (and dependent checks/fks if cascade)
            st.schema.tables[tidx].columns.remove(cidx);
            if cascade {
                st.schema.tables[tidx]
                    .foreign_keys
                    .retain(|fk| !fk.column.eq_ignore_ascii_case(&col_canonical));
                st.schema.tables[tidx]
                    .check_constraints
                    .retain(|chk| !sql_contains_ident(&chk.expression, &col_canonical));
            }
            st.schema.tables[tidx].ddl = synthesize_table_ddl(&st.schema.tables[tidx]);

            // Strip column from all stored rows atomically
            let rows_mut = st.load_rows_for_table_mut(registry, &canonical)?;
            let affected_rows = rows_mut.len();
            for row in rows_mut.values_mut() {
                row.remove(&col_canonical);
            }
            if affected_rows > 0 {
                st.dirty_row_tables.insert(canonical.to_ascii_lowercase());
            }

            // Drop any secondary indexes referencing this dropped column
            let mut i = 0;
            while i < st.indexes.len() {
                let matches = st.indexes[i].table.eq_ignore_ascii_case(&canonical)
                    && st.indexes[i]
                        .columns
                        .iter()
                        .any(|c| c.eq_ignore_ascii_case(&col_canonical));
                if matches {
                    let rem = st.indexes.remove(i);
                    st.drop_index_tables.insert(rem.storage_table());
                    st.rebuild_indexes.remove(&rem.name.to_ascii_lowercase());
                    st.diff.indexes_dropped.push(rem.name);
                } else {
                    i += 1;
                }
            }

            st.diff
                .columns_dropped
                .push(format!("{canonical}.{col_canonical}"));
            st.diff.destructive_warnings.push(format!(
                "DROP COLUMN '{canonical}.{col_canonical}' permanently removes data from {affected_rows} row(s)"
            ));
            Ok(canonical)
        }
        AlterTableOperation::RenameColumn {
            old_column_name,
            new_column_name,
        } => {
            let old_name = old_column_name.value;
            let new_name = new_column_name.value;
            let Some(cidx) = st.schema.tables[tidx]
                .columns
                .iter()
                .position(|c| c.name.eq_ignore_ascii_case(&old_name))
            else {
                return Err(TesseraError::NotFound(format!(
                    "Column '{old_name}' does not exist on table '{canonical}'"
                )));
            };
            if st.schema.tables[tidx]
                .columns
                .iter()
                .any(|c| c.name.eq_ignore_ascii_case(&new_name))
            {
                return Err(TesseraError::InvalidInput(format!(
                    "Column '{new_name}' already exists on table '{canonical}'"
                )));
            }
            let old_canonical = st.schema.tables[tidx].columns[cidx].name.clone();
            st.schema.tables[tidx].columns[cidx].name = new_name.clone();

            // Update own FK column references
            for fk in &mut st.schema.tables[tidx].foreign_keys {
                if fk.column.eq_ignore_ascii_case(&old_canonical) {
                    fk.column = new_name.clone();
                }
            }
            st.schema.tables[tidx].ddl = synthesize_table_ddl(&st.schema.tables[tidx]);

            // Update child tables' FK ref_column pointing to this column
            for other in &mut st.schema.tables {
                let mut changed = false;
                for fk in &mut other.foreign_keys {
                    if fk.ref_table.eq_ignore_ascii_case(&canonical)
                        && fk.ref_column.eq_ignore_ascii_case(&old_canonical)
                    {
                        fk.ref_column = new_name.clone();
                        changed = true;
                    }
                }
                if changed {
                    other.ddl = synthesize_table_ddl(other);
                }
            }

            // Rewrite key inside all stored rows atomically
            let rows_mut = st.load_rows_for_table_mut(registry, &canonical)?;
            let count = rows_mut.len();
            for row in rows_mut.values_mut() {
                if let Some(val) = row.remove(&old_canonical) {
                    row.insert(new_name.clone(), val);
                }
            }
            if count > 0 {
                st.dirty_row_tables.insert(canonical.to_ascii_lowercase());
            }

            // Update secondary index column metadata & schedule rebuild
            for idx in &mut st.indexes {
                if idx.table.eq_ignore_ascii_case(&canonical) {
                    let mut touched = false;
                    for c in &mut idx.columns {
                        if c.eq_ignore_ascii_case(&old_canonical) {
                            *c = new_name.clone();
                            touched = true;
                        }
                    }
                    if touched {
                        st.rebuild_indexes.insert(idx.name.to_ascii_lowercase());
                    }
                }
            }

            st.diff
                .columns_renamed
                .push(format!("{canonical}.{old_canonical} -> {new_name}"));
            Ok(canonical)
        }
        AlterTableOperation::RenameTable {
            table_name: new_obj,
        } => {
            let new_name = new_obj.0.last().map(|i| i.value.clone()).ok_or_else(|| {
                TesseraError::InvalidInput("Missing target table name in RENAME TO".into())
            })?;
            if is_system_table(&new_name) {
                return Err(TesseraError::Forbidden(format!(
                    "Cannot rename table to reserved system table name '{new_name}'"
                )));
            }
            if st.find_table_idx(&new_name).is_some()
                || st
                    .views
                    .iter()
                    .any(|v| v.name.eq_ignore_ascii_case(&new_name))
            {
                return Err(TesseraError::InvalidInput(format!(
                    "Target name '{new_name}' already exists"
                )));
            }

            // Reject if referenced by another table's FK or active view
            for other in &st.schema.tables {
                if other.name.eq_ignore_ascii_case(&canonical) {
                    continue;
                }
                for fk in &other.foreign_keys {
                    if fk.ref_table.eq_ignore_ascii_case(&canonical) {
                        return Err(TesseraError::ForeignKeyViolation {
                            table: other.name.clone(),
                            column: fk.column.clone(),
                            referenced_table: canonical.clone(),
                            detail: format!(
                                "Cannot RENAME TABLE '{canonical}' to '{new_name}': referenced by FOREIGN KEY on '{}.{}'",
                                other.name, fk.column
                            ),
                        });
                    }
                }
            }
            for view in &st.views {
                if view
                    .base_tables
                    .iter()
                    .any(|bt| bt.eq_ignore_ascii_case(&canonical))
                {
                    return Err(TesseraError::SchemaViolation {
                        table: canonical.clone(),
                        constraint: "VIEW_DEPENDENCY".into(),
                        detail: format!(
                            "Cannot RENAME TABLE '{canonical}' to '{new_name}': depended on by view '{}'",
                            view.name
                        ),
                    });
                }
            }

            // Load & move rows from old table -> new table
            let moved_rows = st.load_rows_for_table(registry, &canonical)?.clone();
            st.rows.remove(&canonical.to_ascii_lowercase());
            st.dirty_row_tables.remove(&canonical.to_ascii_lowercase());
            st.drop_physical_tables.insert(canonical.clone());

            st.schema.tables[tidx].name = new_name.clone();
            st.schema.tables[tidx].ddl = synthesize_table_ddl(&st.schema.tables[tidx]);

            st.rows.insert(new_name.to_ascii_lowercase(), moved_rows);
            st.dirty_row_tables.insert(new_name.to_ascii_lowercase());
            st.ensure_physical_tables.insert(new_name.clone());

            // Move & rebuild all secondary indexes for this table
            for idx in &mut st.indexes {
                if idx.table.eq_ignore_ascii_case(&canonical) {
                    st.drop_index_tables.insert(idx.storage_table());
                    idx.table = new_name.clone();
                    st.rebuild_indexes.insert(idx.name.to_ascii_lowercase());
                }
            }

            st.diff.tables_renamed.push((canonical, new_name.clone()));
            Ok(new_name)
        }
        AlterTableOperation::AlterColumn {
            column_name,
            op: col_op,
        } => {
            let target_col = column_name.value;
            let Some(cidx) = st.schema.tables[tidx]
                .columns
                .iter()
                .position(|c| c.name.eq_ignore_ascii_case(&target_col))
            else {
                return Err(TesseraError::NotFound(format!(
                    "Column '{target_col}' does not exist on table '{canonical}'"
                )));
            };
            let col_canonical = st.schema.tables[tidx].columns[cidx].name.clone();
            let col_type = st.schema.tables[tidx].columns[cidx].data_type.clone();

            match col_op {
                AlterColumnOperation::SetNotNull => {
                    // Verify zero existing NULL rows before committing!
                    let rows = st.load_rows_for_table(registry, &canonical)?;
                    for row in rows.values() {
                        if matches!(row.get(&col_canonical), None | Some(JsonValue::Null)) {
                            return Err(TesseraError::NotNullViolation {
                                table: canonical.clone(),
                                column: col_canonical.clone(),
                            });
                        }
                    }
                    st.schema.tables[tidx].columns[cidx].nullable = false;
                    st.diff
                        .columns_altered
                        .push(format!("{canonical}.{col_canonical} SET NOT NULL"));
                }
                AlterColumnOperation::DropNotNull => {
                    if st.schema.tables[tidx].columns[cidx].primary_key {
                        return Err(TesseraError::SchemaViolation {
                            table: canonical.clone(),
                            constraint: "PRIMARY_KEY".into(),
                            detail: format!(
                                "Cannot DROP NOT NULL on PRIMARY KEY column '{canonical}.{col_canonical}'"
                            ),
                        });
                    }
                    st.schema.tables[tidx].columns[cidx].nullable = true;
                    st.diff
                        .columns_altered
                        .push(format!("{canonical}.{col_canonical} DROP NOT NULL"));
                }
                AlterColumnOperation::SetDefault { value } => {
                    let expr_str = value.to_string();
                    let _ = evaluate_default_expr(&expr_str, &col_type)?;
                    st.schema.tables[tidx].columns[cidx].default_expr = Some(expr_str.clone());
                    st.diff.columns_altered.push(format!(
                        "{canonical}.{col_canonical} SET DEFAULT {expr_str}"
                    ));
                }
                AlterColumnOperation::DropDefault => {
                    st.schema.tables[tidx].columns[cidx].default_expr = None;
                    st.diff
                        .columns_altered
                        .push(format!("{canonical}.{col_canonical} DROP DEFAULT"));
                }
                other => {
                    return Err(TesseraError::InvalidInput(format!(
                        "Unsupported ALTER COLUMN operation '{other}'"
                    )));
                }
            }
            st.schema.tables[tidx].ddl = synthesize_table_ddl(&st.schema.tables[tidx]);
            Ok(canonical)
        }
        AlterTableOperation::AddConstraint(constraint) => {
            match constraint {
                TableConstraint::Check { name, expr } => {
                    let cname = name.as_ref().map(|n| n.value.clone()).unwrap_or_else(|| {
                        format!(
                            "chk_{}_{}",
                            canonical.to_ascii_lowercase(),
                            st.schema.tables[tidx].check_constraints.len()
                        )
                    });
                    let expr_str = expr.to_string();
                    // Validate EVERY existing row against the new CHECK constraint!
                    let rows = st.load_rows_for_table(registry, &canonical)?;
                    for row in rows.values() {
                        if !evaluate_check_expr(&expr_str, row)? {
                            return Err(TesseraError::CheckViolation {
                                table: canonical.clone(),
                                constraint: cname,
                                detail: format!(
                                    "Existing row in '{canonical}' violates CHECK ({expr_str})"
                                ),
                            });
                        }
                    }
                    st.schema.tables[tidx]
                        .check_constraints
                        .push(CheckConstraintDef {
                            name: cname.clone(),
                            expression: expr_str,
                        });
                    st.schema.tables[tidx].ddl = synthesize_table_ddl(&st.schema.tables[tidx]);
                    st.diff
                        .constraints_added
                        .push(format!("{canonical}.{cname} (CHECK)"));
                }
                TableConstraint::Unique {
                    name,
                    columns: ucols,
                    ..
                } => {
                    let mut col_names = Vec::with_capacity(ucols.len());
                    for ident in &ucols {
                        let found = st.schema.tables[tidx]
                            .columns
                            .iter()
                            .find(|c| c.name.eq_ignore_ascii_case(&ident.value))
                            .ok_or_else(|| {
                                TesseraError::NotFound(format!(
                                    "Column '{}' does not exist on table '{canonical}'",
                                    ident.value
                                ))
                            })?;
                        col_names.push(found.name.clone());
                    }
                    let idx_name = name.as_ref().map(|n| n.value.clone()).unwrap_or_else(|| {
                        format!(
                            "uniq_{}_{}",
                            canonical.to_ascii_lowercase(),
                            col_names
                                .iter()
                                .map(|c| c.to_ascii_lowercase())
                                .collect::<Vec<_>>()
                                .join("_")
                        )
                    });
                    let udef = IndexDef {
                        name: idx_name.clone(),
                        table: canonical.clone(),
                        columns: col_names.clone(),
                        unique: true,
                        auto: false,
                    };
                    let tbl_clone = st.schema.tables[tidx].clone();
                    validate_unique_index_on_staged_rows(registry, st, &tbl_clone, &udef)?;
                    if col_names.len() == 1 {
                        if let Some(c) = st.schema.tables[tidx]
                            .columns
                            .iter_mut()
                            .find(|c| c.name.eq_ignore_ascii_case(&col_names[0]))
                        {
                            c.unique = true;
                        }
                    }
                    st.schema.tables[tidx].ddl = synthesize_table_ddl(&st.schema.tables[tidx]);
                    st.rebuild_indexes.insert(udef.name.to_ascii_lowercase());
                    st.indexes.push(udef);
                    st.diff.indexes_added.push(idx_name.clone());
                    st.diff
                        .constraints_added
                        .push(format!("{canonical}.{idx_name} (UNIQUE)"));
                }
                TableConstraint::ForeignKey {
                    columns: fk_cols,
                    foreign_table,
                    referred_columns,
                    on_delete,
                    ..
                } => {
                    let ref_table = foreign_table
                        .0
                        .last()
                        .map(|i| i.value.clone())
                        .unwrap_or_default();
                    for (i, col_ident) in fk_cols.iter().enumerate() {
                        let ref_column = referred_columns
                            .get(i)
                            .map(|c| c.value.clone())
                            .unwrap_or_else(|| "id".to_string());
                        let fk = ForeignKeyDef {
                            column: col_ident.value.clone(),
                            ref_table: ref_table.clone(),
                            ref_column,
                            on_delete: on_delete.as_ref().map(|a| a.to_string()),
                        };
                        validate_fk_on_staged_rows(registry, st, &canonical, &fk)?;
                        st.schema.tables[tidx].foreign_keys.push(fk.clone());
                        st.diff.constraints_added.push(format!(
                            "{canonical}.{} -> {}.{}",
                            fk.column, fk.ref_table, fk.ref_column
                        ));
                    }
                    st.schema.tables[tidx].ddl = synthesize_table_ddl(&st.schema.tables[tidx]);
                    st.ensure_auto_indexes_for_table(&canonical, &[]);
                }
                other => {
                    return Err(TesseraError::InvalidInput(format!(
                        "Unsupported ADD CONSTRAINT variant '{other}'"
                    )));
                }
            }
            Ok(canonical)
        }
        AlterTableOperation::DropConstraint {
            if_exists, name, ..
        } => {
            let cname = name.value;
            let before_chk = st.schema.tables[tidx].check_constraints.len();
            st.schema.tables[tidx]
                .check_constraints
                .retain(|c| !c.name.eq_ignore_ascii_case(&cname));
            let before_fk = st.schema.tables[tidx].foreign_keys.len();
            st.schema.tables[tidx].foreign_keys.retain(|fk| {
                !format!("{}_{}_fkey", canonical, fk.column).eq_ignore_ascii_case(&cname)
            });
            if st.schema.tables[tidx].check_constraints.len() == before_chk
                && st.schema.tables[tidx].foreign_keys.len() == before_fk
            {
                if !if_exists {
                    return Err(TesseraError::NotFound(format!(
                        "Constraint '{cname}' not found on table '{canonical}'"
                    )));
                }
            } else {
                st.schema.tables[tidx].ddl = synthesize_table_ddl(&st.schema.tables[tidx]);
                st.diff
                    .constraints_dropped
                    .push(format!("{canonical}.{cname}"));
            }
            Ok(canonical)
        }
        other => Err(TesseraError::InvalidInput(format!(
            "Unsupported ALTER TABLE operation '{other}'"
        ))),
    }
}

fn validate_unique_index_on_staged_rows(
    registry: &SchemaRegistry,
    st: &mut StagedEvolution,
    tbl: &TableSchema,
    def: &IndexDef,
) -> TesseraResult<()> {
    let rows = st.load_rows_for_table(registry, &tbl.name)?;
    let mut seen: HashSet<String> = HashSet::new();
    for (pk, row) in rows {
        let (idx_key, is_unique_non_null) = encode_row_index_key(tbl, def, row, pk)?;
        if is_unique_non_null && !seen.insert(idx_key) {
            return Err(TesseraError::UniqueViolation {
                table: tbl.name.clone(),
                column: def.columns.join(", "),
            });
        }
    }
    Ok(())
}

fn validate_fk_on_staged_rows(
    registry: &SchemaRegistry,
    st: &mut StagedEvolution,
    child_table: &str,
    fk: &ForeignKeyDef,
) -> TesseraResult<()> {
    let Some(parent_idx) = st.find_table_idx(&fk.ref_table) else {
        return Err(TesseraError::NotFound(format!(
            "Referenced parent table '{}' does not exist",
            fk.ref_table
        )));
    };
    let parent_name = st.schema.tables[parent_idx].name.clone();
    let child_rows = st.load_rows_for_table(registry, child_table)?.clone();
    if child_rows.is_empty() {
        return Ok(());
    }
    let parent_rows = st.load_rows_for_table(registry, &parent_name)?.clone();
    for row in child_rows.values() {
        let Some(val) = row.get(&fk.column) else {
            continue;
        };
        if val.is_null() {
            continue;
        }
        let exists = parent_rows.values().any(|prow| {
            prow.get(&fk.ref_column)
                .is_some_and(|pv| !pv.is_null() && json_values_equal(pv, val))
        });
        if !exists {
            return Err(TesseraError::ForeignKeyViolation {
                table: child_table.to_string(),
                column: fk.column.clone(),
                referenced_table: parent_name,
                detail: format!(
                    "Existing row value '{}' not found in '{}.{}'",
                    pk_value_to_string(val),
                    fk.ref_table,
                    fk.ref_column
                ),
            });
        }
    }
    Ok(())
}

/// Commits a validated `StagedEvolution` (row rewrites, index backfills/drops, schema/views/
/// indexes/migrations metadata, and `_ai_audit` event) inside ONE single `redb` ACID transaction.
fn commit_staged_evolution(
    registry: &SchemaRegistry,
    mut st: StagedEvolution,
    migration_entry: Option<(String, String)>,
) -> TesseraResult<(DatabaseSchema, SchemaDiffPreview, Option<MigrationRecord>)> {
    let mut puts: Vec<(String, String, Vec<u8>)> = Vec::new();
    let deletes: Vec<(String, String)> = Vec::new();
    let mut drop_tables: Vec<String> = st.drop_physical_tables.iter().cloned().collect();
    let mut ensure_tables: Vec<String> = st.ensure_physical_tables.iter().cloned().collect();

    // 1. Rewrite all dirty user tables cleanly (drop + re-put guarantees stale renamed/deleted keys gone)
    for dirty_low in &st.dirty_row_tables.clone() {
        if let Some(tbl) = st
            .schema
            .tables
            .iter()
            .find(|t| t.name.eq_ignore_ascii_case(dirty_low))
        {
            let tbl_name = tbl.name.clone();
            if !drop_tables.iter().any(|d| d == &tbl_name) {
                drop_tables.push(tbl_name.clone());
            }
            if !ensure_tables.iter().any(|e| e == &tbl_name) {
                ensure_tables.push(tbl_name.clone());
            }
            if let Some(map) = st.rows.get(dirty_low) {
                for (pk, row) in map {
                    let bytes = serde_json::to_vec(row).map_err(|e| {
                        TesseraError::Storage(format!(
                            "Serialize migrated row '{tbl_name}.{pk}': {e}"
                        ))
                    })?;
                    puts.push((tbl_name.clone(), pk.clone(), bytes));
                }
            }
        }
    }

    // 2. Drop removed/stale secondary index tables
    for idx_tbl in &st.drop_index_tables {
        if !drop_tables.iter().any(|d| d == idx_tbl) {
            drop_tables.push(idx_tbl.clone());
        }
    }

    // 3. Backfill all newly created or rebuilt secondary B-Tree indexes atomically
    let rebuild_list = st.rebuild_indexes.clone();
    let indexes_snapshot = st.indexes.clone();
    for idx_def in &indexes_snapshot {
        if !rebuild_list.contains(&idx_def.name.to_ascii_lowercase()) {
            continue;
        }
        let Some(tidx) = st.find_table_idx(&idx_def.table) else {
            continue;
        };
        let tbl = st.schema.tables[tidx].clone();
        let idx_tbl = idx_def.storage_table();
        if !drop_tables.iter().any(|d| d == &idx_tbl) {
            drop_tables.push(idx_tbl.clone());
        }
        if !ensure_tables.iter().any(|e| e == &idx_tbl) {
            ensure_tables.push(idx_tbl.clone());
        }
        let rows = st.load_rows_for_table(registry, &tbl.name)?;
        let mut seen_uniq: HashSet<String> = HashSet::new();
        for (pk, row) in rows {
            let (idx_key, is_uniq_non_null) = encode_row_index_key(&tbl, idx_def, row, pk)?;
            if is_uniq_non_null && !seen_uniq.insert(idx_key.clone()) {
                return Err(TesseraError::UniqueViolation {
                    table: tbl.name.clone(),
                    column: idx_def.columns.join(", "),
                });
            }
            puts.push((idx_tbl.clone(), idx_key, pk.as_bytes().to_vec()));
        }
    }

    // 4. Bump schema_version & stage `_ai_meta` updates (`schema`, `indexes`, `views`, `migrations`)
    st.schema.schema_version = st.schema.schema_version.saturating_add(1);
    let schema_bytes = serde_json::to_vec(&st.schema)
        .map_err(|e| TesseraError::Storage(format!("Serialize schema: {e}")))?;
    puts.push((
        META_TABLE.to_string(),
        META_SCHEMA_KEY.to_string(),
        schema_bytes,
    ));

    let indexes_bytes = serde_json::to_vec(&st.indexes)
        .map_err(|e| TesseraError::Storage(format!("Serialize indexes meta: {e}")))?;
    puts.push((
        META_TABLE.to_string(),
        META_INDEXES_KEY.to_string(),
        indexes_bytes,
    ));

    let views_bytes = serde_json::to_vec(&st.views)
        .map_err(|e| TesseraError::Storage(format!("Serialize views meta: {e}")))?;
    puts.push((
        META_TABLE.to_string(),
        META_VIEWS_KEY.to_string(),
        views_bytes,
    ));

    let mut applied_record: Option<MigrationRecord> = None;
    if let Some((mig_name, raw_sql)) = migration_entry {
        let mut ledger = registry.list_migrations()?;
        let next_version = ledger.iter().map(|m| m.version).max().unwrap_or(0) + 1;
        let rec = MigrationRecord {
            version: next_version,
            id: format!("mig-{}", uuid::Uuid::now_v7().simple()),
            name: mig_name,
            sql_sha256: st.diff.sql_sha256.clone(),
            sql: raw_sql,
            applied_at: Utc::now().to_rfc3339(),
            summary: st.diff.summary_line(),
        };
        ledger.push(rec.clone());
        let ledger_bytes = serde_json::to_vec(&ledger)
            .map_err(|e| TesseraError::Storage(format!("Serialize migrations ledger: {e}")))?;
        puts.push((
            META_TABLE.to_string(),
            META_MIGRATIONS_KEY.to_string(),
            ledger_bytes,
        ));
        applied_record = Some(rec);
    }

    // 5. Immutable audit log record inside the exact same ACID transaction
    let audit = AuditEvent::new(
        generate_trace_id(),
        None,
        AuditActionType::SchemaLock,
        json!({
            "action": if applied_record.is_some() { "migration_apply" } else { "schema_ddl_evolution" },
            "schema_version": st.schema.schema_version,
            "summary": st.diff.summary_line(),
            "destructive_warnings": st.diff.destructive_warnings,
            "migration": applied_record.as_ref().map(|r| &r.name),
        }),
    );
    let audit_bytes = serde_json::to_vec(&audit)
        .map_err(|e| TesseraError::Storage(format!("Serialize schema audit: {e}")))?;
    puts.push(("_ai_audit".to_string(), audit.id.clone(), audit_bytes));

    // 6. Single atomic ACID commit!
    registry.storage_provider().commit_atomic_writes(
        &puts,
        &deletes,
        &drop_tables,
        &ensure_tables,
    )?;

    // 7. Refresh in-memory schema & index metadata caches
    registry.refresh_caches_after_evolution(st.schema.clone());

    Ok((st.schema, st.diff, applied_record))
}

// ============================================================================
// Public SchemaRegistry Migration & View Extension Methods
// ============================================================================

impl SchemaRegistry {
    /// Lists all persisted virtual SQL views (`_ai_meta["views"]`) for this `.tsr` database.
    pub fn list_views(&self) -> TesseraResult<Vec<ViewDef>> {
        let mut views = self
            .storage_provider()
            .get_json::<Vec<ViewDef>>(META_TABLE, META_VIEWS_KEY)?
            .unwrap_or_default();
        views.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(views)
    }

    /// Lists all applied schema migrations in chronological order (`_ai_meta["migrations"]`).
    pub fn list_migrations(&self) -> TesseraResult<Vec<MigrationRecord>> {
        let mut ledger = self
            .storage_provider()
            .get_json::<Vec<MigrationRecord>>(META_TABLE, META_MIGRATIONS_KEY)?
            .unwrap_or_default();
        ledger.sort_by_key(|m| m.version);
        Ok(ledger)
    }

    /// Computes a full dry-run structural diff & destructive warning preview for `ddl_sql`
    /// without mutating disk or bumping `schema_version`.
    pub fn preview_ddl_diff(&self, ddl_sql: &str) -> TesseraResult<SchemaDiffPreview> {
        let staged = stage_ddl_evolution(self, ddl_sql)?;
        Ok(staged.diff)
    }

    /// Previews a named migration (`name`, `ddl_sql`), checking the migrations ledger for
    /// idempotency (`already_applied == true`) or checksum drift!
    pub fn preview_migration(&self, name: &str, ddl_sql: &str) -> TesseraResult<SchemaDiffPreview> {
        let trimmed_name = name.trim();
        if trimmed_name.is_empty() {
            return Err(TesseraError::InvalidInput(
                "Migration name cannot be empty".into(),
            ));
        }
        let sha = migration_sql_sha256(ddl_sql);
        let ledger = self.list_migrations()?;
        if let Some(existing) = ledger
            .iter()
            .find(|m| m.name.eq_ignore_ascii_case(trimmed_name))
        {
            if existing.sql_sha256 == sha {
                return Ok(SchemaDiffPreview {
                    sql_sha256: sha,
                    already_applied: true,
                    ..Default::default()
                });
            }
            return Err(TesseraError::InvalidInput(format!(
                "Migration checksum drift detected for '{}': expected {}, got {}",
                existing.name, existing.sql_sha256, sha
            )));
        }
        self.preview_ddl_diff(ddl_sql)
    }

    /// Applies a named SQL migration atomically with SHA-256 idempotency, checksum-drift
    /// protection, schema-lock governance, and immutable `_ai_meta["migrations"]` + `_ai_audit` logging.
    pub fn apply_migration(
        &self,
        name: &str,
        ddl_sql: &str,
        allow_when_locked: bool,
    ) -> TesseraResult<MigrationApplyOutcome> {
        let trimmed_name = name.trim();
        if trimmed_name.is_empty() {
            return Err(TesseraError::InvalidInput(
                "Migration name cannot be empty".into(),
            ));
        }
        let sha = migration_sql_sha256(ddl_sql);
        let ledger = self.list_migrations()?;
        if let Some(existing) = ledger
            .iter()
            .find(|m| m.name.eq_ignore_ascii_case(trimmed_name))
        {
            if existing.sql_sha256 == sha {
                return Ok(MigrationApplyOutcome {
                    record: existing.clone(),
                    diff: SchemaDiffPreview {
                        sql_sha256: sha,
                        already_applied: true,
                        ..Default::default()
                    },
                    already_applied: true,
                });
            }
            return Err(TesseraError::InvalidInput(format!(
                "Migration checksum drift detected for '{}': expected {}, got {}",
                existing.name, existing.sql_sha256, sha
            )));
        }

        let current = self.get_schema()?;
        if current.locked && !allow_when_locked {
            return Err(TesseraError::SchemaViolation {
                table: "_ai_meta".into(),
                constraint: "SCHEMA_LOCKED".into(),
                detail: "Schema is locked; unlock the schema as Admin before applying migrations"
                    .into(),
            });
        }

        let staged = stage_ddl_evolution(self, ddl_sql)?;
        let (_updated_schema, diff, rec_opt) = commit_staged_evolution(
            self,
            staged,
            Some((trimmed_name.to_string(), ddl_sql.to_string())),
        )?;
        let record = rec_opt.ok_or_else(|| {
            TesseraError::Internal("Expected MigrationRecord after migration commit".into())
        })?;
        Ok(MigrationApplyOutcome {
            record,
            diff,
            already_applied: false,
        })
    }

    /// Internal unified DDL evolution entrypoint invoked by `apply_ddl` / `apply_ddl_admin`.
    pub(crate) fn apply_ddl_evolution_internal(
        &self,
        ddl_sql: &str,
        allow_when_locked: bool,
    ) -> TesseraResult<DatabaseSchema> {
        let current = self.get_schema()?;
        if current.locked && !allow_when_locked {
            return Err(TesseraError::SchemaViolation {
                table: "_ai_meta".into(),
                constraint: "SCHEMA_LOCKED".into(),
                detail: "Schema is locked; unlock the schema as Admin before applying DDL".into(),
            });
        }

        let staged = stage_ddl_evolution(self, ddl_sql)?;
        let (updated_schema, _diff, _rec) = commit_staged_evolution(self, staged, None)?;
        Ok(updated_schema)
    }
}
