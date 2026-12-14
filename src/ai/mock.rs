//! Deterministic offline `MockInferenceProvider` and `SpyInferenceProvider`.
//!
//! Enables offline demos, unit tests, Gate 3.3 DDL-only payload verification, and
//! Gate 4.1/4.2 zero-LLM-call fast-path proofs without requiring Ollama or network access.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;

use crate::contracts::{
    normalize_slug, CompiledDbletDraft, InferenceProvider, SanitizedErrorResponse, SuggestedFix,
    TesseraError, TesseraResult,
};

/// Recorded invocation of `InferenceProvider::compile_dblet` for Gate 3.3 verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompileCallRecord {
    pub filtered_ddl: String,
    pub prompt: String,
    pub previous_error: Option<String>,
}

/// Deterministic offline `InferenceProvider` for tests and local zero-Ollama demos.
///
/// Inspects ONLY the RBAC-filtered DDL and prompt to produce valid read-only SQL and
/// Tessera Theme Contract v1 HTML/HTMX templates.
pub struct MockInferenceProvider {
    panic_on_call: bool,
    scripted_drafts: Mutex<VecDeque<TesseraResult<CompiledDbletDraft>>>,
    compile_calls: Mutex<Vec<CompileCallRecord>>,
    total_calls: AtomicUsize,
    explain_calls: AtomicUsize,
}

impl Default for MockInferenceProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl MockInferenceProvider {
    /// Creates a standard offline mock inference provider.
    pub fn new() -> Self {
        Self {
            panic_on_call: false,
            scripted_drafts: Mutex::new(VecDeque::new()),
            compile_calls: Mutex::new(Vec::new()),
            total_calls: AtomicUsize::new(0),
            explain_calls: AtomicUsize::new(0),
        }
    }

    /// Creates a provider that panics immediately if ANY inference method is invoked.
    /// Useful for proving Gate 4.1/4.2 zero LLM calls on fast paths.
    pub fn panic_on_call() -> Self {
        Self {
            panic_on_call: true,
            ..Self::new()
        }
    }

    /// Creates a provider that replays scripted `compile_dblet` outputs in FIFO order
    /// before falling back to deterministic DDL-based generation.
    pub fn with_scripted_results(results: Vec<TesseraResult<CompiledDbletDraft>>) -> Self {
        Self {
            scripted_drafts: Mutex::new(results.into()),
            ..Self::new()
        }
    }

    /// Creates a provider that replays scripted `CompiledDbletDraft` values in FIFO order.
    pub fn with_scripted_drafts(drafts: Vec<CompiledDbletDraft>) -> Self {
        Self::with_scripted_results(drafts.into_iter().map(Ok).collect())
    }

    /// Returns total number of calls made across all `InferenceProvider` methods.
    pub fn call_count(&self) -> usize {
        self.total_calls.load(Ordering::SeqCst)
    }

    /// Returns total number of `explain_error` calls made.
    pub fn explain_call_count(&self) -> usize {
        self.explain_calls.load(Ordering::SeqCst)
    }

    /// Returns every `(filtered_ddl, prompt, previous_error)` recorded by `compile_dblet`.
    pub fn compile_calls(&self) -> Vec<CompileCallRecord> {
        self.compile_calls
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }
}

#[async_trait]
impl InferenceProvider for MockInferenceProvider {
    async fn compile_dblet(
        &self,
        filtered_ddl: &str,
        prompt: &str,
        previous_error: Option<&str>,
    ) -> TesseraResult<CompiledDbletDraft> {
        if self.panic_on_call {
            panic!(
                "MockInferenceProvider::panic_on_call triggered on compile_dblet(prompt={prompt:?})"
            );
        }

        self.total_calls.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut calls) = self.compile_calls.lock() {
            calls.push(CompileCallRecord {
                filtered_ddl: filtered_ddl.to_string(),
                prompt: prompt.to_string(),
                previous_error: previous_error.map(std::string::ToString::to_string),
            });
        }

