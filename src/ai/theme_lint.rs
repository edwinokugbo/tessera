//! Tessera Theme Contract v1 HTML5 & MiniJinja AST Linter (Gate 6.1 & Gate 3.5).
//!
//! Validates every compiled UI DBlet template before it is persisted to `_ai_dblets`
//! or rendered in the Thin Frontend Shell.

use minijinja::{AutoEscape, Environment};
use scraper::{Html, Node};

use crate::contracts::{
    DatabaseSchema, TesseraError, TesseraResult, ALLOWED_COMPONENT_CLASSES,
    ALLOWED_DATA_STATUS_VALUES,
};

/// HTML tags unconditionally forbidden in UI DBlet templates.
const FORBIDDEN_TAGS: &[&str] = &[
    "script", "style", "iframe", "object", "embed", "link", "meta", "base", "applet", "frame",
    "frameset",
];

/// Attribute names whose values are inspected for executable URI schemes (`javascript:`, `data:text/html`).
const URL_ATTRIBUTES: &[&str] = &[
    "href",
    "src",
    "action",
    "formaction",
    "poster",
    "cite",
    "data",
    "xlink:href",
];

/// Enforces Tessera Theme Contract v1 and XSS / template-injection safety on DBlet HTML templates.
pub struct ThemeContractLinter;

impl ThemeContractLinter {
    /// Validates that `html_template`:
    /// 1. Contains no forbidden tags (`<script>`, `<style>`, `<iframe>`, `<object>`, `<embed>`, `<link>`, `<meta>`, etc.).
    /// 2. Contains no inline event handlers (`on*`, `hx-on*`) or executable URI schemes (`javascript:`, `data:text/html`).
    /// 3. Contains no MiniJinja raw-output bypasses (`| safe`, `{% autoescape false %}`).
    /// 4. Uses strictly classes from `ALLOWED_COMPONENT_CLASSES` on every element.
    /// 5. Uses strictly values from `ALLOWED_DATA_STATUS_VALUES` on every static `data-status` attribute.
    /// 6. Parses cleanly in `MiniJinja` with `AutoEscape::Html` forced ON.
    pub fn validate_template_html(html_template: &str) -> TesseraResult<()> {
        if html_template.trim().is_empty() {
            return Err(TesseraError::TemplateValidation(
                "DBlet HTML template cannot be empty".into(),
            ));
        }

        // 1. Inspect raw template syntax for MiniJinja raw-bypass filters & autoescape directives.
        check_jinja_directives(html_template)?;

        // 2. Scan raw markup for forbidden opening tags (catches tags hidden inside Jinja branches/comments).
        check_raw_forbidden_tags(html_template)?;

        // 3. Parse with pure-Rust html5ever via `scraper` and validate every DOM element node.
        let fragment = Html::parse_fragment(html_template);
        let root_id = fragment.tree.root().id();

        for node_ref in fragment.tree.nodes() {
            if node_ref.id() == root_id {
                continue;
            }
            if let Node::Element(element) = node_ref.value() {
                let tag = element.name.local.as_ref().to_ascii_lowercase();

                // `Html::parse_fragment` wraps fragments in a synthetic `<html>` root element.
                if tag == "html"
                    && node_ref
                        .parent()
                        .map(|p| p.id() == root_id)
                        .unwrap_or(false)
                {
                    continue;
                }

                if FORBIDDEN_TAGS.contains(&tag.as_str()) {
                    return Err(TesseraError::TemplateValidation(format!(
                        "Forbidden HTML tag '<{tag}>' is not allowed by Tessera Theme Contract v1"
                    )));
                }

                for (attr_qual, attr_val) in &element.attrs {
                    let attr_name = attr_qual.local.as_ref().to_ascii_lowercase();
                    let val_str = attr_val.as_ref();

                    validate_attribute(&tag, &attr_name, val_str)?;
                }
            }
        }

        // 4. Enforce structural form integrity (balanced form/select tags and submit button inside every form).
        validate_form_structure(html_template, &fragment)?;

        // 5. Verify the template parses AND dry-run renders cleanly in MiniJinja with HTML
        // auto-escaping forced ON (catches `undefined value` bugs like `{% for v in vendors %}`
        // at compile time instead of render time, using zero live rows — Gate 3.3).
        let mut env = Environment::new();
        env.set_auto_escape_callback(|_| AutoEscape::Html);
        env.add_template("dblet_validation", html_template)
            .map_err(|err| {
                TesseraError::TemplateValidation(format!("MiniJinja template syntax error: {err}"))
            })?;

        let tmpl = env.get_template("dblet_validation").map_err(|err| {
            TesseraError::TemplateValidation(format!("MiniJinja lookup error: {err}"))
        })?;
        let empty_rows: Vec<serde_json::Value> = Vec::new();
        let empty_cols: Vec<String> = Vec::new();
        let dry_ctx = minijinja::context! {
            rows => &empty_rows,
            columns => &empty_cols,
            total_rows => 0usize,
            user => minijinja::context! {
                id => "u-dryrun",
                email => "dryrun@example.invalid",
                role_id => "user",
                is_admin => false,
            },
            dblet => minijinja::context! {
                id => "d-dryrun",
                slug => "dryrun",
                prompt_text => "dryrun",
                is_pinned => false,
                hit_count => 0u64,
            }
        };
        tmpl.render(dry_ctx).map_err(|err| {
            TesseraError::TemplateValidation(format!(
                "MiniJinja render error ({err}). ONLY these top-level template variables exist: \
`rows` (list of query result objects), `columns`, `total_rows`, `user` (`user.id`, `user.email`, `user.role_id`), and `dblet`. \
NEVER iterate over a table name like `{{% for x in vendors %}}` — ALWAYS iterate over `{{% for row in rows %}}`."
            ))
        })?;

        Ok(())
    }

