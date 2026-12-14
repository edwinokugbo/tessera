//! Prompt-Driven Table Data Analysis & Report Renderers (Markdown & Pure-Rust PDF 1.4).

use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as JsonValue};

use crate::contracts::{
    InferenceConfig, ReadOnlyQueryExecutor, RowMap, SessionClaims, TesseraError, TesseraResult,
};
use crate::query::PlaneAEngine;

const MAX_ANALYSIS_ROWS: usize = 2_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColumnProfile {
    pub name: String,
    pub data_type: String,
    pub non_null_count: usize,
    pub distinct_count: usize,
    pub numeric_min: Option<f64>,
    pub numeric_max: Option<f64>,
    pub numeric_sum: Option<f64>,
    pub numeric_avg: Option<f64>,
    pub top_values: Vec<(String, usize)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReportMetric {
    pub label: String,
    pub value: String,
    pub insight: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalyzedTableReport {
    pub title: String,
    pub table_name: String,
    pub prompt: String,
    pub generated_at: String,
    pub total_rows_in_table: u64,
    pub rows_analyzed: usize,
    pub ai_powered: bool,
    pub executive_summary: String,
    pub key_findings: Vec<String>,
    pub metrics: Vec<ReportMetric>,
    pub recommendations: Vec<String>,
    pub column_profiles: Vec<ColumnProfile>,
}

#[derive(Debug, Deserialize)]
struct LlmReportDraft {
    title: Option<String>,
    executive_summary: Option<String>,
    #[serde(default)]
    key_findings: Vec<String>,
    #[serde(default)]
    metrics: Vec<LlmMetricDraft>,
    #[serde(default)]
    recommendations: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct LlmMetricDraft {
    label: String,
    value: String,
    #[serde(default)]
    insight: String,
}

/// Executes an RBAC- and RLS-enforced scan on `table` (bounded to `MAX_ANALYSIS_ROWS` for fast
/// profiling), computes deterministic column statistics, and runs prompt-driven AI analysis
/// (with a deterministic statistical fallback when no LLM provider is configured).
pub async fn generate_table_analysis_report(
    engine: &PlaneAEngine,
    table: &str,
    prompt: &str,
    claims: &SessionClaims,
) -> TesseraResult<AnalyzedTableReport> {
    let table_schema = engine.schema.get_table(table)?;
    let table_name = table_schema.name.clone();
    let total_rows_in_table = engine.storage.table_len(&table_name).unwrap_or(0);

    let sql = format!(
        "SELECT * FROM \"{}\" LIMIT {MAX_ANALYSIS_ROWS}",
        table_name.replace('"', "\"\"")
    );
    let qres = engine.query.execute_readonly(&sql, claims).await?;
    let rows_analyzed = qres.rows.len();

    let profiles = profile_columns(&qres.columns, &table_schema, &qres.rows);
    let effective_prompt = if prompt.trim().is_empty() {
        format!(
            "Analyze {table_name} data, summarize key metrics, distributions, and recommendations."
        )
    } else {
        prompt.trim().to_string()
    };

    let mut ai_powered = false;
    let mut llm_draft: Option<LlmReportDraft> = None;

    if let Ok(settings) = engine.settings.get() {
        if let Some(mut cfg) = settings.inference {
            if let Some(ref raw_key) = cfg.api_key {
                if let Ok(resolved) = engine.vault.resolve_secret(raw_key) {
                    cfg.api_key = Some(resolved);
                }
            }
            if let Ok(draft) = call_llm_for_report(
                &cfg,
                &table_name,
                &effective_prompt,
                total_rows_in_table,
                &profiles,
                &qres.rows,
            )
            .await
            {
                ai_powered = true;
                llm_draft = Some(draft);
            }
        }
    }

    let (title, executive_summary, key_findings, metrics, recommendations) = match llm_draft {
        Some(d) => (
            d.title
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| format!("Analysis Report: {table_name}")),
            d.executive_summary
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| {
                    build_fallback_summary(
                        &table_name,
                        &effective_prompt,
                        total_rows_in_table,
                        rows_analyzed,
                        &profiles,
                    )
                }),
            if d.key_findings.is_empty() {
                build_fallback_findings(&profiles)
            } else {
                d.key_findings
            },
            if d.metrics.is_empty() {
                build_fallback_metrics(total_rows_in_table, rows_analyzed, &profiles)
            } else {
                d.metrics
                    .into_iter()
                    .map(|m| ReportMetric {
                        label: m.label,
                        value: m.value,
                        insight: m.insight,
                    })
                    .collect()
            },
            if d.recommendations.is_empty() {
                build_fallback_recommendations(&table_name, &profiles)
            } else {
                d.recommendations
            },
        ),
        None => (
            format!("Data Analysis Report: {table_name}"),
            build_fallback_summary(
                &table_name,
                &effective_prompt,
                total_rows_in_table,
                rows_analyzed,
                &profiles,
            ),
            build_fallback_findings(&profiles),
            build_fallback_metrics(total_rows_in_table, rows_analyzed, &profiles),
            build_fallback_recommendations(&table_name, &profiles),
        ),
    };

    Ok(AnalyzedTableReport {
        title,
        table_name,
        prompt: effective_prompt,
        generated_at: Utc::now().format("%Y-%m-%d %H:%M UTC").to_string(),
        total_rows_in_table,
        rows_analyzed,
        ai_powered,
        executive_summary,
        key_findings,
        metrics,
        recommendations,
        column_profiles: profiles,
    })
}

fn profile_columns(
    columns: &[String],
    table_schema: &crate::contracts::TableSchema,
    rows: &[RowMap],
) -> Vec<ColumnProfile> {
    let mut profiles = Vec::with_capacity(columns.len());
    for col in columns {
        let dtype = table_schema
            .columns
            .iter()
            .find(|c| c.name == *col)
            .map(|c| format!("{:?}", c.data_type))
            .unwrap_or_else(|| "Text".to_string());

        let mut non_null = 0usize;
        let mut distinct: HashSet<String> = HashSet::new();
        let mut freq: BTreeMap<String, usize> = BTreeMap::new();
        let mut nums: Vec<f64> = Vec::new();

        for r in rows {
            match r.get(col) {
                None | Some(JsonValue::Null) => {}
                Some(v) => {
                    non_null += 1;
                    let s = match v {
                        JsonValue::String(st) => st.clone(),
                        JsonValue::Number(n) => {
                            if let Some(f) = n.as_f64() {
                                nums.push(f);
                            }
                            n.to_string()
                        }
                        JsonValue::Bool(b) => b.to_string(),
                        other => other.to_string(),
                    };
                    distinct.insert(s.clone());
                    *freq.entry(s).or_insert(0) += 1;
                }
            }
        }

        let (numeric_min, numeric_max, numeric_sum, numeric_avg) = if nums.is_empty() {
            (None, None, None, None)
        } else {
            let min = nums.iter().copied().fold(f64::INFINITY, f64::min);
            let max = nums.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let sum: f64 = nums.iter().sum();
            let avg = sum / (nums.len() as f64);
            (Some(min), Some(max), Some(sum), Some(avg))
        };

        let mut top_values: Vec<(String, usize)> = freq.into_iter().collect();
        top_values.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        top_values.truncate(5);

        profiles.push(ColumnProfile {
            name: col.clone(),
            data_type: dtype,
            non_null_count: non_null,
            distinct_count: distinct.len(),
            numeric_min,
            numeric_max,
            numeric_sum,
            numeric_avg,
            top_values,
        });
    }
    profiles
}

async fn call_llm_for_report(
    cfg: &InferenceConfig,
    table_name: &str,
    prompt: &str,
    total_rows: u64,
    profiles: &[ColumnProfile],
    rows: &[RowMap],
) -> TesseraResult<LlmReportDraft> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(cfg.timeout_secs.clamp(5, 120)))
        .build()
        .map_err(|e| TesseraError::Internal(format!("HTTP client init failed: {e}")))?;

    let sample_rows: Vec<&RowMap> = rows.iter().take(12).collect();
    let payload_context = json!({
        "table": table_name,
        "total_rows_in_table": total_rows,
        "rows_analyzed": rows.len(),
        "user_analysis_prompt": prompt,
        "column_profiles": profiles,
        "sample_rows": sample_rows,
    });

    let system_prompt = "You are Tessera's senior data analyst. Analyze the verified table statistics and sample rows according to the user's prompt. Return ONLY valid JSON with keys: title (string), executive_summary (string), key_findings (array of strings), metrics (array of {label, value, insight}), recommendations (array of strings). Never invent numbers not grounded in the provided statistics.";

    let base = cfg.base_url.trim_end_matches('/');
    let url = format!("{base}/chat/completions");
    let mut req = client.post(url).json(&json!({
        "model": cfg.model,
        "temperature": 0.2,
        "messages": [
            { "role": "system", "content": system_prompt },
            { "role": "user", "content": serde_json::to_string_pretty(&payload_context).unwrap_or_default() }
        ]
    }));
    if let Some(ref key) = cfg.api_key {
        let trimmed = key.trim();
        if !trimmed.is_empty() {
            req = req.bearer_auth(trimmed);
        }
    }

    let resp = req.send().await.map_err(|e| {
        TesseraError::InferenceError(format!("Report inference request failed: {e}"))
    })?;
    if !resp.status().is_success() {
        return Err(TesseraError::InferenceError(format!(
            "Report inference HTTP {}",
            resp.status()
        )));
    }
    let body: JsonValue = resp
        .json()
        .await
        .map_err(|e| TesseraError::InferenceError(format!("Invalid report inference JSON: {e}")))?;
    let content = body["choices"][0]["message"]["content"]
        .as_str()
        .ok_or_else(|| TesseraError::InferenceError("Missing choices[0].message.content".into()))?;
    let cleaned = strip_json_fences(content);
    serde_json::from_str::<LlmReportDraft>(&cleaned)
        .map_err(|e| TesseraError::InferenceError(format!("Failed to parse report JSON: {e}")))
}

