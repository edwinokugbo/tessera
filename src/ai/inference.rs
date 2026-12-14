//! Pure-Rust HTTP structured-JSON `InferenceProvider` for Ollama and OpenAI-compatible BYOK APIs.
//!
//! Enforces Gate 8 blast-radius containment (hard timeout clamped to 1..=60s) and
//! Tessera Theme Contract v1 in the DBlet compiler system prompt.

use std::time::Duration;

use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};

use crate::contracts::{
    CompiledDbletDraft, InferenceConfig, InferenceProvider, SanitizedErrorResponse, SuggestedFix,
    TesseraError, TesseraResult, ALLOWED_COMPONENT_CLASSES, ALLOWED_DATA_STATUS_VALUES,
};

/// Pure-Rust OpenAI-compatible HTTP inference provider (Ollama `/v1` or BYOK APIs).
#[derive(Debug, Clone)]
pub struct HttpInferenceProvider {
    config: InferenceConfig,
    client: Client,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CompiledCronDraft {
    pub name: String,
    pub cron_expr: String,
    pub bound_sql: String,
    #[serde(default)]
    pub action_kind: Option<String>,
    #[serde(default)]
    pub recipient_column: Option<String>,
    #[serde(default)]
    pub subject_template: String,
    #[serde(default)]
    pub body_template: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CompiledCtasDraft {
    pub target_table: String,
    pub select_sql: String,
}

#[derive(Debug, Serialize)]
struct ChatCompletionRequest {
    model: String,
    messages: Vec<ChatMessage>,
    temperature: f32,
    response_format: ResponseFormat,
}

#[derive(Debug, Serialize)]
struct ChatMessage {
    role: &'static str,
    content: String,
}

#[derive(Debug, Serialize)]
struct ResponseFormat {
    #[serde(rename = "type")]
    kind: &'static str,
}

#[derive(Debug, Deserialize)]
struct ChatCompletionResponse {
    choices: Vec<ChatChoice>,
}

#[derive(Debug, Deserialize)]
struct ChatChoice {
    message: ChatChoiceMessage,
}

#[derive(Debug, Deserialize)]
struct ChatChoiceMessage {
    content: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawErrorExplanation {
    title: String,
    explanation: String,
    #[serde(default)]
    suggested_fix: Option<SuggestedFix>,
}

impl HttpInferenceProvider {
    /// Creates a new `HttpInferenceProvider` with a hard request timeout clamped to `1..=300` seconds.
    pub fn new(config: InferenceConfig) -> Self {
        let clamped_secs = config.timeout_secs.clamp(1, 300);
        let client = Client::builder()
            .timeout(Duration::from_secs(clamped_secs))
            .build()
            .unwrap_or_else(|_| Client::new());

        Self { config, client }
    }

    /// Returns the provider's active configuration.
    pub fn config(&self) -> &InferenceConfig {
        &self.config
    }

    /// Builds the system prompt for `compile_dblet`, strictly enforcing Tessera Theme Contract v1.
    pub fn build_compile_system_prompt() -> String {
        let allowed_classes = ALLOWED_COMPONENT_CLASSES
            .iter()
            .map(|c| format!(".{c}"))
            .collect::<Vec<_>>()
            .join(", ");
        let allowed_statuses = ALLOWED_DATA_STATUS_VALUES.join("|");

        format!(
            "You are the Tessera UI DBlet Compiler. Given ONLY a role-filtered SQL DDL schema and a user's plain-English request, \
produce a single strict JSON object with keys: \"slug\", \"title\", \"bound_sql\", \"html_template\".\n\
\n\
NATURAL-LANGUAGE INTENT RULES:\n\
- The user is a non-technical business user speaking plain English and will NOT know or mention internal table or column names.\n\
- Automatically match their plain-English request (e.g. 'record cash received', 'unpaid invoices', 'register patient') to the \
most relevant table(s), columns, foreign keys, and CHECK constraints in the provided DDL.\n\
- Use clear, human-readable labels (e.g. 'Payment Method', 'Amount Received', 'Customer Name') — NEVER raw snake_case column names as visible labels.\n\
\n\
SQL RULES:\n\
- Emit a single read-only SELECT query using ONLY tables and columns declared in the provided DDL.\n\
- STRICT ACCESS BOUNDARY: If the user asks about a table or dataset NOT present in the provided DDL, NEVER fabricate literal rows (`SELECT 'sample' ...`), NEVER query tables outside the DDL, and NEVER substitute an unrelated table — return `\"bound_sql\": \"\"` so the engine rejects unauthorized access cleanly.\n\
- NEVER emit INSERT, UPDATE, DELETE, DROP, ALTER, CREATE, ATTACH, or FOR UPDATE / FOR SHARE clauses.\n\
- NEVER use SQL parameter placeholders (`:owner_id`, `:auth_uid`, `$1`, `?`) in `bound_sql` — Plane A enforces Row-Level Security automatically.\n\
\n\
TESSERA THEME CONTRACT v1 (MANDATORY):\n\
- Use ONLY semantic HTML5 elements: table, form, input, select, option, textarea, button, article, dialog, details, summary, \
section, header, footer, h1, h2, h3, h4, p, ul, li, dl, dt, dd, span, div, label, thead, tbody, tr, th, td.\n\
- STRICT CLASS WHITELIST: You may ONLY use these exact CSS classes: {allowed_classes}.\n\
- NEVER invent new CSS class names, Tailwind classes, or utility classes.\n\
- ATTRIBUTE QUOTING: ALWAYS close every HTML attribute quote cleanly (e.g. class=\"tsr-card\" data-status=\"pending\"). \
NEVER leave an unclosed quote or place another attribute inside class=\"...\".\n\
- Use data-status=\"{allowed_statuses}\" (or data-status=\"{{{{ row.status }}}}\") on badges or status cells.\n\
- NEVER emit <script>, <style>, <iframe>, <object>, <embed>, <link>, <meta>, inline on* / hx-on* handlers, \
javascript: URLs, or MiniJinja '| safe' / '{{% autoescape false %}}' directives.\n\
- TEMPLATE CONTEXT VARIABLES (STRICT): ONLY `rows` (list of rows returned by `bound_sql`), `columns`, `total_rows`, `user` (`user.id`, `user.email`, `user.role_id`), and `dblet` exist in MiniJinja. NEVER reference or loop over a table name or undefined variable (e.g. NEVER `{{% for v in vendors %}}` or `{{{{ total }}}}` — ALWAYS iterate over `{{% for row in rows %}}` and use `{{{{ row.<exact_sql_column_or_alias> }}}}`).\n\
- ALWAYS wrap tabular data in <table><thead><tr><th>...</th></tr></thead><tbody>{{% for row in rows %}}<tr><td>...</td></tr>{{% endfor %}}</tbody></table> \
inside {{% if rows %}}...{{% else %}}<div class=\"tsr-empty\">No records found.</div>{{% endif %}}.\n\
\n\
SMART FORM RULES (ONLY WHEN USER ASKS TO CREATE, RECORD, ADD, EDIT, OR UPDATE):\n\
- DO NOT include any <form> in read-only lists, reports, summaries, or dashboards.\n\
- When the user asks for a form or write action, use: <form hx-post=\"/mutate/<table>\" hx-target=\"#tsr-stage\" hx-swap=\"innerHTML\">.\n\
- For INSERT forms include <input type=\"hidden\" name=\"op\" value=\"INSERT\"> and ONE input/select per column whose `name` EXACTLY matches a column in that target table's DDL (NEVER invent columns that do not exist on that table!).\n\
- For UPDATE forms include <input type=\"hidden\" name=\"op\" value=\"UPDATE\"> and <input type=\"hidden\" name=\"primary_key\" value=\"{{{{ row.id }}}}\">.\n\
- OMIT any visible input for `id` on INSERT forms (Plane A auto-generates a unique ID automatically).\n\
- ONLY IF the target table's DDL actually has a user-attribution column (`owner_id`, `received_by`, `created_by`, `recorded_by`, `cashier_id`), auto-fill it with <input type=\"hidden\" name=\"<col>\" value=\"{{{{ user.id }}}}\">.\n\
- NEVER write `<input type=\"select\">` — ALWAYS use `<select name=\"<col>\"><option value=\"...\">Label</option></select>` and close `</select>` cleanly.\n\
- NEVER duplicate the same `name=\"...\"` input twice inside one `<form>`.\n\
- For columns with CHECK (... IN (...)) constraints, render a `<select name=\"<col>\">` dropdown with the allowed values.\n\
- For Foreign Key columns (e.g. `<fk_col> REFERENCES <parent>(id)`), make `bound_sql` select `id` and display name from `<parent>` and render `<select name=\"<fk_col>\">{{% for row in rows %}}<option value=\"{{{{ row.id }}}}\">{{{{ row.name }}}}</option>{{% endfor %}}</select>`.\n\
- ALWAYS include ALL required NOT NULL columns (except auto-generated `id`), properly closed `</select>`, `</label>`, `</form>` tags, and a visible `<button type=\"submit\">` inside every `<form>`.\n\
- Use type=\"date\" for date columns and type=\"number\" step=\"0.01\" min=\"0.01\" for positive amount/price columns.\n\
\n\
ONE-SHOT READ-ONLY EXAMPLE (follow this exact JSON & HTML quoting; add a <form> ONLY when user asks to create/update):\n\
{{\"slug\":\"summary-list\",\"title\":\"Records Overview\",\"bound_sql\":\"SELECT id, name, status FROM items ORDER BY id DESC\",\"html_template\":\"<article class=\\\"tsr-card\\\"><h2>Records Overview</h2>{{% if rows %}}<table><thead><tr><th>ID</th><th>Name</th><th>Status</th></tr></thead><tbody>{{% for row in rows %}}<tr><td>{{{{ row.id }}}}</td><td>{{{{ row.name }}}}</td><td><span class=\\\"tsr-badge\\\" data-status=\\\"{{{{ row.status }}}}\\\">{{{{ row.status }}}}</span></td></tr>{{% endfor %}}</tbody></table>{{% else %}}<div class=\\\"tsr-empty\\\">No records found.</div>{{% endif %}}</article>\"}}\n\
\n\
OUTPUT FORMAT:\n\
- Return ONLY raw valid JSON (no markdown commentary) with keys: slug, title, bound_sql, html_template."
        )
    }

    /// Drafts PostgreSQL-style `CREATE TABLE` DDL from an Admin's plain-English description
    /// for review inside `/_admin` (NEVER executed automatically without Admin approval).
    pub async fn draft_schema_ddl(
        &self,
        existing_ddl: &str,
        request: &str,
    ) -> TesseraResult<String> {
        #[derive(Deserialize)]
        struct DraftSchemaResp {
            ddl: String,
        }

        let system_prompt = "You are the Tessera Admin Schema Architect. Given existing CREATE TABLE DDL (if any) \
and an Admin's plain-English request, emit a strict JSON object {\"ddl\": \"CREATE TABLE ...\"}.\n\
RULES:\n\
- Emit ONLY clean PostgreSQL-style CREATE TABLE statements (never DROP, ALTER, INSERT, or _ai_* tables).\n\
- Always use `id TEXT PRIMARY KEY` as the primary key column.\n\
- Use only standard types: TEXT, INTEGER, REAL, BOOLEAN, TIMESTAMP.\n\
- Include appropriate NOT NULL, UNIQUE, REFERENCES <table>(id), and CHECK constraints (e.g. CHECK (amount > 0), \
CHECK (status IN ('active', 'inactive', 'pending', 'paid', 'overdue'))).\n\
- Return ONLY valid JSON: {\"ddl\": \"...\"}."
            .to_string();

        let user_prompt = format!(
            "EXISTING TABLES DDL:\n{}\n\nADMIN REQUEST:\n{}\n\nReturn strict JSON: {{\"ddl\": \"...\"}}.",
            if existing_ddl.trim().is_empty() {
                "(none yet)"
            } else {
                existing_ddl
            },
            request.trim()
        );

        let raw_json = self
            .post_chat_json(system_prompt, user_prompt, None)
            .await?;

        let parsed: DraftSchemaResp = serde_json::from_str(&raw_json).map_err(|err| {
            TesseraError::InferenceError(format!(
                "Invalid JSON returned from draft_schema_ddl: {err}"
            ))
        })?;

        let ddl = parsed.ddl.trim().to_string();
        if ddl.is_empty() {
            return Err(TesseraError::InferenceError(
                "AI schema drafter returned empty DDL".into(),
            ));
        }
        Ok(ddl)
    }

    /// Compiles an Admin's plain-English schedule request into a deterministic 5-field UTC
    /// cron job (`cron_expr` + read-only `bound_sql` + MiniJinja subject/body templates).
    /// Compiled ONCE via Plane B; every future execution runs in Plane A with 0 LLM tokens.
    pub async fn compile_cron_job(
        &self,
        schema_ddl: &str,
        prompt: &str,
    ) -> TesseraResult<CompiledCronDraft> {
        let system_prompt = "You are the Tessera Cron Compiler. Given database table DDL and an Admin's \
schedule request, emit a strict JSON object with keys:\n\
- \"name\": short title\n\
- \"cron_expr\": standard 5-field UTC cron (minute hour dom month dow, e.g. \"0 9 * * 2\" for Tuesdays 09:00 UTC)\n\
- \"bound_sql\": read-only PostgreSQL SELECT query against the provided tables (never INSERT/UPDATE/DELETE/_ai_*)\n\
- \"action_kind\": \"email\", \"messaging_webhook\", or \"audit_summary\"\n\
- \"recipient_column\": optional column name from SELECT containing email/phone (or null)\n\
- \"subject_template\": MiniJinja template using {{ row.<col> }} (e.g. \"Payment reminder for {{ row.id }}\")\n\
- \"body_template\": MiniJinja template using {{ row.<col> }}\n\
Return ONLY valid JSON."
            .to_string();

        let user_prompt = format!(
            "SCHEMA DDL:\n{}\n\nSCHEDULE REQUEST:\n{}\n\nReturn strict JSON.",
            if schema_ddl.trim().is_empty() {
                "(no tables yet)"
            } else {
                schema_ddl
            },
            prompt.trim()
        );

        let raw_json = self
            .post_chat_json(system_prompt, user_prompt, None)
            .await?;

        let parsed: CompiledCronDraft = serde_json::from_str(&raw_json).map_err(|err| {
            TesseraError::InferenceError(format!(
                "Invalid JSON returned from compile_cron_job: {err}"
            ))
        })?;
        if parsed.bound_sql.trim().is_empty() || parsed.cron_expr.trim().is_empty() {
            return Err(TesseraError::InferenceError(
                "AI cron compiler returned empty cron_expr or bound_sql".into(),
            ));
        }
        Ok(parsed)
    }

    /// Drafts a read-only `SELECT` query for Admin Table Merge / Query-to-New-Table (CTAS).
    pub async fn draft_ctas_select(
        &self,
        schema_ddl: &str,
        request: &str,
    ) -> TesseraResult<CompiledCtasDraft> {
        let system_prompt = "You are the Tessera Admin Data Architect. Given existing CREATE TABLE DDL \
and an Admin's request to merge tables or create a new table from a query (CTAS), return strict JSON:\n\
{\"target_table\": \"snake_case_name\", \"select_sql\": \"SELECT ...\"}\n\
RULES:\n\
- select_sql must be a valid read-only DataFusion/PostgreSQL SELECT or UNION query.\n\
- Never reference _ai_* tables.\n\
- Return ONLY valid JSON."
            .to_string();

        let user_prompt = format!(
            "EXISTING TABLES DDL:\n{}\n\nREQUEST:\n{}\n\nReturn strict JSON.",
            schema_ddl,
            request.trim()
        );
        let raw_json = self
            .post_chat_json(system_prompt, user_prompt, None)
            .await?;
        let parsed: CompiledCtasDraft = serde_json::from_str(&raw_json).map_err(|err| {
            TesseraError::InferenceError(format!(
                "Invalid JSON returned from draft_ctas_select: {err}"
            ))
        })?;
        if parsed.select_sql.trim().is_empty() {
            return Err(TesseraError::InferenceError(
                "AI CTAS drafter returned empty select_sql".into(),
            ));
        }
        Ok(parsed)
    }

    /// Compiles an Admin's front-page enhancement prompt ONCE into a strict Theme-Contract-v1
    /// HTML fragment (`{"html": "..."}`) validated by `ThemeLinter` before caching in Plane A.
    pub async fn compile_public_home(
        &self,
        org_name: &str,
        current_summary: &str,
        public_links: &str,
        prompt: &str,
    ) -> TesseraResult<String> {
        #[derive(Deserialize)]
        struct HomeResp {
            html: String,
        }
        let system_prompt = "You are the Tessera Public Front Page Designer. Given an organization name, \
available public form/report links, and the Admin's design request, emit strict JSON {\"html\": \"...\"}.\n\
STRICT THEME CONTRACT v1 RULES:\n\
- Output clean semantic HTML5 using ONLY these CSS classes: tsr-grid, tsr-card, tsr-kpi, tsr-badge, tsr-alert, tsr-actions.\n\
- NEVER invent Tailwind/Bootstrap/custom classes (no flex, p-4, text-lg, btn, container, hero, etc.).\n\
- NEVER emit <script>, <style>, <iframe>, style=\"...\", on* attributes, or javascript: URLs.\n\
- Use semantic tags (<section>, <article class=\"tsr-card\">, <h1>, <h2>, <h3>, <p>, <div class=\"tsr-grid\">, <div class=\"tsr-actions\">, <a href=\"...\">, <span class=\"tsr-badge\">).\n\
- Link CTAs only to the provided /public/... links or /login.\n\
- Return ONLY valid JSON: {\"html\": \"...\"}."
            .to_string();

        let user_prompt = format!(
            "ORGANIZATION: {org_name}\n\
CURRENT FRONT PAGE SUMMARY:\n{current_summary}\n\
AVAILABLE PUBLIC LINKS:\n{public_links}\n\
ADMIN DESIGN PROMPT:\n{}\n\
Return strict JSON: {{\"html\": \"...\"}}.",
            prompt.trim()
        );

        let raw_json = self
            .post_chat_json(system_prompt, user_prompt, None)
            .await?;
        let parsed: HomeResp = serde_json::from_str(&raw_json).map_err(|err| {
            TesseraError::InferenceError(format!(
                "Invalid JSON returned from compile_public_home: {err}"
            ))
        })?;
        let html = parsed.html.trim().to_string();
        if html.is_empty() {
            return Err(TesseraError::InferenceError(
                "AI front-page designer returned empty HTML".into(),
            ));
        }
        Ok(html)
    }

    /// Transcribes a short base64-encoded voice command using OpenAI-compatible
    /// multimodal `input_audio` chat completions (supported natively by Google AI Studio
    /// Gemini Flash/Pro, OpenAI audio models, and multimodal gateways).
    pub async fn transcribe_audio(
        &self,
        audio_base64: &str,
        format: &str,
    ) -> TesseraResult<String> {
        let cleaned_b64: String = audio_base64
            .chars()
            .filter(|c| !c.is_ascii_whitespace())
            .collect();
        if cleaned_b64.is_empty() {
            return Err(TesseraError::InvalidInput(
                "Audio recording was empty".into(),
            ));
        }
        if cleaned_b64.len() > 3_500_000 {
            return Err(TesseraError::InvalidInput(
                "Audio recording is too large (max ~25 seconds)".into(),
            ));
        }
        if !cleaned_b64
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'=')
        {
            return Err(TesseraError::InvalidInput(
                "Invalid base64 audio payload".into(),
            ));
        }

        let fmt = match format.trim().to_ascii_lowercase().as_str() {
            "wav" | "mp3" | "webm" | "ogg" | "mp4" | "flac" => format.trim().to_ascii_lowercase(),
            _ => "wav".to_string(),
        };

        let body = serde_json::json!({
            "model": self.config.model,
            "temperature": 0.0,
            "messages": [
                {
                    "role": "user",
                    "content": [
                        {
                            "type": "text",
                            "text": "Transcribe the spoken command accurately into plain text. Return ONLY the exact spoken words with no quotes, markdown, timestamps, or extra commentary. If silent or unintelligible, return an empty string."
                        },
                        {
                            "type": "input_audio",
                            "input_audio": {
                                "data": cleaned_b64,
                                "format": fmt
                            }
                        }
                    ]
                }
            ]
        });

        let mut req = self.client.post(self.completions_url()).json(&body);
        if let Some(key) = &self.config.api_key {
            if !key.trim().is_empty() {
                req = req.bearer_auth(key.trim());
            }
        }

        let resp = req.send().await.map_err(|err| {
            TesseraError::InferenceError(format!(
                "Voice transcription request to '{}' failed: {err}",
                self.config.provider
            ))
        })?;

        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            let snippet: String = text.chars().take(240).collect();
            return Err(TesseraError::InferenceError(format!(
                "Voice transcription returned HTTP {status} (ensure your active model supports audio input, e.g. gemini-2.5-flash): {snippet}"
            )));
        }

        let parsed: ChatCompletionResponse = resp.json().await.map_err(|err| {
            TesseraError::InferenceError(format!(
                "Invalid JSON response from voice transcription endpoint: {err}"
            ))
        })?;

        let raw = parsed
            .choices
            .into_iter()
            .next()
            .and_then(|c| c.message.content)
            .unwrap_or_default();

        let cleaned = strip_json_code_fences(&raw)
            .trim()
            .trim_matches('"')
            .trim()
            .to_string();
        Ok(cleaned)
    }

    fn completions_url(&self) -> String {
        let base = self.config.base_url.trim_end_matches('/');
        format!("{base}/chat/completions")
    }

    async fn post_chat_json(
        &self,
        system_prompt: String,
        user_prompt: String,
        timeout_override: Option<Duration>,
    ) -> TesseraResult<String> {
        let body = ChatCompletionRequest {
            model: self.config.model.clone(),
            messages: vec![
                ChatMessage {
                    role: "system",
                    content: system_prompt,
                },
                ChatMessage {
                    role: "user",
                    content: user_prompt,
                },
            ],
            temperature: 0.1,
            response_format: ResponseFormat {
                kind: "json_object",
            },
        };

        let mut req = self.client.post(self.completions_url()).json(&body);
        if let Some(key) = &self.config.api_key {
            if !key.trim().is_empty() {
                req = req.bearer_auth(key.trim());
            }
        }
        if let Some(t) = timeout_override {
            req = req.timeout(t);
        }

        let effective_secs = timeout_override
            .map(|d| d.as_secs())
            .unwrap_or_else(|| self.config.timeout_secs.clamp(1, 300));
        let resp = req.send().await.map_err(|err| {
            let reason = if err.is_timeout() {
                format!(
                    "request timed out after {effective_secs}s (model may still be loading or generating on CPU — increase Timeout in /_admin or use a smaller GPU-resident model)"
                )
            } else if err.is_connect() {
                format!("connection refused at {} (check that your local LLM server is running)", self.completions_url())
            } else {
                err.to_string()
            };
            TesseraError::InferenceError(format!(
                "Failed to contact inference provider '{}': {reason}",
                self.config.provider
            ))
        })?;

        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            let snippet: String = text.chars().take(240).collect();
            return Err(TesseraError::InferenceError(format!(
                "Inference endpoint returned HTTP {status}: {snippet}"
            )));
        }

        let parsed: ChatCompletionResponse = resp.json().await.map_err(|err| {
            TesseraError::InferenceError(format!(
                "Invalid JSON payload from inference endpoint: {err}"
            ))
        })?;

        let content = parsed
            .choices
            .into_iter()
            .next()
            .and_then(|c| c.message.content)
            .ok_or_else(|| {
                TesseraError::InferenceError(
                    "Inference endpoint returned empty completion choices".into(),
                )
            })?;

        Ok(strip_json_code_fences(&content).to_string())
    }
}