    /// Validates that any `<form hx-post="/mutate/<table>">` INSERT form in `html_template`
    /// includes inputs for all required `NOT NULL` columns (except auto-generated primary keys
    /// and columns with defaults), feeding exact missing columns back to the compiler on retry.
    pub fn validate_forms_against_schema(
        html_template: &str,
        schema: &DatabaseSchema,
    ) -> TesseraResult<()> {
        let fragment = Html::parse_fragment(html_template);

        for node_ref in fragment.tree.nodes() {
            let Node::Element(form_el) = node_ref.value() else {
                continue;
            };
            if !form_el.name.local.as_ref().eq_ignore_ascii_case("form") {
                continue;
            }

            let target_url = form_el
                .attr("hx-post")
                .or_else(|| form_el.attr("action"))
                .unwrap_or("");
            let Some(table_raw) = target_url.strip_prefix("/mutate/") else {
                continue;
            };
            let table_name = table_raw.split(['?', '#', '/']).next().unwrap_or("").trim();
            if table_name.is_empty() {
                continue;
            }

            let Some(table_schema) = schema
                .tables
                .iter()
                .find(|t| t.name.eq_ignore_ascii_case(table_name))
            else {
                continue;
            };
            if table_schema.columns.is_empty() {
                continue;
            }

            let mut op_value = String::from("INSERT");
            let mut field_names: Vec<String> = Vec::new();
            let mut seen_non_multi: Vec<String> = Vec::new();
            for desc in node_ref.descendants() {
                if let Node::Element(el) = desc.value() {
                    let t = el.name.local.as_ref().to_ascii_lowercase();
                    if matches!(t.as_str(), "input" | "select" | "textarea") {
                        if let Some(name) = el.attr("name") {
                            let n = name.trim().to_ascii_lowercase();
                            if n == "op" {
                                if let Some(v) = el.attr("value") {
                                    op_value = v.trim().to_ascii_uppercase();
                                }
                            } else if !n.is_empty() {
                                let is_multi = t == "input"
                                    && matches!(
                                        el.attr("type")
                                            .map(|v| v.trim().to_ascii_lowercase())
                                            .as_deref(),
                                        Some("radio" | "checkbox")
                                    );
                                if !is_multi {
                                    if seen_non_multi.contains(&n) {
                                        return Err(TesseraError::TemplateValidation(format!(
                                            "Form targeting '/mutate/{table_name}' contains duplicate input name='{n}'. Emit only one input/select per column."
                                        )));
                                    }
                                    seen_non_multi.push(n.clone());
                                }
                                field_names.push(n);
                            }
                        }
                    }
                }
            }

            // Reject any form field whose `name` does not exist on the target table (except `op` / `primary_key`).
            let unknown_cols: Vec<String> = field_names
                .iter()
                .filter(|n| n.as_str() != "primary_key")
                .filter(|n| {
                    !table_schema
                        .columns
                        .iter()
                        .any(|col| col.name.eq_ignore_ascii_case(n))
                })
                .cloned()
                .collect();
            if !unknown_cols.is_empty() {
                let valid_cols: Vec<&str> = table_schema
                    .columns
                    .iter()
                    .map(|c| c.name.as_str())
                    .collect();
                return Err(TesseraError::TemplateValidation(format!(
                    "Form targeting '/mutate/{table_name}' references unknown column(s): {}. Valid columns on '{table_name}' are: {}.",
                    unknown_cols.join(", "),
                    valid_cols.join(", ")
                )));
            }

            if op_value != "INSERT" {
                continue;
            }

            let missing: Vec<String> = table_schema
                .columns
                .iter()
                .filter(|col| !col.nullable && !col.primary_key && col.default_expr.is_none())
                .filter(|col| {
                    !field_names
                        .iter()
                        .any(|n| n.eq_ignore_ascii_case(&col.name))
                })
                .map(|col| col.name.clone())
                .collect();

            if !missing.is_empty() {
                return Err(TesseraError::TemplateValidation(format!(
                    "INSERT form targeting '/mutate/{table_name}' is missing required NOT NULL column inputs: {}. \
Include hidden <input type=\"hidden\" name=\"...\" value=\"{{{{ user.id }}}}\"> ONLY for user-attribution columns \
present on '{table_name}', and visible labeled <input>/<select> fields for all other required columns.",
                    missing.join(", ")
                )));
            }

            // Generic CHECK (... IN (...)) validation for `<select>` options: ensures submitted
            // option values match exact allowed literals (e.g. 'pending', not 'Pending').
            if let Some(form_el_ref) = scraper::ElementRef::wrap(node_ref) {
                validate_select_options_against_checks(form_el_ref, table_schema)?;
            }
        }

        // Also dry-run render MiniJinja with 1 synthetic row containing all schema column names
        // (zero live data — Gate 3.3 safe) to catch `undefined value` inside `{% for row in rows %}` loops.
        let mut synthetic_row = serde_json::Map::new();
        for tbl in &schema.tables {
            for col in &tbl.columns {
                synthetic_row
                    .entry(col.name.clone())
                    .or_insert_with(|| serde_json::Value::String("sample".into()));
            }
        }
        let sample_rows = vec![serde_json::Value::Object(synthetic_row)];
        let mut env = Environment::new();
        env.set_auto_escape_callback(|_| AutoEscape::Html);
        env.add_template("dblet_dry_rows", html_template)
            .map_err(|err| {
                TesseraError::TemplateValidation(format!("MiniJinja template syntax error: {err}"))
            })?;
        let tmpl = env.get_template("dblet_dry_rows").map_err(|err| {
            TesseraError::TemplateValidation(format!("MiniJinja lookup error: {err}"))
        })?;
        let ctx = minijinja::context! {
            rows => &sample_rows,
            columns => &Vec::<String>::new(),
            total_rows => 1usize,
            user => minijinja::context! {
                id => "u-dryrun",
                email => "dryrun@example.invalid",
                role_id => "user",
                is_admin => false,
            },
            dblet => minijinja::context! {
                id => "d-dryrun",
                slug => "dryrun",
                prompt_text => "dryrun",
                is_pinned => false,
                hit_count => 0u64,
            }
        };
        tmpl.render(ctx).map_err(|err| {
            TesseraError::TemplateValidation(format!(
                "MiniJinja render error inside row loop ({err}). ONLY `rows`, `columns`, `total_rows`, `user`, and `dblet` exist in context."
            ))
        })?;

        Ok(())
    }
}

