//! HTML views for the Admin Manager (`/_admin`).
//! Zero inline scripts or styles; strictly CSP `default-src 'self'; script-src 'self'; object-src 'none';` compliant.

use crate::contracts::{DatabaseSchema, Dblet, OrgSettings, RlsPolicy, Role, User};
use crate::schema::SchemaTemplate;
use crate::server::html::{escape_html, render_document_with_appearance};
use crate::settings::{
    ApiKeyRecord, CronJobConfig, NetworkRulesConfig, PublicHomeConfig, PublicViewConfig,
    PublicViewKind, ThemeAppearance, UserUiCustomizationPolicy, WebPluginsConfig,
    WebhookTriggerConfig, PUBLIC_HOME_TEMPLATES, THEME_PRESETS,
};

/// Flight 2 per-DB extensions surfaced in the Admin Manager dashboard.
#[derive(Debug, Default)]
pub struct AdminDashboardExtras {
    pub dblets: Vec<Dblet>,
    pub public_home: PublicHomeConfig,
    pub public_views: Vec<PublicViewConfig>,
    pub plugins: WebPluginsConfig,
    pub crons: Vec<CronJobConfig>,
    pub user_ui_policy: UserUiCustomizationPolicy,
    pub api_keys: Vec<ApiKeyRecord>,
    pub webhooks: Vec<WebhookTriggerConfig>,
    pub network_rules: NetworkRulesConfig,
}

/// Shared top navigation for `/_admin` and `/_admin/browser`.
pub fn render_admin_nav(active: &str) -> String {
    let items = [
        ("/", "Workspace", "home"),
        ("/_admin", "Admin Manager", "admin"),
        ("/_admin/browser", "DB Browser", "browser"),
        ("/_admin/browser/sql", "SQL Console", "sql"),
        ("/_admin/browser/dblets", "DBlets", "dblets"),
        ("/_admin/browser/policies", "RLS Policies", "policies"),
        ("/_admin/browser/audit", "Audit & Trace IDs", "audit"),
        ("/help", "User Guide", "help"),
    ];
    let mut links = String::new();
    for (href, label, key) in items {
        let current = if active == key {
            " aria-current=\"page\""
        } else {
            ""
        };
        links.push_str(&format!("<a href=\"{href}\"{current}>{label}</a>\n"));
    }

    format!(
        "<aside id=\"tsr-sidebar\">\n\
<div><h2>Tessera Admin</h2><span class=\"tsr-badge\">Plane A</span></div>\n\
<nav id=\"tsr-nav\" aria-label=\"Admin navigation\">\n\
{links}\
</nav>\n\
<div class=\"tsr-actions\">\n\
<button type=\"button\" class=\"secondary\" data-tsr-theme=\"toggle\" aria-pressed=\"false\">Dark mode</button>\n\
<form method=\"post\" action=\"/logout\">\n\
<button type=\"submit\" class=\"secondary\">Sign out</button>\n\
</form>\n\
</div>\n\
</aside>\n\
<section id=\"tsr-prompt-bar\" aria-label=\"Admin floating command box\">\n\
<div data-tsr-history-panel hidden></div>\n\
<form hx-post=\"/_admin/command\" hx-target=\"#tsr-stage\" hx-swap=\"afterbegin\" hx-indicator=\"#tsr-stage\" method=\"post\" action=\"/_admin/command\">\n\
<textarea name=\"prompt\" rows=\"2\" placeholder=\"Ask or speak Admin command: /sql, /schema, /template, /search, /audit, /view... (Up/Down history · Alt+M voice)\" required></textarea>\n\
<footer>\n\
<div class=\"tsr-actions\">\n\
<select name=\"mode\" aria-label=\"Admin command type\">\n\
<option value=\"auto\">Auto (or /cmd)</option>\n\
<option value=\"schema\">/schema Draft Table</option>\n\
<option value=\"template\">/template ERP/HMS</option>\n\
<option value=\"sql\">/sql Run SQL</option>\n\
<option value=\"search\">/search Everything</option>\n\
<option value=\"audit\">/audit Trace ID</option>\n\
<option value=\"view\">/view Compile View</option>\n\
</select>\n\
<span class=\"tsr-badge\">/schema</span> <span class=\"tsr-badge\">/template</span> <span class=\"tsr-badge\">/sql</span> <span class=\"tsr-badge\">/search</span> <span class=\"tsr-badge\">/audit</span>\n\
<span data-tsr-voice-status aria-live=\"polite\"></span>\n\
</div>\n\
<div class=\"tsr-actions\">\n\
<button type=\"button\" class=\"secondary\" data-tsr-history=\"toggle\" aria-expanded=\"false\" aria-label=\"Recent admin commands (Alt+H)\" title=\"Recall recent admin commands (Alt+H or Up/Down arrows)\">History</button>\n\
<button type=\"button\" class=\"secondary\" data-tsr-voice=\"toggle\" aria-pressed=\"false\" aria-label=\"Voice command (Alt+M)\" title=\"Speak an Admin command (Alt+M)\"><svg width=\"14\" height=\"14\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><path d=\"M12 2a3 3 0 0 0-3 3v7a3 3 0 0 0 6 0V5a3 3 0 0 0-3-3Z\"/><path d=\"M19 10v2a7 7 0 0 1-14 0v-2\"/><line x1=\"12\" x2=\"12\" y1=\"19\" y2=\"22\"/></svg><span data-tsr-voice-label>Voice</span></button>\n\
<button type=\"submit\">Run &uarr;</button>\n\
</div>\n\
</footer>\n\
</form>\n\
</section>"
    )
}

/// Renders the Admin Manager dashboard (`GET /_admin`).
#[allow(clippy::too_many_arguments)]
pub fn render_admin_dashboard(
    org: &OrgSettings,
    appearance: &ThemeAppearance,
    schema: &DatabaseSchema,
    roles: &[Role],
    users: &[User],
    policies: &[RlsPolicy],
    templates: &[SchemaTemplate],
    extras: &AdminDashboardExtras,
    drafted_ddl: Option<&str>,
    flash: Option<&str>,
    error: Option<&str>,
) -> String {
    render_admin_dashboard_ex(
        org,
        appearance,
        schema,
        roles,
        users,
        policies,
        templates,
        extras,
        drafted_ddl,
        flash,
        error,
        "setup",
        None,
    )
}