fn strip_json_fences(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("```") {
        let after_lang = rest.split_once('\n').map(|(_, body)| body).unwrap_or(rest);
        return after_lang
            .trim()
            .strip_suffix("```")
            .unwrap_or(after_lang)
            .trim()
            .to_string();
    }
    trimmed.to_string()
}

fn build_fallback_summary(
    table_name: &str,
    prompt: &str,
    total_rows: u64,
    rows_analyzed: usize,
    profiles: &[ColumnProfile],
) -> String {
    let num_cols = profiles.iter().filter(|p| p.numeric_avg.is_some()).count();
    format!(
        "Analyzed {rows_analyzed} visible row(s) (of {total_rows} total) across {} column(s) ({num_cols} numeric) in '{table_name}' for request: \"{prompt}\".",
        profiles.len()
    )
}

fn build_fallback_metrics(
    total_rows: u64,
    rows_analyzed: usize,
    profiles: &[ColumnProfile],
) -> Vec<ReportMetric> {
    let mut out = vec![
        ReportMetric {
            label: "Total Rows in Table".into(),
            value: total_rows.to_string(),
            insight: "O(1) storage metadata count".into(),
        },
        ReportMetric {
            label: "Rows Profiled".into(),
            value: rows_analyzed.to_string(),
            insight: "RLS-filtered sample analyzed".into(),
        },
    ];
    for p in profiles {
        if let (Some(sum), Some(avg), Some(min), Some(max)) =
            (p.numeric_sum, p.numeric_avg, p.numeric_min, p.numeric_max)
        {
            out.push(ReportMetric {
                label: format!("{} (Sum / Avg)", p.name),
                value: format!("{sum:.2} / {avg:.2}"),
                insight: format!("Range: {min:.2} .. {max:.2}"),
            });
        }
    }
    out
}

