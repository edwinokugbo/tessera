//! HTML views for the 100% deterministic offline Admin DB Browser (`/_admin/browser`).
//!
//! Traditional **Database -> Table -> Rows** explorer with:
//! - Multi-database switcher & `+ Create Database` (isolated `.tsr` files per DB)
//! - Clickable column-header sorting (`asc` / `desc`, numeric-aware)
//! - Conditional multi-field filter bar (`=`, `!=`, `>`, `>=`, `<`, `<=`, `contains`, `starts_with`, `is_null`, `is_not_null` with `AND`/`OR`)
//! - Safe `ADD COLUMN` form (enabled only when Schema is Unlocked)
//! - Inline row CRUD, raw DataFusion SQL console, Import (`--dry-run`) & Export (`CSV`/`JSON`/`Parquet`/`SQL`)
//!
//! Uses ZERO Plane B calls and works completely when `state.inference` is `None` (Gate 5.4).

use crate::contracts::{
    AuditEvent, DatabaseSchema, Dblet, ImportReport, QueryResult, RlsPolicy, RowMap, TableSchema,
};
use crate::query::{CtasPreview, ExplainAnalyzeReport, TableBrowseQuery, TableFilterCond};
use crate::schema::SchemaTemplate;
use crate::server::admin_html::render_admin_nav;
use crate::server::db_manager::DbEntryInfo;
use crate::server::html::{escape_html, render_document_with_appearance};
use crate::settings::ThemeAppearance;
use crate::storage::IndexStats;

/// Shared multi-DB explorer context rendered at the top of DB Browser views.
pub struct BrowserNavContext<'a> {
    pub active_db: &'a str,
    pub databases: &'a [DbEntryInfo],
    pub user_tables: &'a [(String, usize)],
    pub active_table: Option<&'a str>,
    pub schema_locked: bool,
    pub templates: &'a [SchemaTemplate],
    pub appearance: &'a ThemeAppearance,
}

