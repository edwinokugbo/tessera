//! Shared domain types, security constants, and cross-plane traits for Tessera (v0.1).
//!
//! **Architectural Rule (Gate 1.1 & 1.2):**
//! - Plane A (`storage/`, `schema/`, `query/`, `rbac/`, `settings/`, `io/`) may ONLY
//!   depend on `crate::contracts` and other Plane A modules—NEVER `ai/`, `skills/`, or `mcp/`.
//! - Plane B (`ai/`, `skills/`, `mcp/`) interacts with Plane A strictly through the traits
//!   defined in this module.
//! - This file is locked after Phase 0 and may only be changed via an explicit Orchestrator
//!   contract-revision pass.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use datafusion::logical_expr::LogicalPlan;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

// ============================================================================
// Global Security, System Table & Theme Contract v1 Constants
// ============================================================================

/// Reserved internal `_ai_*` system tables stored alongside user tables in `.tsr` files.
pub const SYSTEM_TABLES: &[&str] = &[
    "_ai_roles",
    "_ai_policies",
    "_ai_users",
    "_ai_settings",
    "_ai_dblets",
    "_ai_triggers",
    "_ai_skills",
    "_ai_audit",
];

/// Mandatory Content-Security-Policy header for every HTML response (Gate 3.6).
pub const CSP_HEADER_VALUE: &str = "default-src 'self'; script-src 'self'; object-src 'none';";

/// Fixed structural shell anchor IDs (Tessera Theme Contract v1, Layer 2).
pub const SHELL_ANCHOR_IDS: &[&str] = &[
    "tsr-shell",
    "tsr-sidebar",
    "tsr-nav",
    "tsr-prompt-bar",
    "tsr-stage",
];

/// Frozen whitelist of allowed CSS component classes for DBlets (Theme Contract v1, Layer 4).
/// Plane B's SLM compiler is strictly forbidden from inventing new class names.
pub const ALLOWED_COMPONENT_CLASSES: &[&str] = &[
    "tsr-grid",
    "tsr-card",
    "tsr-kpi",
    "tsr-badge",
    "tsr-alert",
    "tsr-alert-error",
    "tsr-empty",
    "tsr-actions",
];

/// Allowed `data-status` attribute values (Theme Contract v1, Layer 5).
pub const ALLOWED_DATA_STATUS_VALUES: &[&str] =
    &["paid", "overdue", "pending", "active", "inactive"];

/// Published CSS Custom Properties injected from `_ai_settings` (Theme Contract v1, Layer 1).
pub const THEME_CSS_VARS: &[&str] = &[
    "--tsr-primary",
    "--tsr-surface",
    "--tsr-text",
    "--tsr-border",
    "--tsr-radius",
    "--tsr-font",
];

/// Hard payload budget (in bytes) for the embedded Thin Frontend Shell (Gate 4.3).
pub const THIN_SHELL_MAX_BYTES: usize = 50 * 1024;

// ============================================================================
// Unified Error Model
// ============================================================================

/// Canonical error type across Plane A, Plane B, and the HTTP/CLI interface.
#[derive(Debug, Error, Clone, Serialize, Deserialize)]
pub enum TesseraError {
    #[error("Storage error: {0}")]
    Storage(String),

    #[error("Schema violation on '{table}' ({constraint}): {detail}")]
    SchemaViolation {
        table: String,
        constraint: String,
        detail: String,
    },

    #[error(
        "Foreign key violation on '{table}.{column}' referencing '{referenced_table}': {detail}"
    )]
    ForeignKeyViolation {
        table: String,
        column: String,
        referenced_table: String,
        detail: String,
    },

    #[error("CHECK constraint '{constraint}' violated on '{table}': {detail}")]
    CheckViolation {
        table: String,
        constraint: String,
        detail: String,
    },

    #[error("NOT NULL constraint violated on '{table}.{column}'")]
    NotNullViolation { table: String, column: String },

    #[error("UNIQUE constraint violated on '{table}.{column}'")]
    UniqueViolation { table: String, column: String },

    #[error("ERR_RLS_DENIED: {reason}")]
    RlsDenied {
        table: String,
        role_id: String,
        reason: String,
    },

    #[error("Unauthorized: {0}")]
    Unauthorized(String),

    #[error("Forbidden: {0}")]
    Forbidden(String),

    #[error("Not found: {0}")]
    NotFound(String),

    #[error("Query error: {0}")]
    QueryError(String),

    #[error("Inference error: {0}")]
    InferenceError(String),

    #[error("Template validation error: {0}")]
    TemplateValidation(String),

    #[error("Import/Export error: {0}")]
    ImportExport(String),

    #[error("Invalid input: {0}")]
    InvalidInput(String),

    #[error("Internal error: {0}")]
    Internal(String),
}