        if let Ok(mut scripted) = self.scripted_drafts.lock() {
            if let Some(next) = scripted.pop_front() {
                return next;
            }
        }

        let tables = parse_ddl_tables(filtered_ddl);
        if tables.is_empty() {
            return Err(TesseraError::Forbidden(
                "No accessible tables present in filtered schema DDL".into(),
            ));
        }

        let prompt_lower = prompt.to_ascii_lowercase();
        if prompt_lower.contains("invoice") {
            if let Some(inv_table) = tables
                .iter()
                .find(|t| t.name.eq_ignore_ascii_case("invoices"))
            {
                return Ok(build_invoice_demo_draft(&tables, inv_table, prompt));
            }
        }

        let chosen = pick_target_table(&tables, &prompt_lower);
        Ok(build_generic_table_draft(chosen, prompt))
    }

    async fn explain_error(
        &self,
        error_code: &str,
        sanitized_context: &str,
        _filtered_ddl: &str,
    ) -> TesseraResult<SanitizedErrorResponse> {
        if self.panic_on_call {
            panic!("MockInferenceProvider::panic_on_call triggered on explain_error({error_code})");
        }
        self.total_calls.fetch_add(1, Ordering::SeqCst);
        self.explain_calls.fetch_add(1, Ordering::SeqCst);

        let (title, explanation, suggested_fix) = match error_code {
            "ERR_CHECK_VIOLATION" => (
                "Invalid Value".to_string(),
                "The submitted value does not meet this table's validation rule (for example, amounts must be greater than zero).".to_string(),
                Some(SuggestedFix {
                    label: "Enter a valid positive amount".into(),
                    action_url: None,
                    method: None,
                    fields: None,
                }),
            ),
            "ERR_FK_VIOLATION" => (
                "Linked Record Constraint".to_string(),
                "This operation conflicts with a linked record relationship. Update or resolve dependent records first.".to_string(),
                Some(SuggestedFix {
                    label: "Review linked records".into(),
                    action_url: None,
                    method: None,
                    fields: None,
                }),
            ),
            _ => (
                "Request Could Not Be Completed".to_string(),
                if sanitized_context.trim().is_empty() {
                    "Please check your input and try again.".to_string()
                } else {
                    sanitized_context.to_string()
                },
                None,
            ),
        };

        Ok(SanitizedErrorResponse {
            trace_id: String::new(),
            error_code: error_code.to_string(),
            title,
            explanation,
            suggested_fix,
            diagnostic: None,
        })
    }

    async fn health_check(&self) -> TesseraResult<String> {
        if self.panic_on_call {
            panic!("MockInferenceProvider::panic_on_call triggered on health_check");
        }
        self.total_calls.fetch_add(1, Ordering::SeqCst);
        Ok("ok (mock:offline)".to_string())
    }
}

/// Spy wrapper around any `InferenceProvider` (or standalone panic-on-call trap)
/// that records all prompts and `filtered_ddl` payloads for automated security/latency assertions.
pub struct SpyInferenceProvider {
    inner: Option<Arc<dyn InferenceProvider>>,
    panic_on_call: bool,
    compile_calls: Mutex<Vec<CompileCallRecord>>,
    total_calls: AtomicUsize,
    explain_calls: AtomicUsize,
}

impl SpyInferenceProvider {
    /// Wraps an existing `InferenceProvider` and records every call passing through it.
    pub fn new(inner: Arc<dyn InferenceProvider>) -> Self {
        Self {
            inner: Some(inner),
            panic_on_call: false,
            compile_calls: Mutex::new(Vec::new()),
            total_calls: AtomicUsize::new(0),
            explain_calls: AtomicUsize::new(0),
        }
    }

    /// Creates a spy backed by the deterministic offline `MockInferenceProvider`.
    pub fn with_mock() -> Self {
        Self::new(Arc::new(MockInferenceProvider::new()))
    }