/// Ensures `<form>` and `<select>` tags are cleanly closed, forbids invalid `<input type="select">`
/// or orphaned `<option>` tags, and verifies every `<form>` has a submit control.
fn validate_form_structure(html_template: &str, fragment: &Html) -> TesseraResult<()> {
    let lower = html_template.to_ascii_lowercase();
    for tag in ["form", "select"] {
        let open_count = count_html_tag_occurrences(&lower, &format!("<{tag}"));
        let close_count = lower.matches(&format!("</{tag}>")).count();
        if open_count != close_count {
            return Err(TesseraError::TemplateValidation(format!(
                "Unbalanced <{tag}> tags: found {open_count} opening <{tag}> and {close_count} closing </{tag}>. Close every <{tag}> cleanly."
            )));
        }
    }

    for node_ref in fragment.tree.nodes() {
        let Node::Element(el) = node_ref.value() else {
            continue;
        };
        let tag = el.name.local.as_ref().to_ascii_lowercase();
        if tag == "input"
            && el
                .attr("type")
                .map(|v| v.trim().eq_ignore_ascii_case("select"))
                .unwrap_or(false)
        {
            return Err(TesseraError::TemplateValidation(
                "Invalid `<input type=\"select\">` element. Use `<select name=\"...\"><option value=\"...\">...</option></select>` instead.".into(),
            ));
        }
        if tag == "option" {
            let inside_select = node_ref.ancestors().any(|anc| {
                matches!(
                    anc.value(),
                    Node::Element(parent_el)
                        if parent_el.name.local.as_ref().eq_ignore_ascii_case("select")
                            || parent_el.name.local.as_ref().eq_ignore_ascii_case("optgroup")
                            || parent_el.name.local.as_ref().eq_ignore_ascii_case("datalist")
                )
            });
            if !inside_select {
                return Err(TesseraError::TemplateValidation(
                    "Orphaned `<option>` element outside of `<select>`. Wrap all `<option>` tags inside `<select name=\"...\">...</select>`.".into(),
                ));
            }
        }
        if tag != "form" {
            continue;
        }
        let has_submit = node_ref.descendants().any(|desc| {
            let Node::Element(child) = desc.value() else {
                return false;
            };
            let t = child.name.local.as_ref().to_ascii_lowercase();
            if t == "button" {
                !matches!(
                    child
                        .attr("type")
                        .map(|v| v.trim().to_ascii_lowercase())
                        .as_deref(),
                    Some("button" | "reset")
                )
            } else if t == "input" {
                matches!(
                    child
                        .attr("type")
                        .map(|v| v.trim().to_ascii_lowercase())
                        .as_deref(),
                    Some("submit")
                )
            } else {
                false
            }
        });
        if !has_submit {
            return Err(TesseraError::TemplateValidation(
                "Form element is missing a <button type=\"submit\"> submit button".into(),
            ));
        }
    }
    Ok(())
}