impl TesseraError {
    /// Stable, machine-readable error code safe to surface in logs and error interceptors.
    pub fn error_code(&self) -> &'static str {
        match self {
            Self::Storage(_) => "ERR_STORAGE",
            Self::SchemaViolation { .. } => "ERR_SCHEMA_VIOLATION",
            Self::ForeignKeyViolation { .. } => "ERR_FK_VIOLATION",
            Self::CheckViolation { .. } => "ERR_CHECK_VIOLATION",
            Self::NotNullViolation { .. } => "ERR_NOT_NULL_VIOLATION",
            Self::UniqueViolation { .. } => "ERR_UNIQUE_VIOLATION",
            Self::RlsDenied { .. } => "ERR_RLS_DENIED",
            Self::Unauthorized(_) => "ERR_UNAUTHORIZED",
            Self::Forbidden(_) => "ERR_FORBIDDEN",
            Self::NotFound(_) => "ERR_NOT_FOUND",
            Self::QueryError(_) => "ERR_QUERY",
            Self::InferenceError(_) => "ERR_INFERENCE",
            Self::TemplateValidation(_) => "ERR_TEMPLATE_VALIDATION",
            Self::ImportExport(_) => "ERR_IMPORT_EXPORT",
            Self::InvalidInput(_) => "ERR_INVALID_INPUT",
            Self::Internal(_) => "ERR_INTERNAL",
        }
    }

    /// Returns true if this error represents an authorization or RLS denial
    /// that must never disclose target row existence or contents.
    pub fn is_security_denial(&self) -> bool {
        matches!(
            self,
            Self::RlsDenied { .. } | Self::Unauthorized(_) | Self::Forbidden(_)
        )
    }
}

pub type TesseraResult<T> = Result<T, TesseraError>;

// ============================================================================
// Schema, Row & Query Result Types
// ============================================================================

/// Deterministic ordered column-to-value map for rows (used for ACID writes, exports, and MiniJinja).
pub type RowMap = BTreeMap<String, serde_json::Value>;