fn format_cell(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::Null => "NULL".to_string(),
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn format_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

fn enc(val: &str) -> String {
    urlencoding::encode(val).into_owned()
}

/// Renders the traditional **Database -> Table** switcher bar + `+ Create Database` form.
fn render_db_explorer_bar(ctx: &BrowserNavContext<'_>) -> String {
    let mut db_links = String::new();
    for db in ctx.databases {
        let name = escape_html(&db.name);
        let q_db = enc(&db.name);
        let size = format_bytes(db.size_bytes);
        let status = if db.name == ctx.active_db {
            "active"
        } else {
            "inactive"
        };
        let primary_tag = if db.is_primary { " (primary)" } else { "" };
        db_links.push_str(&format!(
            "<a href=\"/_admin/browser?db={q_db}\" class=\"tsr-badge\" data-status=\"{status}\">{name}.tsr{primary_tag} &middot; {size}</a>\n"
        ));
    }

    let mut tpl_options = String::from(
        "<option value=\"\">Blank database (0 tables)</option>\n\
         <option value=\"pack:acme-billing\">Starter Pack: acme-billing (vendors + invoices)</option>\n",
    );
    for tpl in ctx.templates {
        tpl_options.push_str(&format!(
            "<option value=\"template:{}\">Template: {} — {}</option>\n",
            escape_html(&tpl.id),
            escape_html(&tpl.category),
            escape_html(&tpl.title)
        ));
    }

    let q_active = enc(ctx.active_db);
    let table_count = ctx.user_tables.len();
    let mut table_pills = String::new();
    for (tname, count) in ctx.user_tables {
        let safe_t = escape_html(tname);
        let q_t = enc(tname);
        let status = if ctx.active_table == Some(tname.as_str()) {
            "active"
        } else {
            "inactive"
        };
        table_pills.push_str(&format!(
            "<a href=\"/_admin/browser/table/{q_t}?db={q_active}\" class=\"tsr-badge\" data-status=\"{status}\">{safe_t} ({count})</a>\n"
        ));
    }
    if table_pills.is_empty() {
        table_pills.push_str("<small>No user tables in this database yet.</small>");
    }

    let open_attr = if ctx.active_table.is_none() && table_count <= 12 {
        " open"
    } else {
        ""
    };
    let viewing_hint = match ctx.active_table {
        Some(t) => format!(" &middot; Viewing: <code>{}</code>", escape_html(t)),
        None => String::new(),
    };

    format!(
        "<article class=\"tsr-card\">\n\
<div class=\"tsr-actions\">\n\
<strong>Databases:</strong>\n\
{db_links}\
</div>\n\
<details{open_attr}>\n\
<summary><strong>Tables in <code>{}.tsr</code> ({table_count})</strong>{viewing_hint} <small>(click to switch)</small></summary>\n\
<div class=\"tsr-actions\">\n\
{table_pills}\
</div>\n\
</details>\n\
<details>\n\
<summary>+ Create New Database (.tsr)</summary>",
        escape_html(ctx.active_db)
    ) + &format!(
        "\n<form method=\"post\" action=\"/_admin/browser/databases\">\n\
<div class=\"tsr-grid\">\n\
<label>Database Name<input type=\"text\" name=\"name\" placeholder=\"e.g. clinic-ops, hr-payroll, store-pos\" required></label>\n\
<label>Initial Schema (Optional)<select name=\"template\">{tpl_options}</select></label>\n\
<label>Access Lock / Encryption Key (Optional)<input type=\"password\" name=\"db_key\" placeholder=\"Leave blank for unlocked .tsr\"></label>\n\
</div>\n\
<div class=\"tsr-actions\"><button type=\"submit\">Create Database</button></div>\n\
</form>\n\
</details>\n\
</article>\n"
    )
}

/// Renders `GET /_admin/browser` — list of databases, user tables + `_ai_*` system tables.
pub fn render_browser_home(
    nav: &BrowserNavContext<'_>,
    schema: &DatabaseSchema,
    system_tables: &[(String, usize)],
    flash: Option<&str>,
    error: Option<&str>,
) -> String {
    render_browser_home_with_ctas(nav, schema, system_tables, None, None, None, flash, error)
}

/// Renders `GET /_admin/browser` with optional dry-run CTAS preview / drafted merge query.
#[allow(clippy::too_many_arguments)]
pub fn render_browser_home_with_ctas(
    nav: &BrowserNavContext<'_>,
    schema: &DatabaseSchema,
    system_tables: &[(String, usize)],
    ctas_preview: Option<&CtasPreview>,
    ctas_target: Option<&str>,
    ctas_sql: Option<&str>,
    flash: Option<&str>,
    error: Option<&str>,
) -> String {
    let sidebar = render_admin_nav("browser");
    let explorer = render_db_explorer_bar(nav);
    let lock_status = if schema.locked { "active" } else { "pending" };
    let lock_label = if schema.locked { "Locked" } else { "Unlocked" };
    let q_db = enc(nav.active_db);
    let safe_db = escape_html(nav.active_db);

    let flash_html = flash
        .map(|m| format!("<div class=\"tsr-alert\">{}</div>\n", escape_html(m)))
        .unwrap_or_default();
    let error_html = error
        .map(|m| {
            format!(
                "<div class=\"tsr-alert tsr-alert-error\" role=\"alert\">{}</div>\n",
                escape_html(m)
            )
        })
        .unwrap_or_default();

    const ICON_BROWSE: &str = "<svg viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><rect x=\"3\" y=\"3\" width=\"18\" height=\"18\" rx=\"2\"/><path d=\"M3 9h18M9 21V9\"/></svg>";
    const ICON_EDIT_COLS: &str = "<svg viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><path d=\"M12 20h9\"/><path d=\"M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4Z\"/></svg>";
    const ICON_CSV: &str = "<svg viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><path d=\"M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z\"/><polyline points=\"14 2 14 8 20 8\"/><path d=\"M8 13h8M8 17h8\"/></svg>";
    const ICON_JSON: &str = "<svg viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><path d=\"M8 3H7a2 2 0 0 0-2 2v5a2 2 0 0 1-2 2 2 2 0 0 1 2 2v5c0 1.1.9 2 2 2h1\"/><path d=\"M16 3h1a2 2 0 0 1 2 2v5a2 2 0 0 0 2 2 2 2 0 0 0-2 2v5a2 2 0 0 1-2 2h-1\"/></svg>";
    const ICON_PARQUET: &str = "<svg viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><path d=\"M21 16V8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16z\"/><polyline points=\"3.27 6.96 12 12.01 20.73 6.96\"/><line x1=\"12\" y1=\"22.08\" x2=\"12\" y2=\"12\"/></svg>";
    const ICON_XLSX: &str = "<svg viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><rect x=\"3\" y=\"3\" width=\"18\" height=\"18\" rx=\"2\"/><path d=\"M3 9h18M3 15h18M9 3v18M15 3v18\"/></svg>";
    const ICON_DELETE: &str = "<svg viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><polyline points=\"3 6 5 6 21 6\"/><path d=\"M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2\"/><line x1=\"10\" y1=\"11\" x2=\"10\" y2=\"17\"/><line x1=\"14\" y1=\"11\" x2=\"14\" y2=\"17\"/></svg>";

    let mut user_rows = String::new();
    for (name, count) in nav.user_tables {
        let safe = escape_html(name);
        let q_t = enc(name);
        user_rows.push_str(&format!(
            "<tr>\n\
<td><a href=\"/_admin/browser/table/{q_t}?db={q_db}\"><strong>{safe}</strong></a></td>\n\
<td>{count}</td>\n\
<td class=\"tsr-actions\">\n\
<a href=\"/_admin/browser/table/{q_t}?db={q_db}\" data-tsr-btn=\"primary\" data-tsr-size=\"icon\" title=\"Browse Rows\" aria-label=\"Browse Rows\">{ICON_BROWSE}</a>\n\
<a href=\"/_admin/browser/table/{q_t}?db={q_db}#schema-columns\" data-tsr-btn data-tsr-size=\"icon\" title=\"Edit Columns\" aria-label=\"Edit Columns\">{ICON_EDIT_COLS}</a>\n\
<a href=\"/_admin/browser/export/{q_t}?db={q_db}&amp;format=xlsx\" data-tsr-btn data-tsr-size=\"icon\" title=\"Export Excel (.xlsx)\" aria-label=\"Export Excel\">{ICON_XLSX}</a>\n\
<a href=\"/_admin/browser/export/{q_t}?db={q_db}&amp;format=csv\" data-tsr-btn data-tsr-size=\"icon\" title=\"Export CSV\" aria-label=\"Export CSV\">{ICON_CSV}</a>\n\
<a href=\"/_admin/browser/export/{q_t}?db={q_db}&amp;format=json\" data-tsr-btn data-tsr-size=\"icon\" title=\"Export JSON\" aria-label=\"Export JSON\">{ICON_JSON}</a>\n\
<a href=\"/_admin/browser/export/{q_t}?db={q_db}&amp;format=parquet\" data-tsr-btn data-tsr-size=\"icon\" title=\"Export Parquet\" aria-label=\"Export Parquet\">{ICON_PARQUET}</a>\n\
<form class=\"tsr-inline\" method=\"post\" action=\"/_admin/browser/table/{q_t}/drop?db={q_db}\" data-tsr-confirm=\"Permanently DROP table '{safe}' and all {count} rows? This cannot be undone.\">\n\
<button type=\"submit\" data-tsr-btn=\"danger\" data-tsr-size=\"icon\" title=\"Delete Table\" aria-label=\"Delete Table\">{ICON_DELETE}</button>\n\
</form>\n\
</td>\n\
</tr>\n"
        ));
    }
    if user_rows.is_empty() {
        user_rows.push_str(
            "<tr><td colspan=\"3\">No user tables defined in this database yet.</td></tr>\n",
        );
    }

    let mut sys_rows = String::new();
    for (name, count) in system_tables {
        let safe = escape_html(name);
        let q_t = enc(name);
        sys_rows.push_str(&format!(
            "<tr><td><a href=\"/_admin/browser/table/{q_t}?db={q_db}\"><code>{safe}</code></a></td><td>{count}</td></tr>\n"
        ));
    }

    let mut import_table_options = String::new();
    for (name, _) in nav.user_tables {
        let safe = escape_html(name);
        import_table_options.push_str(&format!("<option value=\"{safe}\">{safe}</option>"));
    }
    let csv_import_block = if import_table_options.is_empty() {
        "<p><small>Create a table first (or import a <code>.sql</code> file with <code>CREATE TABLE</code> above) to import CSV/JSON rows.</small></p>".to_string()
    } else {
        format!(
            "<form method=\"post\" action=\"/_admin/browser/import?db={q_db}\">\n\
<div class=\"tsr-grid\">\n\
<label>Target Table<select name=\"table\">{import_table_options}</select></label>\n\
<label>Format<select name=\"format\" id=\"tsr-home-import-fmt\"><option value=\"csv\">CSV</option><option value=\"json\">JSON</option><option value=\"ndjson\">NDJSON</option></select></label>\n\
<label>Upload File (.csv / .json / .ndjson)<input type=\"file\" accept=\".csv,.json,.ndjson,.jsonl,.txt\" data-tsr-file-into=\"#tsr-home-import-data\" data-tsr-fmt-select=\"#tsr-home-import-fmt\"></label>\n\
</div>\n\
<label>Or Paste CSV / JSON / NDJSON<textarea id=\"tsr-home-import-data\" name=\"data\" rows=\"4\" placeholder=\"id,name,amount...\" required></textarea></label>\n\
<div class=\"tsr-actions\">\n\
<label><input type=\"checkbox\" name=\"dry_run\" value=\"true\"> Dry Run (validate without committing)</label>\n\
<button type=\"submit\">Import Table Data</button>\n\
</div>\n\
</form>\n"
        )
    };

    let ctas_preview_html = match ctas_preview {
        Some(prev) => {
            let safe_target = escape_html(&prev.target_table);
            let safe_ddl = escape_html(&prev.proposed_ddl);
            let safe_sql = escape_html(ctas_sql.unwrap_or(""));
            let mut cols_head = String::new();
            for (cname, dt) in &prev.inferred_columns {
                cols_head.push_str(&format!(
                    "<th>{} <small>({dt:?})</small></th>",
                    escape_html(cname)
                ));
            }
            let mut sample_body = String::new();
            for row in &prev.sample_rows {
                sample_body.push_str("<tr>");
                for (cname, _) in &prev.inferred_columns {
                    let cell = row
                        .get(cname)
                        .map(format_cell)
                        .unwrap_or_else(|| "(auto UUID)".to_string());
                    sample_body.push_str(&format!("<td>{}</td>", escape_html(&cell)));
                }
                sample_body.push_str("</tr>\n");
            }
            let conflict_warn = if prev.duplicate_pk_count > 0 || prev.null_key_count > 0 {
                format!(
                    "<div class=\"tsr-alert tsr-alert-error\">Conflicts found: {} duplicate PK(s), {} NULL key(s). Deduplicate before committing.</div>",
                    prev.duplicate_pk_count, prev.null_key_count
                )
            } else {
                format!(
                    "<form method=\"post\" action=\"/_admin/browser/ctas?db={q_db}\">\
<input type=\"hidden\" name=\"action\" value=\"commit\">\
<input type=\"hidden\" name=\"target_table\" value=\"{safe_target}\">\
<input type=\"hidden\" name=\"select_sql\" value=\"{safe_sql}\">\
<button type=\"submit\">Commit New Table '{safe_target}' ({} rows atomically)</button>\
</form>",
                    prev.row_count
                )
            };
            format!(
                "<div class=\"tsr-card\">\n\
<h3>Dry-Run Preview: <code>{safe_target}</code> ({} rows)</h3>\n\
<p><strong>Proposed DDL:</strong></p><pre>{safe_ddl}</pre>\n\
{conflict_warn}\n\
<table><thead><tr>{cols_head}</tr></thead><tbody>{sample_body}</tbody></table>\n\
</div>\n",
                prev.row_count
            )
        }
        None => String::new(),
    };
    let ctas_open = if ctas_preview.is_some() || ctas_sql.is_some() {
        " open"
    } else {
        ""
    };
    let ctas_target_val = escape_html(ctas_target.unwrap_or(""));
    let ctas_sql_val = escape_html(ctas_sql.unwrap_or(""));

    let body = format!(
        "<div id=\"tsr-shell\">\n\
{sidebar}\n\
<main id=\"tsr-stage\">\n\
<h1>Admin DB Browser &mdash; <code>{safe_db}.tsr</code></h1>\n\
{flash_html}{error_html}\
{explorer}\
<div class=\"tsr-grid\">\n\
<div class=\"tsr-kpi\"><span>Databases</span><strong>{}</strong></div>\n\
<div class=\"tsr-kpi\"><span>Schema Version</span><strong>v{}</strong></div>\n\
<div class=\"tsr-kpi\"><span>Schema Lock</span><span class=\"tsr-badge\" data-status=\"{lock_status}\">{lock_label}</span></div>\n\
<div class=\"tsr-kpi\"><span>User Tables</span><strong>{}</strong></div>\n\
</div>\n\
<article>\n\
<h2>User Tables</h2>\n\
<div class=\"tsr-actions\"><input id=\"tsr-user-tables-search\" type=\"search\" placeholder=\"Search tables by name (e.g. patient, invoice, acct)...\" aria-label=\"Search user tables\"></div>\n\
<table data-tsr-search-input=\"#tsr-user-tables-search\"><thead><tr><th>Table</th><th>Rows</th><th>Actions</th></tr></thead><tbody>\n\
{user_rows}\
</tbody></table>\n\
</article>\n\
<article id=\"import\">\n\
<h2>Import Data (SQL File, CSV, JSON, NDJSON &mdash; ACID / Dry-Run)</h2>\n\
<details open>\n\
<summary>Import from <code>.sql</code> File (<code>CREATE TABLE</code> &amp; <code>INSERT INTO</code> &mdash; PostgreSQL, Tessera &amp; MySQL backticks)</summary>\n\
<form method=\"post\" action=\"/_admin/browser/import-sql?db={q_db}\">\n\
<label>Upload <code>.sql</code> File<input type=\"file\" accept=\".sql,.txt\" data-tsr-file-into=\"#tsr-sql-import-data\"></label>\n\
<label>Or Paste SQL Statements<textarea id=\"tsr-sql-import-data\" name=\"sql\" rows=\"5\" placeholder=\"CREATE TABLE ...; INSERT INTO ... VALUES (...);\" required></textarea></label>\n\
<div class=\"tsr-actions\">\n\
<label><input type=\"checkbox\" name=\"dry_run\" value=\"true\"> Dry Run (validate without committing)</label>\n\
<button type=\"submit\">Import SQL</button>\n\
</div>\n\
</form>\n\
</details>\n\
<details>\n\
<summary>Import Table Rows (CSV / JSON / NDJSON)</summary>\n\
{csv_import_block}\
</details>\n\
<details>\n\
<summary>Import from Excel (<code>.xlsx</code> / <code>.xls</code> / <code>.ods</code>)</summary>\n\
<form method=\"post\" enctype=\"multipart/form-data\" action=\"/_admin/browser/import-xlsx?db={q_db}\">\n\
<div class=\"tsr-grid\">\n\
<label>Target Table<select name=\"table\">{import_table_options}</select></label>\n\
<label>Excel File (.xlsx)<input type=\"file\" name=\"file\" accept=\".xlsx,.xls,.ods\" required></label>\n\
</div>\n\
<div class=\"tsr-actions\">\n\
<label><input type=\"checkbox\" name=\"dry_run\" value=\"true\"> Dry Run (validate without committing)</label>\n\
<button type=\"submit\">Import Excel</button>\n\
</div>\n\
</form>\n\
</details>\n\
</article>\n\
<article id=\"ctas\">\n\
<h2>Merge Tables / Query to New Table (CTAS &mdash; Mandatory Dry-Run Preview)</h2>\n\
<details{ctas_open}>\n\
<summary>Create a new relational table from any <code>SELECT</code> or multi-table <code>UNION</code> / <code>JOIN</code></summary>\n\
<form method=\"post\" action=\"/_admin/browser/ctas/draft?db={q_db}\">\n\
<label>Optional: Draft Merge Query with AI (Plain English)\
<input type=\"text\" name=\"request\" placeholder=\"e.g. Merge leads_2025 and leads_2026 into all_leads deduplicated by email\" required></label>\n\
<div class=\"tsr-actions\"><button type=\"submit\" class=\"secondary\">Draft CTAS SQL with AI</button></div>\n\
</form>\n\
<form method=\"post\" action=\"/_admin/browser/ctas?db={q_db}\">\n\
<input type=\"hidden\" name=\"action\" value=\"preview\">\n\
<div class=\"tsr-grid\">\n\
<label>New Target Table Name<input type=\"text\" name=\"target_table\" value=\"{ctas_target_val}\" placeholder=\"e.g. all_leads\" required></label>\n\
</div>\n\
<label>Source SELECT / UNION / JOIN Query<textarea name=\"select_sql\" rows=\"4\" placeholder=\"SELECT email, score FROM leads_2025 UNION SELECT email, score FROM leads_2026\" required>{ctas_sql_val}</textarea></label>\n\
<div class=\"tsr-actions\"><button type=\"submit\">Preview Schema, Row Count &amp; Conflicts (Dry Run)</button></div>\n\
</form>\n\
{ctas_preview_html}\
</details>\n\
</article>\n\
<article>\n\
<h2>Full Database Export (Zero Lock-In)</h2>\n\
<div class=\"tsr-actions\">\n\
<a href=\"/_admin/browser/export-full?db={q_db}&amp;format=sql&amp;include_system=false\" data-tsr-btn>Export Portable SQL</a>\n\
<a href=\"/_admin/browser/export-full?db={q_db}&amp;format=sql&amp;include_system=true\" data-tsr-btn>Export SQL + System Tables</a>\n\
<a href=\"/_admin/browser/sql?db={q_db}\" data-tsr-btn=\"primary\">Open SQL Console for {safe_db}.tsr</a>\n\
</div>\n\
</article>\n\
<article>\n\
<h2>System Tables (_ai_*)</h2>\n\
<div data-tsr-table-wrap><table><thead><tr><th>System Table</th><th>Records</th></tr></thead><tbody>\n\
{sys_rows}\
</tbody></table></div>\n\
</article>\n\
</main>\n\
</div>",
        nav.databases.len(),
        schema.schema_version,
        nav.user_tables.len()
    );

    render_document_with_appearance(
        &format!("Tessera Browser — {safe_db}.tsr"),
        &body,
        nav.appearance,
    )
}

fn build_table_url(
    table_name: &str,
    active_db: &str,
    browse: &TableBrowseQuery,
    page: usize,
    sort_col_override: Option<(&str, bool)>,
) -> String {
    let mut params = vec![
        format!("db={}", enc(active_db)),
        format!("page={page}"),
        format!("page_size={}", browse.page_size),
    ];

    match sort_col_override {
        Some((col, desc)) => {
            params.push(format!("sort={}", enc(col)));
            params.push(format!("dir={}", if desc { "desc" } else { "asc" }));
        }
        None => {
            if let Some(ref sc) = browse.sort_col {
                if !sc.trim().is_empty() {
                    params.push(format!("sort={}", enc(sc)));
                    params.push(format!(
                        "dir={}",
                        if browse.sort_desc { "desc" } else { "asc" }
                    ));
                }
            }
        }
    }

    if let Some(f1) = browse.filters.first() {
        if !f1.column.trim().is_empty() {
            params.push(format!("f1_col={}", enc(&f1.column)));
            params.push(format!("f1_op={}", enc(&f1.op)));
            params.push(format!("f1_val={}", enc(&f1.value)));
        }
    }
    if let Some(f2) = browse.filters.get(1) {
        if !f2.column.trim().is_empty() {
            params.push(format!(
                "comb={}",
                if browse.match_any { "OR" } else { "AND" }
            ));
            params.push(format!("f2_col={}", enc(&f2.column)));
            params.push(format!("f2_op={}", enc(&f2.op)));
            params.push(format!("f2_val={}", enc(&f2.value)));
        }
    }

    format!(
        "/_admin/browser/table/{}?{}",
        enc(table_name),
        params.join("&amp;")
    )
}

fn render_filter_op_options(selected: &str) -> String {
    let ops = [
        ("=", "= (equals)"),
        ("!=", "!= (not equals)"),
        (">", "> (greater than)"),
        (">=", ">= (greater or equal)"),
        ("<", "< (less than)"),
        ("<=", "<= (less or equal)"),
        ("contains", "contains"),
        ("not_contains", "NOT (does not contain)"),
        ("starts_with", "starts with"),
        ("is_null", "IS NULL"),
        ("is_not_null", "IS NOT NULL"),
    ];
    let mut out = String::new();
    for (val, label) in ops {
        let sel = if selected.eq_ignore_ascii_case(val) {
            " selected"
        } else {
            ""
        };
        out.push_str(&format!(
            "<option value=\"{val}\"{sel}>{}</option>",
            escape_html(label)
        ));
    }
    out
}

fn render_col_options(columns: &[String], selected: &str) -> String {
    let mut out = String::from("<option value=\"\">(any field)</option>");
    for c in columns {
        let safe = escape_html(c);
        let sel = if selected.eq_ignore_ascii_case(c) {
            " selected"
        } else {
            ""
        };
        out.push_str(&format!("<option value=\"{safe}\"{sel}>{safe}</option>"));
    }
    out
}

/// Renders `GET /_admin/browser/table/{name}` — traditional sortable, filterable data grid
/// with active B-Tree indexes, inline row CRUD, safe `ADD COLUMN` (when unlocked), and import/export.
#[allow(clippy::too_many_arguments)]
pub fn render_browser_table(
    nav: &BrowserNavContext<'_>,
    table_name: &str,
    table_schema: Option<&TableSchema>,
    is_system: bool,
    rows: &[(String, RowMap)],
    browse: &TableBrowseQuery,
    total_rows: usize,
    indexes: &[IndexStats],
    flash: Option<&str>,
    error: Option<&str>,
    import_report: Option<&ImportReport>,
) -> String {
    let sidebar = render_admin_nav("browser");
    let explorer = render_db_explorer_bar(nav);
    let safe_table = escape_html(table_name);
    let safe_db = escape_html(nav.active_db);
    let q_db = enc(nav.active_db);
    let q_table = enc(table_name);

    let flash_html = flash
        .map(|m| format!("<div class=\"tsr-alert\">{}</div>\n", escape_html(m)))
        .unwrap_or_default();
    let error_html = error
        .map(|m| {
            format!(
                "<div class=\"tsr-alert tsr-alert-error\" role=\"alert\">{}</div>\n",
                escape_html(m)
            )
        })
        .unwrap_or_default();

    let import_html = match import_report {
        Some(rep) => {
            let mut err_list = String::new();
            for e in &rep.errors {
                err_list.push_str(&format!(
                    "<li>Row {}: [{}] {}</li>\n",
                    e.row_number,
                    escape_html(&e.error_code),
                    escape_html(&e.message)
                ));
            }
            let cls = if rep.errors.is_empty() {
                "tsr-alert"
            } else {
                "tsr-alert tsr-alert-error"
            };
            format!(
                "<div class=\"{cls}\">\n\
<strong>Import Report ({})</strong>: processed {}, committed {}, errors {}.\n\
{}\
</div>\n",
                if rep.dry_run { "Dry Run" } else { "Committed" },
                rep.rows_processed,
                rep.rows_committed,
                rep.errors.len(),
                if err_list.is_empty() {
                    String::new()
                } else {
                    format!("<ul>{err_list}</ul>")
                }
            )
        }
        None => String::new(),
    };

    // Determine column headers
    let columns: Vec<String> = if let Some(ts) = table_schema {
        ts.columns.iter().map(|c| c.name.clone()).collect()
    } else if let Some((_, first)) = rows.first() {
        first.keys().cloned().collect()
    } else {
        vec!["key".to_string(), "value".to_string()]
    };

    let sort_hidden = browse
        .sort_col
        .as_deref()
        .map(|sc| {
            format!(
                "<input type=\"hidden\" name=\"sort\" value=\"{}\">\n\
                 <input type=\"hidden\" name=\"dir\" value=\"{}\">\n",
                escape_html(sc),
                if browse.sort_desc { "desc" } else { "asc" }
            )
        })
        .unwrap_or_default();

    // Clickable sort headers + inline Supabase-style quick-filter popover preserving active DB & sort
    let mut header_cells = String::new();
    for col in &columns {
        let is_active_sort = browse
            .sort_col
            .as_deref()
            .map(|sc| sc.eq_ignore_ascii_case(col))
            .unwrap_or(false);
        let next_desc = is_active_sort && !browse.sort_desc;
        let indicator = if is_active_sort {
            if browse.sort_desc {
                " &#9660;"
            } else {
                " &#9650;"
            }
        } else {
            ""
        };
        let sort_href =
            build_table_url(table_name, nav.active_db, browse, 1, Some((col, next_desc)));
        let safe_col = escape_html(col);
        let has_col_filter = browse
            .filters
            .iter()
            .any(|f| f.column.eq_ignore_ascii_case(col));
        let filter_badge = if has_col_filter {
            " data-status=\"active\""
        } else {
            ""
        };
        header_cells.push_str(&format!(
            "<th>\
<div class=\"tsr-actions\">\
<a href=\"{sort_href}\">{safe_col}{indicator}</a>\
<details><summary title=\"Quick filter {safe_col}\"{filter_badge}>&#x25BE;</summary>\
<form method=\"get\" action=\"/_admin/browser/table/{q_table}\">\
<input type=\"hidden\" name=\"db\" value=\"{safe_db}\">\
<input type=\"hidden\" name=\"page_size\" value=\"{}\">\
{sort_hidden}\
<input type=\"hidden\" name=\"q_col\" value=\"{safe_col}\">\
<input type=\"text\" name=\"q_expr\" placeholder='= 90, &gt; 100, NOT &quot;john&quot;, EMPTY' aria-label=\"Quick filter {safe_col}\">\
<button type=\"submit\">Filter</button>\
</form>\
</details>\
</div>\
</th>",
            browse.page_size
        ));
    }
    if !is_system {
        header_cells.push_str("<th>Actions</th>");
    }

    // Conditional Multi-Field Filter Bar (100% deterministic Plane A, collapsible when unused)
    let default_cond = TableFilterCond::default();
    let f1 = browse.filters.first().unwrap_or(&default_cond);
    let f2 = browse.filters.get(1).unwrap_or(&default_cond);
    let f1_cols = render_col_options(&columns, &f1.column);
    let f1_ops = render_filter_op_options(if f1.op.is_empty() { "=" } else { &f1.op });
    let f2_cols = render_col_options(&columns, &f2.column);
    let f2_ops = render_filter_op_options(if f2.op.is_empty() { "=" } else { &f2.op });
    let and_sel = if !browse.match_any { " selected" } else { "" };
    let or_sel = if browse.match_any { " selected" } else { "" };
    let filter_open = if browse.filters.is_empty() {
        ""
    } else {
        " open"
    };
    let filter_count_badge = if browse.filters.is_empty() {
        String::new()
    } else {
        format!(
            " <span class=\"tsr-badge\" data-status=\"active\">{} active</span>",
            browse.filters.len()
        )
    };
    let mut filter_chips = String::new();
    if !browse.filters.is_empty() {
        filter_chips.push_str("<div class=\"tsr-actions\" data-tsr-subnav=\"1\">");
        for f in &browse.filters {
            filter_chips.push_str(&format!(
                "<span class=\"tsr-badge\" data-status=\"active\">{} {} {}</span>",
                escape_html(&f.column),
                escape_html(&f.op),
                escape_html(&f.value)
            ));
        }
        filter_chips.push_str(&format!(
            "<a href=\"/_admin/browser/table/{q_table}?db={q_db}\" data-tsr-btn>Clear filters</a></div>\n"
        ));
    }

    let filter_bar = format!(
        "<details{filter_open} data-tsr-filter-box=\"1\">\n\
<summary>Filters{filter_count_badge}</summary>\n\
<form method=\"get\" action=\"/_admin/browser/table/{q_table}\">\n\
<input type=\"hidden\" name=\"db\" value=\"{safe_db}\">\n\
<input type=\"hidden\" name=\"page_size\" value=\"{}\">\n\
{sort_hidden}\
<div class=\"tsr-grid\">\n\
<label>Filter Field 1<select name=\"f1_col\">{f1_cols}</select></label>\n\
<label>Condition 1<select name=\"f1_op\">{f1_ops}</select></label>\n\
<label>Value 1<input type=\"text\" name=\"f1_val\" value=\"{}\" placeholder=\"value...\"></label>\n\
</div>\n\
<div class=\"tsr-grid\">\n\
<label>Combine<select name=\"comb\"><option value=\"AND\"{and_sel}>AND (all match)</option><option value=\"OR\"{or_sel}>OR (either matches)</option></select></label>\n\
<label>Filter Field 2 (optional)<select name=\"f2_col\">{f2_cols}</select></label>\n\
<label>Condition 2<select name=\"f2_op\">{f2_ops}</select></label>\n\
<label>Value 2<input type=\"text\" name=\"f2_val\" value=\"{}\" placeholder=\"optional...\"></label>\n\
</div>\n\
<div class=\"tsr-actions\">\n\
<button type=\"submit\">Apply Filter</button>\n\
<a href=\"/_admin/browser/table/{q_table}?db={q_db}\" data-tsr-btn>Reset</a>\n\
</div>\n\
</form>\n\
</details>\n{filter_chips}",
        browse.page_size,
        escape_html(&f1.value),
        escape_html(&f2.value),
    );

    let mut body_rows = String::new();
    for (pk, row) in rows {
        body_rows.push_str("<tr>");
        for col in &columns {
            let val = row.get(col).map(format_cell).unwrap_or_default();
            body_rows.push_str(&format!("<td>{}</td>", escape_html(&val)));
        }
        if !is_system {
            let safe_pk = escape_html(pk);
            let mut edit_inputs = String::new();
            for col in &columns {
                let val = row.get(col).map(format_cell).unwrap_or_default();
                edit_inputs.push_str(&format!(
                    "<label>{}<input type=\"text\" name=\"{}\" value=\"{}\"></label>",
                    escape_html(col),
                    escape_html(col),
                    escape_html(&val)
                ));
            }
            const ROW_ICON_EDIT: &str = "<svg viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><path d=\"M12 20h9\"/><path d=\"M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4Z\"/></svg>";
            const ROW_ICON_DELETE: &str = "<svg viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><polyline points=\"3 6 5 6 21 6\"/><path d=\"M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2\"/><line x1=\"10\" y1=\"11\" x2=\"10\" y2=\"17\"/><line x1=\"14\" y1=\"11\" x2=\"14\" y2=\"17\"/></svg>";
            body_rows.push_str(&format!(
                "<td>\n\
<div class=\"tsr-actions\">\n\
<details><summary data-tsr-size=\"icon\" title=\"Edit Row\" aria-label=\"Edit Row\">{ROW_ICON_EDIT}</summary>\n\
<form method=\"post\" action=\"/_admin/browser/table/{q_table}/row?db={q_db}\">\n\
<input type=\"hidden\" name=\"op\" value=\"UPDATE\">\n\
<input type=\"hidden\" name=\"primary_key\" value=\"{safe_pk}\">\n\
{edit_inputs}\
<div class=\"tsr-actions\"><button type=\"submit\">Update Row</button><button type=\"button\" class=\"secondary\" data-tsr-close=\"details\">Cancel</button></div>\n\
</form>\n\
</details>\n\
<form class=\"tsr-inline\" method=\"post\" action=\"/_admin/browser/table/{q_table}/row?db={q_db}\" data-tsr-confirm=\"Permanently delete this row? This action cannot be undone.\">\n\
<input type=\"hidden\" name=\"op\" value=\"DELETE\">\n\
<input type=\"hidden\" name=\"primary_key\" value=\"{safe_pk}\">\n\
<button type=\"submit\" data-tsr-btn=\"danger\" data-tsr-size=\"icon\" title=\"Delete Row\" aria-label=\"Delete Row\">{ROW_ICON_DELETE}</button>\n\
</form>\n\
</div>\n\
</td>"
            ));
        }
        body_rows.push_str("</tr>\n");
    }
    if body_rows.is_empty() {
        let colspan = columns.len() + usize::from(!is_system);
        body_rows.push_str(&format!(
            "<tr><td colspan=\"{colspan}\">No matching rows found.</td></tr>\n"
        ));
    }

    let total_pages = total_rows.div_ceil(browse.page_size.max(1)).max(1);
    let prev_link = if browse.page > 1 {
        let href = build_table_url(table_name, nav.active_db, browse, browse.page - 1, None);
        format!("<a href=\"{href}\" data-tsr-btn>Previous</a>")
    } else {
        String::new()
    };
    let next_link = if browse.page < total_pages {
        let href = build_table_url(table_name, nav.active_db, browse, browse.page + 1, None);
        format!("<a href=\"{href}\" data-tsr-btn>Next</a>")
    } else {
        String::new()
    };

    // Safe Schema & Column Editing section (Add / Rename / Drop when Schema is Unlocked)
    let add_column_html = if !is_system {
        if nav.schema_locked {
            "<article id=\"schema-columns\"><p><span class=\"tsr-badge\" data-status=\"active\">Schema Locked</span> Unlock schema in <a href=\"/_admin\" data-tsr-btn data-tsr-size=\"sm\">Admin Manager</a> to edit columns.</p></article>\n".to_string()
        } else {
            let mut col_manage_rows = String::new();
            for col in &columns {
                let safe_c = escape_html(col);
                col_manage_rows.push_str(&format!(
                    "<tr>\n\
<td><code>{safe_c}</code></td>\n\
<td>\n\
<form class=\"tsr-inline\" method=\"post\" action=\"/_admin/browser/table/{q_table}/column/alter?db={q_db}\">\n\
<input type=\"hidden\" name=\"op\" value=\"RENAME\">\n\
<input type=\"hidden\" name=\"column\" value=\"{safe_c}\">\n\
<input type=\"text\" name=\"new_name\" placeholder=\"New column name\" required>\n\
<button type=\"submit\" data-tsr-size=\"sm\">Rename</button>\n\
</form>\n\
</td>\n\
<td>\n\
<form class=\"tsr-inline\" method=\"post\" action=\"/_admin/browser/table/{q_table}/column/alter?db={q_db}\" data-tsr-confirm=\"Drop column '{safe_c}' from '{safe_table}'?\">\n\
<input type=\"hidden\" name=\"op\" value=\"DROP\">\n\
<input type=\"hidden\" name=\"column\" value=\"{safe_c}\">\n\
<button type=\"submit\" data-tsr-btn=\"danger\" data-tsr-size=\"sm\">Drop</button>\n\
</form>\n\
</td>\n\
</tr>\n"
                ));
            }
            format!(
                "<article id=\"schema-columns\">\n\
<details>\n\
<summary>Edit Columns &amp; Schema for <code>{safe_table}</code> ({} columns &mdash; Schema Unlocked)</summary>\n\
<table><thead><tr><th>Column</th><th>Rename Column</th><th>Drop Column</th></tr></thead><tbody>\n\
{col_manage_rows}\
</tbody></table>\n\
<hr>\n\
<h4>+ Add New Column</h4>\n\
<form method=\"post\" action=\"/_admin/browser/table/{q_table}/column?db={q_db}\">\n\
<div class=\"tsr-grid\">\n\
<label>Column Name<input type=\"text\" name=\"col_name\" placeholder=\"e.g. reference_code\" required></label>\n\
<label>Data Type<select name=\"data_type\">\n\
<option value=\"TEXT\">TEXT</option>\n\
<option value=\"INTEGER\">INTEGER</option>\n\
<option value=\"REAL\">REAL</option>\n\
<option value=\"BOOLEAN\">BOOLEAN</option>\n\
<option value=\"TIMESTAMP\">TIMESTAMP</option>\n\
<option value=\"JSON\">JSON</option>\n\
</select></label>\n\
<label>Default Value (optional)<input type=\"text\" name=\"default_expr\" placeholder=\"optional\"></label>\n\
</div>\n\
<div class=\"tsr-actions\">\n\
<label><input type=\"checkbox\" name=\"nullable\" value=\"true\" checked> Nullable (recommended for existing rows)</label>\n\
<button type=\"submit\">Add Column</button>\n\
</div>\n\
</form>\n\
</details>\n\
</article>\n",
                columns.len()
            )
        }
    } else {
        String::new()
    };

    let crud_and_import = if !is_system {
        let mut insert_inputs = String::new();
        for col in &columns {
            insert_inputs.push_str(&format!(
                "<label>{}<input type=\"text\" name=\"{}\"></label>\n",
                escape_html(col),
                escape_html(col)
            ));
        }
        format!(
            "{add_column_html}\
<article>\n\
<details data-tsr-details-form=\"1\">\n\
<summary>+ Insert Row into {safe_table}</summary>\n\
<form method=\"post\" action=\"/_admin/browser/table/{q_table}/row?db={q_db}\">\n\
<input type=\"hidden\" name=\"op\" value=\"INSERT\">\n\
<div class=\"tsr-grid\">{insert_inputs}</div>\n\
<div class=\"tsr-actions\"><button type=\"submit\">Insert Row</button></div>\n\
</form>\n\
</details>\n\
</article>\n\
<article>\n\
<details data-tsr-details-form=\"1\">\n\
<summary>Import into {safe_table} (ACID / Dry-Run)</summary>\n\
<form method=\"post\" action=\"/_admin/browser/import/{q_table}?db={q_db}\">\n\
<div class=\"tsr-grid\">\n\
<label>Format<select name=\"format\" id=\"tsr-tbl-fmt\"><option value=\"csv\">CSV</option><option value=\"json\">JSON</option><option value=\"ndjson\">NDJSON</option></select></label>\n\
<label>Upload File (.csv / .json / .ndjson)<input type=\"file\" accept=\".csv,.json,.ndjson,.jsonl,.txt\" data-tsr-file-into=\"#tsr-tbl-import-area\" data-tsr-fmt-select=\"#tsr-tbl-fmt\"></label>\n\
</div>\n\
<label>Data<textarea id=\"tsr-tbl-import-area\" name=\"data\" rows=\"5\" required></textarea></label>\n\
<div class=\"tsr-actions\">\n\
<label><input type=\"checkbox\" name=\"dry_run\" value=\"true\"> Dry Run (validate without committing)</label>\n\
<button type=\"submit\">Run Import</button>\n\
</div>\n\
</form>\n\
<details>\n\
<summary>Import Excel (.xlsx) into {safe_table}</summary>\n\
<form method=\"post\" enctype=\"multipart/form-data\" action=\"/_admin/browser/import-xlsx?db={q_db}\">\n\
<input type=\"hidden\" name=\"table\" value=\"{safe_table}\">\n\
<input type=\"hidden\" name=\"from_table\" value=\"1\">\n\
<label>Excel File (.xlsx / .xls / .ods)<input type=\"file\" name=\"file\" accept=\".xlsx,.xls,.ods\" required></label>\n\
<div class=\"tsr-actions\">\n\
<label><input type=\"checkbox\" name=\"dry_run\" value=\"true\"> Dry Run (validate without committing)</label>\n\
<button type=\"submit\">Import Excel</button>\n\
</div>\n\
</form>\n\
</details>\n\
</article>\n\
<article>\n\
<h3>Prompt-Driven Table Analysis Report (Markdown / PDF)</h3>\n\
<form method=\"post\" action=\"/_admin/browser/table/{q_table}/report?db={q_db}\">\n\
<label>Analysis Prompt<input type=\"text\" name=\"prompt\" placeholder=\"e.g. Analyze trends, anomalies, top categories, and recommendations for {safe_table}...\" required></label>\n\
<div class=\"tsr-actions\">\n\
<button type=\"submit\" name=\"format\" value=\"md\">Generate Markdown Report (.md)</button>\n\
<button type=\"submit\" name=\"format\" value=\"pdf\" class=\"secondary\">Generate PDF Report (.pdf)</button>\n\
</div>\n\
</form>\n\
</article>"
        )
    } else {
        String::new()
    };

    let export_links = if !is_system {
        format!(
            "<div class=\"tsr-actions\">\n\
<a href=\"/_admin/browser/export/{q_table}?db={q_db}&amp;format=xlsx\" data-tsr-btn=\"primary\">Export Excel (.xlsx)</a>\n\
<a href=\"/_admin/browser/export/{q_table}?db={q_db}&amp;format=csv\" data-tsr-btn>Export CSV</a>\n\
<a href=\"/_admin/browser/export/{q_table}?db={q_db}&amp;format=json\" data-tsr-btn>Export JSON</a>\n\
<a href=\"/_admin/browser/export/{q_table}?db={q_db}&amp;format=parquet\" data-tsr-btn>Export Parquet</a>\n\
</div>"
        )
    } else {
        String::new()
    };

    let mut page_size_links = String::new();
    for sz in [25usize, 50, 100, 250] {
        let mut sz_query = browse.clone();
        sz_query.page_size = sz;
        let href = build_table_url(table_name, nav.active_db, &sz_query, 1, None);
        if browse.page_size == sz {
            page_size_links.push_str(&format!(
                "<span class=\"tsr-badge\" data-status=\"active\">{sz}</span> "
            ));
        } else {
            page_size_links.push_str(&format!("<a href=\"{href}\">{sz}</a> "));
        }
    }

    let indexes_html = if !is_system {
        if indexes.is_empty() {
            "<article><details><summary>Active B-Tree Indexes (0)</summary><p><small>No secondary B-Tree indexes on this table yet. Create one in Admin Manager DDL via <code>CREATE INDEX idx_name ON table(col);</code>.</small></p></details></article>\n".to_string()
        } else {
            let mut idx_rows = String::new();
            for idx in indexes {
                let kind_badge = if idx.unique {
                    "<span class=\"tsr-badge\" data-status=\"active\">UNIQUE</span>"
                } else {
                    "<span class=\"tsr-badge\">B-TREE</span>"
                };
                let origin_badge = if idx.auto {
                    "<span class=\"tsr-badge\" data-status=\"inactive\">AUTO</span>"
                } else {
                    "<span class=\"tsr-badge\" data-status=\"paid\">USER</span>"
                };
                idx_rows.push_str(&format!(
                    "<tr><td><code>{}</code></td><td><code>{}</code></td><td>{kind_badge} {origin_badge}</td><td>{}</td></tr>\n",
                    escape_html(&idx.name),
                    escape_html(&idx.columns.join(", ")),
                    idx.entry_count
                ));
            }
            format!(
                "<article>\n\
<details open>\n\
<summary>Active B-Tree Indexes ({})</summary>\n\
<table><thead><tr><th>Index Name</th><th>Columns</th><th>Type</th><th>Entries</th></tr></thead><tbody>\n\
{idx_rows}\
</tbody></table>\n\
</details>\n\
</article>\n",
                indexes.len()
            )
        }
    } else {
        String::new()
    };

    let body = format!(
        "<div id=\"tsr-shell\">\n\
{sidebar}\n\
<main id=\"tsr-stage\">\n\
<h1><code>{safe_db}.tsr</code> &rsaquo; {safe_table}</h1>\n\
{explorer}\
<div class=\"tsr-actions\" data-tsr-split=\"1\">\n\
<p data-tsr-flush=\"1\">Matching rows: <strong>{total_rows}</strong> (Page {} of {total_pages}) &mdash; click any column header to sort or &#x25BE; to quick-filter</p>\n\
{export_links}\
</div>\n\
{flash_html}{error_html}{import_html}\
{indexes_html}\
{filter_bar}\
<div data-tsr-table-wrap=\"scroll\"><table data-tsr-server-table=\"true\"><thead><tr>{header_cells}</tr></thead><tbody>\n\
{body_rows}\
</tbody></table></div>\n\
<div class=\"tsr-actions\">{prev_link} <span>Page {} / {total_pages}</span> {next_link} <span>&middot; Per page: {page_size_links}</span></div>\n\
{crud_and_import}\
</main>\n\
</div>",
        browse.page,
        browse.page
    );

    render_document_with_appearance(
        &format!("Tessera Browser — {safe_db}.{table_name}"),
        &body,
        nav.appearance,
    )
}

/// Renders `GET/POST /_admin/browser/sql` — deterministic DataFusion SQL console with EXPLAIN ANALYZE toggle.
#[allow(clippy::too_many_arguments)]
pub fn render_browser_sql(
    active_db: &str,
    sql: &str,
    result: Option<&QueryResult>,
    explain: Option<&ExplainAnalyzeReport>,
    explain_checked: bool,
    error: Option<&str>,
    appearance: &ThemeAppearance,
    nav: Option<&BrowserNavContext<'_>>,
    schema: Option<&DatabaseSchema>,
) -> String {
    let sidebar = render_admin_nav("sql");
    let safe_db = escape_html(active_db);
    let q_db = enc(active_db);
    let checked_attr = if explain_checked { " checked" } else { "" };
    let explorer = nav.map(render_db_explorer_bar).unwrap_or_default();
    let schema_ref = schema
        .map(|sc| {
            let mut items = String::new();
            for t in &sc.tables {
                let cols: Vec<String> = t
                    .columns
                    .iter()
                    .map(|c| format!("{} {:?}", escape_html(&c.name), c.data_type))
                    .collect();
                items.push_str(&format!(
                    "<li><strong><code>{}</code></strong>: {}</li>\n",
                    escape_html(&t.name),
                    cols.join(", ")
                ));
            }
            if items.is_empty() {
                items.push_str("<li>No user tables defined yet.</li>\n");
            }
            format!(
                "<details data-tsr-filter-box=\"1\"><summary>Schema Reference ({} tables)</summary><ul>{items}</ul></details>\n",
                sc.tables.len()
            )
        })
        .unwrap_or_default();
    let err_html = error
        .map(|m| {
            format!(
                "<div class=\"tsr-alert tsr-alert-error\" role=\"alert\">{}</div>\n",
                escape_html(m)
            )
        })
        .unwrap_or_default();

    let explain_html = match explain {
        Some(rep) => {
            let mut notes_html = String::new();
            for note in &rep.index_usage_notes {
                notes_html.push_str(&format!("<li>{}</li>\n", escape_html(note)));
            }
            if notes_html.is_empty() {
                notes_html.push_str("<li>No table scan index notes recorded.</li>\n");
            }
            let rls_badge = if rep.rls_applied {
                "<span class=\"tsr-badge\" data-status=\"active\">RLS Active</span>"
            } else {
                "<span class=\"tsr-badge\" data-status=\"inactive\">Admin Context</span>"
            };
            format!(
                "<article class=\"tsr-card\">\n\
<h2>EXPLAIN ANALYZE Plan</h2>\n\
<div class=\"tsr-grid\">\n\
<div class=\"tsr-kpi\"><span>Rows Returned</span><strong>{}</strong></div>\n\
<div class=\"tsr-kpi\"><span>Execution Time</span><strong>{} &micro;s</strong></div>\n\
<div class=\"tsr-kpi\"><span>Security Context</span>{rls_badge}</div>\n\
</div>\n\
<h3>Index Usage Notes</h3>\n\
<ul>{notes_html}</ul>\n\
<h3>Optimized Logical Plan</h3>\n\
<pre>{}</pre>\n\
<h3>Physical Execution Plan</h3>\n\
<pre>{}</pre>\n\
</article>\n",
                rep.row_count,
                rep.execution_time_us,
                escape_html(&rep.logical_plan),
                escape_html(&rep.physical_plan),
            )
        }
        None => String::new(),
    };

    let result_html = match result {
        Some(res) => {
            let mut thead = String::new();
            for c in &res.columns {
                thead.push_str(&format!("<th>{}</th>", escape_html(c)));
            }
            let mut tbody = String::new();
            for row in &res.rows {
                tbody.push_str("<tr>");
                for c in &res.columns {
                    let v = row.get(c).map(format_cell).unwrap_or_default();
                    tbody.push_str(&format!("<td>{}</td>", escape_html(&v)));
                }
                tbody.push_str("</tr>\n");
            }
            if tbody.is_empty() {
                let colspan = res.columns.len().max(1);
                tbody.push_str(&format!(
                    "<tr><td colspan=\"{colspan}\">Query returned 0 rows.</td></tr>\n"
                ));
            }
            format!(
                "<article>\n\
<h2>Query Result ({} rows)</h2>\n\
<div data-tsr-table-wrap=\"scroll\"><table><thead><tr>{thead}</tr></thead><tbody>{tbody}</tbody></table></div>\n\
</article>",
                res.total_rows
            )
        }
        None => String::new(),
    };

    let body = format!(
        "<div id=\"tsr-shell\">\n\
{sidebar}\n\
<main id=\"tsr-stage\">\n\
<h1>Admin SQL Console &mdash; <code>{safe_db}.tsr</code> (Plane A / DataFusion)</h1>\n\
{explorer}\
{schema_ref}\
{err_html}\
<article>\n\
<form method=\"post\" action=\"/_admin/browser/sql?db={q_db}\">\n\
<label>SQL Query (Ctrl+Enter to execute)<textarea name=\"sql\" rows=\"5\" data-tsr-ctrl-enter=\"1\" required>{}</textarea></label>\n\
<div class=\"tsr-actions\">\n\
<label><input type=\"checkbox\" name=\"explain\" value=\"true\"{checked_attr}> Explain Plan (EXPLAIN ANALYZE)</label>\n\
<button type=\"submit\">Execute SQL</button>\n\
</div>\n\
</form>\n\
</article>\n\
{explain_html}\
{result_html}\
</main>\n\
</div>",
        escape_html(sql)
    );

    render_document_with_appearance("Tessera Browser — SQL Console", &body, appearance)
}

/// Renders `GET /_admin/browser/dblets` — inspect and pin/unpin cached `_ai_dblets`.
pub fn render_browser_dblets(
    dblets: &[Dblet],
    flash: Option<&str>,
    appearance: &ThemeAppearance,
) -> String {
    let sidebar = render_admin_nav("dblets");
    let flash_html = flash
        .map(|m| format!("<div class=\"tsr-alert\">{}</div>\n", escape_html(m)))
        .unwrap_or_default();

    let mut rows = String::new();
    for d in dblets {
        let id = escape_html(&d.id);
        let slug = escape_html(&d.slug);
        let next_pin = !d.is_pinned;
        let pin_label = if d.is_pinned { "Unpin" } else { "Pin" };
        let status = if d.is_pinned { "active" } else { "inactive" };
        rows.push_str(&format!(
            "<tr>\n\
<td><a href=\"/view/{slug}\">{slug}</a></td>\n\
<td>{}</td>\n\
<td>{}</td>\n\
<td>{}</td>\n\
<td>v{}</td>\n\
<td><span class=\"tsr-badge\" data-status=\"{status}\">{}</span></td>\n\
<td>\n\
<div class=\"tsr-actions\">\n\
<a href=\"/view/{slug}\" data-tsr-btn>Open</a>\n\
<form method=\"post\" action=\"/_admin/browser/dblets/{id}/pin\">\n\
<input type=\"hidden\" name=\"pinned\" value=\"{next_pin}\">\n\
<button type=\"submit\" class=\"secondary\">{pin_label}</button>\n\
</form>\n\
</div>\n\
</td>\n\
</tr>\n",
            escape_html(&d.role_id),
            escape_html(&d.prompt_text),
            d.hit_count,
            d.schema_version,
            if d.is_pinned { "Pinned" } else { "Unpinned" }
        ));
    }
    if rows.is_empty() {
        rows.push_str("<tr><td colspan=\"7\">No compiled DBlets stored yet.</td></tr>\n");
    }

    let body = format!(
        "<div id=\"tsr-shell\">\n\
{sidebar}\n\
<main id=\"tsr-stage\">\n\
<h1>Compiled UI DBlets (_ai_dblets)</h1>\n\
{flash_html}\
<div data-tsr-table-wrap=\"scroll\"><table><thead><tr><th>Slug</th><th>Role</th><th>Prompt</th><th>Hits</th><th>Schema</th><th>Pinned</th><th>Action</th></tr></thead><tbody>\n\
{rows}\
</tbody></table></div>\n\
</main>\n\
</div>"
    );

    render_document_with_appearance("Tessera Browser — DBlets", &body, appearance)
}

/// Renders `GET /_admin/browser/policies` — inspect `_ai_policies`.
pub fn render_browser_policies(policies: &[RlsPolicy], appearance: &ThemeAppearance) -> String {
    let sidebar = render_admin_nav("policies");
    let mut rows = String::new();
    for p in policies {
        rows.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{:?}</td><td><code>{}</code></td><td><code>{}</code></td><td>{}</td></tr>\n",
            escape_html(&p.id),
            escape_html(&p.table_name),
            escape_html(&p.role_id),
            p.operation,
            escape_html(&p.using_expr),
            escape_html(p.check_expr.as_deref().unwrap_or("-")),
            escape_html(p.description.as_deref().unwrap_or(""))
        ));
    }
    if rows.is_empty() {
        rows.push_str("<tr><td colspan=\"7\">No RLS policies configured.</td></tr>\n");
    }

    let body = format!(
        "<div id=\"tsr-shell\">\n\
{sidebar}\n\
<main id=\"tsr-stage\">\n\
<h1>Row-Level Security Policies (_ai_policies)</h1>\n\
<div data-tsr-table-wrap=\"scroll\"><table><thead><tr><th>ID</th><th>Table</th><th>Role</th><th>Op</th><th>USING</th><th>WITH CHECK</th><th>Description</th></tr></thead><tbody>\n\
{rows}\
</tbody></table></div>\n\
</main>\n\
</div>"
    );

    render_document_with_appearance("Tessera Browser — RLS Policies", &body, appearance)
}

