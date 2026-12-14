//! HTML rendering helpers, Thin Frontend Shell layout, MiniJinja auto-escaped DBlet
//! renderer (with compiled template cache for <5ms p99), and Semantic Error banners.
//!
//! Security invariants:
//! - Zero inline `<script>` or `<style>` tags (strict CSP `default-src 'self'; script-src 'self'; object-src 'none';`).
//! - `minijinja::AutoEscape::Html` forced ON for all DBlet rendering (Gate 3.5).
//! - Debug `<details>` drawer rendered ONLY when `debug == true` (Gate 5.1).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::RwLock;

use minijinja::{AutoEscape, Environment};
use sha2::{Digest, Sha256};

use crate::contracts::{
    Dblet, OrgSettings, QueryResult, SanitizedErrorResponse, SessionClaims, TesseraError,
    TesseraResult,
};
use crate::settings::ThemeAppearance;

/// Escapes all HTML-significant characters for safe text and attribute interpolation.
pub fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 16);
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Thread-safe cache of compiled MiniJinja DBlet templates with HTML auto-escaping forced ON.
pub struct DbletTemplateCache {
    env: RwLock<(Environment<'static>, HashSet<String>)>,
}

impl Default for DbletTemplateCache {
    fn default() -> Self {
        Self::new()
    }
}

impl DbletTemplateCache {
    pub fn new() -> Self {
        let mut env = Environment::new();
        env.set_auto_escape_callback(|_| AutoEscape::Html);
        Self {
            env: RwLock::new((env, HashSet::new())),
        }
    }