/// Relational column types supported by Tessera's fixed schema engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum DataType {
    Text,
    Integer,
    Real,
    Boolean,
    Timestamp,
    Json,
    Blob,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForeignKeyDef {
    pub column: String,
    pub ref_table: String,
    pub ref_column: String,
    pub on_delete: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckConstraintDef {
    pub name: String,
    pub expression: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColumnDef {
    pub name: String,
    pub data_type: DataType,
    pub nullable: bool,
    pub primary_key: bool,
    pub unique: bool,
    pub default_expr: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableSchema {
    pub name: String,
    pub columns: Vec<ColumnDef>,
    pub foreign_keys: Vec<ForeignKeyDef>,
    pub check_constraints: Vec<CheckConstraintDef>,
    pub ddl: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatabaseSchema {
    pub schema_version: u64,
    pub locked: bool,
    pub tables: Vec<TableSchema>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct QueryResult {
    pub columns: Vec<String>,
    pub rows: Vec<RowMap>,
    pub total_rows: usize,
}

// ============================================================================
// RBAC, Users & PostgreSQL-Style RLS Domain Structs
// ============================================================================

/// Role definition persisted in `_ai_roles`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Role {
    pub id: String,
    pub name: String,
    pub allowed_tables: Vec<String>,
    pub can_write: bool,
    pub can_compile_dblets: bool,
    pub can_use_mcp: bool,
}

/// SQL operations governed by PostgreSQL-style RLS policies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum PolicyOp {
    Select,
    Insert,
    Update,
    Delete,
}

/// Restricted, fast-path-safe AST for v0.1 RLS expressions (no subqueries or UDFs).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PolicyExpr {
    EqClaim {
        column: String,
        claim_key: String,
    },
    NeqClaim {
        column: String,
        claim_key: String,
    },
    EqLiteral {
        column: String,
        value: serde_json::Value,
    },
    NeqLiteral {
        column: String,
        value: serde_json::Value,
    },
    InClaimList {
        column: String,
        claim_key: String,
    },
    IsNull {
        column: String,
    },
    IsNotNull {
        column: String,
    },
    And(Box<PolicyExpr>, Box<PolicyExpr>),
    Or(Box<PolicyExpr>, Box<PolicyExpr>),
    /// Default-deny fallback when RLS is enabled with no matching permissive policy.
    AlwaysFalse,
}

/// Declarative Row-Level Security policy persisted in `_ai_policies`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RlsPolicy {
    pub id: String,
    pub table_name: String,
    /// `"*"` applies to all non-admin roles, or a specific `Role::id`.
    pub role_id: String,
    pub operation: PolicyOp,
    /// Expression enforced on reads (`SELECT`) and existing target rows (`UPDATE`/`DELETE`).
    pub using_expr: String,
    /// Expression enforced on incoming payloads (`INSERT`/`UPDATE` `WITH CHECK`).
    pub check_expr: Option<String>,
    /// Optional human-readable policy description safe to show in sanitized errors.
    pub description: Option<String>,
}

/// Authenticated user context attached to every HTTP, CLI, or MCP request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionClaims {
    pub user_id: String,
    pub email: String,
    pub role_id: String,
    pub is_admin: bool,
    /// Arbitrary claims from `_ai_users.claims_json` (e.g., `"dept_id" -> "finance"`).
    pub custom: HashMap<String, serde_json::Value>,
}

/// User record persisted in `_ai_users`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct User {
    pub id: String,
    pub email: String,
    /// Argon2id PHC password hash string.
    pub password_hash: String,
    pub role_id: String,
    pub claims: HashMap<String, serde_json::Value>,
    pub is_admin: bool,
    pub active: bool,
}

// ============================================================================
// UI DBlets, Settings, Audit & Error Diagnostics
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum DbletOutputFormat {
    #[default]
    Html,
    Pdf,
    Md,
    Audio,
    Csv,
}

/// Compiled UI DBlet persisted in `_ai_dblets`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Dblet {
    pub id: String,
    pub slug: String,
    pub role_id: String,
    pub prompt_text: String,
    pub bound_sql: String,
    pub html_template: String,
    pub output_format: DbletOutputFormat,
    pub is_pinned: bool,
    pub hit_count: u64,
    pub schema_version: u64,
}

/// Candidate DBlet emitted by Plane B before EXPLAIN and Theme Contract v1 validation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompiledDbletDraft {
    pub slug: String,
    pub title: String,
    pub bound_sql: String,
    pub html_template: String,
}

/// Semantic Vanilla CSS tokens injected from `_ai_settings` (Theme Contract v1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeTokens {
    pub primary: String,
    pub surface: String,
    pub text: String,
    pub border: String,
    pub radius: String,
    pub font: String,
}

impl Default for ThemeTokens {
    fn default() -> Self {
        Self {
            primary: "#18181b".to_string(),
            surface: "#ffffff".to_string(),
            text: "#111827".to_string(),
            border: "#e5e7eb".to_string(),
            radius: "0.375rem".to_string(),
            font: "system-ui, -apple-system, BlinkMacSystemFont, 'Segoe UI', sans-serif"
                .to_string(),
        }
    }
}

/// External local/BYOK inference provider settings stored in `_ai_settings`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InferenceConfig {
    /// e.g. `"ollama"` or `"openai"`
    pub provider: String,
    /// e.g. `"http://127.0.0.1:11434/v1"`
    pub base_url: String,
    pub model: String,
    pub api_key: Option<String>,
    pub timeout_secs: u64,
}