/// Renders `GET /_admin/browser/audit` — inspect `_ai_audit` with optional Trace ID search.
pub fn render_browser_audit(
    events: &[AuditEvent],
    trace_filter: Option<&str>,
    appearance: &ThemeAppearance,
) -> String {
    let sidebar = render_admin_nav("audit");
    let safe_filter = escape_html(trace_filter.unwrap_or(""));

    let mut rows = String::new();
    for ev in events {
        let payload_str = serde_json::to_string(&ev.payload).unwrap_or_else(|_| "{}".to_string());
        let tid = escape_html(&ev.trace_id);
        rows.push_str(&format!(
            "<tr>\n\
<td><div class=\"tsr-actions\"><code>{tid}</code><button type=\"button\" class=\"secondary\" data-tsr-copy=\"{tid}\" data-tsr-mini>Copy ID</button></div></td>\n\
<td><span class=\"tsr-badge\">{:?}</span></td>\n\
<td>{}</td>\n\
<td>{}</td>\n\
<td><pre>{}</pre></td>\n\
</tr>\n",
            ev.action_type,
            escape_html(ev.user_id.as_deref().unwrap_or("-")),
            escape_html(&ev.created_at.to_rfc3339()),
            escape_html(&payload_str)
        ));
    }
    if rows.is_empty() {
        rows.push_str("<tr><td colspan=\"5\">No matching audit records found.</td></tr>\n");
    }

    let body = format!(
        "<div id=\"tsr-shell\">\n\
{sidebar}\n\
<main id=\"tsr-stage\">\n\
<h1>Audit Log &amp; Trace ID Inspector (_ai_audit)</h1>\n\
<form method=\"get\" action=\"/_admin/browser/audit\">\n\
<div class=\"tsr-actions\">\n\
<input type=\"search\" name=\"trace_id\" value=\"{safe_filter}\" placeholder=\"Filter by Trace ID (e.g. TSR-84F2A1)\">\n\
<button type=\"submit\">Filter</button>\n\
<a href=\"/_admin/browser/audit\" data-tsr-btn>Clear</a>\n\
</div>\n\
</form>\n\
<div data-tsr-table-wrap=\"scroll\"><table><thead><tr><th>Trace ID</th><th>Action</th><th>User</th><th>Timestamp</th><th>Payload</th></tr></thead><tbody>\n\
{rows}\
</tbody></table></div>\n\
</main>\n\
</div>"
    );

    render_document_with_appearance("Tessera Browser — Audit Log", &body, appearance)
}
