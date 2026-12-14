//! Decoupled On-Disk User Guide Reader (`/help` and `/help/{slug}`).
//!
//! Zero binary & thin-shell bloat:
//! - Reads Markdown chapters dynamically from `docs/user-guide/*.md` on disk (NEVER `include_str!`).
//! - Resolves `TESSERA_DOCS_DIR`, `./docs/user-guide`, or `<exe_dir>/docs/user-guide`.
//! - If docs are intentionally omitted in a minimal container, renders a clean notice with zero crash.
//! - Strictly HTML-escapes all Markdown text (zero raw HTML, zero inline scripts/styles — 100% CSP safe).

use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};
use serde::Deserialize;

use crate::contracts::normalize_slug;
use crate::server::html::{escape_html, render_document_with_appearance};
use crate::server::AppState;

#[derive(Debug, Clone)]
pub struct GuideChapter {
    pub slug: String,
    pub title: String,
    pub path: PathBuf,
}

#[derive(Debug, Deserialize, Default)]
pub struct HelpSearchQuery {
    #[serde(default)]
    pub q: Option<String>,
}

/// Resolves the decoupled `docs/user-guide` directory on disk without embedding any docs in the binary.
pub fn resolve_docs_dir() -> Option<PathBuf> {
    if let Ok(env_dir) = std::env::var("TESSERA_DOCS_DIR") {
        let p = PathBuf::from(env_dir.trim());
        if p.is_dir() {
            return Some(p);
        }
    }
    let cwd_dir = PathBuf::from("docs").join("user-guide");
    if cwd_dir.is_dir() {
        return Some(cwd_dir);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            let beside = parent.join("docs").join("user-guide");
            if beside.is_dir() {
                return Some(beside);
            }
            if let Some(grand) = parent.parent().and_then(|p| p.parent()) {
                let repo_dir = grand.join("docs").join("user-guide");
                if repo_dir.is_dir() {
                    return Some(repo_dir);
                }
            }
        }
    }
    None
}

/// Discovers sorted `.md` chapters from `dir` on disk.
pub fn list_chapters(dir: &std::path::Path) -> Vec<GuideChapter> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("md"))
                    .unwrap_or(false)
        })
        .collect();
    files.sort();

    let mut out = Vec::new();
    for path in files {
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let slug = normalize_slug(stem);
        let title = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| {
                text.lines()
                    .find(|l| l.trim_start().starts_with("# "))
                    .map(|l| l.trim_start().trim_start_matches("# ").trim().to_string())
            })
            .unwrap_or_else(|| slug.replace('-', " "));
        out.push(GuideChapter { slug, title, path });
    }
    out
}

/// `GET /help` — Renders the User Guide table of contents, optional keyword search results,
/// and the opening chapter from `docs/user-guide/`.
pub async fn help_index(
    State(state): State<Arc<AppState>>,
    Query(query): Query<HelpSearchQuery>,
) -> Response {
    render_help_page(&state, None, query.q.as_deref())
}

/// `GET /help/{slug}` — Renders a specific User Guide chapter dynamically from disk.
pub async fn help_chapter(
    State(state): State<Arc<AppState>>,
    Path(slug): Path<String>,
) -> Response {
    render_help_page(&state, Some(&slug), None)
}