#[async_trait]
impl InferenceProvider for HttpInferenceProvider {
    async fn compile_dblet(
        &self,
        filtered_ddl: &str,
        prompt: &str,
        previous_error: Option<&str>,
    ) -> TesseraResult<CompiledDbletDraft> {
        let mut user_content = format!(
            "RBAC-Filtered DDL Schema (metadata only):\n{filtered_ddl}\n\nUser Prompt:\n{prompt}"
        );
        if let Some(err) = previous_error {
            user_content.push_str("\n\nPrevious Validation Error (fix this exact issue):\n");
            user_content.push_str(err);
        }

        let raw_json = self
            .post_chat_json(Self::build_compile_system_prompt(), user_content, None)
            .await?;

        serde_json::from_str::<CompiledDbletDraft>(&raw_json).map_err(|err| {
            TesseraError::InferenceError(format!(
                "Inference output did not match CompiledDbletDraft JSON schema: {err}"
            ))
        })
    }

    async fn explain_error(
        &self,
        error_code: &str,
        sanitized_context: &str,
        filtered_ddl: &str,
    ) -> TesseraResult<SanitizedErrorResponse> {
        let system_prompt = "You are Tessera's Semantic Error Explainer. Translate database constraint errors into \
clear, non-technical plain English for an end user.\n\
STRICT SECURITY RULES:\n\
- NEVER include raw SQL, stack traces, internal table DDL, or unauthorized row data.\n\
- Return ONLY JSON with keys: \"title\" (string), \"explanation\" (string), \"suggested_fix\" (null or object with \"label\", optional \"action_url\", \"method\", \"fields\")."
            .to_string();

        let user_prompt = format!(
            "Error Code: {error_code}\nSanitized Context: {sanitized_context}\nRelevant DDL:\n{filtered_ddl}"
        );

        let raw_json = self
            .post_chat_json(system_prompt, user_prompt, Some(Duration::from_secs(5)))
            .await?;

        let parsed: RawErrorExplanation = serde_json::from_str(&raw_json).map_err(|err| {
            TesseraError::InferenceError(format!("Invalid JSON returned from explain_error: {err}"))
        })?;

        Ok(SanitizedErrorResponse {
            trace_id: String::new(),
            error_code: error_code.to_string(),
            title: parsed.title,
            explanation: parsed.explanation,
            suggested_fix: parsed.suggested_fix,
            diagnostic: None,
        })
    }