    /// Creates a spy that panics immediately on any inference call (Gate 4.1/4.2 proof).
    pub fn panic_on_call() -> Self {
        Self {
            inner: None,
            panic_on_call: true,
            compile_calls: Mutex::new(Vec::new()),
            total_calls: AtomicUsize::new(0),
            explain_calls: AtomicUsize::new(0),
        }
    }

    /// Total number of calls recorded across all `InferenceProvider` methods.
    pub fn call_count(&self) -> usize {
        self.total_calls.load(Ordering::SeqCst)
    }

    /// Total number of `explain_error` calls recorded.
    pub fn explain_call_count(&self) -> usize {
        self.explain_calls.load(Ordering::SeqCst)
    }

    /// Returns all recorded `compile_dblet` calls.
    pub fn compile_calls(&self) -> Vec<CompileCallRecord> {
        self.compile_calls
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    /// Returns all `filtered_ddl` strings passed to `compile_dblet`.
    pub fn recorded_ddls(&self) -> Vec<String> {
        self.compile_calls()
            .into_iter()
            .map(|c| c.filtered_ddl)
            .collect()
    }

    /// Returns all prompt strings passed to `compile_dblet`.
    pub fn recorded_prompts(&self) -> Vec<String> {
        self.compile_calls().into_iter().map(|c| c.prompt).collect()
    }
}

#[async_trait]
impl InferenceProvider for SpyInferenceProvider {
    async fn compile_dblet(
        &self,
        filtered_ddl: &str,
        prompt: &str,
        previous_error: Option<&str>,
    ) -> TesseraResult<CompiledDbletDraft> {
        if self.panic_on_call {
            panic!(
                "SpyInferenceProvider::panic_on_call triggered on compile_dblet(prompt={prompt:?})"
            );
        }
        self.total_calls.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut calls) = self.compile_calls.lock() {
            calls.push(CompileCallRecord {
                filtered_ddl: filtered_ddl.to_string(),
                prompt: prompt.to_string(),
                previous_error: previous_error.map(std::string::ToString::to_string),
            });
        }
        let inner = self
            .inner
            .as_ref()
            .ok_or_else(|| TesseraError::InferenceError("No inner inference provider".into()))?;
        inner
            .compile_dblet(filtered_ddl, prompt, previous_error)
            .await
    }

    async fn explain_error(
        &self,
        error_code: &str,
        sanitized_context: &str,
        filtered_ddl: &str,
    ) -> TesseraResult<SanitizedErrorResponse> {
        if self.panic_on_call {
            panic!("SpyInferenceProvider::panic_on_call triggered on explain_error({error_code})");
        }
        self.total_calls.fetch_add(1, Ordering::SeqCst);
        self.explain_calls.fetch_add(1, Ordering::SeqCst);
        let inner = self
            .inner
            .as_ref()
            .ok_or_else(|| TesseraError::InferenceError("No inner inference provider".into()))?;
        inner
            .explain_error(error_code, sanitized_context, filtered_ddl)
            .await
    }

    async fn health_check(&self) -> TesseraResult<String> {
        if self.panic_on_call {
            panic!("SpyInferenceProvider::panic_on_call triggered on health_check");
        }
        self.total_calls.fetch_add(1, Ordering::SeqCst);
        let inner = self
            .inner
            .as_ref()
            .ok_or_else(|| TesseraError::InferenceError("No inner inference provider".into()))?;
        inner.health_check().await
    }
}

// ============================================================================
// Lightweight DDL Inspector & Deterministic Theme Contract v1 Builders
// ============================================================================

#[derive(Debug, Clone)]
struct ParsedTable {
    name: String,
    columns: Vec<String>,
}

impl ParsedTable {
    fn find_col(&self, candidates: &[&str]) -> Option<String> {
        for cand in candidates {
            if let Some(found) = self.columns.iter().find(|c| c.eq_ignore_ascii_case(cand)) {
                return Some(found.clone());
            }
        }
        None
    }
}