/// Global organization particulars, theme tokens, and error-sink targets stored in `_ai_settings`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrgSettings {
    pub org_name: String,
    pub logo_asset: Option<String>,
    pub address: Option<String>,
    pub support_email: Option<String>,
    pub admin_alert_email: Option<String>,
    pub error_webhook_url: Option<String>,
    pub phone: Option<String>,
    pub currency: String,
    pub tax_id: Option<String>,
    pub theme: ThemeTokens,
    pub layout_preset: String,
    pub custom_css: Option<String>,
    pub frontend_active: bool,
    pub inference: Option<InferenceConfig>,
}

impl Default for OrgSettings {
    fn default() -> Self {
        Self {
            org_name: "Tessera".to_string(),
            logo_asset: None,
            address: None,
            support_email: None,
            admin_alert_email: None,
            error_webhook_url: None,
            phone: None,
            currency: "USD".to_string(),
            tax_id: None,
            theme: ThemeTokens::default(),
            layout_preset: "sidebar".to_string(),
            custom_css: None,
            frontend_active: false,
            inference: None,
        }
    }
}

/// Enumerated audit log event kinds persisted in `_ai_audit`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AuditActionType {
    CompileDblet,
    Mutation,
    TriggerRun,
    ErrorIntercept,
    RlsDenied,
    SchemaLock,
    SkillInstall,
    AdminSql,
    ImportExport,
    McpCall,
    AdminRlsBypass,
}

/// Audit entry persisted in `_ai_audit`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditEvent {
    pub id: String,
    pub trace_id: String,
    pub user_id: Option<String>,
    pub action_type: AuditActionType,
    pub payload: serde_json::Value,
    pub created_at: DateTime<Utc>,
}

impl AuditEvent {
    pub fn new(
        trace_id: impl Into<String>,
        user_id: Option<String>,
        action_type: AuditActionType,
        payload: serde_json::Value,
    ) -> Self {
        Self {
            id: Uuid::now_v7().to_string(),
            trace_id: trace_id.into(),
            user_id,
            action_type,
            payload,
            created_at: Utc::now(),
        }
    }
}

/// Full internal diagnostic bundle routed to `--error-sink` (`_ai_audit` / email / webhook)
/// and rendered ONLY inside the `--debug` drawer (never exposed in production HTTP responses).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticBundle {
    pub trace_id: String,
    pub user_id: Option<String>,
    pub role_id: Option<String>,
    pub error_code: String,
    pub raw_error: String,
    pub failing_sql: Option<String>,
    pub rewritten_plan: Option<String>,
    pub table_ddl: Option<String>,
    pub created_at: DateTime<Utc>,
}

/// Optional one-click recovery control rendered by the Semantic Error Interceptor.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SuggestedFix {
    pub label: String,
    pub action_url: Option<String>,
    pub method: Option<String>,
    pub fields: Option<BTreeMap<String, serde_json::Value>>,
}

/// End-user-safe semantic error response. `diagnostic` MUST be `None` unless `--debug` is enabled.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SanitizedErrorResponse {
    pub trace_id: String,
    pub error_code: String,
    pub title: String,
    pub explanation: String,
    pub suggested_fix: Option<SuggestedFix>,
    pub diagnostic: Option<DiagnosticBundle>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ErrorSinkMode {
    Log,
    Email,
    Webhook,
}

