//! 100% Deterministic Offline Admin DB Browser (`/_admin/browser/*`).
//!
//! **Gate 5.4:** Strictly requires `claims.is_admin`, uses **ZERO Plane B calls**, and
//! operates completely even when `state.inference` is `None`.
//! Supports multi-DB `.tsr` workspace switching & creation, clickable column sorting,
//! conditional multi-field filtering (`AND`/`OR`), and safe `ADD COLUMN` (when unlocked).

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::Json;
use axum_extra::extract::CookieJar;
use serde::Deserialize;

use crate::contracts::{
    is_system_table, ColumnDef, DataType, ExportFormat, ImportFormat, RbacGuard, RowMap,
    TableSchema, SYSTEM_TABLES,
};
use crate::query::{PlaneAEngine, TableBrowseQuery, TableFilterCond};
use crate::schema::{pk_value_to_string, PackLoader, SchemaRegistry};
use crate::server::browser_html::{
    render_browser_audit, render_browser_dblets, render_browser_home,
    render_browser_home_with_ctas, render_browser_policies, render_browser_sql,
    render_browser_table, BrowserNavContext,
};
use crate::server::coerce::{error_status_code, parse_mutation_payload};
use crate::server::handlers::require_admin;
use crate::server::AppState;

fn parse_form_map(body: &[u8]) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Ok(text) = std::str::from_utf8(body) else {
        return map;
    };
    for pair in text.split('&') {
        if pair.is_empty() {
            continue;
        }
        let mut parts = pair.splitn(2, '=');
        let raw_k = parts.next().unwrap_or("");
        let raw_v = parts.next().unwrap_or("");
        if let (Ok(k), Ok(v)) = (
            urlencoding::decode(&raw_k.replace('+', " ")),
            urlencoding::decode(&raw_v.replace('+', " ")),
        ) {
            map.insert(k.into_owned(), v.into_owned());
        }
    }
    map
}

fn wants_json(headers: &HeaderMap) -> bool {
    headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.to_ascii_lowercase().contains("application/json"))
        .unwrap_or(false)
}

fn collect_user_table_counts(engine: &PlaneAEngine) -> Vec<(String, usize)> {
    let schema = engine.schema.get_schema().unwrap_or_default();
    let mut out = Vec::with_capacity(schema.tables.len());
    for t in &schema.tables {
        let count = engine
            .storage
            .table_len(&t.name)
            .map(|c| c as usize)
            .unwrap_or(0);
        out.push((t.name.clone(), count));
    }
    out
}

fn collect_system_table_counts(engine: &PlaneAEngine) -> Vec<(String, usize)> {
    let mut out = Vec::with_capacity(SYSTEM_TABLES.len());
    for sys in SYSTEM_TABLES {
        let count = engine
            .storage
            .table_len(sys)
            .map(|c| c as usize)
            .unwrap_or(0);
        out.push(((*sys).to_string(), count));
    }
    out
}

#[derive(Debug, Deserialize, Default)]
pub struct DbQuery {
    pub db: Option<String>,
}

/// `GET /_admin/browser` — Lists all `.tsr` databases, user tables + `_ai_*` system tables.
pub async fn browser_home(
    State(state): State<Arc<AppState>>,
    Query(q): Query<DbQuery>,
    jar: CookieJar,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }

    let databases = state.db_registry.list_databases();
    let templates = PackLoader::list_schema_templates();
    let (active_db, engine, _) = match state.db_registry.resolve(q.db.as_deref()) {
        Ok(res) => res,
        Err(err) => {
            let schema = state.engine.schema.get_schema().unwrap_or_default();
            let user_tables = collect_user_table_counts(&state.engine);
            let sys_tables = collect_system_table_counts(&state.engine);
            let appearance = state.engine.settings.get_appearance().unwrap_or_default();
            let nav = BrowserNavContext {
                active_db: state.db_registry.primary_name(),
                databases: &databases,
                user_tables: &user_tables,
                active_table: None,
                schema_locked: schema.locked,
                templates: &templates,
                appearance: &appearance,
            };
            return (
                error_status_code(&err),
                Html(render_browser_home(
                    &nav,
                    &schema,
                    &sys_tables,
                    None,
                    Some(&err.to_string()),
                )),
            )
                .into_response();
        }
    };

    let schema = engine.schema.get_schema().unwrap_or_default();
    let user_tables = collect_user_table_counts(&engine);
    let sys_tables = collect_system_table_counts(&engine);
    let appearance = engine.settings.get_appearance().unwrap_or_default();
    let nav = BrowserNavContext {
        active_db: &active_db,
        databases: &databases,
        user_tables: &user_tables,
        active_table: None,
        schema_locked: schema.locked,
        templates: &templates,
        appearance: &appearance,
    };

    (
        StatusCode::OK,
        Html(render_browser_home(&nav, &schema, &sys_tables, None, None)),
    )
        .into_response()
}

/// `POST /_admin/browser/databases` — Creates a new isolated `.tsr` database file in the workspace folder.
pub async fn browser_create_db_post(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }

    let (raw_name, template, db_key) = if headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|ct| ct.to_ascii_lowercase().contains("application/json"))
        .unwrap_or(false)
    {
        let val = serde_json::from_slice::<serde_json::Value>(&body).unwrap_or_default();
        (
            val.get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            val.get("template")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            val.get("db_key")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
        )
    } else {
        let form = parse_form_map(&body);
        (
            form.get("name").cloned().unwrap_or_default(),
            form.get("template").cloned(),
            form.get("db_key").cloned(),
        )
    };

    let clean_key = db_key
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    match state.db_registry.create_database_with_key(
        &raw_name,
        template.as_deref(),
        clean_key.as_deref(),
        true,
    ) {
        Ok(created_name) => {
            if wants_json(&headers) {
                (
                    StatusCode::CREATED,
                    Json(serde_json::json!({ "database": created_name })),
                )
                    .into_response()
            } else {
                Redirect::to(&format!(
                    "/_admin/browser?db={}",
                    urlencoding::encode(&created_name)
                ))
                .into_response()
            }
        }
        Err(err) => {
            if wants_json(&headers) {
                return (
                    error_status_code(&err),
                    Json(serde_json::json!({
                        "error_code": err.error_code(),
                        "message": err.to_string()
                    })),
                )
                    .into_response();
            }
            let databases = state.db_registry.list_databases();
            let templates = PackLoader::list_schema_templates();
            let schema = state.engine.schema.get_schema().unwrap_or_default();
            let user_tables = collect_user_table_counts(&state.engine);
            let sys_tables = collect_system_table_counts(&state.engine);
            let appearance = state.engine.settings.get_appearance().unwrap_or_default();
            let nav = BrowserNavContext {
                active_db: state.db_registry.primary_name(),
                databases: &databases,
                user_tables: &user_tables,
                active_table: None,
                schema_locked: schema.locked,
                templates: &templates,
                appearance: &appearance,
            };
            (
                error_status_code(&err),
                Html(render_browser_home(
                    &nav,
                    &schema,
                    &sys_tables,
                    None,
                    Some(&err.to_string()),
                )),
            )
                .into_response()
        }
    }
}