fn render_help_page(
    state: &AppState,
    requested_slug: Option<&str>,
    search: Option<&str>,
) -> Response {
    let org = state.engine.settings.get().unwrap_or_default();
    let appearance = state.engine.settings.get_appearance().unwrap_or_default();

    let Some(docs_dir) = resolve_docs_dir() else {
        let missing = "<div id=\"tsr-shell\">\n\
<aside id=\"tsr-sidebar\">\n\
<div><h2>User Guide</h2><span class=\"tsr-badge\">Decoupled</span></div>\n\
<nav id=\"tsr-nav\"><a href=\"/\">&larr; Back to Workspace</a><a href=\"/_admin\">Admin Manager</a></nav>\n\
<div class=\"tsr-actions\">\n\
<button type=\"button\" class=\"secondary\" data-tsr-theme=\"toggle\" aria-pressed=\"false\">Dark mode</button>\n\
</div>\n\
</aside>\n\
<main id=\"tsr-stage\" data-tsr-no-prompt>\n\
<article class=\"tsr-card\">\n\
<h1>External User Guide Not Mounted</h1>\n\
<p>Tessera keeps its User Guide decoupled from the compiled binary so the runtime stays lean.</p>\n\
<p>To enable in-app documentation, place the <code>docs/user-guide/</code> folder beside the <code>tessera</code> binary or set <code>TESSERA_DOCS_DIR=/path/to/user-guide</code>.</p>\n\
</article>\n\
</main>\n\
</div>";
        return (
            StatusCode::OK,
            Html(render_document_with_appearance(
                &format!("{} — User Guide", org.org_name),
                missing,
                &appearance,
            )),
        )
            .into_response();
    };

    let chapters = list_chapters(&docs_dir);
    if chapters.is_empty() {
        return (
            StatusCode::NOT_FOUND,
            Html(render_document_with_appearance(
                &format!("{} — User Guide", org.org_name),
                "<main id=\"tsr-stage\"><article class=\"tsr-card\"><h1>No Guide Chapters Found</h1><p>No Markdown files were found in the configured docs directory.</p></article></main>",
                &appearance,
            )),
        )
            .into_response();
    }

    let search_q = search.map(str::trim).filter(|s| !s.is_empty());
    let active_idx = if let Some(raw_slug) = requested_slug {
        let norm = normalize_slug(raw_slug);
        match chapters.iter().position(|c| c.slug == norm) {
            Some(i) => Some(i),
            None => {
                let not_found_html = format!(
                    "<main id=\"tsr-stage\"><article class=\"tsr-card\"><h1>Chapter Not Found</h1><p>No user guide chapter matched <code>{}</code>.</p><a href=\"/help\">Return to User Guide</a></article></main>",
                    escape_html(&norm)
                );
                return (
                    StatusCode::NOT_FOUND,
                    Html(render_document_with_appearance(
                        &format!("{} — User Guide", org.org_name),
                        &not_found_html,
                        &appearance,
                    )),
                )
                    .into_response();
            }
        }
    } else if search_q.is_some() {
        None
    } else {
        Some(0)
    };

    // Build sidebar navigation
    let mut nav_links = String::from(
        "<a href=\"/\">&larr; Workspace</a>\n<a href=\"/_admin\">Admin Manager</a>\n<hr>\n",
    );
    for (i, ch) in chapters.iter().enumerate() {
        let current = if active_idx == Some(i) {
            " aria-current=\"page\""
        } else {
            ""
        };
        nav_links.push_str(&format!(
            "<a href=\"/help/{}\"{current}>{}</a>\n",
            escape_html(&ch.slug),
            escape_html(&ch.title)
        ));
    }

    let search_val = escape_html(search_q.unwrap_or(""));
    let search_bar = format!(
        "<article class=\"tsr-card\">\n\
<form method=\"get\" action=\"/help\">\n\
<div class=\"tsr-actions\">\n\
<input type=\"search\" name=\"q\" value=\"{search_val}\" placeholder=\"Search user guide (e.g. RLS, voice, pgwire, cron, webhook, CTAS)...\" aria-label=\"Search user guide\">\n\
<button type=\"submit\">Search</button>\n\
</div>\n\
</form>\n\
</article>\n"
    );

    let (page_title, stage_html) = if let Some(q) = search_q {
        let q_lower = q.to_ascii_lowercase();
        let mut results_html = String::new();
        let mut hit_count = 0usize;
        for ch in &chapters {
            let Ok(md) = std::fs::read_to_string(&ch.path) else {
                continue;
            };
            let matches: Vec<&str> = md
                .lines()
                .filter(|line| line.to_ascii_lowercase().contains(&q_lower))
                .take(3)
                .collect();
            if !matches.is_empty() || ch.title.to_ascii_lowercase().contains(&q_lower) {
                hit_count += 1;
                let snippet = matches
                    .into_iter()
                    .map(|l| format!("<li><code>{}</code></li>", escape_html(l.trim())))
                    .collect::<Vec<_>>()
                    .join("\n");
                results_html.push_str(&format!(
                    "<article class=\"tsr-card\">\n\
<h3><a href=\"/help/{}\">{}</a></h3>\n\
<ul>{snippet}</ul>\n\
</article>\n",
                    escape_html(&ch.slug),
                    escape_html(&ch.title)
                ));
            }
        }
        if results_html.is_empty() {
            results_html = format!(
                "<article class=\"tsr-card\"><p>No chapters matched <strong>{}</strong>.</p><a href=\"/help\">Browse all chapters</a></article>",
                escape_html(q)
            );
        }
        (
            format!("Search '{}' — User Guide", q),
            format!(
                "{search_bar}<p><small>Found {hit_count} matching chapter(s) on disk.</small></p>\n{results_html}"
            ),
        )
    } else {
        let idx = active_idx.unwrap_or(0);
        let ch = &chapters[idx];
        let md = std::fs::read_to_string(&ch.path).unwrap_or_default();
        let rendered_md = render_markdown_safe(&md);

        let prev_link = if idx > 0 {
            let prev = &chapters[idx - 1];
            format!(
                "<a href=\"/help/{}\" data-tsr-btn>&larr; {}</a>",
                escape_html(&prev.slug),
                escape_html(&prev.title)
            )
        } else {
            "<span></span>".to_string()
        };
        let next_link = if idx + 1 < chapters.len() {
            let next = &chapters[idx + 1];
            format!(
                "<a href=\"/help/{}\" data-tsr-btn>{} &rarr;</a>",
                escape_html(&next.slug),
                escape_html(&next.title)
            )
        } else {
            "<span></span>".to_string()
        };

        (
            format!("{} — User Guide", ch.title),
            format!(
                "{search_bar}\
<article class=\"tsr-card\">\n\
{rendered_md}\n\
<hr>\n\
<div class=\"tsr-actions\" data-tsr-split=\"1\">{prev_link} {next_link}</div>\n\
</article>"
            ),
        )
    };

    let body = format!(
        "<div id=\"tsr-shell\">\n\
<aside id=\"tsr-sidebar\">\n\
<div><h2>User Guide</h2><span class=\"tsr-badge\">Decoupled Docs</span></div>\n\
<nav id=\"tsr-nav\" aria-label=\"User Guide chapters\">\n\
{nav_links}\
</nav>\n\
<div class=\"tsr-actions\">\n\
<button type=\"button\" class=\"secondary\" data-tsr-theme=\"toggle\" aria-pressed=\"false\">Dark mode</button>\n\
</div>\n\
</aside>\n\
<main id=\"tsr-stage\" data-tsr-no-prompt>\n\
{stage_html}\n\
</main>\n\
</div>"
    );

    (
        StatusCode::OK,
        Html(render_document_with_appearance(
            &format!("{page_title} — {}", org.org_name),
            &body,
            &appearance,
        )),
    )
        .into_response()
}