/// Renders the Admin Manager dashboard (`GET /_admin`) with explicit active tab and optional one-time secret banner.
#[allow(clippy::too_many_arguments)]
pub fn render_admin_dashboard_ex(
    org: &OrgSettings,
    appearance: &ThemeAppearance,
    schema: &DatabaseSchema,
    roles: &[Role],
    users: &[User],
    policies: &[RlsPolicy],
    templates: &[SchemaTemplate],
    extras: &AdminDashboardExtras,
    drafted_ddl: Option<&str>,
    flash: Option<&str>,
    error: Option<&str>,
    active_tab: &str,
    secret_banner: Option<(&str, &str)>,
) -> String {
    let sidebar = render_admin_nav("admin");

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
    let secret_html = secret_banner
        .map(|(lbl, sec)| {
            let elbl = escape_html(lbl);
            let esec = escape_html(sec);
            format!(
                "<div class=\"tsr-alert\" data-tsr-secret-banner role=\"status\">\
<strong>{elbl}</strong> (copy now &mdash; shown once): \
<div class=\"tsr-actions\"><code>{esec}</code> \
<button type=\"button\" class=\"secondary\" data-tsr-copy=\"{esec}\">Copy Secret</button></div></div>\n"
            )
        })
        .unwrap_or_default();

    // Inference defaults
    let inf_provider = org
        .inference
        .as_ref()
        .map(|i| i.provider.as_str())
        .unwrap_or("ollama");
    let inf_url = org
        .inference
        .as_ref()
        .map(|i| i.base_url.as_str())
        .unwrap_or("http://127.0.0.1:11434/v1");
    let inf_model = org
        .inference
        .as_ref()
        .map(|i| i.model.as_str())
        .unwrap_or("qwen2.5-coder:7b");
    let inf_timeout = org.inference.as_ref().map(|i| i.timeout_secs).unwrap_or(30);

    // Schema summary
    let lock_status = if schema.locked { "active" } else { "pending" };
    let lock_label = if schema.locked { "Locked" } else { "Unlocked" };
    let mut tables_list = String::new();
    for tbl in &schema.tables {
        let name = escape_html(&tbl.name);
        let col_count = tbl.columns.len();
        tables_list.push_str(&format!(
            "<tr><td><a href=\"/_admin/browser/table/{name}\">{name}</a></td><td>{col_count}</td><td>{}</td><td>{}</td></tr>\n",
            tbl.foreign_keys.len(),
            tbl.check_constraints.len()
        ));
    }
    if tables_list.is_empty() {
        tables_list.push_str("<tr><td colspan=\"4\">No user tables defined yet.</td></tr>\n");
    }

    // Roles table with inline Edit (check/uncheck tables & permissions on existing roles)
    let mut roles_rows = String::new();
    for r in roles {
        let rid = escape_html(&r.id);
        let rname = escape_html(&r.name);
        let has_star = r.allowed_tables.iter().any(|t| t == "*");
        let mut table_checks = String::new();
        for tbl in &schema.tables {
            let tname = escape_html(&tbl.name);
            let checked = if has_star
                || r.allowed_tables
                    .iter()
                    .any(|a| a.eq_ignore_ascii_case(&tbl.name))
            {
                " checked"
            } else {
                ""
            };
            table_checks.push_str(&format!(
                "<label><input type=\"checkbox\" name=\"allowed_table\" value=\"{tname}\"{checked}> {tname}</label>"
            ));
        }
        // Preserve any extra/wildcard entries not currently in schema.tables
        let extra_tables: Vec<String> = r
            .allowed_tables
            .iter()
            .filter(|a| *a == "*" || !schema.tables.iter().any(|t| t.name.eq_ignore_ascii_case(a)))
            .cloned()
            .collect();
        let extra_val = escape_html(&extra_tables.join(", "));
        let w_chk = if r.can_write { " checked" } else { "" };
        let c_chk = if r.can_compile_dblets { " checked" } else { "" };
        let m_chk = if r.can_use_mcp { " checked" } else { "" };

        roles_rows.push_str(&format!(
            "<tr>\
<td><code>{rid}</code></td>\
<td>{rname}</td>\
<td>{}</td>\
<td>{}</td>\
<td>{}</td>\
<td>{}</td>\
<td>\
<details><summary>Edit</summary>\
<form method=\"post\" action=\"/_admin/roles\">\
<input type=\"hidden\" name=\"id\" value=\"{rid}\">\
<label>Display Name<input type=\"text\" name=\"name\" value=\"{rname}\" required></label>\
<div class=\"tsr-actions\">{table_checks}</div>\
<label>Additional / Wildcard Tables (comma-separated, e.g. <code>*</code>)<input type=\"text\" name=\"allowed_tables\" value=\"{extra_val}\" placeholder=\"optional\"></label>\
<div class=\"tsr-actions\">\
<label><input type=\"checkbox\" name=\"can_write\" value=\"true\"{w_chk}> Can Write</label>\
<label><input type=\"checkbox\" name=\"can_compile_dblets\" value=\"true\"{c_chk}> Can Compile DBlets</label>\
<label><input type=\"checkbox\" name=\"can_use_mcp\" value=\"true\"{m_chk}> Can Use MCP</label>\
<button type=\"submit\">Update Role</button>\
</div>\
</form>\
</details>\
</td>\
</tr>\n",
            escape_html(&r.allowed_tables.join(", ")),
            r.can_write,
            r.can_compile_dblets,
            r.can_use_mcp
        ));
    }
    if roles_rows.is_empty() {
        roles_rows.push_str("<tr><td colspan=\"7\">No custom roles yet.</td></tr>\n");
    }

    let mut new_role_table_checks = String::new();
    for tbl in &schema.tables {
        let tname = escape_html(&tbl.name);
        new_role_table_checks.push_str(&format!(
            "<label><input type=\"checkbox\" name=\"allowed_table\" value=\"{tname}\"> {tname}</label>"
        ));
    }

    // Users table (NEVER expose password hashes)
    let mut users_rows = String::new();
    for u in users {
        let status = if u.active { "active" } else { "inactive" };
        users_rows.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td>{}</td><td><span class=\"tsr-badge\" data-status=\"{status}\">{status}</span></td></tr>\n",
            escape_html(&u.email),
            escape_html(&u.role_id),
            u.is_admin,
        ));
    }

    // Policies table
    let mut pol_rows = String::new();
    for p in policies {
        pol_rows.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{:?}</td><td><code>{}</code></td><td><code>{}</code></td></tr>\n",
            escape_html(&p.id),
            escape_html(&p.table_name),
            escape_html(&p.role_id),
            p.operation,
            escape_html(&p.using_expr),
            escape_html(p.check_expr.as_deref().unwrap_or("-"))
        ));
    }
    if pol_rows.is_empty() {
        pol_rows.push_str("<tr><td colspan=\"6\">No RLS policies configured.</td></tr>\n");
    }

    let frontend_checked = if org.frontend_active { " checked" } else { "" };

    // Opt-in ERP & HMS table templates (discovered dynamically from packs/templates/*.sql)
    let mut role_options = String::from("<option value=\"\">(Admin only — assign later)</option>");
    for r in roles {
        if r.id != "admin" {
            let rid = escape_html(&r.id);
            let rname = escape_html(&r.name);
            role_options.push_str(&format!("<option value=\"{rid}\">{rname} ({rid})</option>"));
        }
    }

    let mut template_rows = String::new();
    for tpl in templates {
        let tid = escape_html(&tpl.id);
        let tcat = escape_html(&tpl.category);
        let ttitle = escape_html(&tpl.title);
        let tdesc = escape_html(&tpl.description);
        let ttables = escape_html(&tpl.tables.join(", "));
        template_rows.push_str(&format!(
            "<tr>\n\
<td><span class=\"tsr-badge\">{tcat}</span></td>\n\
<td><strong>{ttitle}</strong><br><small>{tdesc}</small></td>\n\
<td><code>{ttables}</code></td>\n\
<td>\n\
<form method=\"post\" action=\"/_admin/schema/template\">\n\
<input type=\"hidden\" name=\"template_id\" value=\"{tid}\">\n\
<select name=\"grant_role\">{role_options}</select>\n\
<button type=\"submit\">Import</button>\n\
</form>\n\
</td>\n\
</tr>\n"
        ));
    }
    let templates_section = if template_rows.is_empty() {
        String::new()
    } else {
        format!(
            "<details>\n\
<summary>Import Ready-Made ERP &amp; HMS Table Templates ({} available — zero SQL required)</summary>\n\
<div data-tsr-table-wrap><table><thead><tr><th>Domain</th><th>Template</th><th>Tables</th><th>Import &amp; Grant Role</th></tr></thead><tbody>\n\
{template_rows}\
</tbody></table></div>\n\
</details>\n",
            templates.len()
        )
    };

    let mut preset_cards = String::new();
    let mut preset_options = String::new();
    for p in THEME_PRESETS {
        let is_active = appearance.preset.eq_ignore_ascii_case(p.id);
        let sel = if is_active { " selected" } else { "" };
        let badge = if is_active {
            "<span class=\"tsr-badge\" data-status=\"active\">Active</span>"
        } else if p.default_mode == "dark" {
            "<span class=\"tsr-badge\">Dark</span>"
        } else {
            "<span class=\"tsr-badge\">Light</span>"
        };
        let pid = escape_html(p.id);
        let pname = escape_html(p.name);
        let pdesc = escape_html(p.description);
        let pmode = escape_html(p.default_mode);
        preset_options.push_str(&format!("<option value=\"{pid}\"{sel}>{pname}</option>"));
        preset_cards.push_str(&format!(
            "<div class=\"tsr-card\">\n\
<div class=\"tsr-actions\"><strong>{pname}</strong> {badge}</div>\n\
<p><small>{pdesc}</small></p>\n\
<form method=\"post\" action=\"/_admin/settings\" data-tsr-clear-theme-pref=\"1\">\n\
<input type=\"hidden\" name=\"apply_preset\" value=\"{pid}\">\n\
<input type=\"hidden\" name=\"preset\" value=\"{pid}\">\n\
<input type=\"hidden\" name=\"color_mode\" value=\"{pmode}\">\n\
<button type=\"submit\" class=\"secondary\">Apply Template</button>\n\
</form>\n\
</div>\n"
        ));
    }

    let mode_light = if appearance.color_mode == "light" {
        " selected"
    } else {
        ""
    };
    let mode_dark = if appearance.color_mode == "dark" {
        " selected"
    } else {
        ""
    };
    let mode_auto = if appearance.color_mode == "auto" {
        " selected"
    } else {
        ""
    };
    let layout_sidebar = if appearance.layout_mode == "sidebar" {
        " selected"
    } else {
        ""
    };
    let layout_topnav = if appearance.layout_mode == "topnav" {
        " selected"
    } else {
        ""
    };
    let layout_compact = if appearance.layout_mode == "compact" {
        " selected"
    } else {
        ""
    };
    let brand_tagline = escape_html(appearance.brand_tagline.as_deref().unwrap_or(""));

    let ddl_prefill = escape_html(drafted_ddl.unwrap_or(""));

    // Section 7: Public Forms & Reports + Per-DB Web Plugins
    let mut pub_rows = String::new();
    for pv in &extras.public_views {
        let pslug = escape_html(&pv.slug);
        let ptitle = escape_html(&pv.title);
        let pkind = if pv.kind == PublicViewKind::Form {
            "Form (INSERT-only)"
        } else {
            "Report (Read-only)"
        };
        let target = pv.target_table.as_deref().unwrap_or(pv.dblet_id.as_str());
        let cap = pv
            .max_submissions
            .map(|m| format!("{}/{m}", pv.submissions_count))
            .unwrap_or_else(|| format!("{}", pv.submissions_count));
        let exp = pv.expires_at.as_deref().unwrap_or("-");
        pub_rows.push_str(&format!(
            "<tr><td><div class=\"tsr-actions\"><a href=\"/public/{pslug}\" target=\"_blank\">/public/{pslug}</a>\
<button type=\"button\" class=\"secondary\" data-tsr-copy=\"/public/{pslug}\" data-tsr-copy-origin=\"1\" data-tsr-mini>Copy URL</button></div></td>\
<td>{ptitle}</td><td><span class=\"tsr-badge\">{pkind}</span></td>\
<td><code>{}</code></td><td>{cap}</td><td>{}</td>\
<td><form method=\"post\" action=\"/_admin/public/{pslug}/delete\" data-tsr-confirm=\"Unpublish /public/{pslug}? Visitors will immediately get 404.\"><button type=\"submit\" class=\"secondary\" data-tsr-danger>Unpublish</button></form></td></tr>\n",
            escape_html(target),
            escape_html(exp),
        ));
    }
    if pub_rows.is_empty() {
        pub_rows.push_str("<tr><td colspan=\"7\">No public forms or reports published for this database yet.</td></tr>\n");
    }

    let mut pub_table_opts =
        String::from("<option value=\"\">(Select table for Public Form)</option>");
    for tbl in &schema.tables {
        let t = escape_html(&tbl.name);
        pub_table_opts.push_str(&format!("<option value=\"{t}\">{t}</option>"));
    }
    let mut pub_dblet_opts =
        String::from("<option value=\"\">(Select compiled DBlet for Public Report)</option>");
    for d in &extras.dblets {
        let id = escape_html(&d.id);
        let label = escape_html(&format!(
            "{} (/{})",
            d.prompt_text.chars().take(40).collect::<String>(),
            d.slug
        ));
        pub_dblet_opts.push_str(&format!("<option value=\"{id}\">{label}</option>"));
    }

    let pl = &extras.plugins;
    let chk = |b: bool| if b { " checked" } else { "" };
    let secret_ph = |s: &str| {
        if s.trim().is_empty() {
            "Not configured"
        } else {
            "•••••••• (saved — leave blank to keep)"
        }
    };

    // Public Front Page Studio (4 zero-code layout templates + optional compile-once AI enhancement)
    let home = &extras.public_home;
    let mut home_tpl_opts = String::new();
    for tpl in PUBLIC_HOME_TEMPLATES {
        let sel = if home.template.eq_ignore_ascii_case(tpl.id) {
            " selected"
        } else {
            ""
        };
        home_tpl_opts.push_str(&format!(
            "<option value=\"{}\"{sel}>{} &mdash; {}</option>",
            escape_html(tpl.id),
            escape_html(tpl.name),
            escape_html(tpl.description)
        ));
    }
    let mut feat_slug_checks = String::new();
    for pv in &extras.public_views {
        if !pv.active {
            continue;
        }
        let s = escape_html(&pv.slug);
        let t = escape_html(&pv.title);
        let checked = if home
            .featured_public_slugs
            .iter()
            .any(|x| x.eq_ignore_ascii_case(&pv.slug))
        {
            " checked"
        } else {
            ""
        };
        feat_slug_checks.push_str(&format!(
            "<label><input type=\"checkbox\" name=\"featured_slug\" value=\"{s}\"{checked}> {t} (<code>/public/{s}</code>)</label>"
        ));
    }
    if feat_slug_checks.is_empty() {
        feat_slug_checks.push_str("<small>Publish a Public Form or Public Report below to embed it directly on your front page.</small>");
    }
    let f_at = |idx: usize| home.features.get(idx);
    let mut feat_inputs = String::new();
    for idx in 0..3 {
        let n = idx + 1;
        let ft = escape_html(f_at(idx).map(|f| f.title.as_str()).unwrap_or(""));
        let fd = escape_html(f_at(idx).map(|f| f.description.as_str()).unwrap_or(""));
        let fl = escape_html(
            f_at(idx)
                .and_then(|f| f.link_label.as_deref())
                .unwrap_or(""),
        );
        let fu = escape_html(f_at(idx).and_then(|f| f.link_url.as_deref()).unwrap_or(""));
        feat_inputs.push_str(&format!(
            "<div class=\"tsr-grid\">\
<label>Card {n} Title<input type=\"text\" name=\"f{n}_title\" value=\"{ft}\" placeholder=\"Feature heading\"></label>\
<label>Card {n} Description<input type=\"text\" name=\"f{n}_desc\" value=\"{fd}\" placeholder=\"Short description\"></label>\
<label>Card {n} Link Label (optional)<input type=\"text\" name=\"f{n}_link_label\" value=\"{fl}\" placeholder=\"e.g. Open Form\"></label>\
<label>Card {n} Link URL (optional)<input type=\"text\" name=\"f{n}_link_url\" value=\"{fu}\" placeholder=\"e.g. /public/contact-us\"></label>\
</div>\n"
        ));
    }
    let home_status_badge = if org.frontend_active {
        "<span class=\"tsr-badge\" data-status=\"active\">Live on /</span>"
    } else {
        "<span class=\"tsr-badge\" data-status=\"pending\">Preview Only (/public)</span>"
    };
    let ai_home_status = if home.ai_enhanced_html.is_some() {
        format!(
            "<div class=\"tsr-alert\">AI-enhanced Theme Contract v1 front page is active (&lt;5ms cached, 0 runtime LLM tokens). Prompt: <em>{}</em></div>\
<form method=\"post\" action=\"/_admin/public-home/reset-ai\" data-tsr-confirm=\"Discard AI-enhanced front page HTML and revert to structured template?\"><button type=\"submit\" class=\"secondary\" data-tsr-danger>Reset to Structured Layout Template</button></form>\n",
            escape_html(home.ai_prompt_used.as_deref().unwrap_or(""))
        )
    } else {
        String::new()
    };

    let public_home_studio_html = format!(
        "<div class=\"tsr-card\" id=\"public-home-studio\">\n\
<div class=\"tsr-actions\"><h3>Public Front Page Studio</h3> {home_status_badge} <a href=\"/public\" target=\"_blank\">Preview Front Page (/public) &rarr;</a></div>\n\
<p><small>Choose a zero-code layout template styled by your active Theme Studio preset, embed any published Public Form or &lt;5ms Report right on the front page, or enhance it once with AI. Flip <strong>Enable Public Front Page on /</strong> ON to serve it to visitors on <code>/</code> (team login stays at <code>/login</code>, workspace at <code>/app</code>).</small></p>\n\
{ai_home_status}\
<form method=\"post\" action=\"/_admin/public-home\">\n\
<div class=\"tsr-grid\">\n\
<label>Layout Template<select name=\"template\">{home_tpl_opts}</select></label>\n\
<label>Hero Eyebrow Badge<input type=\"text\" name=\"eyebrow\" value=\"{}\" placeholder=\"e.g. Public Portal\"></label>\n\
<label>Hero Headline (blank = Org Name)<input type=\"text\" name=\"hero_title\" value=\"{}\" placeholder=\"e.g. Welcome to Idlelo Ltd\"></label>\n\
<label>Hero Subtitle<input type=\"text\" name=\"hero_subtitle\" value=\"{}\" placeholder=\"Short value proposition...\"></label>\n\
<label>Primary Button Label<input type=\"text\" name=\"primary_cta_label\" value=\"{}\" placeholder=\"e.g. Submit a Request\"></label>\n\
<label>Primary Button URL<input type=\"text\" name=\"primary_cta_url\" value=\"{}\" placeholder=\"e.g. /public/contact-us or /login\"></label>\n\
<label>Secondary Button Label (optional)<input type=\"text\" name=\"secondary_cta_label\" value=\"{}\" placeholder=\"e.g. Team Sign in\"></label>\n\
<label>Secondary Button URL (optional)<input type=\"text\" name=\"secondary_cta_url\" value=\"{}\" placeholder=\"/login\"></label>\n\
<label>Footer Text<input type=\"text\" name=\"footer_text\" value=\"{}\" placeholder=\"© 2026 Your Organization\"></label>\n\
</div>\n\
<details><summary>Edit Highlight / Feature Cards (up to 3)</summary>\n{feat_inputs}</details>\n\
<div class=\"tsr-actions\"><small>Embed Directly on Front Page:</small> {feat_slug_checks}</div>\n\
<div class=\"tsr-actions\">\n\
<label><input type=\"checkbox\" name=\"show_public_directory\" value=\"true\"{}> Auto-list all published /public/* links</label>\n\
<label><input type=\"checkbox\" name=\"frontend_active\" value=\"true\"{}> Enable Public Front Page on <code>/</code></label>\n\
<button type=\"submit\">Save Public Front Page</button>\n\
</div>\n\
</form>\n\
<details><summary>Optional: Enhance Front Page Layout with AI Prompt (Compile Once, &lt;5ms Serve)</summary>\n\
<form method=\"post\" action=\"/_admin/public-home/enhance\">\n\
<label>Describe the custom front-page look &amp; sections you want (AST-validated against Theme Contract v1)\
<input type=\"text\" name=\"prompt\" placeholder=\"e.g. Create a welcoming logistics portal landing page with a 3-step onboarding guide and CTA to /public/vendor-intake\" required></label>\n\
<div class=\"tsr-actions\"><button type=\"submit\" class=\"secondary\">Enhance Front Page with AI</button></div>\n\
</form>\n\
</details>\n\
</div>\n<hr>\n",
        escape_html(&home.eyebrow),
        escape_html(&home.hero_title),
        escape_html(&home.hero_subtitle),
        escape_html(&home.primary_cta_label),
        escape_html(&home.primary_cta_url),
        escape_html(&home.secondary_cta_label),
        escape_html(&home.secondary_cta_url),
        escape_html(&home.footer_text),
        chk(home.show_public_directory),
        chk(org.frontend_active),
    );

    let section_7_html = format!(
        "<article id=\"public-plugins\">\n\
<h2>7. Public Front Page, Public Forms/Reports &amp; Per-DB Web Plugins (_ai_plugins)</h2>\n\
{public_home_studio_html}\
<h3>Published Public Forms &amp; Reports (/public/{{slug}})</h3>\n\
<p><small>Public Forms bind to anonymous <code>INSERT</code>-only Plane A routes (zero <code>SELECT</code> access). Public Reports render cached DBlets in &lt;5ms. All plugins below are scoped strictly to this <code>.tsr</code> database.</small></p>\n\
<div data-tsr-table-wrap><table><thead><tr><th>Public URL</th><th>Title</th><th>Type</th><th>Target</th><th>Responses</th><th>Expires</th><th>Action</th></tr></thead><tbody>\n\
{pub_rows}\
</tbody></table></div>\n\
<h3>Publish Public Form or Public Report</h3>\n\
<form method=\"post\" action=\"/_admin/public\">\n\
<div class=\"tsr-grid\">\n\
<label>Type<select name=\"kind\"><option value=\"form\">Public Form (Anonymous INSERT-only)</option><option value=\"report\">Public Report (Read-only DBlet)</option></select></label>\n\
<label>Public Slug<input type=\"text\" name=\"slug\" placeholder=\"e.g. contact-us or q4-summary\" required></label>\n\
<label>Display Title<input type=\"text\" name=\"title\" placeholder=\"e.g. Vendor Onboarding Form\" required></label>\n\
<label>Target Table (for Forms)<select name=\"target_table\">{pub_table_opts}</select></label>\n\
<label>Compiled DBlet (for Reports)<select name=\"dblet_id\">{pub_dblet_opts}</select></label>\n\
<label>Max Submissions (optional)<input type=\"number\" name=\"max_submissions\" min=\"1\" placeholder=\"Unlimited\"></label>\n\
<label>Expires At (YYYY-MM-DD, optional)<input type=\"text\" name=\"expires_at\" placeholder=\"2026-12-31\"></label>\n\
<label>Success Message (optional)<input type=\"text\" name=\"success_message\" placeholder=\"Thank you! Your entry was saved.\"></label>\n\
</div>\n\
<div class=\"tsr-actions\">\n\
<label><input type=\"checkbox\" name=\"require_bot_guard\" value=\"true\"> Require Bot Guard (Turnstile / hCaptcha)</label>\n\
<button type=\"submit\">Publish Public Link</button>\n\
</div>\n\
</form>\n\
<hr>\n\
<h3>Opt-In Web Plugins (Per Database)</h3>\n\
<form method=\"post\" action=\"/_admin/plugins\">\n\
<details open><summary>Bot Guard (Cloudflare Turnstile / hCaptcha)</summary>\n\
<div class=\"tsr-grid\">\n\
<label><input type=\"checkbox\" name=\"bot_enabled\" value=\"true\"{}> Enable Bot Guard</label>\n\
<label>Provider<input type=\"text\" name=\"bot_provider\" value=\"{}\" placeholder=\"turnstile or hcaptcha\"></label>\n\
<label>Site Key<input type=\"text\" name=\"bot_site_key\" value=\"{}\"></label>\n\
<label>Secret Key<input type=\"password\" name=\"bot_secret_key\" placeholder=\"{}\"></label>\n\
</div>\n\
<div class=\"tsr-actions\">\n\
<label><input type=\"checkbox\" name=\"bot_protect_public_forms\" value=\"true\"{}> Auto-protect Public Forms</label>\n\
<label><input type=\"checkbox\" name=\"bot_protect_login\" value=\"true\"{}> Protect Login Page</label>\n\
</div>\n\
</details>\n\
<details><summary>OAuth / SSO Login (Google / GitHub / OIDC)</summary>\n\
<div class=\"tsr-grid\">\n\
<label><input type=\"checkbox\" name=\"oauth_enabled\" value=\"true\"{}> Enable OAuth Login</label>\n\
<label>Provider<input type=\"text\" name=\"oauth_provider\" value=\"{}\" placeholder=\"google, github, or oidc\"></label>\n\
<label>Client ID<input type=\"text\" name=\"oauth_client_id\" value=\"{}\"></label>\n\
<label>Client Secret<input type=\"password\" name=\"oauth_client_secret\" placeholder=\"{}\"></label>\n\
<label>Redirect URI<input type=\"url\" name=\"oauth_redirect_uri\" value=\"{}\" placeholder=\"http://127.0.0.1:8090/auth/oauth/callback\"></label>\n\
<label>Auto-Provision Default Role (optional)<input type=\"text\" name=\"oauth_default_role_id\" value=\"{}\" placeholder=\"Leave blank to require pre-created user\"></label>\n\
</div>\n\
</details>\n\
<details><summary>Outbound Email &amp; Messaging Gateways (Resend / SMTP Relay / Twilio / WhatsApp)</summary>\n\
<div class=\"tsr-grid\">\n\
<label><input type=\"checkbox\" name=\"email_enabled\" value=\"true\"{}> Enable Email Gateway</label>\n\
<label>Email Provider<input type=\"text\" name=\"email_provider\" value=\"{}\" placeholder=\"resend or webhook\"></label>\n\
<label>Email Endpoint URL<input type=\"url\" name=\"email_endpoint_url\" value=\"{}\" placeholder=\"https://api.resend.com/emails\"></label>\n\
<label>Email API Key<input type=\"password\" name=\"email_api_key\" placeholder=\"{}\"></label>\n\
<label>From Address<input type=\"email\" name=\"email_from_email\" value=\"{}\" placeholder=\"ops@yourdomain.com\"></label>\n\
<label><input type=\"checkbox\" name=\"msg_enabled\" value=\"true\"{}> Enable Messaging Gateway</label>\n\
<label>Messaging Provider<input type=\"text\" name=\"msg_provider\" value=\"{}\" placeholder=\"webhook, twilio, whatsapp\"></label>\n\
<label>Messaging Endpoint URL<input type=\"url\" name=\"msg_endpoint_url\" value=\"{}\"></label>\n\
<label>Messaging API Key<input type=\"password\" name=\"msg_api_key\" placeholder=\"{}\"></label>\n\
<label>Sender ID<input type=\"text\" name=\"msg_sender_id\" value=\"{}\"></label>\n\
</div>\n\
</details>\n\
<details><summary>Payment Gateway (Stripe / Flutterwave)</summary>\n\
<div class=\"tsr-grid\">\n\
<label><input type=\"checkbox\" name=\"pay_enabled\" value=\"true\"{}> Enable Payment Gateway</label>\n\
<label>Provider<input type=\"text\" name=\"pay_provider\" value=\"{}\" placeholder=\"stripe or flutterwave\"></label>\n\
<label>Public Key<input type=\"text\" name=\"pay_public_key\" value=\"{}\"></label>\n\
<label>Secret Key<input type=\"password\" name=\"pay_secret_key\" placeholder=\"{}\"></label>\n\
<label>Webhook Secret<input type=\"password\" name=\"pay_webhook_secret\" placeholder=\"{}\"></label>\n\
</div>\n\
</details>\n\
<div class=\"tsr-actions\"><button type=\"submit\">Save Per-DB Plugins</button></div>\n\
</form>\n\
</article>\n",
        chk(pl.bot_guard.enabled),
        escape_html(&pl.bot_guard.provider),
        escape_html(&pl.bot_guard.site_key),
        secret_ph(&pl.bot_guard.secret_key),
        chk(pl.bot_guard.protect_public_forms),
        chk(pl.bot_guard.protect_login),
        chk(pl.oauth.enabled),
        escape_html(&pl.oauth.provider),
        escape_html(&pl.oauth.client_id),
        secret_ph(&pl.oauth.client_secret),
        escape_html(&pl.oauth.redirect_uri),
        escape_html(&pl.oauth.default_role_id),
        chk(pl.email.enabled),
        escape_html(&pl.email.provider),
        escape_html(&pl.email.endpoint_url),
        secret_ph(&pl.email.api_key),
        escape_html(&pl.email.from_email),
        chk(pl.messaging.enabled),
        escape_html(&pl.messaging.provider),
        escape_html(&pl.messaging.endpoint_url),
        secret_ph(&pl.messaging.api_key),
        escape_html(&pl.messaging.sender_id),
        chk(pl.payments.enabled),
        escape_html(&pl.payments.provider),
        escape_html(&pl.payments.public_key),
        secret_ph(&pl.payments.secret_key),
        secret_ph(&pl.payments.webhook_secret),
    );

    // Section 8: Prompt-Driven Cron Jobs (_ai_crons)
    let mut cron_rows = String::new();
    for job in &extras.crons {
        let jid = escape_html(&job.id);
        let jname = escape_html(&job.name);
        let jexpr = escape_html(&job.cron_expr);
        let jsql = escape_html(&job.bound_sql);
        let jstatus = escape_html(job.last_status.as_deref().unwrap_or("Never run"));
        let jlast = escape_html(job.last_run_at.as_deref().unwrap_or("-"));
        let state_badge = if job.enabled { "active" } else { "inactive" };
        let toggle_lbl = if job.enabled { "Pause" } else { "Enable" };
        cron_rows.push_str(&format!(
            "<tr>\
<td><strong>{jname}</strong><br><small><code>{jsql}</code></small></td>\
<td><code>{jexpr}</code></td>\
<td><span class=\"tsr-badge\" data-status=\"{state_badge}\">{state_badge}</span></td>\
<td>{} ({jlast})<br><small>{jstatus}</small></td>\
<td><div class=\"tsr-actions\">\
<form method=\"post\" action=\"/_admin/crons/{jid}/run\"><button type=\"submit\">Run Now</button></form>\
<form method=\"post\" action=\"/_admin/crons/{jid}/toggle\"><button type=\"submit\" class=\"secondary\">{toggle_lbl}</button></form>\
<form method=\"post\" action=\"/_admin/crons/{jid}/delete\" data-tsr-confirm=\"Delete scheduled cron job '{jname}'?\"><button type=\"submit\" class=\"secondary\" data-tsr-danger>Delete</button></form>\
</div></td>\
</tr>\n",
            job.run_count
        ));
    }
    if cron_rows.is_empty() {
        cron_rows.push_str(
            "<tr><td colspan=\"5\">No scheduled cron jobs for this database yet.</td></tr>\n",
        );
    }

    let section_8_html = format!(
        "<article id=\"crons\">\n\
<h2>8. Prompt-Driven Cron Jobs (_ai_crons &mdash; Zero-Token Deterministic Runs)</h2>\n\
<p><small>Compile a plain-English schedule ONCE via Plane B into a 5-field UTC cron + EXPLAIN-verified SQL. Every future execution runs 100% inside Plane A with <strong>0 LLM tokens</strong> and logs to <code>_ai_audit</code>.</small></p>\n\
<div data-tsr-table-wrap><table><thead><tr><th>Job &amp; Bound SQL</th><th>Schedule (UTC)</th><th>State</th><th>Runs &amp; Last Status</th><th>Actions</th></tr></thead><tbody>\n\
{cron_rows}\
</tbody></table></div>\n\
<form method=\"post\" action=\"/_admin/crons/compile\">\n\
<label>Compile Schedule from Plain English (Plane B, Compile-Once)\
<input type=\"text\" name=\"prompt\" placeholder=\"e.g. Every Tuesday at 9 AM UTC, email payment reminders to overdue invoices\" required></label>\n\
<div class=\"tsr-actions\"><button type=\"submit\">Compile Cron with AI</button></div>\n\
</form>\n\
<details><summary>+ Create Deterministic Cron Manually (100% Offline)</summary>\n\
<form method=\"post\" action=\"/_admin/crons\">\n\
<div class=\"tsr-grid\">\n\
<label>Name<input type=\"text\" name=\"name\" placeholder=\"Weekly Overdue Check\" required></label>\n\
<label>5-Field UTC Cron<input type=\"text\" name=\"cron_expr\" placeholder=\"0 9 * * 2\" required></label>\n\
<label>Action<select name=\"action_kind\"><option value=\"audit_summary\">Audit Summary (Plane A)</option><option value=\"email\">Send Email (Email Plugin)</option><option value=\"messaging_webhook\">Messaging Webhook (Messaging Plugin)</option></select></label>\n\
<label>Recipient Column (optional)<input type=\"text\" name=\"recipient_column\" placeholder=\"e.g. email\"></label>\n\
<label>Subject Template<input type=\"text\" name=\"subject_template\" placeholder=\"Reminder for {{ row.id }}\"></label>\n\
<label>Body Template<input type=\"text\" name=\"body_template\" placeholder=\"Amount due: {{ row.amount }}\"></label>\n\
</div>\n\
<label>Read-Only Bound SQL<textarea name=\"bound_sql\" rows=\"2\" placeholder=\"SELECT id, amount FROM invoices WHERE status = 'overdue'\" required></textarea></label>\n\
<div class=\"tsr-actions\"><button type=\"submit\">Save Deterministic Cron</button></div>\n\
</form>\n\
</details>\n\
</article>\n"
    );

    // Section 9: Per-User Customized Views Policy (Wave 3)
    let uip = &extras.user_ui_policy;
    let section_9_html = format!(
        "<article id=\"user-ui-policy\">\n\
<h2>9. Per-User Customized Views Policy (Personal DBlets)</h2>\n\
<p><small>When enabled, each user can customize any view layout (e.g. Kanban, KPI cards, compact table) under their own <code>user_id</code> with zero security tradeoff (Plane A RBAC &amp; RLS remain identical). Every customized view includes an instant <strong>Switch to Default View</strong> button and schema-version drift guard.</small></p>\n\
<form method=\"post\" action=\"/_admin/user-ui-policy\">\n\
<div class=\"tsr-grid\">\n\
<label><input type=\"checkbox\" name=\"enabled\" value=\"true\"{}> Allow users in this database to save personal view overrides</label>\n\
<label>Max Personal Views Per User (LRU cap)<input type=\"number\" name=\"max_personal_views_per_user\" value=\"{}\" min=\"1\" max=\"100\"></label>\n\
</div>\n\
<div class=\"tsr-actions\"><button type=\"submit\">Save UI Customization Policy</button></div>\n\
</form>\n\
</article>\n",
        chk(uip.enabled),
        uip.max_personal_views_per_user
    );

    // Section 10: External REST API Keys & Inbound HMAC Webhooks (Wave 4)
    let mut key_rows = String::new();
    for k in &extras.api_keys {
        let kid = escape_html(&k.id);
        let kname = escape_html(&k.name);
        let kpref = escape_html(&k.key_prefix);
        let krole = escape_html(&k.role_id);
        let kscopes = escape_html(&k.scopes.join(", "));
        let kips = if k.allowed_ips.is_empty() {
            "Any (within DB CIDR)".to_string()
        } else {
            escape_html(&k.allowed_ips.join(", "))
        };
        key_rows.push_str(&format!(
            "<tr><td><strong>{kname}</strong><br><code>{kpref}...</code></td>\
<td><code>{krole}</code></td><td><code>{kscopes}</code></td><td><code>{kips}</code></td><td>{}/min</td>\
<td><form method=\"post\" action=\"/_admin/api-keys/{kid}/delete\" data-tsr-confirm=\"Revoke API key '{kname}'? External integrations using it will stop immediately.\"><button type=\"submit\" class=\"secondary\" data-tsr-danger>Revoke</button></form></td></tr>\n",
            k.rate_limit_rpm
        ));
    }
    if key_rows.is_empty() {
        key_rows.push_str(
            "<tr><td colspan=\"6\">No API keys issued for this database yet.</td></tr>\n",
        );
    }

    let mut wh_rows = String::new();
    for h in &extras.webhooks {
        let hid = escape_html(&h.id);
        let hname = escape_html(&h.name);
        let htbl = escape_html(&h.target_table);
        wh_rows.push_str(&format!(
            "<tr><td><strong>{hname}</strong></td><td><div class=\"tsr-actions\"><code>POST /api/v1/webhooks/{hid}</code>\
<button type=\"button\" class=\"secondary\" data-tsr-copy=\"/api/v1/webhooks/{hid}\" data-tsr-copy-origin=\"1\" data-tsr-mini>Copy URL</button></div></td>\
<td><code>{htbl}</code></td><td>{}</td>\
<td><form method=\"post\" action=\"/_admin/webhooks/{hid}/delete\" data-tsr-confirm=\"Delete inbound webhook '{hname}'?\"><button type=\"submit\" class=\"secondary\" data-tsr-danger>Delete</button></form></td></tr>\n",
            h.deliveries_count
        ));
    }
    if wh_rows.is_empty() {
        wh_rows
            .push_str("<tr><td colspan=\"5\">No inbound HMAC webhooks configured yet.</td></tr>\n");
    }

    let mut all_role_opts = String::new();
    for r in roles {
        let rid = escape_html(&r.id);
        let rname = escape_html(&r.name);
        all_role_opts.push_str(&format!("<option value=\"{rid}\">{rname} ({rid})</option>"));
    }
    if all_role_opts.is_empty() {
        all_role_opts.push_str("<option value=\"admin\">admin</option>");
    }
    let mut all_table_opts = String::new();
    for tbl in &schema.tables {
        let t = escape_html(&tbl.name);
        all_table_opts.push_str(&format!("<option value=\"{t}\">{t}</option>"));
    }

    let section_10_html = format!(
        "<article id=\"api-webhooks\">\n\
<h2>10. External REST API Keys &amp; Inbound HMAC Webhooks (/api/v1/*)</h2>\n\
<p><small>External apps can call <code>GET/POST/PUT/DELETE /api/v1/data/{{table}}</code>, <code>GET /api/v1/dblets/{{slug}}</code> (&lt;5ms JSON), and opt-in <code>POST /api/v1/ask</code> with <code>Authorization: Bearer tsr_live_...</code>. Every request obeys Plane A RBAC, RLS, scopes, CIDR IP pinning, and RPM limits.</small></p>\n\
<div data-tsr-table-wrap><table><thead><tr><th>Key Name &amp; Prefix</th><th>Role</th><th>Scopes</th><th>Pinned IPs</th><th>Rate Limit</th><th>Action</th></tr></thead><tbody>\n\
{key_rows}\
</tbody></table></div>\n\
<h3>Generate API Key (SHA-256 Hashed)</h3>\n\
<form method=\"post\" action=\"/_admin/api-keys\">\n\
<div class=\"tsr-grid\">\n\
<label>Key Name<input type=\"text\" name=\"name\" placeholder=\"e.g. Mobile App Backend\" required></label>\n\
<label>Bound Role ID<select name=\"role_id\" required>{all_role_opts}</select></label>\n\
<label>Pinned IPs / CIDRs (optional)<input type=\"text\" name=\"allowed_ips\" placeholder=\"e.g. 127.0.0.1/32, 10.0.0.0/8\"></label>\n\
<label>Rate Limit (req/min)<input type=\"number\" name=\"rate_limit_rpm\" value=\"120\" min=\"1\" max=\"10000\"></label>\n\
<label>Static RLS Claims JSON (optional)<input type=\"text\" name=\"claims_json\" value=\"{{}}\"></label>\n\
</div>\n\
<div class=\"tsr-actions\">\n\
<label><input type=\"checkbox\" name=\"scope\" value=\"data:read\" checked> data:read</label>\n\
<label><input type=\"checkbox\" name=\"scope\" value=\"data:write\"> data:write</label>\n\
<label><input type=\"checkbox\" name=\"scope\" value=\"realtime:read\"> realtime:read</label>\n\
<label><input type=\"checkbox\" name=\"scope\" value=\"storage:read\"> storage:read</label>\n\
<label><input type=\"checkbox\" name=\"scope\" value=\"storage:write\"> storage:write</label>\n\
<label><input type=\"checkbox\" name=\"scope\" value=\"dblets:read\" checked> dblets:read</label>\n\
<label><input type=\"checkbox\" name=\"scope\" value=\"ai:ask\"> ai:ask</label>\n\
<button type=\"submit\">Create API Key</button>\n\
</div>\n\
</form>\n\
<hr>\n\
<h3>Inbound HMAC-SHA256 Webhooks (5-Minute Replay Window)</h3>\n\
<div data-tsr-table-wrap><table><thead><tr><th>Name</th><th>Endpoint</th><th>Target Table</th><th>Deliveries</th><th>Action</th></tr></thead><tbody>\n\
{wh_rows}\
</tbody></table></div>\n\
<form method=\"post\" action=\"/_admin/webhooks\">\n\
<div class=\"tsr-grid\">\n\
<label>Webhook Name<input type=\"text\" name=\"name\" placeholder=\"e.g. stripe-payments\" required></label>\n\
<label>Target Table<select name=\"target_table\">{pub_table_opts}</select></label>\n\
<label>Signing Secret (blank = auto-generate)<input type=\"password\" name=\"secret\" placeholder=\"Auto-generated whsec_...\"></label>\n\
</div>\n\
<div class=\"tsr-actions\"><button type=\"submit\">Create HMAC Webhook</button></div>\n\
</form>\n\
</article>\n"
    );

    // Section 11: Per-DB Network & CIDR IP Allowlist Rules (Wave 5)
    let nr = &extras.network_rules;
    let nr_cidrs = escape_html(&nr.allowed_cidrs.join(", "));
    let nr_cors = escape_html(&nr.allowed_cors_origins.join(", "));
    let section_11_html = format!(
        "<article id=\"network-rules\">\n\
<h2>11. Headless DB Port, CORS &amp; CIDR IP Allowlist Rules (_ai_network_rules)</h2>\n\
<p><small>Dual-layer network firewall (Rule 10): enforced on both the dedicated <code>--db-port</code> PostgreSQL wire listener (<code>pgwire</code>) and external <code>/api/v1/*</code> API calls for this database. Leave CIDR blank to allow all clients permitted by the server's instance-level <code>--db-allow-ips</code>. CORS origins apply to <code>/api/v1/*</code>, <code>/storage/v1/*</code>, and <code>/public/*</code> (fail-closed when empty).</small></p>\n\
<form method=\"post\" action=\"/_admin/network-rules\">\n\
<label>Allowed IPv4 / IPv6 CIDRs (comma-separated)<input type=\"text\" name=\"allowed_cidrs\" value=\"{nr_cidrs}\" placeholder=\"e.g. 127.0.0.1/32, 10.0.0.0/8, 203.0.113.42/32\"></label>\n\
<label>Allowed CORS Origins (comma-separated)<input type=\"text\" name=\"allowed_cors_origins\" value=\"{nr_cors}\" placeholder=\"e.g. http://127.0.0.1:5173, https://app.example.com\"></label>\n\
<div class=\"tsr-actions\">\n\
<label><input type=\"checkbox\" name=\"require_tls_for_remote\" value=\"true\"{}> Require TLS for remote DB connections</label>\n\
<button type=\"submit\">Save Network Rules</button>\n\
</div>\n\
</form>\n\
</article>\n",
        chk(nr.require_tls_for_remote)
    );

    let has_inf_key = org
        .inference
        .as_ref()
        .and_then(|i| i.api_key.as_deref())
        .is_some_and(|k| !k.trim().is_empty());
    let inf_key_ph = if has_inf_key {
        "•••••••• (saved — leave blank to keep)"
    } else {
        "Leave blank for local Ollama (or vault://KEY_NAME)"
    };
    let inf_clear_chk = if has_inf_key {
        "<label><input type=\"checkbox\" name=\"clear_api_key\" value=\"true\"> Clear stored API key</label>"
    } else {
        ""
    };
    let lock_confirm_attr = if schema.locked {
        " data-tsr-confirm=\"Unlock schema? DDL changes will be permitted until re-locked.\""
    } else {
        ""
    };
    let lock_danger_attr = if schema.locked {
        " data-tsr-danger"
    } else {
        ""
    };
    let pub_live_badge = if org.frontend_active {
        "<span class=\"tsr-badge\" data-status=\"active\">Live on /</span>"
    } else {
        "<span class=\"tsr-badge\">Preview /public</span>"
    };
    let active_tab_esc = escape_html(active_tab);
    let svc_spec = crate::service::ServiceSpec {
        name: "tessera".to_string(),
        exe_path: std::env::current_exe().unwrap_or_else(|_| std::path::PathBuf::from("tessera")),
        db_path: std::path::PathBuf::from("app.tsr"),
        host: "127.0.0.1".to_string(),
        port: 8090,
        db_port: Some(5433),
        headless: false,
        system_wide: false,
    };
    let svc_os_label = escape_html(crate::service::ServicePlatform::current().label());
    let svc_badge_status = "pending";
    let svc_detail = "Ready (Click Install or run CLI)";
    let svc_cli_cmd = escape_html(&crate::service::format_cli_install_cmd(&svc_spec));

    let body = format!(
        "<div id=\"tsr-shell\">\n\
{sidebar}\n\
<main id=\"tsr-stage\">\n\
<h1>Admin Manager</h1>\n\
{flash_html}{error_html}{secret_html}\
<div class=\"tsr-grid\" aria-label=\"Admin overview\">\n\
<a class=\"tsr-kpi-link\" href=\"#tab-schema\"><div class=\"tsr-kpi\"><small>Tables</small><strong>{}</strong><span class=\"tsr-badge\" data-status=\"{lock_status}\">{lock_label}</span></div></a>\n\
<a class=\"tsr-kpi-link\" href=\"#tab-access\"><div class=\"tsr-kpi\"><small>Users / Roles</small><strong>{} / {}</strong><span class=\"tsr-badge\">RBAC + RLS</span></div></a>\n\
<a class=\"tsr-kpi-link\" href=\"/_admin/browser/dblets\"><div class=\"tsr-kpi\"><small>DBlets</small><strong>{}</strong><span class=\"tsr-badge\">&lt;5ms Views</span></div></a>\n\
<a class=\"tsr-kpi-link\" href=\"#tab-appearance\"><div class=\"tsr-kpi\"><small>Public Links</small><strong>{}</strong>{pub_live_badge}</div></a>\n\
<a class=\"tsr-kpi-link\" href=\"#tab-automation\"><div class=\"tsr-kpi\"><small>Automations &amp; Keys</small><strong>{} / {}</strong><span class=\"tsr-badge\">Crons &amp; API</span></div></a>\n\
</div>\n\
<div class=\"tsr-actions\" data-tsr-subnav=\"1\">\n\
<a href=\"/_admin/migrations\" data-tsr-btn>Migrations</a>\n\
<a href=\"/_admin/triggers\" data-tsr-btn>Triggers</a>\n\
<a href=\"/_admin/security\" data-tsr-btn>Column Security</a>\n\
<a href=\"/_admin/vault\" data-tsr-btn>Secrets Vault</a>\n\
<a href=\"/_admin/storage\" data-tsr-btn>Object Storage</a>\n\
<a href=\"/_admin/db-users\" data-tsr-btn>DB Users (pgwire)</a>\n\
<a href=\"/_admin/health\" data-tsr-btn>Health &amp; Backups</a>\n\
</div>\n\
<div data-tsr-tab-root data-tsr-default-tab=\"{active_tab_esc}\">\n\
<nav data-tsr-tabs role=\"tablist\" aria-label=\"Admin sections\">\n\
<button type=\"button\" role=\"tab\" data-tsr-tab=\"setup\" aria-selected=\"true\">Setup &amp; AI</button>\n\
<button type=\"button\" role=\"tab\" data-tsr-tab=\"schema\" aria-selected=\"false\">Schema &amp; Data</button>\n\
<button type=\"button\" role=\"tab\" data-tsr-tab=\"access\" aria-selected=\"false\">Access &amp; RLS</button>\n\
<button type=\"button\" role=\"tab\" data-tsr-tab=\"appearance\" aria-selected=\"false\">Appearance &amp; Public Site</button>\n\
<button type=\"button\" role=\"tab\" data-tsr-tab=\"automation\" aria-selected=\"false\">Automation &amp; API</button>\n\
<button type=\"button\" role=\"tab\" data-tsr-tab=\"security\" aria-selected=\"false\">Security &amp; Network</button>\n\
<button type=\"button\" role=\"tab\" data-tsr-tab=\"all\" aria-selected=\"false\">All Sections</button>\n\
</nav>\n\
\
<section data-tsr-panel=\"setup\">\n\
<article id=\"inference\">\n\
<h2>1. Inference Engine Binding (Plane B)</h2>\n\
<form method=\"post\" action=\"/_admin/inference\">\n\
<div class=\"tsr-grid\">\n\
<label>Provider<input type=\"text\" name=\"provider\" list=\"tsr-inf-providers\" value=\"{}\" required></label>\n\
<label>Base URL<input type=\"text\" name=\"base_url\" value=\"{}\" required></label>\n\
<label>Model<input type=\"text\" name=\"model\" value=\"{}\" required></label>\n\
<label>API Key (optional)<input type=\"password\" name=\"api_key\" placeholder=\"{inf_key_ph}\"></label>\n\
<label>Timeout (secs)<input type=\"number\" name=\"timeout_secs\" value=\"{inf_timeout}\" min=\"1\" max=\"300\"></label>\n\
</div>\n\
<datalist id=\"tsr-inf-providers\"><option value=\"ollama\"><option value=\"openai\"><option value=\"gemini\"><option value=\"anthropic\"><option value=\"groq\"><option value=\"lmstudio\"></datalist>\n\
<p><small>Examples: Ollama <code>http://127.0.0.1:11434/v1</code> &middot; OpenAI <code>https://api.openai.com/v1</code> &middot; Gemini <code>https://generativelanguage.googleapis.com/v1beta/openai</code></small></p>\n\
<div class=\"tsr-actions\">\n\
{inf_clear_chk}\
<button type=\"submit\">Save Inference Config</button>\n\
</div>\n\
</form>\n\
<form method=\"post\" action=\"/_admin/inference/health\">\n\
<button type=\"submit\" class=\"secondary\">Run Structured Health Check</button>\n\
</form>\n\
</article>\n\
{section_9_html}\
</section>\n\
\
<section data-tsr-panel=\"schema\">\n\
<article id=\"schema\">\n\
<h2>2. Fixed Schema Governance</h2>\n\
<p>Schema Version: <strong>v{}</strong> <span class=\"tsr-badge\" data-status=\"{lock_status}\">{lock_label}</span></p>\n\
<div data-tsr-table-wrap><table><thead><tr><th>Table</th><th>Columns</th><th>Foreign Keys</th><th>CHECKs</th></tr></thead><tbody>\n\
{tables_list}\
</tbody></table></div>\n\
{templates_section}\
<form method=\"post\" action=\"/_admin/schema/draft\">\n\
<label>Draft New Table(s) with AI (Plain English — Reviewed Before Applying)\
<input type=\"text\" name=\"request\" placeholder=\"e.g. Create a cash receipts table linked to invoices with payment method and date\" required></label>\n\
<div class=\"tsr-actions\"><button type=\"submit\" class=\"secondary\">Draft SQL with AI</button></div>\n\
</form>\n\
<form method=\"post\" action=\"/_admin/schema\">\n\
<label>Apply CREATE TABLE DDL<textarea name=\"ddl\" rows=\"6\" data-tsr-ctrl-enter=\"1\" placeholder=\"CREATE TABLE invoices (...);\">{ddl_prefill}</textarea></label>\n\
<div class=\"tsr-actions\"><button type=\"submit\">Apply DDL</button></div>\n\
</form>\n\
<div class=\"tsr-actions\">\n\
<form method=\"post\" action=\"/_admin/schema/lock\"{lock_confirm_attr}>\n\
<input type=\"hidden\" name=\"locked\" value=\"{}\">\n\
<button type=\"submit\" class=\"secondary\"{lock_danger_attr}>{}</button>\n\
</form>\n\
<a href=\"/_admin/browser#import\" data-tsr-btn>Import Data (.sql / CSV / JSON) &amp; Export &rarr;</a>\n\
<a href=\"/_admin/migrations\" data-tsr-btn>Schema Migrations &rarr;</a>\n\
</div>\n\
</article>\n\
</section>\n\
\
<section data-tsr-panel=\"access\">\n\
<article id=\"roles\">\n\
<h2>3. Roles (_ai_roles)</h2>\n\
<div data-tsr-table-wrap><table><thead><tr><th>ID</th><th>Name</th><th>Allowed Tables</th><th>Write</th><th>Compile</th><th>MCP</th><th>Manage</th></tr></thead><tbody>\n\
{roles_rows}\
</tbody></table></div>\n\
<h3>Create New Role</h3>\n\
<form method=\"post\" action=\"/_admin/roles\">\n\
<div class=\"tsr-grid\">\n\
<label>Role ID<input type=\"text\" name=\"id\" placeholder=\"e.g. cashier\" required></label>\n\
<label>Display Name<input type=\"text\" name=\"name\" placeholder=\"e.g. Cashier\" required></label>\n\
<label>Extra / Wildcard Tables (optional)<input type=\"text\" name=\"allowed_tables\" placeholder=\"e.g. * or extra_table\"></label>\n\
</div>\n\
<div class=\"tsr-actions\"><small>Allowed Tables:</small> {new_role_table_checks}</div>\n\
<div class=\"tsr-actions\">\n\
<label><input type=\"checkbox\" name=\"can_write\" value=\"true\"> Can Write</label>\n\
<label><input type=\"checkbox\" name=\"can_compile_dblets\" value=\"true\" checked> Can Compile DBlets</label>\n\
<label><input type=\"checkbox\" name=\"can_use_mcp\" value=\"true\"> Can Use MCP</label>\n\
<button type=\"submit\">Create Role</button>\n\
</div>\n\
</form>\n\
</article>\n\
\
<article id=\"users\">\n\
<h2>4. Users (_ai_users)</h2>\n\
<div data-tsr-table-wrap><table><thead><tr><th>Email</th><th>Role</th><th>Admin</th><th>Status</th></tr></thead><tbody>\n\
{users_rows}\
</tbody></table></div>\n\
<form method=\"post\" action=\"/_admin/users\">\n\
<div class=\"tsr-grid\">\n\
<label>Email<input type=\"email\" name=\"email\" required></label>\n\
<label>Password<input type=\"password\" name=\"password\" required minlength=\"8\"></label>\n\
<label>Role ID<select name=\"role_id\" required>{all_role_opts}</select></label>\n\
<label>Claims JSON<input type=\"text\" name=\"claims_json\" value=\"{{}}\"></label>\n\
</div>\n\
<div class=\"tsr-actions\">\n\
<label><input type=\"checkbox\" name=\"is_admin\" value=\"true\"> Is Admin</label>\n\
<button type=\"submit\">Create User</button>\n\
</div>\n\
</form>\n\
</article>\n\
\
<article id=\"policies\">\n\
<h2>5. Row-Level Security Policies (_ai_policies)</h2>\n\
<div data-tsr-table-wrap><table><thead><tr><th>ID</th><th>Table</th><th>Role</th><th>Op</th><th>USING</th><th>WITH CHECK</th></tr></thead><tbody>\n\
{pol_rows}\
</tbody></table></div>\n\
<form method=\"post\" action=\"/_admin/policies\">\n\
<div class=\"tsr-grid\">\n\
<label>Policy ID<input type=\"text\" name=\"id\" required></label>\n\
<label>Table Name<select name=\"table_name\" required>{all_table_opts}</select></label>\n\
<label>Role ID (* for all)<select name=\"role_id\" required><option value=\"*\">* (All roles)</option>{all_role_opts}</select></label>\n\
<label>Operation<select name=\"operation\"><option value=\"SELECT\">SELECT</option><option value=\"INSERT\">INSERT</option><option value=\"UPDATE\">UPDATE</option><option value=\"DELETE\">DELETE</option></select></label>\n\
<label>USING Expr<input type=\"text\" name=\"using_expr\" placeholder=\"owner_id = :auth_uid\" required></label>\n\
<label>WITH CHECK Expr (optional)<input type=\"text\" name=\"check_expr\" placeholder=\"owner_id = :auth_uid\"></label>\n\
<label>Description (safe for errors)<input type=\"text\" name=\"description\"></label>\n\
</div>\n\
<div class=\"tsr-actions\"><button type=\"submit\">Save Policy</button></div>\n\
</form>\n\
</article>\n\
</section>\n\
\
<section data-tsr-panel=\"appearance\">\n\
<article id=\"theme-studio\">\n\
<h2>6. Theme Studio, Layouts, Dark Mode &amp; Branding (_ai_settings — per database)</h2>\n\
<p><small>Instant zero-AI global re-theming: switching a CSS template, dark mode, or layout immediately restyles the login page, every compiled DBlet, and upcoming public forms inside this <code>.tsr</code> database.</small></p>\n\
<div class=\"tsr-grid\">\n\
{preset_cards}\
</div>\n\
<form method=\"post\" action=\"/_admin/settings\" data-tsr-clear-theme-pref=\"1\">\n\
<div class=\"tsr-grid\">\n\
<label>Org / App Name<input type=\"text\" name=\"org_name\" value=\"{}\"></label>\n\
<label>Brand Tagline<input type=\"text\" name=\"brand_tagline\" value=\"{brand_tagline}\" placeholder=\"e.g. Finance Operations Portal\"></label>\n\
<label>Currency<input type=\"text\" name=\"currency\" value=\"{}\"></label>\n\
<label>CSS Theme Preset<select name=\"preset\">{preset_options}</select></label>\n\
<label>Default Color Mode<select name=\"color_mode\"><option value=\"light\"{mode_light}>Light</option><option value=\"dark\"{mode_dark}>Dark</option><option value=\"auto\"{mode_auto}>Auto (Follow OS)</option></select></label>\n\
<label>App Layout<select name=\"layout_mode\"><option value=\"sidebar\"{layout_sidebar}>Sidebar App</option><option value=\"topnav\"{layout_topnav}>Top Navigation Bar</option><option value=\"compact\"{layout_compact}>Compact Ops Density</option></select></label>\n\
<label>--tsr-primary<input type=\"text\" name=\"primary\" value=\"{}\"></label>\n\
<label>--tsr-surface<input type=\"text\" name=\"surface\" value=\"{}\"></label>\n\
<label>--tsr-text<input type=\"text\" name=\"text\" value=\"{}\"></label>\n\
<label>--tsr-border<input type=\"text\" name=\"border\" value=\"{}\"></label>\n\
<label>--tsr-radius<input type=\"text\" name=\"radius\" value=\"{}\"></label>\n\
<label>--tsr-font<input type=\"text\" name=\"font\" value=\"{}\"></label>\n\
<label>Admin Alert Email<input type=\"email\" name=\"admin_alert_email\" value=\"{}\"></label>\n\
<label>Error Webhook URL<input type=\"url\" name=\"error_webhook_url\" value=\"{}\"></label>\n\
</div>\n\
<label>Custom CSS Override<textarea name=\"custom_css\" rows=\"4\">{}</textarea></label>\n\
<div class=\"tsr-actions\">\n\
<label><input type=\"checkbox\" name=\"frontend_active\" value=\"true\"{frontend_checked}> Frontend Active</label>\n\
<button type=\"submit\">Save Theme &amp; Settings</button>\n\
</div>\n\
</form>\n\
</article>\n\
{section_7_html}\
</section>\n\
\
<section data-tsr-panel=\"automation\">\n\
{section_8_html}\
{section_10_html}\
</section>\n\
\
<section data-tsr-panel=\"security\">\n\
{section_11_html}\
<article id=\"service-manager\">\n\
<h2>12. Background System Service Manager (Windows / Linux / macOS &mdash; XAMPP Style)</h2>\n\
<p><small>Run Tessera automatically in the background on boot (Windows Task Scheduler, Linux <code>systemd</code>, or macOS <code>launchd</code>). Note: once stopped, start the service from your OS or run <code>tessera service start</code>.</small></p>\n\
<div class=\"tsr-actions\">\n\
<span class=\"tsr-badge\" data-status=\"active\">HTTP UI/API: Active</span>\n\
<span class=\"tsr-badge\" data-status=\"active\">OS: {svc_os_label}</span>\n\
<span class=\"tsr-badge\" data-status=\"{svc_badge_status}\">Service: {svc_detail}</span>\n\
</div>\n\
<form method=\"post\" action=\"/_admin/service/install\">\n\
<div class=\"tsr-grid\">\n\
<label>Service Name<input type=\"text\" name=\"name\" value=\"tessera\" pattern=\"[A-Za-z0-9_-]+\" required></label>\n\
<label><input type=\"checkbox\" name=\"system_wide\" value=\"true\"> Machine-wide boot service (requires Admin/root; unchecked = current user login)</label>\n\
<label><input type=\"checkbox\" name=\"headless\" value=\"true\"> Headless DB-only mode (<code>--headless</code> + <code>pgwire</code>)</label>\n\
</div>\n\
<div class=\"tsr-actions\">\n\
<button type=\"submit\">Install &amp; Start as Service</button>\n\
</div>\n\
</form>\n\
<div class=\"tsr-actions\">\n\
<form method=\"post\" action=\"/_admin/service/start\"><input type=\"hidden\" name=\"name\" value=\"tessera\"><button type=\"submit\" class=\"secondary\">Start Service</button></form>\n\
<form method=\"post\" action=\"/_admin/service/stop\" data-tsr-confirm=\"Stop the background Tessera service?\"><input type=\"hidden\" name=\"name\" value=\"tessera\"><button type=\"submit\" class=\"secondary\">Stop Service</button></form>\n\
<form method=\"post\" action=\"/_admin/service/uninstall\" data-tsr-confirm=\"Uninstall the background Tessera service registration?\"><input type=\"hidden\" name=\"name\" value=\"tessera\"><button type=\"submit\" class=\"secondary\" data-tsr-danger>Uninstall Service</button></form>\n\
<button type=\"button\" class=\"secondary\" data-tsr-copy=\"{svc_cli_cmd}\">Copy CLI Install Command</button>\n\
</div>\n\
<pre><code>{svc_cli_cmd}</code></pre>\n\
</article>\n\
<article>\n\
<h3>Additional Security &amp; Governance Surfaces</h3>\n\
<div class=\"tsr-actions\">\n\
<a href=\"/_admin/browser/audit\" data-tsr-btn>Audit &amp; Trace IDs</a>\n\
<a href=\"/_admin/security\" data-tsr-btn>Column Masking &amp; Policies</a>\n\
<a href=\"/_admin/vault\" data-tsr-btn>Secrets Vault</a>\n\
<a href=\"/_admin/db-users\" data-tsr-btn>DB Users (pgwire)</a>\n\
<a href=\"/_admin/health\" data-tsr-btn>Health, VACUUM &amp; Backups</a>\n\
</div>\n\
</article>\n\
</section>\n\
</div>\n\
\
</main>\n\
</div>",
        schema.tables.len(),
        users.len(),
        roles.len(),
        extras.dblets.len(),
        extras.public_views.len(),
        extras.crons.len(),
        extras.api_keys.len(),
        escape_html(inf_provider),
        escape_html(inf_url),
        escape_html(inf_model),
        schema.schema_version,
        if schema.locked { "false" } else { "true" },
        if schema.locked {
            "Unlock Schema"
        } else {
            "Lock Schema"
        },
        escape_html(&org.org_name),
        escape_html(&org.currency),
        escape_html(&org.theme.primary),
        escape_html(&org.theme.surface),
        escape_html(&org.theme.text),
        escape_html(&org.theme.border),
        escape_html(&org.theme.radius),
        escape_html(&org.theme.font),
        escape_html(org.admin_alert_email.as_deref().unwrap_or("")),
        escape_html(org.error_webhook_url.as_deref().unwrap_or("")),
        escape_html(org.custom_css.as_deref().unwrap_or("")),
    );

    render_document_with_appearance(
        &format!("{} — Admin Manager", org.org_name),
        &body,
        appearance,
    )
}