/// Validates that static `<option>` values inside any `<select name="<col>">` match
/// the exact string literals allowed by a `CHECK (<col> IN ('a', 'b', ...))` constraint.
fn validate_select_options_against_checks(
    form_node: scraper::ElementRef<'_>,
    table_schema: &crate::contracts::TableSchema,
) -> TesseraResult<()> {
    // Parse simple `col IN ('lit1', 'lit2', ...)` CHECK expressions dynamically from TableSchema.
    let mut allowed_by_col: Vec<(String, Vec<String>)> = Vec::new();
    for chk in &table_schema.check_constraints {
        if let Some((col, vals)) = extract_check_in_literals(&chk.expression) {
            allowed_by_col.push((col, vals));
        }
    }
    if allowed_by_col.is_empty() {
        return Ok(());
    }

    for desc in form_node.descendants() {
        let Node::Element(sel_el) = desc.value() else {
            continue;
        };
        if !sel_el.name.local.as_ref().eq_ignore_ascii_case("select") {
            continue;
        }
        let Some(col_name) = sel_el.attr("name").map(str::trim) else {
            continue;
        };
        let Some((_, allowed_vals)) = allowed_by_col
            .iter()
            .find(|(c, _)| c.eq_ignore_ascii_case(col_name))
        else {
            continue;
        };

        for opt_node in desc.descendants() {
            let Node::Element(opt_el) = opt_node.value() else {
                continue;
            };
            if !opt_el.name.local.as_ref().eq_ignore_ascii_case("option") {
                continue;
            }
            let raw_val = match opt_el.attr("value") {
                Some(v) => v.trim().to_string(),
                None => opt_node
                    .descendants()
                    .filter_map(|n| match n.value() {
                        Node::Text(t) => Some(t.text.as_ref()),
                        _ => None,
                    })
                    .collect::<String>()
                    .trim()
                    .to_string(),
            };
            // Skip empty placeholder options (`-- Select --` with `value=""`) and Jinja expressions.
            if raw_val.is_empty() || raw_val.contains("{{") || raw_val.contains("{%") {
                continue;
            }
            if !allowed_vals.iter().any(|allowed| allowed == &raw_val) {
                return Err(TesseraError::TemplateValidation(format!(
                    "Select `<select name=\"{col_name}\">` on '{}' has invalid option value '{raw_val}'. \
Allowed CHECK values are exact case-sensitive strings: {}. Set explicit `value=\"...\"` attributes matching them.",
                    table_schema.name,
                    allowed_vals.join(", ")
                )));
            }
        }
    }

    Ok(())
}