fn parse_ddl_tables(ddl: &str) -> Vec<ParsedTable> {
    let mut tables = Vec::new();
    let lower = ddl.to_ascii_lowercase();
    let mut search_pos = 0;

    while let Some(rel_idx) = lower[search_pos..].find("create table") {
        let mut cursor = search_pos + rel_idx + "create table".len();
        let rest = &ddl[cursor..];
        let trimmed = rest.trim_start();
        cursor += rest.len() - trimmed.len();

        // Optional IF NOT EXISTS
        let lower_after = ddl[cursor..].to_ascii_lowercase();
        if lower_after.starts_with("if not exists") {
            cursor += "if not exists".len();
            let rest2 = &ddl[cursor..];
            let trimmed2 = rest2.trim_start();
            cursor += rest2.len() - trimmed2.len();
        }

        // Read table name up to '(' or whitespace
        let name_start = cursor;
        while cursor < ddl.len() {
            let b = ddl.as_bytes()[cursor];
            if b == b'(' || b.is_ascii_whitespace() {
                break;
            }
            cursor += 1;
        }
        let table_name = ddl[name_start..cursor]
            .trim()
            .trim_matches(|c| c == '"' || c == '`' || c == '[' || c == ']')
            .to_string();

        // Find matching balanced parentheses for column list
        let Some(open_rel) = ddl[cursor..].find('(') else {
            search_pos = cursor;
            continue;
        };
        let body_start = cursor + open_rel + 1;
        let mut depth = 1usize;
        let mut body_end = body_start;
        for (offset, ch) in ddl[body_start..].char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        body_end = body_start + offset;
                        break;
                    }
                }
                _ => {}
            }
        }

        if !table_name.is_empty() && body_end >= body_start {
            let body = &ddl[body_start..body_end];
            let columns = parse_column_names(body);
            tables.push(ParsedTable {
                name: table_name,
                columns,
            });
            search_pos = (body_end + 1).min(ddl.len());
        } else {
            search_pos = body_start.min(ddl.len());
        }
    }

    tables
}

fn parse_column_names(body: &str) -> Vec<String> {
    let mut cols = Vec::new();
    let mut current = String::new();
    let mut depth = 0usize;

    for ch in body.chars() {
        match ch {
            '(' => {
                depth += 1;
                current.push(ch);
            }
            ')' => {
                depth = depth.saturating_sub(1);
                current.push(ch);
            }
            ',' if depth == 0 => {
                if let Some(col) = extract_col_ident(&current) {
                    cols.push(col);
                }
                current.clear();
            }
            _ => current.push(ch),
        }
    }
    if let Some(col) = extract_col_ident(&current) {
        cols.push(col);
    }
    cols
}

fn extract_col_ident(segment: &str) -> Option<String> {
    let trimmed = segment.trim();
    if trimmed.is_empty() {
        return None;
    }
    let first = trimmed.split_whitespace().next()?;
    let upper = first.to_ascii_uppercase();
    if matches!(
        upper.as_str(),
        "PRIMARY" | "FOREIGN" | "CONSTRAINT" | "UNIQUE" | "CHECK"
    ) {
        return None;
    }
    let cleaned = first.trim_matches(|c| c == '"' || c == '`' || c == '[' || c == ']');
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned.to_string())
    }
}

fn pick_target_table<'a>(tables: &'a [ParsedTable], prompt_lower: &str) -> &'a ParsedTable {
    for t in tables {
        let lower_name = t.name.to_ascii_lowercase();
        let singular = lower_name.strip_suffix('s').unwrap_or(&lower_name);
        if prompt_lower.contains(&lower_name)
            || (singular.len() >= 3 && prompt_lower.contains(singular))
        {
            return t;
        }
    }
    &tables[0]
}