#[derive(Debug, Deserialize, Default)]
pub struct TableBrowseParams {
    pub db: Option<String>,
    pub page: Option<usize>,
    pub page_size: Option<usize>,
    pub sort: Option<String>,
    pub dir: Option<String>,
    pub q_col: Option<String>,
    pub q_expr: Option<String>,
    pub f1_col: Option<String>,
    pub f1_op: Option<String>,
    pub f1_val: Option<String>,
    pub comb: Option<String>,
    pub f2_col: Option<String>,
    pub f2_op: Option<String>,
    pub f2_val: Option<String>,
}

impl TableBrowseParams {
    fn to_browse_query(&self) -> TableBrowseQuery {
        let mut filters = Vec::new();
        if let (Some(ref qc), Some(ref qe)) = (&self.q_col, &self.q_expr) {
            if let Some(cond) = TableFilterCond::parse_quick_expr(qc, qe) {
                filters.push(cond);
            }
        }
        if let Some(ref c1) = self.f1_col {
            if !c1.trim().is_empty() {
                filters.push(TableFilterCond {
                    column: c1.trim().to_string(),
                    op: self.f1_op.clone().unwrap_or_else(|| "=".to_string()),
                    value: self.f1_val.clone().unwrap_or_default(),
                });
            }
        }
        if let Some(ref c2) = self.f2_col {
            if !c2.trim().is_empty() {
                filters.push(TableFilterCond {
                    column: c2.trim().to_string(),
                    op: self.f2_op.clone().unwrap_or_else(|| "=".to_string()),
                    value: self.f2_val.clone().unwrap_or_default(),
                });
            }
        }
        TableBrowseQuery {
            page: self.page.unwrap_or(1).max(1),
            page_size: self.page_size.unwrap_or(50).clamp(1, 500),
            sort_col: self.sort.clone().filter(|s| !s.trim().is_empty()),
            sort_desc: self
                .dir
                .as_deref()
                .map(|d| d.eq_ignore_ascii_case("desc"))
                .unwrap_or(false),
            filters,
            match_any: self
                .comb
                .as_deref()
                .map(|c| c.eq_ignore_ascii_case("OR"))
                .unwrap_or(false),
        }
    }
}

fn browse_table_with_pks(
    engine: &PlaneAEngine,
    table_name: &str,
    table_schema: Option<&TableSchema>,
    query: &TableBrowseQuery,
) -> Result<(Vec<(String, RowMap)>, usize), crate::contracts::TesseraError> {
    let qr = engine.browse_table_rows(table_name, query)?;
    let pk_col = table_schema
        .and_then(SchemaRegistry::primary_key_column)
        .map(|c| c.name.as_str())
        .unwrap_or("id");
    let rows = qr
        .rows
        .into_iter()
        .map(|mut row| {
            // Never display password hashes even in browser table view
            if table_name == "_ai_users" && row.contains_key("password_hash") {
                row.insert(
                    "password_hash".to_string(),
                    serde_json::Value::String("[redacted]".to_string()),
                );
            }
            let pk = row.get(pk_col).map(pk_value_to_string).unwrap_or_default();
            (pk, row)
        })
        .collect();
    Ok((rows, qr.total_rows))
}

/// `GET /_admin/browser/table/{name}` — Traditional sortable & filterable paginated data grid.
pub async fn browser_table_get(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
    Query(q): Query<TableBrowseParams>,
    jar: CookieJar,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }

    let browse = q.to_browse_query();
    let databases = state.db_registry.list_databases();
    let templates = PackLoader::list_schema_templates();
    let (active_db, engine, _) = match state.db_registry.resolve(q.db.as_deref()) {
        Ok(res) => res,
        Err(err) => {
            return (error_status_code(&err), err.to_string()).into_response();
        }
    };

    let schema = engine.schema.get_schema().unwrap_or_default();
    let user_tables = collect_user_table_counts(&engine);
    let appearance = engine.settings.get_appearance().unwrap_or_default();
    let nav = BrowserNavContext {
        active_db: &active_db,
        databases: &databases,
        user_tables: &user_tables,
        active_table: Some(&name),
        schema_locked: schema.locked,
        templates: &templates,
        appearance: &appearance,
    };

    let sys = is_system_table(&name);
    if sys {
        let (rows, total) =
            browse_table_with_pks(&engine, &name, None, &browse).unwrap_or_default();
        return (
            StatusCode::OK,
            Html(render_browser_table(
                &nav,
                &name,
                None,
                true,
                &rows,
                &browse,
                total,
                &[],
                None,
                None,
                None,
            )),
        )
            .into_response();
    }

    let table_schema = match engine.schema.get_table(&name) {
        Ok(ts) => ts,
        Err(err) => {
            return (
                error_status_code(&err),
                Html(render_browser_table(
                    &nav,
                    &name,
                    None,
                    false,
                    &[],
                    &browse,
                    0,
                    &[],
                    None,
                    Some(&err.to_string()),
                    None,
                )),
            )
                .into_response();
        }
    };

    let table_indexes = engine
        .indexes
        .index_stats(Some(&table_schema.name))
        .unwrap_or_default();

    match browse_table_with_pks(&engine, &name, Some(&table_schema), &browse) {
        Ok((rows, total)) => (
            StatusCode::OK,
            Html(render_browser_table(
                &nav,
                &name,
                Some(&table_schema),
                false,
                &rows,
                &browse,
                total,
                &table_indexes,
                None,
                None,
                None,
            )),
        )
            .into_response(),
        Err(err) => (
            error_status_code(&err),
            Html(render_browser_table(
                &nav,
                &name,
                Some(&table_schema),
                false,
                &[],
                &browse,
                0,
                &table_indexes,
                None,
                Some(&err.to_string()),
                None,
            )),
        )
            .into_response(),
    }
}

/// `POST /_admin/browser/table/{name}/row` — Inline INSERT / UPDATE / DELETE via Plane A.
pub async fn browser_table_row_post(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
    Query(q): Query<DbQuery>,
    headers: HeaderMap,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    let claims = match require_admin(&state, &jar) {
        Ok(c) => c,
        Err(resp) => return resp,
    };

    let (active_db, engine, _) = match state.db_registry.resolve(q.db.as_deref()) {
        Ok(res) => res,
        Err(err) => return (error_status_code(&err), err.to_string()).into_response(),
    };

    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok());
    let table_schema = engine.schema.get_table(&name).ok();

    let (status, flash, err_msg) =
        match parse_mutation_payload(&name, content_type, &body, table_schema.as_ref()) {
            Ok(req) => match engine.mutate(&claims, req) {
                Ok(res) => (
                    StatusCode::OK,
                    Some(format!(
                        "{:?} succeeded on '{}' ({} row(s) affected).",
                        res.op, res.table, res.affected_rows
                    )),
                    None,
                ),
                Err(err) => (error_status_code(&err), None, Some(err.to_string())),
            },
            Err(err) => (error_status_code(&err), None, Some(err.to_string())),
        };

    let browse = TableBrowseQuery::default();
    let (rows, total) =
        browse_table_with_pks(&engine, &name, table_schema.as_ref(), &browse).unwrap_or_default();
    let databases = state.db_registry.list_databases();
    let templates = PackLoader::list_schema_templates();
    let schema = engine.schema.get_schema().unwrap_or_default();
    let user_tables = collect_user_table_counts(&engine);
    let appearance = engine.settings.get_appearance().unwrap_or_default();
    let nav = BrowserNavContext {
        active_db: &active_db,
        databases: &databases,
        user_tables: &user_tables,
        active_table: Some(&name),
        schema_locked: schema.locked,
        templates: &templates,
        appearance: &appearance,
    };

    let table_indexes = engine.indexes.index_stats(Some(&name)).unwrap_or_default();

    (
        status,
        Html(render_browser_table(
            &nav,
            &name,
            table_schema.as_ref(),
            false,
            &rows,
            &browse,
            total,
            &table_indexes,
            flash.as_deref(),
            err_msg.as_deref(),
            None,
        )),
    )
        .into_response()
}