/// Extracts `(column_name, allowed_string_literals)` from a simple `col IN ('a', 'b')` CHECK expr.
fn extract_check_in_literals(expr: &str) -> Option<(String, Vec<String>)> {
    let trimmed = expr
        .trim()
        .trim_start_matches('(')
        .trim_end_matches(')')
        .trim();
    let upper = trimmed.to_ascii_uppercase();
    let in_pos = upper.find(" IN ")?;
    let col = trimmed[..in_pos]
        .trim()
        .trim_matches(['"', '`'])
        .to_string();
    if col.is_empty() || col.contains(char::is_whitespace) {
        return None;
    }
    let rest = trimmed[in_pos + 4..].trim();
    let inner = rest.strip_prefix('(')?.strip_suffix(')')?;
    let mut vals = Vec::new();
    for part in inner.split(',') {
        let p = part.trim();
        let unquoted = p.strip_prefix('\'')?.strip_suffix('\'')?;
        vals.push(unquoted.to_string());
    }
    if vals.is_empty() {
        None
    } else {
        Some((col, vals))
    }
}

fn count_html_tag_occurrences(lower_html: &str, open_prefix: &str) -> usize {
    let bytes = lower_html.as_bytes();
    let mut count = 0;
    let mut search_start = 0;
    while let Some(pos) = lower_html[search_start..].find(open_prefix) {
        let abs = search_start + pos;
        let next_idx = abs + open_prefix.len();
        if let Some(&next_b) = bytes.get(next_idx) {
            if matches!(next_b, b' ' | b'\t' | b'\r' | b'\n' | b'>' | b'/') {
                count += 1;
            }
        }
        search_start = next_idx;
    }
    count
}