fn build_invoice_demo_draft(
    tables: &[ParsedTable],
    inv: &ParsedTable,
    prompt: &str,
) -> CompiledDbletDraft {
    let prompt_lower = prompt.to_ascii_lowercase();
    let vendors = tables
        .iter()
        .find(|t| t.name.eq_ignore_ascii_case("vendors"));
    let payments = tables
        .iter()
        .find(|t| t.name.eq_ignore_ascii_case("payments"));

    let pk_col = inv
        .find_col(&["id", "invoice_id"])
        .unwrap_or_else(|| inv.columns.first().cloned().unwrap_or_else(|| "id".into()));
    let amount_col = inv.find_col(&["amount", "total", "balance", "amount_due", "amount_cents"]);
    let status_col = inv.find_col(&["status", "state"]);
    let due_col = inv.find_col(&["due_date", "due_at"]);
    let vendor_fk = inv.find_col(&["vendor_id"]);
    let direct_vendor = inv.find_col(&["vendor_name", "vendor"]);

    let join_vendors = vendors.and_then(|v| {
        let v_id = v.find_col(&["id", "vendor_id"])?;
        let v_name = v.find_col(&["name", "vendor_name", "title"])?;
        let fk = vendor_fk.clone()?;
        Some((v.name.clone(), v_id, v_name, fk))
    });

    let mut select_cols = vec![format!("i.{pk_col}")];
    let mut display_cols: Vec<(String, String)> = vec![(pk_col.clone(), "Invoice".into())];

    if let Some((_, _, ref v_name, _)) = join_vendors {
        select_cols.push(format!("v.{v_name} AS vendor_name"));
        display_cols.push(("vendor_name".into(), "Vendor".into()));
    } else if let Some(ref dv) = direct_vendor {
        select_cols.push(format!("i.{dv}"));
        display_cols.push((dv.clone(), "Vendor".into()));
    }

    if let Some(ref amt) = amount_col {
        select_cols.push(format!("i.{amt}"));
        display_cols.push((amt.clone(), "Amount".into()));
    }
    if let Some(ref st) = status_col {
        select_cols.push(format!("i.{st}"));
        display_cols.push((st.clone(), "Status".into()));
    }
    if let Some(ref due) = due_col {
        select_cols.push(format!("i.{due}"));
        display_cols.push((due.clone(), "Due Date".into()));
    }

    let mut where_clauses = Vec::new();
    if prompt_lower.contains("unpaid") {
        if let Some(ref st) = status_col {
            where_clauses.push(format!("i.{st} != 'paid'"));
        }
    }
    if prompt_lower.contains("1,000") || prompt_lower.contains("1000") {
        if let Some(ref amt) = amount_col {
            let threshold = if amt.eq_ignore_ascii_case("amount_cents") {
                "100000"
            } else {
                "1000"
            };
            where_clauses.push(format!("i.{amt} > {threshold}"));
        }
    }

    let mut sql = format!("SELECT {} FROM {} i", select_cols.join(", "), inv.name);
    if let Some((ref v_tbl, ref v_id, _, ref fk)) = join_vendors {
        sql.push_str(&format!(" JOIN {v_tbl} v ON i.{fk} = v.{v_id}"));
    }
    if !where_clauses.is_empty() {
        sql.push_str(&format!(" WHERE {}", where_clauses.join(" AND ")));
    }
    if join_vendors.is_some() {
        sql.push_str(" ORDER BY vendor_name ASC");
    } else if let Some(ref dv) = direct_vendor {
        sql.push_str(&format!(" ORDER BY i.{dv} ASC"));
    }

    // Build partial payment action target
    let (action_table, fk_field, pay_amount_field, owner_hidden) = if let Some(p) = payments {
        let p_inv_fk = p
            .find_col(&["invoice_id"])
            .unwrap_or_else(|| "invoice_id".into());
        let p_amt = p
            .find_col(&["amount", "payment_amount", "amount_cents"])
            .unwrap_or_else(|| "amount".into());
        let owner_input = p
            .find_col(&[
                "owner_id",
                "recorded_by",
                "received_by",
                "created_by",
                "user_id",
            ])
            .map(|c| {
                format!(
                    "\n            <input type=\"hidden\" name=\"{c}\" value=\"{{{{ user.id }}}}\">"
                )
            })
            .unwrap_or_default();
        (p.name.clone(), p_inv_fk, p_amt, owner_input)
    } else {
        let amt = amount_col.clone().unwrap_or_else(|| "amount".into());
        let owner_input = inv
            .find_col(&["owner_id", "created_by", "user_id"])
            .map(|c| {
                format!(
                    "\n            <input type=\"hidden\" name=\"{c}\" value=\"{{{{ user.id }}}}\">"
                )
            })
            .unwrap_or_default();
        (inv.name.clone(), pk_col.clone(), amt, owner_input)
    };

    let mut header_cells = String::new();
    let mut row_cells = String::new();
    for (col_key, label) in &display_cols {
        header_cells.push_str(&format!("<th>{label}</th>"));
        if status_col
            .as_deref()
            .map(|s| s.eq_ignore_ascii_case(col_key))
            .unwrap_or(false)
        {
            row_cells.push_str(&format!(
                "<td><span class=\"tsr-badge\" data-status=\"{{{{ row.{col_key} }}}}\">{{{{ row.{col_key} }}}}</span></td>"
            ));
        } else {
            row_cells.push_str(&format!("<td>{{{{ row.{col_key} }}}}</td>"));
        }
    }
    header_cells.push_str("<th>Partial Payment</th>");

    let html_template = format!(
        "<section class=\"tsr-card\">\n\
  <header>\n\
    <h2>Unpaid Invoices by Vendor</h2>\n\
    <div class=\"tsr-kpi\">{{{{ rows | length }}}} matching invoices</div>\n\
  </header>\n\
  {{% if rows %}}\n\
  <table>\n\
    <thead>\n\
      <tr>{header_cells}</tr>\n\
    </thead>\n\
    <tbody>\n\
      {{% for row in rows %}}\n\
      <tr>\n\
        {row_cells}\n\
        <td class=\"tsr-actions\">\n\
          <form hx-post=\"/mutate/{action_table}\" hx-target=\"#tsr-stage\" hx-swap=\"innerHTML\">\n\
            <input type=\"hidden\" name=\"{fk_field}\" value=\"{{{{ row.{pk_col} }}}}\">{owner_hidden}\n\
            <input type=\"number\" name=\"{pay_amount_field}\" step=\"0.01\" placeholder=\"Amount\" required>\n\
            <button type=\"submit\">Record Partial Payment</button>\n\
          </form>\n\
        </td>\n\
      </tr>\n\
      {{% endfor %}}\n\
    </tbody>\n\
  </table>\n\
  {{% else %}}\n\
  <div class=\"tsr-empty\"><p>No unpaid invoices match your criteria.</p></div>\n\
  {{% endif %}}\n\
</section>"
    );

    let slug = if prompt_lower.contains("unpaid") && prompt_lower.contains("vendor") {
        "unpaid-invoices-by-vendor".to_string()
    } else {
        normalize_slug(prompt)
    };

    CompiledDbletDraft {
        slug,
        title: "Unpaid Invoices by Vendor".to_string(),
        bound_sql: sql,
        html_template,
    }
}