/// `POST /_admin/browser/table/{name}/column` — Safe `ADD COLUMN` (only when Schema is Unlocked).
pub async fn browser_table_add_column_post(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
    Query(q): Query<DbQuery>,
    headers: HeaderMap,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }

    let (active_db, engine, _) = match state.db_registry.resolve(q.db.as_deref()) {
        Ok(res) => res,
        Err(err) => return (error_status_code(&err), err.to_string()).into_response(),
    };

    let form = parse_form_map(&body);
    let col_name = form.get("col_name").cloned().unwrap_or_default();
    let data_type = match form
        .get("data_type")
        .map(|s| s.trim().to_ascii_uppercase())
        .as_deref()
    {
        Some("INTEGER") => DataType::Integer,
        Some("REAL") => DataType::Real,
        Some("BOOLEAN") => DataType::Boolean,
        Some("TIMESTAMP") => DataType::Timestamp,
        Some("JSON") => DataType::Json,
        _ => DataType::Text,
    };
    let nullable = form
        .get("nullable")
        .map(|v| {
            matches!(
                v.trim().to_ascii_lowercase().as_str(),
                "true" | "1" | "on" | "yes"
            )
        })
        .unwrap_or(false);
    let default_expr = form
        .get("default_expr")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let col = ColumnDef {
        name: col_name.clone(),
        data_type,
        nullable,
        primary_key: false,
        unique: false,
        default_expr,
    };

    let (status, flash, err_msg) = match engine.schema.add_column(&name, col) {
        Ok(updated_schema) => {
            engine.query.invalidate_cache();
            (
                StatusCode::OK,
                Some(format!(
                    "Added column '{}' to '{}' (schema v{}).",
                    col_name.trim().to_ascii_lowercase(),
                    name,
                    updated_schema.schema_version
                )),
                None,
            )
        }
        Err(err) => (error_status_code(&err), None, Some(err.to_string())),
    };

    if wants_json(&headers) {
        return (
            status,
            Json(serde_json::json!({
                "flash": flash,
                "error": err_msg,
            })),
        )
            .into_response();
    }

    let browse = TableBrowseQuery::default();
    let table_schema = engine.schema.get_table(&name).ok();
    let (rows, total) =
        browse_table_with_pks(&engine, &name, table_schema.as_ref(), &browse).unwrap_or_default();
    let databases = state.db_registry.list_databases();
    let templates = PackLoader::list_schema_templates();
    let schema = engine.schema.get_schema().unwrap_or_default();
    let user_tables = collect_user_table_counts(&engine);
    let appearance = engine.settings.get_appearance().unwrap_or_default();
    let nav = BrowserNavContext {
        active_db: &active_db,
        databases: &databases,
        user_tables: &user_tables,
        active_table: Some(&name),
        schema_locked: schema.locked,
        templates: &templates,
        appearance: &appearance,
    };

    let table_indexes = engine.indexes.index_stats(Some(&name)).unwrap_or_default();

    (
        status,
        Html(render_browser_table(
            &nav,
            &name,
            table_schema.as_ref(),
            false,
            &rows,
            &browse,
            total,
            &table_indexes,
            flash.as_deref(),
            err_msg.as_deref(),
            None,
        )),
    )
        .into_response()
}

/// `POST /_admin/browser/table/{name}/drop` — Safely drops a user table via Plane A migration checks.
pub async fn browser_table_drop_post(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
    Query(q): Query<DbQuery>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }

    let (active_db, engine, _) = match state.db_registry.resolve(q.db.as_deref()) {
        Ok(res) => res,
        Err(err) => return (error_status_code(&err), err.to_string()).into_response(),
    };

    let quoted_tbl = format!("\"{}\"", name.replace('"', "\"\""));
    let ddl = format!("DROP TABLE {quoted_tbl};");
    let (status, flash, err_msg) =
        match engine
            .schema
            .apply_migration("browser-drop-table", &ddl, false)
        {
            Ok(rec) => {
                engine.query.invalidate_cache();
                (
                    StatusCode::OK,
                    Some(format!(
                        "Dropped table '{}' ({}).",
                        name, rec.record.summary
                    )),
                    None,
                )
            }
            Err(err) => (error_status_code(&err), None, Some(err.to_string())),
        };

    if wants_json(&headers) {
        return (
            status,
            Json(serde_json::json!({
                "flash": flash,
                "error": err_msg,
            })),
        )
            .into_response();
    }

    let databases = state.db_registry.list_databases();
    let templates = PackLoader::list_schema_templates();
    let schema = engine.schema.get_schema().unwrap_or_default();
    let user_tables = collect_user_table_counts(&engine);
    let system_tables = collect_system_table_counts(&engine);
    let appearance = engine.settings.get_appearance().unwrap_or_default();
    let nav = BrowserNavContext {
        active_db: &active_db,
        databases: &databases,
        user_tables: &user_tables,
        active_table: None,
        schema_locked: schema.locked,
        templates: &templates,
        appearance: &appearance,
    };

    (
        status,
        Html(render_browser_home(
            &nav,
            &schema,
            &system_tables,
            flash.as_deref(),
            err_msg.as_deref(),
        )),
    )
        .into_response()
}