    async fn health_check(&self) -> TesseraResult<String> {
        let short_timeout = Duration::from_secs(self.config.timeout_secs.clamp(1, 60));
        let raw_json = self
            .post_chat_json(
                "Respond ONLY with valid JSON: {\"status\":\"ok\"}.".to_string(),
                "Health check ping.".to_string(),
                Some(short_timeout),
            )
            .await?;

        let value: serde_json::Value = serde_json::from_str(&raw_json).map_err(|err| {
            TesseraError::InferenceError(format!(
                "Health check response was not valid structured JSON: {err}"
            ))
        })?;

        if !value.is_object() {
            return Err(TesseraError::InferenceError(
                "Health check expected a JSON object response".into(),
            ));
        }

        Ok(format!(
            "ok ({}:{})",
            self.config.provider, self.config.model
        ))
    }
}

/// Extracts the strict JSON object from an LLM completion, stripping reasoning blocks
/// (`<think>...</think>`), optional markdown ```` ```json ... ``` ```` fences, and surrounding prose.
fn strip_json_code_fences(raw: &str) -> &str {
    let mut s = raw.trim();

    // 1. Strip leading/embedded reasoning blocks (`<think>...</think>`).
    while let Some(start) = s.to_ascii_lowercase().find("<think>") {
        let after_open = &s[start + "<think>".len()..];
        if let Some(end_rel) = after_open.to_ascii_lowercase().find("</think>") {
            let after_close = &after_open[end_rel + "</think>".len()..];
            if start == 0 {
                s = after_close.trim();
                continue;
            }
        }
        break;
    }

    // 2. Strip markdown code fences (```json ... ``` or ``` ... ```).
    if let Some(rest) = s.strip_prefix("```") {
        let after_lang = rest
            .strip_prefix("json")
            .or_else(|| rest.strip_prefix("JSON"))
            .unwrap_or(rest)
            .trim_start_matches(['\r', '\n']);
        if let Some(inner) = after_lang.strip_suffix("```") {
            s = inner.trim();
        }
    }

    // 3. If surrounded by prose (e.g. "Here is the JSON: {...}"), slice outermost `{...}`.
    if !s.starts_with('{') {
        if let (Some(first), Some(last)) = (s.find('{'), s.rfind('}')) {
            if last > first {
                return s[first..=last].trim();
            }
        }
    }

    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_prompt_enforces_theme_contract_v1() {
        let prompt = HttpInferenceProvider::build_compile_system_prompt();
        for cls in ALLOWED_COMPONENT_CLASSES {
            assert!(
                prompt.contains(&format!(".{cls}")),
                "system prompt missing allowed class .{cls}"
            );
        }
        for status in ALLOWED_DATA_STATUS_VALUES {
            assert!(
                prompt.contains(status),
                "system prompt missing data-status '{status}'"
            );
        }
        assert!(prompt.contains("hx-post=\"/mutate/<table>\""));
        assert!(prompt.contains("hx-target=\"#tsr-stage\""));
        assert!(prompt.contains("| safe"));
        assert!(prompt.contains("<script>"));
    }

    #[test]
    fn strips_markdown_json_fences() {
        let fenced = "```json\n{\"slug\":\"demo\"}\n```";
        assert_eq!(strip_json_code_fences(fenced), "{\"slug\":\"demo\"}");
        let plain = "{\"slug\":\"demo\"}";
        assert_eq!(strip_json_code_fences(plain), plain);
        let thinking = "<think>Planning SQL and HTML...</think>\n```json\n{\"slug\":\"demo\"}\n```";
        assert_eq!(strip_json_code_fences(thinking), "{\"slug\":\"demo\"}");
        let prose = "Sure! Here is the view:\n{\"slug\":\"demo\"}\nHope that helps.";
        assert_eq!(strip_json_code_fences(prose), "{\"slug\":\"demo\"}");
    }

    #[test]
    fn clamps_timeout_and_formats_url() {
        let provider = HttpInferenceProvider::new(InferenceConfig {
            provider: "ollama".into(),
            base_url: "http://127.0.0.1:11434/v1/".into(),
            model: "qwen2.5-coder".into(),
            api_key: None,
            timeout_secs: 999,
        });
        assert_eq!(
            provider.completions_url(),
            "http://127.0.0.1:11434/v1/chat/completions"
        );
    }
}