fn build_generic_table_draft(table: &ParsedTable, prompt: &str) -> CompiledDbletDraft {
    let cols: Vec<String> = if table.columns.is_empty() {
        vec!["id".into()]
    } else {
        table.columns.clone()
    };

    let bound_sql = if table.columns.is_empty() {
        format!("SELECT * FROM {}", table.name)
    } else {
        format!("SELECT {} FROM {}", cols.join(", "), table.name)
    };

    let status_col = table.find_col(&["status", "state"]);
    let mut header_cells = String::new();
    let mut row_cells = String::new();
    for col in &cols {
        header_cells.push_str(&format!("<th>{col}</th>"));
        if status_col
            .as_deref()
            .map(|s| s.eq_ignore_ascii_case(col))
            .unwrap_or(false)
        {
            row_cells.push_str(&format!(
                "<td><span class=\"tsr-badge\" data-status=\"{{{{ row.{col} }}}}\">{{{{ row.{col} }}}}</span></td>"
            ));
        } else {
            row_cells.push_str(&format!("<td>{{{{ row.{col} }}}}</td>"));
        }
    }

    let title = format!("{} View", capitalize(&table.name));
    let html_template = format!(
        "<section class=\"tsr-card\">\n\
  <header>\n\
    <h2>{title}</h2>\n\
    <div class=\"tsr-kpi\">{{{{ rows | length }}}} records</div>\n\
  </header>\n\
  {{% if rows %}}\n\
  <table>\n\
    <thead><tr>{header_cells}</tr></thead>\n\
    <tbody>\n\
      {{% for row in rows %}}\n\
      <tr>{row_cells}</tr>\n\
      {{% endfor %}}\n\
    </tbody>\n\
  </table>\n\
  {{% else %}}\n\
  <div class=\"tsr-empty\"><p>No records available.</p></div>\n\
  {{% endif %}}\n\
</section>"
    );

    CompiledDbletDraft {
        slug: normalize_slug(prompt),
        title,
        bound_sql,
        html_template,
    }
}

fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::theme_lint::ThemeContractLinter;

    const DEMO_DDL: &str = r#"
        CREATE TABLE vendors (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL
        );
        CREATE TABLE invoices (
            id TEXT PRIMARY KEY,
            vendor_id TEXT NOT NULL,
            amount REAL NOT NULL,
            status TEXT NOT NULL,
            due_date TEXT
        );
        CREATE TABLE payments (
            id TEXT PRIMARY KEY,
            invoice_id TEXT NOT NULL,
            amount REAL NOT NULL
        );
    "#;

    #[tokio::test]
    async fn mock_generates_valid_invoice_demo_dblet() {
        let mock = MockInferenceProvider::new();
        let prompt = "Show me all unpaid invoices over $1,000 grouped by vendor, with a button to record a partial payment.";
        let draft = mock.compile_dblet(DEMO_DDL, prompt, None).await.unwrap();

        assert_eq!(draft.slug, "unpaid-invoices-by-vendor");
        assert!(draft.bound_sql.contains("FROM invoices i"));
        assert!(draft.bound_sql.contains("JOIN vendors v"));
        assert!(draft.bound_sql.contains("i.status != 'paid'"));
        assert!(draft.bound_sql.contains("i.amount > 1000"));
        assert!(draft.html_template.contains("hx-post=\"/mutate/payments\""));
        assert!(ThemeContractLinter::validate_template_html(&draft.html_template).is_ok());
        assert_eq!(mock.call_count(), 1);
        assert_eq!(mock.compile_calls().len(), 1);
    }

    #[tokio::test]
    async fn mock_generates_valid_generic_table_dblet() {
        let mock = MockInferenceProvider::new();
        let ddl = "CREATE TABLE customers (id TEXT PRIMARY KEY, name TEXT, status TEXT);";
        let draft = mock
            .compile_dblet(ddl, "List all customers", None)
            .await
            .unwrap();

        assert_eq!(draft.bound_sql, "SELECT id, name, status FROM customers");
        assert!(ThemeContractLinter::validate_template_html(&draft.html_template).is_ok());
    }

    #[tokio::test]
    #[should_panic(expected = "panic_on_call")]
    async fn spy_panic_on_call_trips_when_invoked() {
        let spy = SpyInferenceProvider::panic_on_call();
        let _ = spy.health_check().await;
    }

    #[tokio::test]
    async fn spy_records_ddls_and_prompts() {
        let spy = SpyInferenceProvider::with_mock();
        let _ = spy
            .compile_dblet(DEMO_DDL, "Show invoices", None)
            .await
            .unwrap();
        assert_eq!(spy.call_count(), 1);
        assert_eq!(spy.recorded_prompts(), vec!["Show invoices"]);
        assert!(spy.recorded_ddls()[0].contains("CREATE TABLE invoices"));
    }
}