/// `POST /_admin/browser/table/{name}/column/alter` — Renames or drops a column (requires unlocked schema).
pub async fn browser_table_alter_column_post(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
    Query(q): Query<DbQuery>,
    headers: HeaderMap,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }

    let (active_db, engine, _) = match state.db_registry.resolve(q.db.as_deref()) {
        Ok(res) => res,
        Err(err) => return (error_status_code(&err), err.to_string()).into_response(),
    };

    let form = parse_form_map(&body);
    let op = form
        .get("op")
        .map(|s| s.trim().to_ascii_uppercase())
        .unwrap_or_default();
    let col = form.get("column").map(|s| s.trim()).unwrap_or("");
    let new_name = form.get("new_name").map(|s| s.trim()).unwrap_or("");

    let q_tbl = format!("\"{}\"", name.replace('"', "\"\""));
    let q_col = format!("\"{}\"", col.replace('"', "\"\""));
    let ddl = match op.as_str() {
        "RENAME" => {
            let q_new = format!("\"{}\"", new_name.replace('"', "\"\""));
            Some(format!(
                "ALTER TABLE {q_tbl} RENAME COLUMN {q_col} TO {q_new};"
            ))
        }
        "DROP" => Some(format!("ALTER TABLE {q_tbl} DROP COLUMN {q_col};")),
        _ => None,
    };

    let (status, flash, err_msg) = match ddl {
        Some(sql) => match engine
            .schema
            .apply_migration("browser-alter-column", &sql, false)
        {
            Ok(rec) => {
                engine.query.invalidate_cache();
                (
                    StatusCode::OK,
                    Some(format!("Updated '{name}': {}", rec.record.summary)),
                    None,
                )
            }
            Err(err) => (error_status_code(&err), None, Some(err.to_string())),
        },
        None => (
            StatusCode::BAD_REQUEST,
            None,
            Some("Invalid column operation; expected RENAME or DROP.".into()),
        ),
    };

    if wants_json(&headers) {
        return (
            status,
            Json(serde_json::json!({
                "flash": flash,
                "error": err_msg,
            })),
        )
            .into_response();
    }

    let browse = TableBrowseQuery::default();
    let table_schema = engine.schema.get_table(&name).ok();
    let (rows, total) =
        browse_table_with_pks(&engine, &name, table_schema.as_ref(), &browse).unwrap_or_default();
    let databases = state.db_registry.list_databases();
    let templates = PackLoader::list_schema_templates();
    let schema = engine.schema.get_schema().unwrap_or_default();
    let user_tables = collect_user_table_counts(&engine);
    let appearance = engine.settings.get_appearance().unwrap_or_default();
    let nav = BrowserNavContext {
        active_db: &active_db,
        databases: &databases,
        user_tables: &user_tables,
        active_table: Some(&name),
        schema_locked: schema.locked,
        templates: &templates,
        appearance: &appearance,
    };
    let table_indexes = engine.indexes.index_stats(Some(&name)).unwrap_or_default();

    (
        status,
        Html(render_browser_table(
            &nav,
            &name,
            table_schema.as_ref(),
            false,
            &rows,
            &browse,
            total,
            &table_indexes,
            flash.as_deref(),
            err_msg.as_deref(),
            None,
        )),
    )
        .into_response()
}

/// `GET /_admin/browser/sql` — Raw DataFusion SQL console.
pub async fn browser_sql_get(
    State(state): State<Arc<AppState>>,
    Query(q): Query<DbQuery>,
    jar: CookieJar,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }
    let (active_db, engine) = match state.db_registry.resolve(q.db.as_deref()) {
        Ok((n, e, _)) => (n, e),
        Err(_) => (
            state.db_registry.primary_name().to_string(),
            state.engine.clone(),
        ),
    };
    let databases = state.db_registry.list_databases();
    let templates = PackLoader::list_schema_templates();
    let schema = engine.schema.get_schema().unwrap_or_default();
    let user_tables = collect_user_table_counts(&engine);
    let appearance = engine.settings.get_appearance().unwrap_or_default();
    let nav = BrowserNavContext {
        active_db: &active_db,
        databases: &databases,
        user_tables: &user_tables,
        active_table: None,
        schema_locked: schema.locked,
        templates: &templates,
        appearance: &appearance,
    };
    (
        StatusCode::OK,
        Html(render_browser_sql(
            &active_db,
            "",
            None,
            None,
            false,
            None,
            &appearance,
            Some(&nav),
            Some(&schema),
        )),
    )
        .into_response()
}

/// `POST /_admin/browser/sql` — Executes raw DataFusion SQL via `engine.query.execute_admin_sql`
/// or `explain_analyze_admin` when the "Explain Plan" toggle (or `EXPLAIN` prefix) is active.
pub async fn browser_sql_post(
    State(state): State<Arc<AppState>>,
    Query(q): Query<DbQuery>,
    headers: HeaderMap,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    let claims = match require_admin(&state, &jar) {
        Ok(c) => c,
        Err(resp) => return resp,
    };

    let (active_db, engine, _) = match state.db_registry.resolve(q.db.as_deref()) {
        Ok(res) => res,
        Err(err) => return (error_status_code(&err), err.to_string()).into_response(),
    };
    let databases = state.db_registry.list_databases();
    let templates = PackLoader::list_schema_templates();
    let schema = engine.schema.get_schema().unwrap_or_default();
    let user_tables = collect_user_table_counts(&engine);
    let appearance = engine.settings.get_appearance().unwrap_or_default();
    let nav = BrowserNavContext {
        active_db: &active_db,
        databases: &databases,
        user_tables: &user_tables,
        active_table: None,
        schema_locked: schema.locked,
        templates: &templates,
        appearance: &appearance,
    };

    let (sql, explain_flag) = if headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|ct| ct.to_ascii_lowercase().contains("application/json"))
        .unwrap_or(false)
    {
        let parsed = serde_json::from_slice::<serde_json::Value>(&body).unwrap_or_default();
        let sql_str = parsed
            .get("sql")
            .and_then(|s| s.as_str())
            .unwrap_or("")
            .to_string();
        let exp = parsed
            .get("explain")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        (sql_str, exp)
    } else {
        let form = parse_form_map(&body);
        let sql_str = form.get("sql").cloned().unwrap_or_default();
        let exp = form
            .get("explain")
            .map(|v| {
                matches!(
                    v.trim().to_ascii_lowercase().as_str(),
                    "true" | "1" | "on" | "yes"
                )
            })
            .unwrap_or(false);
        (sql_str, exp)
    };

    let trimmed_upper = sql.trim().to_ascii_uppercase();
    let explain = explain_flag
        || trimmed_upper.starts_with("EXPLAIN ANALYZE ")
        || trimmed_upper.starts_with("EXPLAIN ");

    if explain {
        match engine.query.explain_analyze_admin(&sql, &claims).await {
            Ok(report) => {
                if wants_json(&headers) {
                    (StatusCode::OK, Json(report)).into_response()
                } else {
                    (
                        StatusCode::OK,
                        Html(render_browser_sql(
                            &active_db,
                            &sql,
                            None,
                            Some(&report),
                            true,
                            None,
                            &appearance,
                            Some(&nav),
                            Some(&schema),
                        )),
                    )
                        .into_response()
                }
            }
            Err(err) => {
                if wants_json(&headers) {
                    (
                        error_status_code(&err),
                        Json(serde_json::json!({
                            "error_code": err.error_code(),
                            "message": err.to_string()
                        })),
                    )
                        .into_response()
                } else {
                    (
                        error_status_code(&err),
                        Html(render_browser_sql(
                            &active_db,
                            &sql,
                            None,
                            None,
                            true,
                            Some(&err.to_string()),
                            &appearance,
                            Some(&nav),
                            Some(&schema),
                        )),
                    )
                        .into_response()
                }
            }
        }
    } else {
        match engine.query.execute_admin_sql(&sql, &claims).await {
            Ok(res) => {
                if wants_json(&headers) {
                    (StatusCode::OK, Json(res)).into_response()
                } else {
                    (
                        StatusCode::OK,
                        Html(render_browser_sql(
                            &active_db,
                            &sql,
                            Some(&res),
                            None,
                            false,
                            None,
                            &appearance,
                            Some(&nav),
                            Some(&schema),
                        )),
                    )
                        .into_response()
                }
            }
            Err(err) => {
                if wants_json(&headers) {
                    (
                        error_status_code(&err),
                        Json(serde_json::json!({
                            "error_code": err.error_code(),
                            "message": err.to_string()
                        })),
                    )
                        .into_response()
                } else {
                    (
                        error_status_code(&err),
                        Html(render_browser_sql(
                            &active_db,
                            &sql,
                            None,
                            None,
                            false,
                            Some(&err.to_string()),
                            &appearance,
                            Some(&nav),
                            Some(&schema),
                        )),
                    )
                        .into_response()
                }
            }
        }
    }
}