// ============================================================================
// Pure-Rust CSP-Safe Markdown -> Semantic HTML Renderer (Zero Raw HTML)
// ============================================================================

/// Converts Markdown to clean, strictly HTML-escaped semantic HTML5 with zero inline scripts/styles.
pub fn render_markdown_safe(md: &str) -> String {
    let lines: Vec<&str> = md.lines().collect();
    let mut out = String::new();
    let mut i = 0usize;

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();

        if trimmed.is_empty() {
            i += 1;
            continue;
        }

        // Fenced code blocks (```)
        if trimmed.starts_with("```") {
            i += 1;
            let mut code = String::new();
            while i < lines.len() && !lines[i].trim().starts_with("```") {
                code.push_str(lines[i]);
                code.push('\n');
                i += 1;
            }
            if i < lines.len() {
                i += 1;
            }
            out.push_str(&format!("<pre><code>{}</code></pre>\n", escape_html(&code)));
            continue;
        }

        // Horizontal rule
        if trimmed == "---" || trimmed == "***" {
            out.push_str("<hr>\n");
            i += 1;
            continue;
        }

        // Headings
        if let Some(rest) = trimmed.strip_prefix("### ") {
            out.push_str(&format!("<h3>{}</h3>\n", render_inline_md(rest)));
            i += 1;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("## ") {
            out.push_str(&format!("<h2>{}</h2>\n", render_inline_md(rest)));
            i += 1;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("# ") {
            out.push_str(&format!("<h1>{}</h1>\n", render_inline_md(rest)));
            i += 1;
            continue;
        }

        // Blockquotes
        if trimmed.starts_with("> ") {
            let mut quote_lines = Vec::new();
            while i < lines.len() && lines[i].trim().starts_with("> ") {
                quote_lines.push(lines[i].trim().trim_start_matches("> "));
                i += 1;
            }
            out.push_str(&format!(
                "<div class=\"tsr-alert\">{}</div>\n",
                render_inline_md(&quote_lines.join(" "))
            ));
            continue;
        }

        // Markdown Tables (`| col1 | col2 |` followed by `| :--- | :--- |`)
        if trimmed.starts_with('|')
            && i + 1 < lines.len()
            && lines[i + 1].trim().starts_with('|')
            && lines[i + 1].contains("---")
        {
            let header_cells = split_md_table_row(trimmed);
            i += 2; // skip header + separator
            out.push_str("<div data-tsr-table-wrap><table><thead><tr>");
            for cell in header_cells {
                out.push_str(&format!("<th>{}</th>", render_inline_md(&cell)));
            }
            out.push_str("</tr></thead><tbody>\n");
            while i < lines.len() && lines[i].trim().starts_with('|') {
                let row_cells = split_md_table_row(lines[i].trim());
                out.push_str("<tr>");
                for cell in row_cells {
                    out.push_str(&format!("<td>{}</td>", render_inline_md(&cell)));
                }
                out.push_str("</tr>\n");
                i += 1;
            }
            out.push_str("</tbody></table></div>\n");
            continue;
        }

        // Unordered lists
        if trimmed.starts_with("- ") || trimmed.starts_with("* ") {
            out.push_str("<ul>\n");
            while i < lines.len() {
                let lt = lines[i].trim();
                if let Some(item) = lt.strip_prefix("- ").or_else(|| lt.strip_prefix("* ")) {
                    out.push_str(&format!("<li>{}</li>\n", render_inline_md(item)));
                    i += 1;
                } else {
                    break;
                }
            }
            out.push_str("</ul>\n");
            continue;
        }

        // Ordered lists (`1. `, `2. `, ...)
        if is_ordered_list_item(trimmed).is_some() {
            out.push_str("<ol>\n");
            while i < lines.len() {
                if let Some(item) = is_ordered_list_item(lines[i].trim()) {
                    out.push_str(&format!("<li>{}</li>\n", render_inline_md(item)));
                    i += 1;
                } else {
                    break;
                }
            }
            out.push_str("</ol>\n");
            continue;
        }

        // Paragraph
        let mut para = Vec::new();
        while i < lines.len() {
            let lt = lines[i].trim();
            if lt.is_empty()
                || lt.starts_with('#')
                || lt.starts_with("```")
                || lt.starts_with("- ")
                || lt.starts_with("* ")
                || lt.starts_with("> ")
                || lt.starts_with('|')
                || lt == "---"
                || is_ordered_list_item(lt).is_some()
            {
                break;
            }
            para.push(lt);
            i += 1;
        }
        if !para.is_empty() {
            out.push_str(&format!("<p>{}</p>\n", render_inline_md(&para.join(" "))));
        }
    }

    out
}

fn split_md_table_row(line: &str) -> Vec<String> {
    let trimmed = line.trim().trim_start_matches('|').trim_end_matches('|');
    trimmed.split('|').map(|s| s.trim().to_string()).collect()
}

fn is_ordered_list_item(s: &str) -> Option<&str> {
    let dot = s.find(". ")?;
    if dot > 0 && s[..dot].chars().all(|c| c.is_ascii_digit()) {
        Some(&s[dot + 2..])
    } else {
        None
    }
}

fn render_inline_md(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0usize;

    while i < chars.len() {
        // Inline code: `...`
        if chars[i] == '`' {
            if let Some(end) = chars[i + 1..].iter().position(|&c| c == '`') {
                let code: String = chars[i + 1..i + 1 + end].iter().collect();
                out.push_str(&format!("<code>{}</code>", escape_html(&code)));
                i += end + 2;
                continue;
            }
        }
        // Bold: **...**
        if i + 1 < chars.len() && chars[i] == '*' && chars[i + 1] == '*' {
            if let Some(end) = find_double_star(&chars[i + 2..]) {
                let inner: String = chars[i + 2..i + 2 + end].iter().collect();
                out.push_str(&format!("<strong>{}</strong>", render_inline_md(&inner)));
                i += end + 4;
                continue;
            }
        }
        // Markdown links: [label](href)
        if chars[i] == '[' {
            if let Some(close_br) = chars[i + 1..].iter().position(|&c| c == ']') {
                let after_br = i + 1 + close_br + 1;
                if after_br < chars.len() && chars[after_br] == '(' {
                    if let Some(close_pa) = chars[after_br + 1..].iter().position(|&c| c == ')') {
                        let label: String = chars[i + 1..i + 1 + close_br].iter().collect();
                        let raw_href: String = chars[after_br + 1..after_br + 1 + close_pa]
                            .iter()
                            .collect();
                        let safe_href = sanitize_doc_href(&raw_href);
                        out.push_str(&format!(
                            "<a href=\"{}\">{}</a>",
                            escape_html(&safe_href),
                            render_inline_md(&label)
                        ));
                        i = after_br + 1 + close_pa + 1;
                        continue;
                    }
                }
            }
        }
        // Plain character (HTML-escaped)
        match chars[i] {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
        i += 1;
    }

    out
}

fn find_double_star(slice: &[char]) -> Option<usize> {
    (0..slice.len().saturating_sub(1)).find(|&idx| slice[idx] == '*' && slice[idx + 1] == '*')
}

fn sanitize_doc_href(raw: &str) -> String {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("javascript:") || lower.starts_with("data:") {
        return "#".to_string();
    }
    // Rewrite relative chapter links like `02-workspace-and-prompts.md` to `/help/02-workspace-and-prompts`
    if lower.ends_with(".md") && !lower.starts_with("http://") && !lower.starts_with("https://") {
        let stem = trimmed
            .rsplit('/')
            .next()
            .unwrap_or(trimmed)
            .trim_end_matches(".md");
        return format!("/help/{}", normalize_slug(stem));
    }
    trimmed.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    use crate::query::PlaneAEngine;
    use crate::server::{build_router, ServerConfig};

    #[test]
    fn markdown_renderer_escapes_xss_and_renders_tables_and_code() {
        let md = "# Title <script>alert(1)</script>\n\n\
                  **Bold** and `code` and [bad](javascript:alert(1))\n\n\
                  | Col | Val |\n\
                  | :--- | :--- |\n\
                  | A | 1 |\n";
        let html = render_markdown_safe(md);
        assert!(!html.contains("<script>"));
        assert!(html.contains("&lt;script&gt;"));
        assert!(html.contains("<strong>Bold</strong>"));
        assert!(html.contains("<code>code</code>"));
        assert!(!html.contains("javascript:"));
        assert!(html.contains("<table><thead><tr><th>Col</th><th>Val</th></tr></thead>"));
    }

    #[tokio::test]
    async fn decoupled_help_routes_load_on_disk_chapters_and_search() {
        let dir = tempfile::tempdir().unwrap();
        let engine = Arc::new(PlaneAEngine::open(dir.path().join("help.tsr")).unwrap());
        let state = Arc::new(AppState::new(engine, ServerConfig::default(), None));
        let app = build_router(state);

        let resp = app
            .clone()
            .oneshot(Request::builder().uri("/help").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let html = String::from_utf8(
            resp.into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes()
                .to_vec(),
        )
        .unwrap();
        assert!(html.contains("Getting Started"));

        // Search across chapters on disk
        let search = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/help?q=pgwire")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(search.status(), StatusCode::OK);
        let s_html = String::from_utf8(
            search
                .into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes()
                .to_vec(),
        )
        .unwrap();
        assert!(s_html.contains("08-headless-pgwire-and-deployment"));

        // Path traversal attempt is safely normalized & rejected with 404
        let bad = app
            .oneshot(
                Request::builder()
                    .uri("/help/..%2F..%2FCargo.toml")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(bad.status(), StatusCode::NOT_FOUND);
    }
}