/// Validates a single HTML element attribute against Theme Contract v1 & XSS guardrails.
fn validate_attribute(tag: &str, attr_name: &str, val_str: &str) -> TesseraResult<()> {
    // Reject all inline DOM event handlers (`onclick`, `onload`, `onerror`, etc.)
    // and HTMX inline script triggers (`hx-on:*`, `hx-on`, `data-hx-on*`).
    if attr_name.starts_with("on")
        || attr_name == "hx-on"
        || attr_name.starts_with("hx-on:")
        || attr_name.starts_with("hx-on-")
        || attr_name == "data-hx-on"
        || attr_name.starts_with("data-hx-on:")
        || attr_name.starts_with("data-hx-on-")
    {
        return Err(TesseraError::TemplateValidation(format!(
            "Inline event handler attribute '{attr_name}' on '<{tag}>' is forbidden"
        )));
    }

    if attr_name == "srcdoc" {
        return Err(TesseraError::TemplateValidation(format!(
            "Attribute 'srcdoc' on '<{tag}>' is forbidden"
        )));
    }

    // Reject dangerous URI schemes in URL-bearing and HTMX attributes.
    if (URL_ATTRIBUTES.contains(&attr_name)
        || attr_name.starts_with("hx-")
        || attr_name.starts_with("data-hx-"))
        && contains_dangerous_uri(val_str)
    {
        return Err(TesseraError::TemplateValidation(format!(
            "Attribute '{attr_name}' on '<{tag}>' contains a forbidden executable URI scheme"
        )));
    }

    // Enforce frozen Theme Contract v1 class whitelist.
    if attr_name == "class" {
        for token in extract_static_class_tokens(val_str) {
            if !ALLOWED_COMPONENT_CLASSES.contains(&token.as_str()) {
                return Err(TesseraError::TemplateValidation(format!(
                    "CSS class '{token}' on '<{tag}>' is not in Tessera Theme Contract v1 whitelist: {:?}",
                    ALLOWED_COMPONENT_CLASSES
                )));
            }
        }
    }

    // Enforce Theme Contract v1 `data-status` vocabulary on static values.
    if attr_name == "data-status" {
        let trimmed = val_str.trim();
        if !trimmed.is_empty()
            && !trimmed.contains("{{")
            && !trimmed.contains("{%")
            && !ALLOWED_DATA_STATUS_VALUES.contains(&trimmed)
        {
            return Err(TesseraError::TemplateValidation(format!(
                "Attribute data-status='{trimmed}' on '<{tag}>' is not allowed; expected one of {:?}",
                ALLOWED_DATA_STATUS_VALUES
            )));
        }
    }

    Ok(())
}

/// Checks for `javascript:`, `vbscript:`, or `data:text/html` after stripping ASCII whitespace
/// and control characters (defeats obfuscation like `java\tscript:`).
fn contains_dangerous_uri(raw: &str) -> bool {
    let normalized: String = raw
        .chars()
        .filter(|c| !c.is_ascii_whitespace() && !c.is_ascii_control())
        .map(|c| c.to_ascii_lowercase())
        .collect();

    normalized.contains("javascript:")
        || normalized.contains("vbscript:")
        || normalized.contains("data:text/html")
        || normalized.contains("data:application/xhtml")
}

/// Extracts static CSS class tokens from a `class="..."` attribute value.
///
/// - Strips `{{ ... }}` dynamic expressions and `{# ... #}` comments.
/// - Replaces `{% ... %}` control tags with whitespace so static class names inside
///   conditional branches (e.g. `{% if overdue %}bad-class{% endif %}`) are still linted.
fn extract_static_class_tokens(raw: &str) -> Vec<String> {
    let mut cleaned = String::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'{' {
            let delim = bytes[i + 1];
            if delim == b'{' || delim == b'%' || delim == b'#' {
                let close = match delim {
                    b'{' => b"}",
                    b'%' => b"%",
                    _ => b"#",
                };
                i += 2;
                while i + 1 < bytes.len() {
                    if bytes[i] == close[0] && bytes[i + 1] == b'}' {
                        i += 2;
                        break;
                    }
                    i += 1;
                }
                cleaned.push(' ');
                continue;
            }
        }
        if let Some(ch) = raw[i..].chars().next() {
            cleaned.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }

    cleaned
        .split_whitespace()
        .map(std::string::ToString::to_string)
        .collect()
}

/// Inspects MiniJinja expression (`{{ ... }}`) and block (`{% ... %}`) tags to reject
/// `| safe` raw-HTML bypass filters and `{% autoescape ... %}` directives.
fn check_jinja_directives(template: &str) -> TesseraResult<()> {
    let bytes = template.as_bytes();
    let mut i = 0;

    while i + 1 < bytes.len() {
        if bytes[i] == b'{' && bytes[i + 1] == b'{' {
            let start = i + 2;
            if let Some(rel_end) = template[start..].find("}}") {
                let expr = &template[start..start + rel_end];
                if contains_safe_filter(expr) {
                    return Err(TesseraError::TemplateValidation(
                        "MiniJinja '| safe' filter is strictly forbidden (HTML auto-escaping must remain ON)"
                            .into(),
                    ));
                }
                i = start + rel_end + 2;
                continue;
            }
        } else if bytes[i] == b'{' && bytes[i + 1] == b'%' {
            let start = i + 2;
            if let Some(rel_end) = template[start..].find("%}") {
                let block = &template[start..start + rel_end];
                let trimmed = block.trim_start_matches('-').trim_end_matches('-').trim();
                let first_word = trimmed
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase();

                if first_word == "autoescape" || first_word == "endautoescape" {
                    return Err(TesseraError::TemplateValidation(
                        "MiniJinja '{% autoescape %}' directives are forbidden; HTML auto-escaping is enforced globally"
                            .into(),
                    ));
                }

                if contains_safe_filter(block) {
                    return Err(TesseraError::TemplateValidation(
                        "MiniJinja '| safe' filter is strictly forbidden inside template blocks"
                            .into(),
                    ));
                }

                i = start + rel_end + 2;
                continue;
            }
        }
        i += 1;
    }

    Ok(())
}