/// `GET /_admin/browser/dblets` — Inspects all cached `_ai_dblets`.
pub async fn browser_dblets_get(State(state): State<Arc<AppState>>, jar: CookieJar) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }
    let dblets = state.engine.list_all_dblets().unwrap_or_default();
    (
        StatusCode::OK,
        Html(render_browser_dblets(
            &dblets,
            None,
            &state.engine.settings.get_appearance().unwrap_or_default(),
        )),
    )
        .into_response()
}

/// `POST /_admin/browser/dblets/{id}/pin` — Pins or unpins a DBlet in `_ai_dblets`.
pub async fn browser_dblet_pin_post(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }

    let pinned = if headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|ct| ct.to_ascii_lowercase().contains("application/json"))
        .unwrap_or(false)
    {
        serde_json::from_slice::<serde_json::Value>(&body)
            .ok()
            .and_then(|v| v.get("pinned").and_then(|b| b.as_bool()))
            .unwrap_or(true)
    } else {
        parse_form_map(&body)
            .get("pinned")
            .map(|v| !v.eq_ignore_ascii_case("false"))
            .unwrap_or(true)
    };

    let flash = match state.engine.set_dblet_pinned(&id, pinned) {
        Ok(()) => Some(format!(
            "DBlet '{}' {}.",
            id,
            if pinned { "pinned" } else { "unpinned" }
        )),
        Err(err) => Some(format!("Failed to update DBlet: {err}")),
    };

    let dblets = state.engine.list_all_dblets().unwrap_or_default();
    (
        StatusCode::OK,
        Html(render_browser_dblets(
            &dblets,
            flash.as_deref(),
            &state.engine.settings.get_appearance().unwrap_or_default(),
        )),
    )
        .into_response()
}

/// `GET /_admin/browser/policies` — Inspects `_ai_policies`.
pub async fn browser_policies_get(State(state): State<Arc<AppState>>, jar: CookieJar) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }
    let policies = state.engine.rbac.get_rls_policies(None).unwrap_or_default();
    (
        StatusCode::OK,
        Html(render_browser_policies(
            &policies,
            &state.engine.settings.get_appearance().unwrap_or_default(),
        )),
    )
        .into_response()
}

#[derive(Debug, Deserialize)]
pub struct AuditQuery {
    pub trace_id: Option<String>,
}

/// `GET /_admin/browser/audit` — Inspects `_ai_audit` with optional `?trace_id=TSR-...` filter.
pub async fn browser_audit_get(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AuditQuery>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }

    let filter = q
        .trace_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let events = match filter {
        Some(tid) => state
            .engine
            .storage
            .find_audit_by_trace_id(tid)
            .unwrap_or_default(),
        None => state.engine.storage.list_audit(200).unwrap_or_default(),
    };

    if wants_json(&headers) {
        (StatusCode::OK, Json(events)).into_response()
    } else {
        (
            StatusCode::OK,
            Html(render_browser_audit(
                &events,
                filter,
                &state.engine.settings.get_appearance().unwrap_or_default(),
            )),
        )
            .into_response()
    }
}

#[derive(Debug, Deserialize)]
pub struct ImportQuery {
    pub db: Option<String>,
    pub format: Option<String>,
    pub dry_run: Option<bool>,
}

/// `POST /_admin/browser/import` — Table-picker CSV/JSON/NDJSON import from DB Browser home.
pub async fn browser_import_any_post(
    State(state): State<Arc<AppState>>,
    Query(q): Query<ImportQuery>,
    headers: HeaderMap,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    let form = parse_form_map(&body);
    let table = form.get("table").cloned().unwrap_or_default();
    if table.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Html("<div class=\"tsr-alert tsr-alert-error\">Please select a target table to import into.</div>"),
        )
            .into_response();
    }
    browser_import_post(State(state), Path(table), Query(q), headers, jar, body).await
}

/// `POST /_admin/browser/import-sql` — Deterministic ACID `.sql` file import supporting
/// `CREATE TABLE` and `INSERT INTO` statements (PostgreSQL, Tessera dumps, MySQL backticks).
pub async fn browser_import_sql_post(
    State(state): State<Arc<AppState>>,
    Query(q): Query<ImportQuery>,
    headers: HeaderMap,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }

    let (active_db, engine, io) = match state.db_registry.resolve(q.db.as_deref()) {
        Ok(res) => res,
        Err(err) => return (error_status_code(&err), err.to_string()).into_response(),
    };

    let ct = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();

    let (raw_sql, dry_run) = if ct.contains("application/x-www-form-urlencoded") {
        let form = parse_form_map(&body);
        let dr = form
            .get("dry_run")
            .map(|v| {
                matches!(
                    v.trim().to_ascii_lowercase().as_str(),
                    "true" | "1" | "on" | "yes"
                )
            })
            .or(q.dry_run)
            .unwrap_or(false);
        (form.get("sql").cloned().unwrap_or_default(), dr)
    } else {
        (
            String::from_utf8_lossy(&body).to_string(),
            q.dry_run.unwrap_or(false),
        )
    };

    let databases = state.db_registry.list_databases();
    let templates = PackLoader::list_schema_templates();

    match io.import_sql(&raw_sql, dry_run) {
        Ok(report) => {
            if wants_json(&headers) {
                let status = if report.errors.is_empty() {
                    StatusCode::OK
                } else {
                    StatusCode::UNPROCESSABLE_ENTITY
                };
                return (status, Json(report)).into_response();
            }
            let schema = engine.schema.get_schema().unwrap_or_default();
            let user_tables = collect_user_table_counts(&engine);
            let sys_tables = collect_system_table_counts(&engine);
            let appearance = engine.settings.get_appearance().unwrap_or_default();
            let nav = BrowserNavContext {
                active_db: &active_db,
                databases: &databases,
                user_tables: &user_tables,
                active_table: None,
                schema_locked: schema.locked,
                templates: &templates,
                appearance: &appearance,
            };
            if report.errors.is_empty() {
                let msg = format!(
                    "{} ({}): {} row(s) processed, {} row(s) committed.",
                    report.table,
                    if report.dry_run {
                        "Dry Run"
                    } else {
                        "Committed"
                    },
                    report.rows_processed,
                    report.rows_committed
                );
                (
                    StatusCode::OK,
                    Html(render_browser_home(
                        &nav,
                        &schema,
                        &sys_tables,
                        Some(&msg),
                        None,
                    )),
                )
                    .into_response()
            } else {
                let summary: Vec<String> = report
                    .errors
                    .iter()
                    .take(5)
                    .map(|e| format!("Row {}: [{}] {}", e.row_number, e.error_code, e.message))
                    .collect();
                let err_msg = format!(
                    "SQL import rolled back ({} error(s)): {}",
                    report.errors.len(),
                    summary.join(" | ")
                );
                (
                    StatusCode::UNPROCESSABLE_ENTITY,
                    Html(render_browser_home(
                        &nav,
                        &schema,
                        &sys_tables,
                        None,
                        Some(&err_msg),
                    )),
                )
                    .into_response()
            }
        }
        Err(err) => {
            if wants_json(&headers) {
                return (
                    error_status_code(&err),
                    Json(serde_json::json!({
                        "error_code": err.error_code(),
                        "message": err.to_string()
                    })),
                )
                    .into_response();
            }
            let schema = engine.schema.get_schema().unwrap_or_default();
            let user_tables = collect_user_table_counts(&engine);
            let sys_tables = collect_system_table_counts(&engine);
            let appearance = engine.settings.get_appearance().unwrap_or_default();
            let nav = BrowserNavContext {
                active_db: &active_db,
                databases: &databases,
                user_tables: &user_tables,
                active_table: None,
                schema_locked: schema.locked,
                templates: &templates,
                appearance: &appearance,
            };
            (
                error_status_code(&err),
                Html(render_browser_home(
                    &nav,
                    &schema,
                    &sys_tables,
                    None,
                    Some(&err.to_string()),
                )),
            )
                .into_response()
        }
    }
}