// ============================================================================
// Mutations, Import/Export & Starter Pack Contracts
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum MutationOp {
    Insert,
    Update,
    Delete,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MutationRequest {
    pub table: String,
    pub op: MutationOp,
    pub row: RowMap,
    pub primary_key: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MutationResult {
    pub table: String,
    pub op: MutationOp,
    pub affected_rows: usize,
    pub returned_row: Option<RowMap>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImportFormat {
    Csv,
    Json,
    Ndjson,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportFormat {
    Csv,
    Json,
    Parquet,
    Sql,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportRowError {
    pub row_number: usize,
    pub error_code: String,
    pub message: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ImportReport {
    pub table: String,
    pub dry_run: bool,
    pub rows_processed: usize,
    pub rows_committed: usize,
    pub errors: Vec<ImportRowError>,
}

/// Declarative `.tsrpack` industry starter pack structure (opt-in only).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StarterPack {
    pub name: String,
    pub version: String,
    pub schema_sql: String,
    pub roles: Vec<Role>,
    pub policies: Vec<RlsPolicy>,
    pub dblets: Vec<Dblet>,
    pub demo_seed_sql: Option<String>,
}

// ============================================================================
// Opt-In Flight 2 Ecosystem Boundaries (Skills & MCP)
// ============================================================================

/// Declarative or Wasm skill manifest stored in `_ai_skills`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub source_url: Option<String>,
    pub permissions: Vec<String>,
    pub required_role: Option<String>,
    pub enabled: bool,
}

/// Async trigger definition persisted in `_ai_triggers`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentTrigger {
    pub id: String,
    pub target_table: String,
    pub event_type: String,
    pub skill_id: String,
    pub instruction: String,
    pub enabled: bool,
}

/// Sandbox execution boundary for `.tsrskill` modules (Wasmtime implementation in Flight 2).
#[async_trait]
pub trait SkillExecutor: Send + Sync {
    async fn execute(
        &self,
        skill_id: &str,
        claims: &SessionClaims,
        input: serde_json::Value,
    ) -> TesseraResult<serde_json::Value>;
}

/// Opt-in Model Context Protocol (MCP) JSON-RPC/SSE boundary governed by RBAC + RLS.
#[async_trait]
pub trait McpBridge: Send + Sync {
    async fn handle_rpc(
        &self,
        claims: &SessionClaims,
        payload: serde_json::Value,
    ) -> TesseraResult<serde_json::Value>;
}

// ============================================================================
// Core Cross-Plane Traits (Phase 0 Contract Lock)
// ============================================================================

/// Active ACID write/read transaction handle returned by `StorageProvider::begin_tx`.
pub trait StorageTx: Send {
    fn get(&self, table: &str, key: &str) -> TesseraResult<Option<Vec<u8>>>;
    fn put(&mut self, table: &str, key: &str, value: &[u8]) -> TesseraResult<()>;
    fn delete(&mut self, table: &str, key: &str) -> TesseraResult<bool>;
    fn scan_prefix(&self, table: &str, prefix: &str) -> TesseraResult<Vec<(String, Vec<u8>)>>;
    fn commit(self: Box<Self>) -> TesseraResult<()>;
    fn rollback(self: Box<Self>) -> TesseraResult<()>;
}

/// Plane A pluggable storage engine contract (`RedbProvider` in v0.1; Postgres/Oracle in Flight 3).
pub trait StorageProvider: Send + Sync {
    fn get(&self, table: &str, key: &str) -> TesseraResult<Option<Vec<u8>>>;
    fn put(&self, table: &str, key: &str, value: &[u8]) -> TesseraResult<()>;
    fn delete(&self, table: &str, key: &str) -> TesseraResult<bool>;
    fn scan_prefix(&self, table: &str, prefix: &str) -> TesseraResult<Vec<(String, Vec<u8>)>>;
    fn begin_tx(&self) -> TesseraResult<Box<dyn StorageTx>>;
    fn commit_tx(&self, tx: Box<dyn StorageTx>) -> TesseraResult<()>;
    fn introspect_schema(&self) -> TesseraResult<DatabaseSchema>;
    fn snapshot(&self, dest_path: &Path) -> TesseraResult<()>;
}

/// Plane A read-only SQL execution & EXPLAIN validation contract used by Plane B's DBlet compiler
/// and the HTTP hypermedia layer without exposing Plane A query internals.
#[async_trait]
pub trait ReadOnlyQueryExecutor: Send + Sync {
    async fn explain_readonly(&self, sql: &str, claims: &SessionClaims) -> TesseraResult<String>;
    async fn execute_readonly(
        &self,
        sql: &str,
        claims: &SessionClaims,
    ) -> TesseraResult<QueryResult>;
}

/// Plane B structured-JSON inference client contract (Ollama / OpenAI-compatible BYOK).
#[async_trait]
pub trait InferenceProvider: Send + Sync {
    /// Compiles a UI DBlet draft from **only** RBAC-filtered DDL and the user prompt.
    /// Live table rows MUST NEVER be passed to this method (Gate 3.3).
    async fn compile_dblet(
        &self,
        filtered_ddl: &str,
        prompt: &str,
        previous_error: Option<&str>,
    ) -> TesseraResult<CompiledDbletDraft>;

    /// Translates a sanitized constraint/RLS error code into plain-English guidance.
    async fn explain_error(
        &self,
        error_code: &str,
        sanitized_context: &str,
        filtered_ddl: &str,
    ) -> TesseraResult<SanitizedErrorResponse>;

    /// Runs a lightweight structured-output connectivity check against the bound endpoint.
    async fn health_check(&self) -> TesseraResult<String>;
}

/// Plane A authentication, role authorization, and RBAC schema-slicing contract.
pub trait RbacGuard: Send + Sync {
    fn authenticate(&self, email: &str, password: &str) -> TesseraResult<SessionClaims>;
    fn slice_schema_for_role(
        &self,
        schema: &DatabaseSchema,
        claims: &SessionClaims,
    ) -> TesseraResult<String>;
    fn authorize_mutation(
        &self,
        claims: &SessionClaims,
        table: &str,
        op: MutationOp,
    ) -> TesseraResult<()>;
    fn get_rls_policies(&self, table: Option<&str>) -> TesseraResult<Vec<RlsPolicy>>;
}

/// Plane A deterministic Row-Level Security contract (DataFusion `TableScan` leaf rewriter
/// and `WITH CHECK` mutation evaluator).
pub trait RlsRewriter: Send + Sync {
    fn rewrite_logical_plan(
        &self,
        plan: LogicalPlan,
        claims: &SessionClaims,
        policies: &[RlsPolicy],
    ) -> TesseraResult<LogicalPlan>;

    fn evaluate_with_check(
        &self,
        claims: &SessionClaims,
        policies: &[RlsPolicy],
        table_name: &str,
        op: PolicyOp,
        existing_row: Option<&RowMap>,
        incoming_row: Option<&RowMap>,
    ) -> TesseraResult<()>;
}

/// Async production diagnostic sink contract (`_ai_audit`, email, webhook).
#[async_trait]
pub trait ErrorSink: Send + Sync {
    async fn emit_diagnostic(
        &self,
        trace_id: &str,
        diagnostic_bundle: DiagnosticBundle,
    ) -> TesseraResult<()>;
}

// ============================================================================
// Cross-Platform Hygiene & Trace Helpers (Gate 7.4)
// ============================================================================

/// Returns `true` if `table_name` belongs to the reserved `_ai_*` system namespace.
pub fn is_system_table(table_name: &str) -> bool {
    table_name.to_ascii_lowercase().starts_with("_ai_")
}

/// Generates a concise, human-readable Trace ID (e.g., `TSR-84F2A1`) for error tracking.
pub fn generate_trace_id() -> String {
    let raw = Uuid::new_v4().simple().to_string();
    format!("TSR-{}", raw[..6].to_ascii_uppercase())
}

/// Normalizes DBlet slugs and logical identifiers to lowercase UTF-8 with safe characters,
/// enforcing Linux/Windows case parity and preventing path traversal (Gate 7.4).
pub fn normalize_slug(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_dash = false;
    for ch in raw.trim().to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch);
            prev_dash = false;
        } else if (ch == '-' || ch.is_whitespace() || ch == '/') && !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "view".to_string()
    } else {
        trimmed
    }
}

/// Normalizes a relative `.tsrpack` asset path to lowercase UTF-8 segments using `PathBuf`,
/// rejecting parent-directory traversal (`..`) and root prefixes (Gate 7.4).
pub fn normalize_asset_path(raw: &str) -> TesseraResult<PathBuf> {
    let cleaned = raw.replace('\\', "/");
    let mut buf = PathBuf::new();
    for segment in cleaned.split('/') {
        let seg = segment.trim();
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." || seg.contains(':') {
            return Err(TesseraError::InvalidInput(format!(
                "Invalid asset path segment '{}'",
                seg
            )));
        }
        buf.push(seg.to_lowercase());
    }
    if buf.as_os_str().is_empty() {
        return Err(TesseraError::InvalidInput("Asset path is empty".into()));
    }
    Ok(buf)
}