/// Returns `true` if a MiniJinja expression contains a `| safe` filter outside string literals.
fn contains_safe_filter(expr: &str) -> bool {
    let chars: Vec<char> = expr.chars().collect();
    let mut i = 0;
    let mut in_quote: Option<char> = None;

    while i < chars.len() {
        let ch = chars[i];
        if let Some(q) = in_quote {
            if ch == '\\' {
                i += 2;
                continue;
            }
            if ch == q {
                in_quote = None;
            }
            i += 1;
            continue;
        }

        if ch == '\'' || ch == '"' {
            in_quote = Some(ch);
            i += 1;
            continue;
        }

        if ch == '|' {
            // Skip whitespace after `|` and read identifier
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            let ident_start = j;
            while j < chars.len() && (chars[j].is_ascii_alphanumeric() || chars[j] == '_') {
                j += 1;
            }
            let ident: String = chars[ident_start..j].iter().collect();
            if ident.eq_ignore_ascii_case("safe") {
                return true;
            }
            i = j;
            continue;
        }

        i += 1;
    }

    false
}

/// Scans raw template text for forbidden opening HTML tags even if wrapped in Jinja blocks.
fn check_raw_forbidden_tags(template: &str) -> TesseraResult<()> {
    let lower = template.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'<' {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            let tag_start = j;
            while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'-') {
                j += 1;
            }
            if j > tag_start {
                let tag = &lower[tag_start..j];
                let next_is_delim = j == bytes.len()
                    || bytes[j].is_ascii_whitespace()
                    || bytes[j] == b'>'
                    || bytes[j] == b'/';
                if next_is_delim && FORBIDDEN_TAGS.contains(&tag) {
                    return Err(TesseraError::TemplateValidation(format!(
                        "Forbidden HTML tag '<{tag}>' is not allowed by Tessera Theme Contract v1"
                    )));
                }
            }
        }
        i += 1;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_valid_theme_contract_v1_template() {
        let html = r##"
        <section class="tsr-card">
          <header>
            <h2>Unpaid Invoices</h2>
            <div class="tsr-kpi">{{ rows | length }} open</div>
          </header>
          {% if rows %}
          <div class="tsr-grid">
            <table>
              <thead>
                <tr><th>Vendor</th><th>Amount</th><th>Status</th><th>Action</th></tr>
              </thead>
              <tbody>
                {% for row in rows %}
                <tr>
                  <td>{{ row.vendor_name }}</td>
                  <td>{{ row.amount }}</td>
                  <td><span class="tsr-badge" data-status="{{ row.status }}">{{ row.status }}</span></td>
                  <td class="tsr-actions">
                    <form hx-post="/mutate/payments" hx-target="#tsr-stage" hx-swap="innerHTML">
                      <input type="hidden" name="invoice_id" value="{{ row.id }}">
                      <input type="number" name="amount" step="0.01" required>
                      <button type="submit">Pay</button>
                    </form>
                  </td>
                </tr>
                {% endfor %}
              </tbody>
            </table>
          </div>
          {% else %}
          <div class="tsr-empty"><p>No unpaid invoices found.</p></div>
          {% endif %}
        </section>
        "##;

        assert!(ThemeContractLinter::validate_template_html(html).is_ok());
    }

    #[test]
    fn accepts_static_allowed_data_status() {
        let html = r#"<span class="tsr-badge" data-status="overdue">Overdue</span>"#;
        assert!(ThemeContractLinter::validate_template_html(html).is_ok());
    }

    #[test]
    fn rejects_invalid_static_data_status() {
        let html = r#"<span class="tsr-badge" data-status="purple-blink">Bad</span>"#;
        let err = ThemeContractLinter::validate_template_html(html).unwrap_err();
        assert!(matches!(err, TesseraError::TemplateValidation(_)));
    }

    #[test]
    fn rejects_invented_and_tailwind_classes() {
        let html = r#"<div class="tsr-card bg-blue-500 p-4 rounded-lg"><p>Hi</p></div>"#;
        let err = ThemeContractLinter::validate_template_html(html).unwrap_err();
        assert!(matches!(err, TesseraError::TemplateValidation(_)));
        assert!(err.to_string().contains("bg-blue-500"));
    }

    #[test]
    fn rejects_invented_class_inside_jinja_conditional() {
        let html = r#"<div class="tsr-card {% if flag %}shadow-xl{% endif %}"></div>"#;
        let err = ThemeContractLinter::validate_template_html(html).unwrap_err();
        assert!(matches!(err, TesseraError::TemplateValidation(_)));
        assert!(err.to_string().contains("shadow-xl"));
    }

    #[test]
    fn rejects_forbidden_tags() {
        for bad in [
            "<script>alert(1)</script>",
            "<style>body{color:red}</style>",
            "<iframe src='/x'></iframe>",
            "<object data='/x'></object>",
            "<embed src='/x'>",
            "<link rel='stylesheet' href='/x.css'>",
            "<meta http-equiv='refresh' content='0'>",
        ] {
            let err = ThemeContractLinter::validate_template_html(bad).unwrap_err();
            assert!(
                matches!(err, TesseraError::TemplateValidation(_)),
                "expected failure for {bad}"
            );
        }
    }

    #[test]
    fn rejects_inline_event_handlers_and_hx_on() {
        for bad in [
            r#"<button onclick="alert(1)">Click</button>"#,
            r#"<img src="/logo.png" onerror="fetch('/steal')">"#,
            r#"<button hx-on:click="alert(1)">Click</button>"#,
        ] {
            let err = ThemeContractLinter::validate_template_html(bad).unwrap_err();
            assert!(
                matches!(err, TesseraError::TemplateValidation(_)),
                "expected failure for {bad}"
            );
        }
    }

    #[test]
    fn rejects_javascript_and_data_html_uris() {
        for bad in [
            r#"<a href="javascript:alert(1)">Bad</a>"#,
            "<a href=\"  JaVa\tScRiPt:alert(1)\">Bad</a>",
            r#"<form action="data:text/html,<script>alert(1)</script>"></form>"#,
            r#"<button hx-post="javascript:void(0)">Bad</button>"#,
        ] {
            let err = ThemeContractLinter::validate_template_html(bad).unwrap_err();
            assert!(
                matches!(err, TesseraError::TemplateValidation(_)),
                "expected failure for {bad}"
            );
        }
    }

    #[test]
    fn rejects_minijinja_safe_filter_and_autoescape_false() {
        for bad in [
            r#"<p>{{ row.bio | safe }}</p>"#,
            r#"<p>{{ row.bio|safe }}</p>"#,
            r#"{% autoescape false %}<p>{{ row.bio }}</p>{% endautoescape %}"#,
        ] {
            let err = ThemeContractLinter::validate_template_html(bad).unwrap_err();
            assert!(
                matches!(err, TesseraError::TemplateValidation(_)),
                "expected failure for {bad}"
            );
        }
    }

    #[test]
    fn allows_literal_word_safe_inside_string_or_prose() {
        let html = r#"<p>{{ "stay | safe" }} — safe data</p>"#;
        assert!(ThemeContractLinter::validate_template_html(html).is_ok());
    }

    #[test]
    fn rejects_invalid_minijinja_syntax() {
        let html = r#"<section>{% for row in rows %}<p>{{ row.name }}</p></section>"#;
        let err = ThemeContractLinter::validate_template_html(html).unwrap_err();
        assert!(matches!(err, TesseraError::TemplateValidation(_)));
    }
}