/// `POST /_admin/browser/import/{table}` — Deterministic ACID table import supporting
/// `dry_run=true|false` and CSV/JSON/NDJSON (both HTML form and raw/JSON body).
pub async fn browser_import_post(
    State(state): State<Arc<AppState>>,
    Path(table): Path<String>,
    Query(q): Query<ImportQuery>,
    headers: HeaderMap,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }

    let (active_db, engine, io) = match state.db_registry.resolve(q.db.as_deref()) {
        Ok(res) => res,
        Err(err) => return (error_status_code(&err), err.to_string()).into_response(),
    };

    let ct = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();

    let (fmt_str, dry_run, raw_bytes): (String, bool, Vec<u8>) =
        if ct.contains("application/x-www-form-urlencoded") {
            let form = parse_form_map(&body);
            let f = form
                .get("format")
                .cloned()
                .or(q.format)
                .unwrap_or_else(|| "csv".to_string());
            let dr = form
                .get("dry_run")
                .map(|v| {
                    matches!(
                        v.trim().to_ascii_lowercase().as_str(),
                        "true" | "1" | "on" | "yes"
                    )
                })
                .or(q.dry_run)
                .unwrap_or(false);
            let data = form.get("data").cloned().unwrap_or_default().into_bytes();
            (f, dr, data)
        } else {
            let f = q.format.unwrap_or_else(|| {
                if ct.contains("application/json") {
                    "json".to_string()
                } else {
                    "csv".to_string()
                }
            });
            let dr = q.dry_run.unwrap_or(false);
            (f, dr, body.to_vec())
        };

    let format = match fmt_str.trim().to_ascii_lowercase().as_str() {
        "json" => ImportFormat::Json,
        "ndjson" | "jsonl" => ImportFormat::Ndjson,
        _ => ImportFormat::Csv,
    };

    let browse = TableBrowseQuery::default();
    let databases = state.db_registry.list_databases();
    let templates = PackLoader::list_schema_templates();

    let report = match io.import_table(&table, format, &raw_bytes, dry_run) {
        Ok(r) => r,
        Err(err) => {
            if wants_json(&headers) {
                return (
                    error_status_code(&err),
                    Json(serde_json::json!({
                        "error_code": err.error_code(),
                        "message": err.to_string()
                    })),
                )
                    .into_response();
            }
            let table_schema = engine.schema.get_table(&table).ok();
            let (rows, total) =
                browse_table_with_pks(&engine, &table, table_schema.as_ref(), &browse)
                    .unwrap_or_default();
            let schema = engine.schema.get_schema().unwrap_or_default();
            let user_tables = collect_user_table_counts(&engine);
            let appearance = engine.settings.get_appearance().unwrap_or_default();
            let nav = BrowserNavContext {
                active_db: &active_db,
                databases: &databases,
                user_tables: &user_tables,
                active_table: Some(&table),
                schema_locked: schema.locked,
                templates: &templates,
                appearance: &appearance,
            };
            let table_indexes = engine.indexes.index_stats(Some(&table)).unwrap_or_default();
            return (
                error_status_code(&err),
                Html(render_browser_table(
                    &nav,
                    &table,
                    table_schema.as_ref(),
                    false,
                    &rows,
                    &browse,
                    total,
                    &table_indexes,
                    None,
                    Some(&err.to_string()),
                    None,
                )),
            )
                .into_response();
        }
    };

    let status = if report.errors.is_empty() {
        StatusCode::OK
    } else {
        StatusCode::UNPROCESSABLE_ENTITY
    };

    if wants_json(&headers) {
        (status, Json(report)).into_response()
    } else {
        let table_schema = engine.schema.get_table(&table).ok();
        let (rows, total) = browse_table_with_pks(&engine, &table, table_schema.as_ref(), &browse)
            .unwrap_or_default();
        let schema = engine.schema.get_schema().unwrap_or_default();
        let user_tables = collect_user_table_counts(&engine);
        let table_indexes = engine.indexes.index_stats(Some(&table)).unwrap_or_default();
        let appearance = engine.settings.get_appearance().unwrap_or_default();
        let nav = BrowserNavContext {
            active_db: &active_db,
            databases: &databases,
            user_tables: &user_tables,
            active_table: Some(&table),
            schema_locked: schema.locked,
            templates: &templates,
            appearance: &appearance,
        };
        (
            status,
            Html(render_browser_table(
                &nav,
                &table,
                table_schema.as_ref(),
                false,
                &rows,
                &browse,
                total,
                &table_indexes,
                None,
                None,
                Some(&report),
            )),
        )
            .into_response()
    }
}

#[derive(Debug, Deserialize)]
pub struct ExportTableQuery {
    pub db: Option<String>,
    pub format: Option<String>,
}