fn build_fallback_findings(profiles: &[ColumnProfile]) -> Vec<String> {
    let mut out = Vec::new();
    for p in profiles {
        if let (Some(min), Some(max), Some(avg)) = (p.numeric_min, p.numeric_max, p.numeric_avg) {
            out.push(format!(
                "Numeric column '{}': min {min:.2}, max {max:.2}, average {avg:.2} ({} non-null).",
                p.name, p.non_null_count
            ));
        } else if !p.top_values.is_empty() {
            let top_str: Vec<String> = p
                .top_values
                .iter()
                .take(3)
                .map(|(v, c)| format!("{v} ({c})"))
                .collect();
            out.push(format!(
                "Column '{}' has {} distinct value(s); top: {}.",
                p.name,
                p.distinct_count,
                top_str.join(", ")
            ));
        }
    }
    if out.is_empty() {
        out.push("No non-null values found in the analyzed sample.".into());
    }
    out
}

fn build_fallback_recommendations(table_name: &str, profiles: &[ColumnProfile]) -> Vec<String> {
    let mut recs = vec![format!(
        "Configure an AI inference provider in Admin Manager to enrich '{table_name}' reports with narrative domain insights."
    )];
    if profiles.iter().any(|p| p.non_null_count == 0) {
        recs.push("Review columns with 100% NULL values for cleanup or default rules.".into());
    }
    recs
}