    /// Renders a compiled DBlet template against live query rows using forced HTML auto-escaping.
    pub fn render_dblet(
        &self,
        dblet: &Dblet,
        result: &QueryResult,
        claims: &SessionClaims,
    ) -> TesseraResult<String> {
        let mut hasher = Sha256::new();
        hasher.update(dblet.html_template.as_bytes());
        let hash_hex = hex::encode(hasher.finalize());
        let cache_key = format!("{}:{}:{}", dblet.id, dblet.schema_version, &hash_hex[..16]);

        let ctx = minijinja::context! {
            rows => &result.rows,
            columns => &result.columns,
            total_rows => result.total_rows,
            user => minijinja::context! {
                id => &claims.user_id,
                email => &claims.email,
                role_id => &claims.role_id,
                is_admin => claims.is_admin,
            },
            dblet => minijinja::context! {
                id => &dblet.id,
                slug => &dblet.slug,
                prompt_text => &dblet.prompt_text,
                is_pinned => dblet.is_pinned,
                hit_count => dblet.hit_count,
            }
        };

        // Fast path: read-locked lookup of already compiled template.
        {
            let guard = self
                .env
                .read()
                .map_err(|_| TesseraError::Internal("Template cache lock poisoned".into()))?;
            if guard.1.contains(&cache_key) {
                let tmpl = guard
                    .0
                    .get_template(&cache_key)
                    .map_err(|e| TesseraError::TemplateValidation(e.to_string()))?;
                return tmpl
                    .render(ctx)
                    .map_err(|e| TesseraError::TemplateValidation(e.to_string()));
            }
        }

        // Slow path (first load of this template version): compile & cache once.
        let mut guard = self
            .env
            .write()
            .map_err(|_| TesseraError::Internal("Template cache lock poisoned".into()))?;
        if !guard.1.contains(&cache_key) {
            guard
                .0
                .add_template_owned(cache_key.clone(), dblet.html_template.clone())
                .map_err(|e| TesseraError::TemplateValidation(e.to_string()))?;
            guard.1.insert(cache_key.clone());
        }
        let tmpl = guard
            .0
            .get_template(&cache_key)
            .map_err(|e| TesseraError::TemplateValidation(e.to_string()))?;
        tmpl.render(ctx)
            .map_err(|e| TesseraError::TemplateValidation(e.to_string()))
    }
}

/// Renders the minimal `<head>` shared across all Tessera HTML pages (strictly offline & CSP-safe).
pub fn render_document(title: &str, body_html: &str) -> String {
    render_document_with_appearance(title, body_html, &ThemeAppearance::default())
}

/// Renders the minimal `<head>` stamped with the database's active `data-theme` and `data-layout`.
pub fn render_document_with_appearance(
    title: &str,
    body_html: &str,
    appearance: &ThemeAppearance,
) -> String {
    let safe_title = escape_html(title);
    let theme_attr = match appearance.color_mode.as_str() {
        "dark" => " data-theme=\"dark\"",
        "light" => " data-theme=\"light\"",
        _ => "",
    };
    let layout_attr = match appearance.layout_mode.as_str() {
        "topnav" => " data-layout=\"topnav\"",
        "compact" => " data-layout=\"compact\"",
        _ => " data-layout=\"sidebar\"",
    };
    format!(
        "<!DOCTYPE html>\n\
<html lang=\"en\"{theme_attr}{layout_attr}>\n\
<head>\n\
<meta charset=\"utf-8\">\n\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
<title>{safe_title}</title>\n\
<link rel=\"stylesheet\" href=\"/assets/tessera.css?v=14\">\n\
<link rel=\"stylesheet\" href=\"/assets/theme.css\">\n\
<script src=\"/assets/htmx.js?v=14\" defer></script>\n\
</head>\n\
<body>\n\
{body_html}\n\
</body>\n\
</html>"
    )
}

fn brand_monogram(org_name: &str) -> String {
    let initials: String = org_name
        .split_whitespace()
        .filter_map(|w| w.chars().next())
        .take(2)
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if initials.is_empty() {
        "T".to_string()
    } else {
        initials
    }
}

/// First-boot locked notice shown on `GET /` when zero users exist in `_ai_users` (Gate 3.7 & 6.3).
pub fn render_locked_setup_notice(org: &OrgSettings) -> String {
    let org_name = escape_html(&org.org_name);
    let mark = escape_html(&brand_monogram(&org.org_name));
    let body = format!(
        "<main id=\"tsr-stage\" data-tsr-auth>\n\
<article class=\"tsr-card\">\n\
<div data-tsr-brand><span data-tsr-brand-mark>{mark}</span><div><h1>{org_name}</h1><p data-tsr-tagline>Initial Setup Required</p></div></div>\n\
<hr>\n\
<p>This Tessera database has no administrator yet. Public access is locked until the root Admin account is claimed.</p>\n\
<p class=\"tsr-alert\">Open the one-time cryptographic setup URL printed in your server terminal to claim the root Admin account.</p>\n\
</article>\n\
</main>"
    );
    render_document(&format!("{org_name} — Setup Required"), &body)
}

/// Completely blank page with ONLY a clean branded login form (Gate 6.3 & 90-second demo).
pub fn render_login_page(org: &OrgSettings, error_msg: Option<&str>) -> String {
    render_login_page_with_appearance(org, &ThemeAppearance::default(), error_msg)
}

/// Branded login page styled with the database's active theme preset, dark mode, and tagline.
pub fn render_login_page_with_appearance(
    org: &OrgSettings,
    appearance: &ThemeAppearance,
    error_msg: Option<&str>,
) -> String {
    render_login_page_with_plugins(org, appearance, None, None, error_msg)
}

/// Branded login page with optional per-DB OAuth/SSO button and Bot Guard field.
pub fn render_login_page_with_plugins(
    org: &OrgSettings,
    appearance: &ThemeAppearance,
    oauth_provider: Option<&str>,
    bot_guard_hint: Option<(&str, &str)>,
    error_msg: Option<&str>,
) -> String {
    let org_name = escape_html(&org.org_name);
    let mark = escape_html(&brand_monogram(&org.org_name));
    let tagline = appearance
        .brand_tagline
        .as_deref()
        .map(|t| format!("<p data-tsr-tagline>{}</p>", escape_html(t)))
        .unwrap_or_default();
    let err_html = match error_msg {
        Some(msg) => format!(
            "<div class=\"tsr-alert tsr-alert-error\" role=\"alert\">{}</div>\n",
            escape_html(msg)
        ),
        None => String::new(),
    };
    let bot_html = match bot_guard_hint {
        Some((prov, site_key)) => format!(
            "<label>Bot Verification ({} &mdash; <code>{}</code>)<input type=\"text\" name=\"bot_guard_token\" placeholder=\"Verification token\" required></label>\n",
            escape_html(prov),
            escape_html(site_key)
        ),
        None => String::new(),
    };
    let oauth_html = match oauth_provider {
        Some(prov) => format!(
            "<hr>\n<div class=\"tsr-actions\"><a href=\"/auth/oauth/start\" data-tsr-btn data-tsr-full=\"1\">Continue with {}</a></div>\n",
            escape_html(&humanize_table_name(prov))
        ),
        None => String::new(),
    };
    let body = format!(
        "<main id=\"tsr-stage\" data-tsr-auth>\n\
<article class=\"tsr-card\">\n\
<div data-tsr-brand><span data-tsr-brand-mark>{mark}</span><div><h1>{org_name}</h1>{tagline}</div></div>\n\
<hr>\n\
{err_html}\
<form method=\"post\" action=\"/login\">\n\
<label>Email<input type=\"email\" name=\"email\" required autocomplete=\"username\"></label>\n\
<label>Password<input type=\"password\" name=\"password\" required autocomplete=\"current-password\"></label>\n\
{bot_html}\
<div class=\"tsr-actions\"><button type=\"submit\">Sign in</button></div>\n\
</form>\n\
{oauth_html}\
</article>\n\
</main>"
    );
    render_document_with_appearance(&format!("{org_name} — Sign in"), &body, appearance)
}

/// First-boot Admin claim page (`GET /_admin/setup?token=...`).
pub fn render_setup_page(token: &str, error_msg: Option<&str>) -> String {
    let safe_token = escape_html(token);
    let err_html = match error_msg {
        Some(msg) => format!(
            "<div class=\"tsr-alert tsr-alert-error\" role=\"alert\">{}</div>\n",
            escape_html(msg)
        ),
        None => String::new(),
    };
    let body = format!(
        "<main id=\"tsr-stage\" data-tsr-auth>\n\
<article class=\"tsr-card\">\n\
<div data-tsr-brand><span data-tsr-brand-mark>T</span><div><h1>Claim Root Admin Account</h1><p data-tsr-tagline>First-boot setup</p></div></div>\n\
<hr>\n\
<p>Create the initial administrator credentials for this Tessera instance. This setup token can only be used once.</p>\n\
{err_html}\
<form method=\"post\" action=\"/_admin/setup\">\n\
<input type=\"hidden\" name=\"token\" value=\"{safe_token}\">\n\
<label>Admin Email<input type=\"email\" name=\"email\" required autocomplete=\"username\"></label>\n\
<label>Password (min 8 chars)<input type=\"password\" name=\"password\" required minlength=\"8\" autocomplete=\"new-password\"></label>\n\
<div class=\"tsr-actions\"><button type=\"submit\">Create Root Admin</button></div>\n\
</form>\n\
</article>\n\
</main>"
    );
    render_document("Tessera — Claim Root Admin", &body)
}

/// Converts a snake_case table identifier (e.g. `cash_receipts`) into a friendly label
/// (`Cash Receipts`) for non-technical workspace users.
pub fn humanize_table_name(table: &str) -> String {
    table
        .split(['_', '-'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Resolves the sidebar menu group for a pinned DBlet:
/// 1. User/admin custom group stored per-DB in `_ai_settings["sidebar_groups"]`.
/// 2. Auto-detected target table from `<form hx-post="/mutate/<table>">` (for forms)
///    or the primary `FROM <table>` clause in `bound_sql` (100% schema-driven).
/// 3. Fallback `"General"`.
pub fn resolve_dblet_group(dblet: &Dblet, custom_groups: &HashMap<String, String>) -> String {
    if let Some(custom) = custom_groups.get(&dblet.id) {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }

    // 1. Check mutation target table in HTML template (for form DBlets)
    let html_lower = dblet.html_template.to_ascii_lowercase();
    if let Some(idx) = html_lower.find("/mutate/") {
        let after = &dblet.html_template[idx + "/mutate/".len()..];
        let table: String = after
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        if !table.is_empty() {
            return humanize_table_name(&table);
        }
    }

    // 2. Check first FROM <table> identifier in bound_sql
    let tokens: Vec<&str> = dblet.bound_sql.split_whitespace().collect();
    for pair in tokens.windows(2) {
        if pair[0].eq_ignore_ascii_case("FROM") {
            let cleaned = pair[1]
                .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .trim();
            if !cleaned.is_empty() && !cleaned.starts_with("_ai_") {
                return humanize_table_name(cleaned);
            }
        }
    }

    "General".to_string()
}

/// Renders the <50KB Thin Frontend Shell with all 5 Theme Contract v1 anchor IDs:
/// `#tsr-shell`, `#tsr-sidebar`, `#tsr-nav`, `#tsr-prompt-bar`, `#tsr-stage`.
#[allow(clippy::too_many_arguments)]
pub fn render_shell(
    org: &OrgSettings,
    appearance: &ThemeAppearance,
    claims: &SessionClaims,
    pinned_dblets: &[Dblet],
    sidebar_groups: &HashMap<String, String>,
    can_compile: bool,
    available_areas: &[String],
    stage_html: &str,
    active_slug: Option<&str>,
) -> String {
    let org_name = escape_html(&org.org_name);
    let mark = escape_html(&brand_monogram(&org.org_name));
    let tagline = appearance
        .brand_tagline
        .as_deref()
        .map(|t| format!("<p data-tsr-tagline>{}</p>", escape_html(t)))
        .unwrap_or_default();
    let user_email = escape_html(&claims.email);
    let role_id = escape_html(&claims.role_id);
    let can_manage_pins = can_compile || claims.is_admin;

    // Organize pinned views into collapsible sidebar menu groups so long menus stay compact.
    let mut grouped: BTreeMap<String, Vec<&Dblet>> = BTreeMap::new();
    for dblet in pinned_dblets {
        let group_name = resolve_dblet_group(dblet, sidebar_groups);
        grouped.entry(group_name).or_default().push(dblet);
    }

    let expand_all = grouped.len() <= 3 && pinned_dblets.len() <= 8;
    let mut nav_links = String::new();
    for (idx, (group_name, items)) in grouped.iter().enumerate() {
        let contains_active = active_slug
            .map(|act| items.iter().any(|d| d.slug == act))
            .unwrap_or(false);
        let open_attr = if expand_all || contains_active || (active_slug.is_none() && idx == 0) {
            " open"
        } else {
            ""
        };
        let safe_group = escape_html(group_name);
        let count = items.len();
        let mut group_items_html = String::new();
        for dblet in items {
            let slug = escape_html(&dblet.slug);
            let label = if dblet.prompt_text.is_empty() {
                slug.clone()
            } else {
                let trimmed: String = dblet.prompt_text.chars().take(30).collect();
                escape_html(&trimmed)
            };
            let current = if active_slug == Some(dblet.slug.as_str()) {
                " aria-current=\"page\""
            } else {
                ""
            };
            let unpin_form = if can_manage_pins {
                format!(
                    "<form method=\"post\" action=\"/view/{slug}/pin\">\
<input type=\"hidden\" name=\"pinned\" value=\"false\">\
<input type=\"hidden\" name=\"redirect\" value=\"home\">\
<button type=\"submit\" class=\"secondary\" aria-label=\"Unpin {label}\" title=\"Unpin from sidebar\">&times;</button>\
</form>"
                )
            } else {
                String::new()
            };
            group_items_html.push_str(&format!(
                "<div class=\"tsr-actions\">\
<a href=\"/view/{slug}\" hx-get=\"/view/{slug}\" hx-target=\"#tsr-stage\"{current} title=\"{label}\">{label}</a>\
{unpin_form}\
</div>\n"
            ));
        }
        nav_links.push_str(&format!(
            "<details{open_attr}>\n\
<summary><span>{safe_group}</span><span class=\"tsr-badge\">{count}</span></summary>\n\
<div>\n{group_items_html}</div>\n\
</details>\n"
        ));
    }

    if nav_links.is_empty() {
        nav_links.push_str("<p class=\"tsr-empty\">No pinned views yet.</p>\n");
    }

    let public_site_link = if org.frontend_active {
        "<a href=\"/public\">Public Front Page</a>\n"
    } else {
        ""
    };
    let admin_links = if claims.is_admin {
        format!(
            "<hr>\n\
{public_site_link}\
<a href=\"/_admin\">Admin Manager</a>\n\
<a href=\"/_admin/browser\">Admin DB Browser</a>\n\
<a href=\"/help\">User Guide</a>\n"
        )
    } else {
        format!(
            "<hr>\n\
{public_site_link}\
<a href=\"/help\">User Guide</a>\n"
        )
    };

    let areas_hint = if available_areas.is_empty() {
        "<small>Enter to send &middot; Shift+Enter newline &middot; Ctrl+K</small>".to_string()
    } else {
        let visible = available_areas.iter().take(4);
        let mut badges: String = visible
            .map(|a| format!("<span class=\"tsr-badge\">{}</span>", escape_html(a)))
            .collect::<Vec<_>>()
            .join(" ");
        if available_areas.len() > 4 {
            let extra = available_areas.len() - 4;
            let all_list = escape_html(&available_areas.join(", "));
            badges.push_str(&format!(
                " <span class=\"tsr-badge\" title=\"{all_list}\">+{extra} more</span>"
            ));
        }
        format!("<small>Ask about:</small> {badges}")
    };

    let has_prompt_bar = can_compile || claims.is_admin;
    let prompt_bar_html = if has_prompt_bar {
        format!(
            "<section id=\"tsr-prompt-bar\" aria-label=\"User floating prompt box\">\n\
<div data-tsr-history-panel hidden></div>\n\
<form hx-post=\"/prompt\" hx-target=\"#tsr-stage\" hx-indicator=\"#tsr-stage\" method=\"post\" action=\"/prompt\">\n\
<textarea name=\"prompt\" rows=\"2\" placeholder=\"Ask or speak in plain English, or type /view, /form, /ask, /find... (Up/Down for history · Alt+M for voice)\" required></textarea>\n\
<footer>\n\
<div class=\"tsr-actions\">\n\
<select name=\"mode\" aria-label=\"Prompt type\">\n\
<option value=\"auto\">Auto (or /cmd)</option>\n\
<option value=\"view\">/view Table / Dashboard</option>\n\
<option value=\"form\">/form Data Entry Form</option>\n\
<option value=\"ask\">/ask Quick Question</option>\n\
<option value=\"find\">/find Saved View</option>\n\
</select>\n\
{areas_hint}\n\
<span data-tsr-voice-status aria-live=\"polite\"></span>\n\
</div>\n\
<div class=\"tsr-actions\">\n\
<button type=\"button\" class=\"secondary\" data-tsr-history=\"toggle\" aria-expanded=\"false\" aria-label=\"Recent prompts (Alt+H)\" title=\"Recall recent prompts (Alt+H or Up/Down arrows)\">History</button>\n\
<button type=\"button\" class=\"secondary\" data-tsr-voice=\"toggle\" aria-pressed=\"false\" aria-label=\"Voice command (Alt+M)\" title=\"Speak a command (Alt+M)\"><svg width=\"14\" height=\"14\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><path d=\"M12 2a3 3 0 0 0-3 3v7a3 3 0 0 0 6 0V5a3 3 0 0 0-3-3Z\"/><path d=\"M19 10v2a7 7 0 0 1-14 0v-2\"/><line x1=\"12\" x2=\"12\" y1=\"19\" y2=\"22\"/></svg><span data-tsr-voice-label>Voice</span></button>\n\
<button type=\"submit\">Send &uarr;</button>\n\
</div>\n\
</footer>\n\
</form>\n\
</section>\n"
        )
    } else {
        String::new()
    };

    let readonly_badge = if !has_prompt_bar {
        " <span class=\"tsr-badge\" data-status=\"inactive\">Read-only</span>"
    } else {
        ""
    };
    let stage_attr = if !has_prompt_bar {
        " data-tsr-no-prompt"
    } else {
        ""
    };

    let onboarding_html = if stage_html.is_empty() && has_prompt_bar {
        let mut chips = String::new();
        if let Some(t1) = available_areas.first() {
            let st1 = escape_html(t1);
            chips.push_str(&format!(
                "<button type=\"button\" class=\"secondary\" data-tsr-fill-prompt=\"Show all {st1} in a sortable table\">Show all {st1}</button>\n\
<button type=\"button\" class=\"secondary\" data-tsr-fill-prompt=\"Add a new {st1} entry form\">New {st1} form</button>\n\
<button type=\"button\" class=\"secondary\" data-tsr-fill-prompt=\"Summary KPI dashboard for {st1}\">{st1} KPIs</button>\n"
            ));
        }
        chips.push_str("<button type=\"button\" class=\"secondary\" data-tsr-fill-prompt=\"/find \">/find saved view</button>\n");
        format!(
            "<div class=\"tsr-empty\" data-tsr-onboarding>\n\
<h2>What would you like to build or inspect?</h2>\n\
<p>Select a pinned view from the sidebar, click a starter prompt below, or type your own request.</p>\n\
<div class=\"tsr-actions\" data-tsr-center=\"1\">\n{chips}</div>\n\
</div>"
        )
    } else {
        "<div class=\"tsr-empty\"><p>Select a pinned view from the sidebar.</p></div>".to_string()
    };

    let stage_content = if stage_html.is_empty() {
        onboarding_html.as_str()
    } else {
        stage_html
    };

    let body = format!(
        "<div id=\"tsr-shell\">\n\
<aside id=\"tsr-sidebar\">\n\
<div>\n\
<div data-tsr-brand><span data-tsr-brand-mark>{mark}</span><div><h2>{org_name}</h2>{tagline}</div></div>\n\
<span class=\"tsr-badge\">{role_id}</span>{readonly_badge}\n\
</div>\n\
<nav id=\"tsr-nav\" aria-label=\"Workspace views\">\n\
{nav_links}\
{admin_links}\
</nav>\n\
<div>\n\
<small>{user_email}</small>\n\
<div class=\"tsr-actions\">\n\
<button type=\"button\" class=\"secondary\" data-tsr-theme=\"toggle\" aria-pressed=\"false\">Dark mode</button>\n\
<form method=\"post\" action=\"/logout\">\n\
<button type=\"submit\" class=\"secondary\">Sign out</button>\n\
</form>\n\
</div>\n\
</div>\n\
</aside>\n\
<div>\n\
{prompt_bar_html}\
<main id=\"tsr-stage\"{stage_attr}>\n\
{stage_content}\n\
</main>\n\
</div>\n\
</div>"
    );

    render_document_with_appearance(&org.org_name, &body, appearance)
}

/// Renders an end-user-safe Semantic Error banner (`.tsr-alert.tsr-alert-error`).
///
/// **Gate 5.1:** When `debug == false`, ONLY the sanitized title, plain-English explanation,
/// `Ref: TSR-XXXX` Trace ID, and optional one-click fix are emitted. The collapsible `<details>`
/// diagnostic drawer is rendered ONLY when `debug == true` AND `err.diagnostic.is_some()`.
pub fn render_sanitized_error_html(err: &SanitizedErrorResponse, debug: bool) -> String {
    let title = escape_html(&err.title);
    let explanation = escape_html(&err.explanation);
    let trace_id = escape_html(&err.trace_id);

    let mut out = format!(
        "<div class=\"tsr-alert tsr-alert-error\" role=\"alert\">\n\
<p class=\"tsr-actions\"><strong>{title}</strong> <span class=\"tsr-badge\">Ref: {trace_id}</span>\
<button type=\"button\" class=\"secondary\" data-tsr-copy=\"{trace_id}\" data-tsr-mini>Copy ID</button></p>\n\
<p>{explanation}</p>\n"
    );

    if let Some(fix) = &err.suggested_fix {
        let label = escape_html(&fix.label);
        if let Some(url) = &fix.action_url {
            let safe_url = escape_html(url);
            let method = fix.method.as_deref().unwrap_or("POST").to_ascii_uppercase();
            if method == "GET" {
                out.push_str(&format!(
                    "<div class=\"tsr-actions\"><a href=\"{safe_url}\" hx-get=\"{safe_url}\" hx-target=\"#tsr-stage\">{label}</a></div>\n"
                ));
            } else {
                let mut hidden_inputs = String::new();
                if let Some(fields) = &fix.fields {
                    for (k, v) in fields {
                        let val_str = match v {
                            serde_json::Value::String(s) => s.clone(),
                            other => other.to_string(),
                        };
                        hidden_inputs.push_str(&format!(
                            "<input type=\"hidden\" name=\"{}\" value=\"{}\">",
                            escape_html(k),
                            escape_html(&val_str)
                        ));
                    }
                }
                out.push_str(&format!(
                    "<form hx-post=\"{safe_url}\" hx-target=\"closest .tsr-alert\" hx-swap=\"outerHTML\" method=\"post\" action=\"{safe_url}\">{hidden_inputs}<button type=\"submit\">{label}</button></form>\n"
                ));
            }
        }
    }

    if debug {
        if let Some(diag) = &err.diagnostic {
            let err_code = escape_html(&diag.error_code);
            let raw_err = escape_html(&diag.raw_error);
            let sql_block = diag
                .failing_sql
                .as_deref()
                .map(|s| format!("<p><strong>SQL:</strong></p><pre>{}</pre>", escape_html(s)))
                .unwrap_or_default();
            let plan_block = diag
                .rewritten_plan
                .as_deref()
                .map(|p| {
                    format!(
                        "<p><strong>Rewritten RLS Plan:</strong></p><pre>{}</pre>",
                        escape_html(p)
                    )
                })
                .unwrap_or_default();
            let ddl_block = diag
                .table_ddl
                .as_deref()
                .map(|d| {
                    format!(
                        "<p><strong>Table DDL:</strong></p><pre>{}</pre>",
                        escape_html(d)
                    )
                })
                .unwrap_or_default();

            out.push_str(&format!(
                "<details>\n\
<summary>Debug Diagnostics ({trace_id} — {err_code})</summary>\n\
<p><strong>Raw Error:</strong></p><pre>{raw_err}</pre>\n\
{sql_block}{plan_block}{ddl_block}\
</details>\n"
            ));
        }
    }

    out.push_str("</div>");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_dblet(id: &str, slug: &str, sql: &str, html: &str) -> Dblet {
        Dblet {
            id: id.into(),
            slug: slug.into(),
            role_id: "finance_manager".into(),
            prompt_text: slug.replace('-', " "),
            bound_sql: sql.into(),
            html_template: html.into(),
            is_pinned: true,
            schema_version: 1,
            output_format: crate::contracts::DbletOutputFormat::Html,
            hit_count: 0,
        }
    }

    #[test]
    fn sidebar_groups_and_unpin_buttons_render_cleanly() {
        let d_inv = sample_dblet(
            "d1",
            "open-invoices",
            "SELECT id, amount FROM invoices",
            "<article class=\"tsr-card\"></article>",
        );
        let d_rcpt = sample_dblet(
            "d2",
            "record-cash-receipt",
            "SELECT id FROM invoices",
            "<form hx-post=\"/mutate/cash_receipts\"></form>",
        );
        let d_custom = sample_dblet(
            "d3",
            "vendor-report",
            "SELECT id FROM vendors",
            "<article class=\"tsr-card\"></article>",
        );

        let mut custom_groups = HashMap::new();
        custom_groups.insert("d3".into(), "Executive".into());

        assert_eq!(resolve_dblet_group(&d_inv, &custom_groups), "Invoices");
        assert_eq!(
            resolve_dblet_group(&d_rcpt, &custom_groups),
            "Cash Receipts"
        );
        assert_eq!(resolve_dblet_group(&d_custom, &custom_groups), "Executive");

        let claims = SessionClaims {
            user_id: "u1".into(),
            email: "fm@acme.test".into(),
            role_id: "finance_manager".into(),
            is_admin: false,
            custom: HashMap::new(),
        };
        let html = render_shell(
            &OrgSettings::default(),
            &ThemeAppearance::default(),
            &claims,
            &[d_inv, d_rcpt, d_custom],
            &custom_groups,
            true,
            &[],
            "",
            None,
        );
        assert!(html.contains("<summary><span>Invoices</span>"));
        assert!(html.contains("<summary><span>Cash Receipts</span>"));
        assert!(html.contains("<summary><span>Executive</span>"));
        assert!(html.contains("action=\"/view/open-invoices/pin\""));
        assert!(html.contains("name=\"pinned\" value=\"false\""));
    }
}