/// `GET /_admin/browser/export/{table}?format=csv|json|parquet|xlsx` — Deterministic table export.
pub async fn browser_export_table(
    State(state): State<Arc<AppState>>,
    Path(table): Path<String>,
    Query(q): Query<ExportTableQuery>,
    jar: CookieJar,
) -> Response {
    let claims = match require_admin(&state, &jar) {
        Ok(c) => c,
        Err(resp) => return resp,
    };

    let (_, _, io) = match state.db_registry.resolve(q.db.as_deref()) {
        Ok(res) => res,
        Err(err) => return (error_status_code(&err), err.to_string()).into_response(),
    };

    let fmt_str = q
        .format
        .as_deref()
        .unwrap_or("csv")
        .trim()
        .to_ascii_lowercase();

    if fmt_str == "xlsx" || fmt_str == "excel" {
        return match io.export_table_xlsx(&table, &claims).await {
            Ok(bytes) => {
                let mut resp = (StatusCode::OK, bytes).into_response();
                resp.headers_mut().insert(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static(
                        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
                    ),
                );
                if let Ok(disp) = HeaderValue::from_str(&format!(
                    "attachment; filename=\"{}.xlsx\"",
                    table.replace('"', "")
                )) {
                    resp.headers_mut().insert(header::CONTENT_DISPOSITION, disp);
                }
                resp
            }
            Err(err) => (error_status_code(&err), err.to_string()).into_response(),
        };
    }

    let (fmt, content_type, ext) = match fmt_str.as_str() {
        "json" => (
            ExportFormat::Json,
            "application/json; charset=utf-8",
            "json",
        ),
        "parquet" => (ExportFormat::Parquet, "application/octet-stream", "parquet"),
        _ => (ExportFormat::Csv, "text/csv; charset=utf-8", "csv"),
    };

    match io.export_table(&table, fmt, &claims).await {
        Ok(bytes) => {
            let mut resp = (StatusCode::OK, bytes).into_response();
            resp.headers_mut()
                .insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
            if let Ok(disp) = HeaderValue::from_str(&format!(
                "attachment; filename=\"{}.{}\"",
                table.replace('"', ""),
                ext
            )) {
                resp.headers_mut().insert(header::CONTENT_DISPOSITION, disp);
            }
            resp
        }
        Err(err) => (error_status_code(&err), err.to_string()).into_response(),
    }
}

/// `POST /_admin/browser/import-xlsx` — Multipart Excel (`.xlsx`) upload into a target table.
pub async fn browser_import_xlsx_post(
    State(state): State<Arc<AppState>>,
    Query(q): Query<DbQuery>,
    jar: CookieJar,
    mut multipart: axum::extract::Multipart,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }

    let (active_db, engine, io) = match state.db_registry.resolve(q.db.as_deref()) {
        Ok(res) => res,
        Err(err) => return (error_status_code(&err), err.to_string()).into_response(),
    };

    let mut table_name = String::new();
    let mut dry_run = false;
    let mut file_bytes: Vec<u8> = Vec::new();
    let mut from_table = false;

    while let Ok(Some(field)) = multipart.next_field().await {
        let name = field.name().unwrap_or("").to_string();
        if name == "file" {
            if let Ok(bytes) = field.bytes().await {
                file_bytes = bytes.to_vec();
            }
        } else if let Ok(txt) = field.text().await {
            match name.as_str() {
                "table" => table_name = txt.trim().to_string(),
                "dry_run" => dry_run = txt == "true" || txt == "1" || txt == "on",
                "from_table" => from_table = txt == "true" || txt == "1",
                _ => {}
            }
        }
    }

    let (status, flash, err_msg) = if table_name.is_empty() || file_bytes.is_empty() {
        (
            StatusCode::BAD_REQUEST,
            None,
            Some("Select a target table and an Excel (.xlsx) file to import.".to_string()),
        )
    } else {
        match io.import_table_xlsx(&table_name, &file_bytes, dry_run) {
            Ok(rep) => {
                if rep.errors.is_empty() {
                    let msg = if rep.dry_run {
                        format!(
                            "Excel Dry Run passed for '{}': {} row(s) validated cleanly.",
                            rep.table, rep.rows_processed
                        )
                    } else {
                        format!(
                            "Imported {} row(s) from Excel into '{}' cleanly.",
                            rep.rows_committed, rep.table
                        )
                    };
                    (StatusCode::OK, Some(msg), None)
                } else {
                    let first_err = &rep.errors[0];
                    (
                        StatusCode::UNPROCESSABLE_ENTITY,
                        None,
                        Some(format!(
                            "Excel import failed on row {} ({}): {} (total {} error(s))",
                            first_err.row_number,
                            first_err.error_code,
                            first_err.message,
                            rep.errors.len()
                        )),
                    )
                }
            }
            Err(err) => (error_status_code(&err), None, Some(err.to_string())),
        }
    };

    let databases = state.db_registry.list_databases();
    let templates = PackLoader::list_schema_templates();
    let schema = engine.schema.get_schema().unwrap_or_default();
    let user_tables = collect_user_table_counts(&engine);
    let appearance = engine.settings.get_appearance().unwrap_or_default();

    if from_table && !table_name.is_empty() {
        let browse = TableBrowseQuery::default();
        let table_schema = engine.schema.get_table(&table_name).ok();
        let (rows, total) =
            browse_table_with_pks(&engine, &table_name, table_schema.as_ref(), &browse)
                .unwrap_or_default();
        let nav = BrowserNavContext {
            active_db: &active_db,
            databases: &databases,
            user_tables: &user_tables,
            active_table: Some(&table_name),
            schema_locked: schema.locked,
            templates: &templates,
            appearance: &appearance,
        };
        let table_indexes = engine
            .indexes
            .index_stats(Some(&table_name))
            .unwrap_or_default();
        return (
            status,
            Html(render_browser_table(
                &nav,
                &table_name,
                table_schema.as_ref(),
                false,
                &rows,
                &browse,
                total,
                &table_indexes,
                flash.as_deref(),
                err_msg.as_deref(),
                None,
            )),
        )
            .into_response();
    }

    let system_tables = collect_system_table_counts(&engine);
    let nav = BrowserNavContext {
        active_db: &active_db,
        databases: &databases,
        user_tables: &user_tables,
        active_table: None,
        schema_locked: schema.locked,
        templates: &templates,
        appearance: &appearance,
    };
    (
        status,
        Html(render_browser_home(
            &nav,
            &schema,
            &system_tables,
            flash.as_deref(),
            err_msg.as_deref(),
        )),
    )
        .into_response()
}

/// `POST /_admin/browser/table/{name}/report` — Prompt-driven table data analysis exported as Markdown (`.md`) or PDF (`.pdf`).
pub async fn browser_table_report_post(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
    Query(q): Query<DbQuery>,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    let claims = match require_admin(&state, &jar) {
        Ok(c) => c,
        Err(resp) => return resp,
    };

    let (_, engine, _) = match state.db_registry.resolve(q.db.as_deref()) {
        Ok(res) => res,
        Err(err) => return (error_status_code(&err), err.to_string()).into_response(),
    };

    let form = parse_form_map(&body);
    let prompt = form.get("prompt").map(|s| s.trim()).unwrap_or("");
    let fmt = form
        .get("format")
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_else(|| "md".to_string());

    let report =
        match crate::ai::report::generate_table_analysis_report(&engine, &name, prompt, &claims)
            .await
        {
            Ok(r) => r,
            Err(err) => return (error_status_code(&err), err.to_string()).into_response(),
        };

    let safe_base = name.replace('"', "").replace(['/', '\\'], "_");
    if fmt == "pdf" {
        let pdf_bytes = crate::ai::report::render_report_pdf(&report);
        let mut resp = (StatusCode::OK, pdf_bytes).into_response();
        resp.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/pdf"),
        );
        if let Ok(disp) = HeaderValue::from_str(&format!(
            "attachment; filename=\"{safe_base}_analysis.pdf\""
        )) {
            resp.headers_mut().insert(header::CONTENT_DISPOSITION, disp);
        }
        resp
    } else {
        let md = crate::ai::report::render_report_markdown(&report);
        let mut resp = (StatusCode::OK, md.into_bytes()).into_response();
        resp.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/markdown; charset=utf-8"),
        );
        if let Ok(disp) =
            HeaderValue::from_str(&format!("attachment; filename=\"{safe_base}_analysis.md\""))
        {
            resp.headers_mut().insert(header::CONTENT_DISPOSITION, disp);
        }
        resp
    }
}