/// Renders an `AnalyzedTableReport` into clean GitHub-Flavored Markdown.
pub fn render_report_markdown(r: &AnalyzedTableReport) -> String {
    let mut md = String::new();
    md.push_str(&format!("# {}\n\n", r.title));
    md.push_str(&format!(
        "- **Table:** `{}`\n- **Generated:** {}\n- **Prompt:** {}\n- **Scope:** {} rows analyzed ({} total in table) · Mode: {}\n\n",
        r.table_name,
        r.generated_at,
        r.prompt,
        r.rows_analyzed,
        r.total_rows_in_table,
        if r.ai_powered { "AI Analysis (Plane B)" } else { "Deterministic Profile (Plane A)" }
    ));
    md.push_str("## Executive Summary\n\n");
    md.push_str(&r.executive_summary);
    md.push_str("\n\n");

    if !r.metrics.is_empty() {
        md.push_str("## Key Metrics\n\n");
        md.push_str("| Metric | Value | Insight |\n| :--- | :--- | :--- |\n");
        for m in &r.metrics {
            md.push_str(&format!(
                "| {} | {} | {} |\n",
                escape_md(&m.label),
                escape_md(&m.value),
                escape_md(&m.insight)
            ));
        }
        md.push('\n');
    }

    if !r.key_findings.is_empty() {
        md.push_str("## Key Findings\n\n");
        for f in &r.key_findings {
            md.push_str(&format!("- {f}\n"));
        }
        md.push('\n');
    }

    if !r.recommendations.is_empty() {
        md.push_str("## Recommendations\n\n");
        for rec in &r.recommendations {
            md.push_str(&format!("- {rec}\n"));
        }
        md.push('\n');
    }

    if !r.column_profiles.is_empty() {
        md.push_str("## Column Breakdown\n\n");
        md.push_str("| Column | Type | Non-Null | Distinct | Top Values / Range |\n| :--- | :--- | ---: | ---: | :--- |\n");
        for p in &r.column_profiles {
            let summary = if let (Some(min), Some(max), Some(avg)) =
                (p.numeric_min, p.numeric_max, p.numeric_avg)
            {
                format!("min {min:.2}, max {max:.2}, avg {avg:.2}")
            } else {
                p.top_values
                    .iter()
                    .take(3)
                    .map(|(v, c)| format!("{v} ({c})"))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            md.push_str(&format!(
                "| `{}` | {} | {} | {} | {} |\n",
                escape_md(&p.name),
                escape_md(&p.data_type),
                p.non_null_count,
                p.distinct_count,
                escape_md(&summary)
            ));
        }
    }
    md
}

fn escape_md(s: &str) -> String {
    s.replace('|', "\\|").replace(['\r', '\n'], " ")
}

/// Renders an `AnalyzedTableReport` into a valid multi-page binary PDF 1.4 document using
/// standard built-in Helvetica / Helvetica-Bold fonts (zero external tools or C dependencies).
pub fn render_report_pdf(r: &AnalyzedTableReport) -> Vec<u8> {
    let mut lines: Vec<(bool, f32, String)> = Vec::new();
    lines.push((true, 16.0, r.title.clone()));
    lines.push((
        false,
        9.5,
        format!(
            "Table: {}  |  Generated: {}  |  Rows: {} analyzed / {} total",
            r.table_name, r.generated_at, r.rows_analyzed, r.total_rows_in_table
        ),
    ));
    lines.push((false, 9.5, format!("Prompt: {}", r.prompt)));
    lines.push((false, 6.0, String::new()));

    lines.push((true, 12.0, "Executive Summary".into()));
    for w in wrap_text(&r.executive_summary, 88) {
        lines.push((false, 10.0, w));
    }
    lines.push((false, 6.0, String::new()));

    if !r.metrics.is_empty() {
        lines.push((true, 12.0, "Key Metrics".into()));
        for m in &r.metrics {
            let row = if m.insight.is_empty() {
                format!("* {}: {}", m.label, m.value)
            } else {
                format!("* {}: {} ({})", m.label, m.value, m.insight)
            };
            for w in wrap_text(&row, 88) {
                lines.push((false, 10.0, w));
            }
        }
        lines.push((false, 6.0, String::new()));
    }

    if !r.key_findings.is_empty() {
        lines.push((true, 12.0, "Key Findings".into()));
        for f in &r.key_findings {
            for w in wrap_text(&format!("* {f}"), 88) {
                lines.push((false, 10.0, w));
            }
        }
        lines.push((false, 6.0, String::new()));
    }

    if !r.recommendations.is_empty() {
        lines.push((true, 12.0, "Recommendations".into()));
        for rec in &r.recommendations {
            for w in wrap_text(&format!("* {rec}"), 88) {
                lines.push((false, 10.0, w));
            }
        }
        lines.push((false, 6.0, String::new()));
    }

    if !r.column_profiles.is_empty() {
        lines.push((true, 12.0, "Column Breakdown".into()));
        for p in &r.column_profiles {
            let detail = if let (Some(min), Some(max), Some(avg)) =
                (p.numeric_min, p.numeric_max, p.numeric_avg)
            {
                format!(
                    "{} ({}): {} non-null, {} distinct | min {:.2}, max {:.2}, avg {:.2}",
                    p.name, p.data_type, p.non_null_count, p.distinct_count, min, max, avg
                )
            } else {
                let top = p
                    .top_values
                    .iter()
                    .take(3)
                    .map(|(v, c)| format!("{v} ({c})"))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!(
                    "{} ({}): {} non-null, {} distinct | top: {}",
                    p.name, p.data_type, p.non_null_count, p.distinct_count, top
                )
            };
            for w in wrap_text(&detail, 88) {
                lines.push((false, 9.5, w));
            }
        }
    }

    // Paginate into US Letter (612 x 792 pt) content streams
    let mut pages: Vec<String> = Vec::new();
    let mut cur = String::from("BT\n");
    let mut y: f32 = 748.0;
    for (bold, size, text) in lines {
        let step = if text.is_empty() { size } else { size + 4.5 };
        if y - step < 52.0 {
            cur.push_str("ET\n");
            pages.push(cur);
            cur = String::from("BT\n");
            y = 748.0;
        }
        if !text.is_empty() {
            let font = if bold { "/F2" } else { "/F1" };
            cur.push_str(&format!(
                "{font} {size:.1} Tf 1 0 0 1 48.0 {y:.1} Tm ({}) Tj\n",
                escape_pdf_text(&text)
            ));
        }
        y -= step;
    }
    cur.push_str("ET\n");
    pages.push(cur);

    assemble_pdf_document(&pages)
}

fn wrap_text(input: &str, max_chars: usize) -> Vec<String> {
    let mut out = Vec::new();
    for para in input.lines() {
        let mut line = String::new();
        for word in para.split_whitespace() {
            if line.is_empty() {
                line.push_str(word);
            } else if line.len() + 1 + word.len() <= max_chars {
                line.push(' ');
                line.push_str(word);
            } else {
                out.push(line);
                line = word.to_string();
            }
        }
        if !line.is_empty() {
            out.push(line);
        }
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

fn escape_pdf_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        let c = match ch {
            '—' | '–' => '-',
            '•' | '·' => '*',
            '“' | '”' => '"',
            '‘' | '’' => '\'',
            c if c.is_ascii() && !c.is_control() => c,
            _ => ' ',
        };
        match c {
            '\\' => out.push_str("\\\\"),
            '(' => out.push_str("\\("),
            ')' => out.push_str("\\)"),
            _ => out.push(c),
        }
    }
    out
}

fn assemble_pdf_document(page_streams: &[String]) -> Vec<u8> {
    let mut buf: Vec<u8> = Vec::new();
    buf.extend_from_slice(b"%PDF-1.4\n");

    // Object numbering:
    // 1: Catalog, 2: Pages, 3: F1 Helvetica, 4: F2 Helvetica-Bold
    // For each page i (0..N): Page obj = 5 + i*2, Content obj = 6 + i*2
    let mut offsets: Vec<usize> = vec![0];
    let n = page_streams.len();
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 5 + i * 2)).collect();

    let push_obj = |buf: &mut Vec<u8>, offsets: &mut Vec<usize>, id: usize, body: &str| {
        offsets.push(buf.len());
        buf.extend_from_slice(format!("{id} 0 obj\n{body}\nendobj\n").as_bytes());
    };

    push_obj(
        &mut buf,
        &mut offsets,
        1,
        "<< /Type /Catalog /Pages 2 0 R >>",
    );
    push_obj(
        &mut buf,
        &mut offsets,
        2,
        &format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" ")),
    );
    push_obj(
        &mut buf,
        &mut offsets,
        3,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    );
    push_obj(
        &mut buf,
        &mut offsets,
        4,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>",
    );

    for (i, stream) in page_streams.iter().enumerate() {
        let page_id = 5 + i * 2;
        let content_id = page_id + 1;
        push_obj(
            &mut buf,
            &mut offsets,
            page_id,
            &format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents {content_id} 0 R >>"
            ),
        );
        push_obj(
            &mut buf,
            &mut offsets,
            content_id,
            &format!("<< /Length {} >>\nstream\n{stream}endstream", stream.len()),
        );
    }

    let xref_pos = buf.len();
    let total_objs = offsets.len();
    buf.extend_from_slice(format!("xref\n0 {total_objs}\n0000000000 65535 f \n").as_bytes());
    for off in offsets.iter().skip(1) {
        buf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    buf.extend_from_slice(
        format!("trailer\n<< /Size {total_objs} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n")
            .as_bytes(),
    );
    buf
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::ImportFormat;
    use crate::io::IoEngine;
    use std::collections::HashMap;
    use std::sync::Arc;

    #[tokio::test]
    async fn deterministic_analysis_renders_valid_markdown_and_pdf() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("report.tsr");
        let engine = Arc::new(PlaneAEngine::open(&db_path).unwrap());
        engine
            .schema
            .apply_ddl(
                "CREATE TABLE invoices (id TEXT PRIMARY KEY, vendor TEXT NOT NULL, amount REAL NOT NULL, status TEXT NOT NULL)",
            )
            .unwrap();
        let io = IoEngine::new(Arc::clone(&engine));
        let csv_data = "id,vendor,amount,status\ni1,Acme,1200.5,overdue\ni2,Beta,800.0,paid\ni3,Acme,450.0,overdue\n";
        io.import_table("invoices", ImportFormat::Csv, csv_data.as_bytes(), false)
            .unwrap();

        let admin = SessionClaims {
            user_id: "adm-1".into(),
            email: "admin@test".into(),
            role_id: "admin".into(),
            is_admin: true,
            custom: HashMap::new(),
        };
        let report = generate_table_analysis_report(
            &engine,
            "invoices",
            "Analyze overdue exposure and vendor concentration",
            &admin,
        )
        .await
        .unwrap();
        assert_eq!(report.rows_analyzed, 3);

        let md = render_report_markdown(&report);
        assert!(md.contains("# Data Analysis Report: invoices"));
        assert!(md.contains("Analyze overdue exposure and vendor concentration"));
        assert!(md.contains("## Key Metrics"));

        let pdf = render_report_pdf(&report);
        assert!(pdf.starts_with(b"%PDF-1.4"));
        assert!(pdf.windows(5).any(|w| w == b"%%EOF"));
        assert!(String::from_utf8_lossy(&pdf).contains("/Type /Page"));
    }
}