#[derive(Debug, Deserialize)]
pub struct ExportFullQuery {
    pub db: Option<String>,
    pub format: Option<String>,
    pub include_system: Option<bool>,
}

/// `GET /_admin/browser/export-full?format=sql&include_system=true|false` — Portable SQL dump.
pub async fn browser_export_full(
    State(state): State<Arc<AppState>>,
    Query(q): Query<ExportFullQuery>,
    jar: CookieJar,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }

    let (active_db, _, io) = match state.db_registry.resolve(q.db.as_deref()) {
        Ok(res) => res,
        Err(err) => return (error_status_code(&err), err.to_string()).into_response(),
    };

    let include_system = q.include_system.unwrap_or(false);
    match io.export_full_sql(include_system) {
        Ok(sql) => {
            let mut resp = (StatusCode::OK, sql).into_response();
            resp.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/plain; charset=utf-8"),
            );
            if let Ok(disp) = HeaderValue::from_str(&format!(
                "attachment; filename=\"{}_export.sql\"",
                active_db.replace('"', "")
            )) {
                resp.headers_mut().insert(header::CONTENT_DISPOSITION, disp);
            }
            resp
        }
        Err(err) => (error_status_code(&err), err.to_string()).into_response(),
    }
}

/// `POST /_admin/browser/ctas` — Admin Table Merge / Query-to-New-Table (`CTAS`).
/// Runs a mandatory dry-run preview (`action=preview`) showing inferred column types,
/// row count, duplicate/null PK conflicts, and proposed DDL; commits atomically on `action=commit`.
pub async fn browser_ctas_post(
    State(state): State<Arc<AppState>>,
    Query(q): Query<DbQuery>,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    let claims = match require_admin(&state, &jar) {
        Ok(c) => c,
        Err(resp) => return resp,
    };

    let databases = state.db_registry.list_databases();
    let templates = PackLoader::list_schema_templates();
    let (active_db, engine, _) = match state.db_registry.resolve(q.db.as_deref()) {
        Ok(res) => res,
        Err(err) => return (error_status_code(&err), err.to_string()).into_response(),
    };

    let form = parse_form_map(&body);
    let action = form
        .get("action")
        .map(String::as_str)
        .unwrap_or("preview")
        .trim()
        .to_ascii_lowercase();
    let target_table = form.get("target_table").cloned().unwrap_or_default();
    let select_sql = form.get("select_sql").cloned().unwrap_or_default();

    let (preview, flash, error, status) = if action == "commit" {
        match engine
            .commit_ctas(&target_table, &select_sql, &claims)
            .await
        {
            Ok(p) => (
                None,
                Some(format!(
                    "Committed merged table '{}' with {} row(s) atomically!",
                    p.target_table, p.row_count
                )),
                None,
                StatusCode::OK,
            ),
            Err(err) => (None, None, Some(err.to_string()), error_status_code(&err)),
        }
    } else {
        match engine
            .preview_ctas(&target_table, &select_sql, &claims)
            .await
        {
            Ok(p) => (
                Some(p),
                Some(
                    "Dry-run preview ready below — review schema & conflicts, then click Commit."
                        .into(),
                ),
                None,
                StatusCode::OK,
            ),
            Err(err) => (None, None, Some(err.to_string()), error_status_code(&err)),
        }
    };

    let schema = engine.schema.get_schema().unwrap_or_default();
    let user_tables = collect_user_table_counts(&engine);
    let sys_tables = collect_system_table_counts(&engine);
    let appearance = engine.settings.get_appearance().unwrap_or_default();
    let nav = BrowserNavContext {
        active_db: &active_db,
        databases: &databases,
        user_tables: &user_tables,
        active_table: None,
        schema_locked: schema.locked,
        templates: &templates,
        appearance: &appearance,
    };

    (
        status,
        Html(render_browser_home_with_ctas(
            &nav,
            &schema,
            &sys_tables,
            preview.as_ref(),
            Some(&target_table),
            Some(&select_sql),
            flash.as_deref(),
            error.as_deref(),
        )),
    )
        .into_response()
}

/// `POST /_admin/browser/ctas/draft` — Uses Plane B to draft a CTAS `SELECT`/`UNION` query
/// and automatically runs Plane A's dry-run preview (NEVER auto-commits).
pub async fn browser_ctas_draft_post(
    State(state): State<Arc<AppState>>,
    Query(q): Query<DbQuery>,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    let claims = match require_admin(&state, &jar) {
        Ok(c) => c,
        Err(resp) => return resp,
    };

    let databases = state.db_registry.list_databases();
    let templates = PackLoader::list_schema_templates();
    let (active_db, engine, _) = match state.db_registry.resolve(q.db.as_deref()) {
        Ok(res) => res,
        Err(err) => return (error_status_code(&err), err.to_string()).into_response(),
    };

    let form = parse_form_map(&body);
    let request = form.get("request").cloned().unwrap_or_default();
    let schema = engine.schema.get_schema().unwrap_or_default();
    let user_tables = collect_user_table_counts(&engine);
    let sys_tables = collect_system_table_counts(&engine);
    let appearance = engine.settings.get_appearance().unwrap_or_default();
    let nav = BrowserNavContext {
        active_db: &active_db,
        databases: &databases,
        user_tables: &user_tables,
        active_table: None,
        schema_locked: schema.locked,
        templates: &templates,
        appearance: &appearance,
    };

    let org = engine.settings.get().unwrap_or_default();
    let Some(cfg) = org.inference else {
        return (
            StatusCode::BAD_REQUEST,
            Html(render_browser_home_with_ctas(
                &nav,
                &schema,
                &sys_tables,
                None,
                None,
                None,
                None,
                Some("Configure an Inference Engine in /_admin to draft CTAS queries with AI, or enter SQL directly."),
            )),
        )
            .into_response();
    };

    let ddl = schema
        .tables
        .iter()
        .map(|t| t.ddl.as_str())
        .collect::<Vec<_>>()
        .join("\n\n");
    let provider = crate::ai::HttpInferenceProvider::new(cfg);
    match provider.draft_ctas_select(&ddl, &request).await {
        Ok(draft) => {
            let preview = engine
                .preview_ctas(&draft.target_table, &draft.select_sql, &claims)
                .await
                .ok();
            (
                StatusCode::OK,
                Html(render_browser_home_with_ctas(
                    &nav,
                    &schema,
                    &sys_tables,
                    preview.as_ref(),
                    Some(&draft.target_table),
                    Some(&draft.select_sql),
                    Some("AI drafted a merge query below — inspect the dry-run preview before committing."),
                    None,
                )),
            )
                .into_response()
        }
        Err(err) => (
            StatusCode::BAD_GATEWAY,
            Html(render_browser_home_with_ctas(
                &nav,
                &schema,
                &sys_tables,
                None,
                None,
                None,
                None,
                Some(&format!("AI CTAS draft failed: {err}")),
            )),
        )
            .into_response(),
    }
}
