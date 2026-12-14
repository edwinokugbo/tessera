//! Per-Database Flight 2 (v1.0) Extension Configurations stored inside each `.tsr` file's
//! `_ai_settings` table (Rule 9: Per-Database Scoping & Isolation).
//!
//! Strictly Plane A: zero imports from `ai/`, `skills/`, or `mcp/`.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::contracts::{
    is_system_table, Dblet, MutationOp, StorageProvider, TesseraError, TesseraResult,
};
use crate::settings::SettingsStore;

const SETTINGS_TABLE: &str = "_ai_settings";
const TRIGGERS_TABLE: &str = "_ai_triggers";
const PUBLIC_VIEWS_KEY: &str = "public_views";
const PUBLIC_HOME_KEY: &str = "public_home";
const WEB_PLUGINS_KEY: &str = "web_plugins";
const CRON_JOBS_KEY: &str = "cron_jobs";
const USER_DBLETS_KEY: &str = "user_dblets";
const USER_CUSTOM_FLAG_KEY: &str = "user_ui_customization";
const API_KEYS_KEY: &str = "api_keys";
const WEBHOOK_TRIGGERS_KEY: &str = "webhook_triggers";
const NETWORK_RULES_KEY: &str = "network_rules";
const DB_USERS_KEY: &str = "db_users";
const BACKUP_SCHEDULE_KEY: &str = "backup_schedule";

// ============================================================================
// Wave 1: Instant Public Forms & Reports + Per-DB Opt-In Web Plugins
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PublicViewKind {
    Form,
    Report,
}

/// Configuration for a publicly published form (`INSERT`-only) or read-only report (`/public/{slug}`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PublicViewConfig {
    pub slug: String,
    pub dblet_id: String,
    pub title: String,
    pub kind: PublicViewKind,
    #[serde(default)]
    pub target_table: Option<String>,
    #[serde(default = "default_true")]
    pub active: bool,
    /// Optional RFC3339 or `YYYY-MM-DD` expiration timestamp.
    #[serde(default)]
    pub expires_at: Option<String>,
    /// Optional maximum total submissions for public forms.
    #[serde(default)]
    pub max_submissions: Option<u64>,
    #[serde(default)]
    pub submissions_count: u64,
    #[serde(default)]
    pub require_bot_guard: bool,
    #[serde(default)]
    pub success_message: Option<String>,
}

fn default_true() -> bool {
    true
}

/// Built-in layout descriptor for the Public Front Page Studio (zero-code, Theme-Studio-aware).
#[derive(Debug, Clone, Copy)]
pub struct PublicHomeTemplate {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
}

pub const PUBLIC_HOME_TEMPLATES: &[PublicHomeTemplate] = &[
    PublicHomeTemplate {
        id: "saas-landing",
        name: "SaaS / Business Landing",
        description: "Bold hero banner, primary & secondary CTAs, highlight cards, featured forms/reports, and branded footer.",
    },
    PublicHomeTemplate {
        id: "service-portal",
        name: "Service Portal & Intake Hub",
        description: "Directory-first portal showcasing all published public forms and reports as clickable cards.",
    },
    PublicHomeTemplate {
        id: "live-dashboard",
        name: "Live Public Dashboard",
        description: "Compact header leading straight into embedded <5ms live public reports and status metrics.",
    },
    PublicHomeTemplate {
        id: "minimal-editorial",
        name: "Minimal Editorial",
        description: "Centered typography-first announcement layout with a focused call-to-action.",
    },
];

/// Structured highlight card displayed on a Public Front Page.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PublicHomeFeature {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub link_label: Option<String>,
    #[serde(default)]
    pub link_url: Option<String>,
}

/// Per-DB configuration for the Public Front Page (`GET /` when `frontend_active == true`,
/// and always previewable at `GET /public`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PublicHomeConfig {
    /// `"saas-landing"`, `"service-portal"`, `"live-dashboard"`, or `"minimal-editorial"`.
    #[serde(default = "default_home_tpl")]
    pub template: String,
    #[serde(default)]
    pub eyebrow: String,
    #[serde(default)]
    pub hero_title: String,
    #[serde(default)]
    pub hero_subtitle: String,
    #[serde(default)]
    pub primary_cta_label: String,
    #[serde(default)]
    pub primary_cta_url: String,
    #[serde(default)]
    pub secondary_cta_label: String,
    #[serde(default)]
    pub secondary_cta_url: String,
    #[serde(default)]
    pub features: Vec<PublicHomeFeature>,
    /// Slugs from `public_views` embedded directly on the front page (anonymous INSERT forms or <5ms reports).
    #[serde(default)]
    pub featured_public_slugs: Vec<String>,
    #[serde(default = "default_true")]
    pub show_public_directory: bool,
    #[serde(default)]
    pub footer_text: String,
    /// Optional compile-once Theme-Contract-v1-validated HTML fragment from Plane B (`<5ms` serve, 0 AI tokens).
    #[serde(default)]
    pub ai_enhanced_html: Option<String>,
    #[serde(default)]
    pub ai_prompt_used: Option<String>,
}

fn default_home_tpl() -> String {
    "saas-landing".to_string()
}

impl Default for PublicHomeConfig {
    fn default() -> Self {
        Self {
            template: default_home_tpl(),
            eyebrow: "Public Portal".to_string(),
            hero_title: String::new(),
            hero_subtitle: "Submit requests, explore live reports, or sign in to your workspace."
                .to_string(),
            primary_cta_label: "Sign in to Workspace".to_string(),
            primary_cta_url: "/login".to_string(),
            secondary_cta_label: String::new(),
            secondary_cta_url: String::new(),
            features: vec![
                PublicHomeFeature {
                    title: "Instant Submissions".to_string(),
                    description: "Submit structured forms directly into verified relational records."
                        .to_string(),
                    link_label: None,
                    link_url: None,
                },
                PublicHomeFeature {
                    title: "Live Transparent Reports".to_string(),
                    description: "Real-time metrics hydrated in milliseconds straight from the core database."
                        .to_string(),
                    link_label: None,
                    link_url: None,
                },
                PublicHomeFeature {
                    title: "Role-Secured Workspace".to_string(),
                    description: "Team members sign in for personalized dashboards, approvals, and workflows."
                        .to_string(),
                    link_label: Some("Sign in".to_string()),
                    link_url: Some("/login".to_string()),
                },
            ],
            featured_public_slugs: Vec::new(),
            show_public_directory: true,
            footer_text: String::new(),
            ai_enhanced_html: None,
            ai_prompt_used: None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BotGuardPlugin {
    #[serde(default)]
    pub enabled: bool,
    /// `"turnstile"` or `"hcaptcha"`
    #[serde(default = "default_turnstile")]
    pub provider: String,
    #[serde(default)]
    pub site_key: String,
    #[serde(default)]
    pub secret_key: String,
    #[serde(default)]
    pub protect_public_forms: bool,
    #[serde(default)]
    pub protect_login: bool,
}

fn default_turnstile() -> String {
    "turnstile".to_string()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OAuthPlugin {
    #[serde(default)]
    pub enabled: bool,
    /// `"google"`, `"github"`, or `"oidc"`
    #[serde(default = "default_google")]
    pub provider: String,
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub client_secret: String,
    #[serde(default)]
    pub auth_url: String,
    #[serde(default)]
    pub token_url: String,
    #[serde(default)]
    pub userinfo_url: String,
    #[serde(default)]
    pub redirect_uri: String,
    /// Role assigned to newly provisioned OAuth users (never `"admin"` unless explicitly set).
    #[serde(default)]
    pub default_role_id: String,
}

fn default_google() -> String {
    "google".to_string()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EmailGatewayPlugin {
    #[serde(default)]
    pub enabled: bool,
    /// `"resend"`, `"webhook"`, or `"smtp_relay"`
    #[serde(default = "default_resend")]
    pub provider: String,
    #[serde(default)]
    pub endpoint_url: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub from_email: String,
}

fn default_resend() -> String {
    "resend".to_string()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MessagingGatewayPlugin {
    #[serde(default)]
    pub enabled: bool,
    /// `"twilio"`, `"whatsapp"`, `"telegram"`, or `"webhook"`
    #[serde(default = "default_webhook_str")]
    pub provider: String,
    #[serde(default)]
    pub endpoint_url: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub sender_id: String,
}

fn default_webhook_str() -> String {
    "webhook".to_string()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PaymentGatewayPlugin {
    #[serde(default)]
    pub enabled: bool,
    /// `"stripe"` or `"flutterwave"`
    #[serde(default = "default_stripe")]
    pub provider: String,
    #[serde(default)]
    pub public_key: String,
    #[serde(default)]
    pub secret_key: String,
    #[serde(default)]
    pub webhook_secret: String,
}

fn default_stripe() -> String {
    "stripe".to_string()
}

/// All opt-in web infrastructure plugins scoped strictly to a single `.tsr` database.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WebPluginsConfig {
    #[serde(default)]
    pub bot_guard: BotGuardPlugin,
    #[serde(default)]
    pub oauth: OAuthPlugin,
    #[serde(default)]
    pub email: EmailGatewayPlugin,
    #[serde(default)]
    pub messaging: MessagingGatewayPlugin,
    #[serde(default)]
    pub payments: PaymentGatewayPlugin,
}

// ============================================================================
// Wave 2: Prompt-Driven Cron Engine (`_ai_crons`)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CronActionKind {
    #[default]
    AuditSummary,
    Email,
    MessagingWebhook,
}

/// Deterministic, compile-once cron job stored per-DB; executes with ZERO LLM tokens.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CronJobConfig {
    pub id: String,
    pub name: String,
    pub prompt: String,
    /// Standard 5-field UTC cron expression (`min hour dom month dow`).
    pub cron_expr: String,
    /// Plane A `EXPLAIN`-verified read-only `SELECT` query.
    pub bound_sql: String,
    #[serde(default)]
    pub action_kind: CronActionKind,
    #[serde(default)]
    pub recipient_column: Option<String>,
    #[serde(default)]
    pub subject_template: String,
    #[serde(default)]
    pub body_template: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub last_run_at: Option<String>,
    #[serde(default)]
    pub last_status: Option<String>,
    #[serde(default)]
    pub run_count: u64,
}

// ============================================================================
// Wave 3: Per-User Customized Views
// ============================================================================

/// Personal per-user DBlet override stamped with `schema_version` for staleness detection.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserDbletOverride {
    pub user_id: String,
    pub slug: String,
    pub dblet: Dblet,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserUiCustomizationPolicy {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_max_personal")]
    pub max_personal_views_per_user: usize,
}

fn default_max_personal() -> usize {
    15
}

impl Default for UserUiCustomizationPolicy {
    fn default() -> Self {
        Self {
            enabled: true,
            max_personal_views_per_user: 15,
        }
    }
}

// ============================================================================
// Wave 4: External REST API Keys & Inbound HMAC Webhooks
// ============================================================================

/// SHA-256 hashed API key bound to a Plane A role, scopes, rate limit, and optional CIDR allowlist.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiKeyRecord {
    pub id: String,
    pub name: String,
    /// Prefix for display (e.g. `tsr_live_ab12cd`).
    pub key_prefix: String,
    /// Hex-encoded SHA-256 hash of the full bearer token.
    pub key_hash: String,
    pub role_id: String,
    #[serde(default)]
    pub claims: HashMap<String, serde_json::Value>,
    /// Scopes: `data:read`, `data:write`, `dblets:read`, `ai:ask`.
    #[serde(default)]
    pub scopes: Vec<String>,
    /// Optional per-key CIDR/IP allowlist pinning (e.g., `["10.0.0.5/32"]`).
    #[serde(default)]
    pub allowed_ips: Vec<String>,
    /// Requests per minute token bucket cap.
    #[serde(default = "default_rpm")]
    pub rate_limit_rpm: u32,
    #[serde(default = "default_true")]
    pub active: bool,
    pub created_at: String,
}

fn default_rpm() -> u32 {
    120
}

/// Inbound HMAC-SHA256 webhook trigger configuration (with 5-minute replay protection).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebhookTriggerConfig {
    pub id: String,
    pub name: String,
    pub target_table: String,
    pub secret: String,
    #[serde(default = "default_true")]
    pub active: bool,
    #[serde(default)]
    pub deliveries_count: u64,
}

// ============================================================================
// Wave 5: Per-DB Network Exposure & IP Whitelisting Rules
// ============================================================================

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NetworkRulesConfig {
    /// Additional per-DB CIDR / IP allowlist rules (`127.0.0.1/32`, `10.0.0.0/8`, etc.).
    #[serde(default)]
    pub allowed_cidrs: Vec<String>,
    #[serde(default)]
    pub require_tls_for_remote: bool,
    /// Per-DB allowed CORS origins for `/api/v1/*`, `/storage/v1/*`, and `/public/*`.
    #[serde(default)]
    pub allowed_cors_origins: Vec<String>,
}

// ============================================================================
// SettingsStore Persistence Helpers (100% Per-DB Isolated in `_ai_settings`)
// ============================================================================

impl SettingsStore {
    pub fn list_public_views(&self) -> TesseraResult<Vec<PublicViewConfig>> {
        let mut views = self
            .storage
            .get_json::<Vec<PublicViewConfig>>(SETTINGS_TABLE, PUBLIC_VIEWS_KEY)?
            .unwrap_or_default();
        views.sort_by(|a, b| a.slug.cmp(&b.slug));
        Ok(views)
    }

    pub fn get_public_view(&self, slug: &str) -> TesseraResult<Option<PublicViewConfig>> {
        let target = crate::contracts::normalize_slug(slug);
        Ok(self
            .list_public_views()?
            .into_iter()
            .find(|v| v.slug == target))
    }

    pub fn upsert_public_view(&self, mut view: PublicViewConfig) -> TesseraResult<()> {
        view.slug = crate::contracts::normalize_slug(&view.slug);
        let mut all = self.list_public_views()?;
        if let Some(existing) = all.iter_mut().find(|v| v.slug == view.slug) {
            view.submissions_count = existing.submissions_count;
            *existing = view;
        } else {
            all.push(view);
        }
        self.storage
            .put_json(SETTINGS_TABLE, PUBLIC_VIEWS_KEY, &all)
    }

    pub fn increment_public_submission(&self, slug: &str) -> TesseraResult<u64> {
        let target = crate::contracts::normalize_slug(slug);
        let mut all = self.list_public_views()?;
        let mut count = 0;
        if let Some(existing) = all.iter_mut().find(|v| v.slug == target) {
            existing.submissions_count = existing.submissions_count.saturating_add(1);
            count = existing.submissions_count;
        }
        self.storage
            .put_json(SETTINGS_TABLE, PUBLIC_VIEWS_KEY, &all)?;
        Ok(count)
    }

    pub fn delete_public_view(&self, slug: &str) -> TesseraResult<bool> {
        let target = crate::contracts::normalize_slug(slug);
        let mut all = self.list_public_views()?;
        let before = all.len();
        all.retain(|v| v.slug != target);
        self.storage
            .put_json(SETTINGS_TABLE, PUBLIC_VIEWS_KEY, &all)?;
        Ok(all.len() < before)
    }

    pub fn get_web_plugins(&self) -> TesseraResult<WebPluginsConfig> {
        Ok(self
            .storage
            .get_json::<WebPluginsConfig>(SETTINGS_TABLE, WEB_PLUGINS_KEY)?
            .unwrap_or_default())
    }

    pub fn save_web_plugins(&self, plugins: &WebPluginsConfig) -> TesseraResult<()> {
        self.storage
            .put_json(SETTINGS_TABLE, WEB_PLUGINS_KEY, plugins)
    }

    pub fn get_public_home(&self) -> TesseraResult<PublicHomeConfig> {
        Ok(self
            .storage
            .get_json::<PublicHomeConfig>(SETTINGS_TABLE, PUBLIC_HOME_KEY)?
            .unwrap_or_default())
    }

    pub fn save_public_home(&self, cfg: &PublicHomeConfig) -> TesseraResult<()> {
        self.storage.put_json(SETTINGS_TABLE, PUBLIC_HOME_KEY, cfg)
    }

    pub fn list_cron_jobs(&self) -> TesseraResult<Vec<CronJobConfig>> {
        let mut jobs = self
            .storage
            .get_json::<Vec<CronJobConfig>>(SETTINGS_TABLE, CRON_JOBS_KEY)?
            .unwrap_or_default();
        jobs.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(jobs)
    }

    pub fn upsert_cron_job(&self, job: CronJobConfig) -> TesseraResult<()> {
        let mut all = self.list_cron_jobs()?;
        if let Some(existing) = all.iter_mut().find(|j| j.id == job.id) {
            *existing = job;
        } else {
            all.push(job);
        }
        self.storage.put_json(SETTINGS_TABLE, CRON_JOBS_KEY, &all)
    }

    pub fn delete_cron_job(&self, id: &str) -> TesseraResult<bool> {
        let mut all = self.list_cron_jobs()?;
        let before = all.len();
        all.retain(|j| j.id != id);
        self.storage.put_json(SETTINGS_TABLE, CRON_JOBS_KEY, &all)?;
        Ok(all.len() < before)
    }

    pub fn get_user_ui_policy(&self) -> TesseraResult<UserUiCustomizationPolicy> {
        Ok(self
            .storage
            .get_json::<UserUiCustomizationPolicy>(SETTINGS_TABLE, USER_CUSTOM_FLAG_KEY)?
            .unwrap_or_default())
    }

    pub fn save_user_ui_policy(&self, policy: &UserUiCustomizationPolicy) -> TesseraResult<()> {
        self.storage
            .put_json(SETTINGS_TABLE, USER_CUSTOM_FLAG_KEY, policy)
    }

    pub fn list_user_dblets(&self) -> TesseraResult<Vec<UserDbletOverride>> {
        Ok(self
            .storage
            .get_json::<Vec<UserDbletOverride>>(SETTINGS_TABLE, USER_DBLETS_KEY)?
            .unwrap_or_default())
    }

    pub fn get_user_dblet(
        &self,
        user_id: &str,
        slug: &str,
    ) -> TesseraResult<Option<UserDbletOverride>> {
        let target = crate::contracts::normalize_slug(slug);
        Ok(self
            .list_user_dblets()?
            .into_iter()
            .find(|o| o.user_id == user_id && o.slug == target))
    }

    pub fn save_user_dblet(&self, mut ov: UserDbletOverride) -> TesseraResult<()> {
        ov.slug = crate::contracts::normalize_slug(&ov.slug);
        let policy = self.get_user_ui_policy()?;
        let mut all = self.list_user_dblets()?;
        if let Some(existing) = all
            .iter_mut()
            .find(|o| o.user_id == ov.user_id && o.slug == ov.slug)
        {
            *existing = ov;
        } else {
            // Enforce per-user cache cap (LRU eviction on oldest override for this user)
            let user_count = all.iter().filter(|o| o.user_id == ov.user_id).count();
            if user_count >= policy.max_personal_views_per_user.max(1) {
                if let Some(oldest_idx) = all.iter().position(|o| o.user_id == ov.user_id) {
                    all.remove(oldest_idx);
                }
            }
            all.push(ov);
        }
        self.storage.put_json(SETTINGS_TABLE, USER_DBLETS_KEY, &all)
    }

    pub fn delete_user_dblet(&self, user_id: &str, slug: &str) -> TesseraResult<bool> {
        let target = crate::contracts::normalize_slug(slug);
        let mut all = self.list_user_dblets()?;
        let before = all.len();
        all.retain(|o| !(o.user_id == user_id && o.slug == target));
        self.storage
            .put_json(SETTINGS_TABLE, USER_DBLETS_KEY, &all)?;
        Ok(all.len() < before)
    }

    pub fn list_api_keys(&self) -> TesseraResult<Vec<ApiKeyRecord>> {
        let mut keys = self
            .storage
            .get_json::<Vec<ApiKeyRecord>>(SETTINGS_TABLE, API_KEYS_KEY)?
            .unwrap_or_default();
        keys.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(keys)
    }

    pub fn upsert_api_key(&self, key: ApiKeyRecord) -> TesseraResult<()> {
        let mut all = self.list_api_keys()?;
        if let Some(existing) = all.iter_mut().find(|k| k.id == key.id) {
            *existing = key;
        } else {
            all.push(key);
        }
        self.storage.put_json(SETTINGS_TABLE, API_KEYS_KEY, &all)
    }

    pub fn delete_api_key(&self, id: &str) -> TesseraResult<bool> {
        let mut all = self.list_api_keys()?;
        let before = all.len();
        all.retain(|k| k.id != id);
        self.storage.put_json(SETTINGS_TABLE, API_KEYS_KEY, &all)?;
        Ok(all.len() < before)
    }

    pub fn list_webhook_triggers(&self) -> TesseraResult<Vec<WebhookTriggerConfig>> {
        let mut hooks = self
            .storage
            .get_json::<Vec<WebhookTriggerConfig>>(SETTINGS_TABLE, WEBHOOK_TRIGGERS_KEY)?
            .unwrap_or_default();
        hooks.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(hooks)
    }

    pub fn upsert_webhook_trigger(&self, hook: WebhookTriggerConfig) -> TesseraResult<()> {
        let mut all = self.list_webhook_triggers()?;
        if let Some(existing) = all.iter_mut().find(|h| h.id == hook.id) {
            *existing = hook;
        } else {
            all.push(hook);
        }
        self.storage
            .put_json(SETTINGS_TABLE, WEBHOOK_TRIGGERS_KEY, &all)
    }

    pub fn delete_webhook_trigger(&self, id: &str) -> TesseraResult<bool> {
        let mut all = self.list_webhook_triggers()?;
        let before = all.len();
        all.retain(|h| h.id != id);
        self.storage
            .put_json(SETTINGS_TABLE, WEBHOOK_TRIGGERS_KEY, &all)?;
        Ok(all.len() < before)
    }

    pub fn get_network_rules(&self) -> TesseraResult<NetworkRulesConfig> {
        Ok(self
            .storage
            .get_json::<NetworkRulesConfig>(SETTINGS_TABLE, NETWORK_RULES_KEY)?
            .unwrap_or_default())
    }

    pub fn save_network_rules(&self, rules: &NetworkRulesConfig) -> TesseraResult<()> {
        self.storage
            .put_json(SETTINGS_TABLE, NETWORK_RULES_KEY, rules)
    }

    // ========================================================================
    // Per-DB SCRAM-SHA-256 Database Users (`_ai_db_users` inside `_ai_settings`)
    // ========================================================================

    pub fn list_db_users(&self) -> TesseraResult<Vec<DbUserRecord>> {
        let mut users = self
            .storage
            .get_json::<Vec<DbUserRecord>>(SETTINGS_TABLE, DB_USERS_KEY)?
            .unwrap_or_default();
        users.sort_by(|a, b| a.username.cmp(&b.username));
        Ok(users)
    }

    pub fn get_db_user_by_username(&self, username: &str) -> TesseraResult<Option<DbUserRecord>> {
        let target = username.trim();
        Ok(self
            .list_db_users()?
            .into_iter()
            .find(|u| u.active && u.username.eq_ignore_ascii_case(target)))
    }

    pub fn upsert_db_user(&self, user: DbUserRecord) -> TesseraResult<()> {
        let mut all = self.list_db_users()?;
        if let Some(existing) = all
            .iter_mut()
            .find(|u| u.id == user.id || u.username.eq_ignore_ascii_case(&user.username))
        {
            *existing = user;
        } else {
            all.push(user);
        }
        self.storage.put_json(SETTINGS_TABLE, DB_USERS_KEY, &all)
    }

    pub fn delete_db_user(&self, id: &str) -> TesseraResult<bool> {
        let mut all = self.list_db_users()?;
        let before = all.len();
        all.retain(|u| u.id != id);
        self.storage.put_json(SETTINGS_TABLE, DB_USERS_KEY, &all)?;
        Ok(all.len() < before)
    }

    // ========================================================================
    // ITEM-05: Deterministic Reactive Database Triggers (`_ai_triggers`)
    // ========================================================================

    pub fn list_reactive_triggers(&self) -> TesseraResult<Vec<ReactiveTriggerConfig>> {
        let raw = self.storage.scan_prefix(TRIGGERS_TABLE, "")?;
        let mut triggers = Vec::new();
        for (_k, bytes) in raw {
            if let Ok(cfg) = serde_json::from_slice::<ReactiveTriggerConfig>(&bytes) {
                triggers.push(cfg);
            }
        }
        triggers.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
        Ok(triggers)
    }

    pub fn get_reactive_trigger(&self, id: &str) -> TesseraResult<Option<ReactiveTriggerConfig>> {
        self.storage.get_json(TRIGGERS_TABLE, id)
    }

    pub fn upsert_reactive_trigger(&self, cfg: ReactiveTriggerConfig) -> TesseraResult<()> {
        if is_system_table(&cfg.target_table) {
            return Err(TesseraError::Forbidden(format!(
                "Cannot register reactive triggers on reserved system table '{}'",
                cfg.target_table
            )));
        }
        if cfg.id.trim().is_empty() || cfg.target_table.trim().is_empty() {
            return Err(TesseraError::InvalidInput(
                "Trigger id and target_table are required".into(),
            ));
        }
        self.storage.put_json(TRIGGERS_TABLE, &cfg.id, &cfg)
    }

    pub fn delete_reactive_trigger(&self, id: &str) -> TesseraResult<bool> {
        let existed = self
            .storage
            .get_json::<ReactiveTriggerConfig>(TRIGGERS_TABLE, id)?
            .is_some();
        if existed {
            self.storage.delete(TRIGGERS_TABLE, id)?;
        }
        Ok(existed)
    }

    pub fn toggle_reactive_trigger(&self, id: &str) -> TesseraResult<Option<bool>> {
        let Some(mut cfg) = self.get_reactive_trigger(id)? else {
            return Ok(None);
        };
        cfg.enabled = !cfg.enabled;
        let new_state = cfg.enabled;
        self.storage.put_json(TRIGGERS_TABLE, &cfg.id, &cfg)?;
        Ok(Some(new_state))
    }

    pub fn record_reactive_trigger_run(
        &self,
        id: &str,
        succeeded: bool,
        status_msg: &str,
    ) -> TesseraResult<()> {
        let Some(mut cfg) = self.get_reactive_trigger(id)? else {
            return Ok(());
        };
        cfg.run_count = cfg.run_count.saturating_add(1);
        if !succeeded {
            cfg.failure_count = cfg.failure_count.saturating_add(1);
        }
        cfg.last_run_at = Some(chrono::Utc::now().to_rfc3339());
        cfg.last_status = Some(status_msg.chars().take(240).collect());
        self.storage.put_json(TRIGGERS_TABLE, &cfg.id, &cfg)
    }

    // ========================================================================
    // ITEM-09: Per-DB Rotating Hot Backup Schedule (`_ai_settings["backup_schedule"]`)
    // ========================================================================

    pub fn get_backup_schedule(&self) -> TesseraResult<BackupScheduleConfig> {
        Ok(self
            .storage
            .get_json::<BackupScheduleConfig>(SETTINGS_TABLE, BACKUP_SCHEDULE_KEY)?
            .unwrap_or_default())
    }

    pub fn save_backup_schedule(&self, cfg: &BackupScheduleConfig) -> TesseraResult<()> {
        self.storage
            .put_json(SETTINGS_TABLE, BACKUP_SCHEDULE_KEY, cfg)
    }
}

/// Per-DB scheduled rotating hot `.tsr` backup configuration (`ITEM-09`, Rule 9).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupScheduleConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_backup_cron")]
    pub cron_expr: String,
    #[serde(default = "default_backup_dir")]
    pub dest_dir: String,
    #[serde(default = "default_backup_retention")]
    pub retention_count: usize,
    #[serde(default)]
    pub last_backup_at: Option<String>,
    #[serde(default)]
    pub last_backup_file: Option<String>,
    #[serde(default)]
    pub last_backup_sha256: Option<String>,
    #[serde(default)]
    pub last_status: Option<String>,
}

fn default_backup_cron() -> String {
    "0 2 * * *".to_string()
}

fn default_backup_dir() -> String {
    "backups".to_string()
}

fn default_backup_retention() -> usize {
    7
}

impl Default for BackupScheduleConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            cron_expr: default_backup_cron(),
            dest_dir: default_backup_dir(),
            retention_count: default_backup_retention(),
            last_backup_at: None,
            last_backup_file: None,
            last_backup_sha256: None,
            last_status: None,
        }
    }
}

/// Supported reactive trigger timing/event matchers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TriggerEventKind {
    #[serde(rename = "AFTER INSERT")]
    AfterInsert,
    #[serde(rename = "AFTER UPDATE")]
    AfterUpdate,
    #[serde(rename = "AFTER DELETE")]
    AfterDelete,
    #[serde(rename = "AFTER ANY")]
    AfterAny,
}

impl TriggerEventKind {
    pub fn matches_op(self, op: MutationOp) -> bool {
        match self {
            Self::AfterInsert => op == MutationOp::Insert,
            Self::AfterUpdate => op == MutationOp::Update,
            Self::AfterDelete => op == MutationOp::Delete,
            Self::AfterAny => true,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::AfterInsert => "AFTER INSERT",
            Self::AfterUpdate => "AFTER UPDATE",
            Self::AfterDelete => "AFTER DELETE",
            Self::AfterAny => "AFTER ANY",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_uppercase().as_str() {
            "AFTER INSERT" | "INSERT" => Some(Self::AfterInsert),
            "AFTER UPDATE" | "UPDATE" => Some(Self::AfterUpdate),
            "AFTER DELETE" | "DELETE" => Some(Self::AfterDelete),
            "AFTER ANY" | "ANY" | "*" => Some(Self::AfterAny),
            _ => None,
        }
    }
}

/// Deterministic Plane A action executed when a reactive trigger fires (zero LLM tokens).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerActionKind {
    AuditDiff,
    OutboundWebhook,
    EmailGateway,
    MessagingGateway,
}

impl TriggerActionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AuditDiff => "audit_diff",
            Self::OutboundWebhook => "outbound_webhook",
            Self::EmailGateway => "email_gateway",
            Self::MessagingGateway => "messaging_gateway",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "audit_diff" | "audit" => Some(Self::AuditDiff),
            "outbound_webhook" | "webhook" => Some(Self::OutboundWebhook),
            "email_gateway" | "email" => Some(Self::EmailGateway),
            "messaging_gateway" | "messaging" | "sms" | "whatsapp" => Some(Self::MessagingGateway),
            _ => None,
        }
    }
}

/// Deterministic reactive database trigger persisted per-DB inside `_ai_triggers` (Rule 9).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReactiveTriggerConfig {
    pub id: String,
    pub name: String,
    pub target_table: String,
    pub event_type: TriggerEventKind,
    #[serde(default)]
    pub when_expr: Option<String>,
    pub action_kind: TriggerActionKind,
    #[serde(default)]
    pub webhook_url: Option<String>,
    #[serde(default)]
    pub webhook_secret: Option<String>,
    #[serde(default)]
    pub recipient_column: Option<String>,
    #[serde(default)]
    pub subject_template: String,
    #[serde(default)]
    pub body_template: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default, alias = "fire_count")]
    pub run_count: u64,
    #[serde(default)]
    pub failure_count: u64,
    #[serde(default, alias = "last_fired_at")]
    pub last_run_at: Option<String>,
    #[serde(default)]
    pub last_status: Option<String>,
    pub created_at: String,
}

/// Per-DB PostgreSQL wire (`pgwire`) user storing ONLY RFC 5802 / RFC 7677 SCRAM-SHA-256
/// derived keys (`StoredKey` + `ServerKey` + random salt + iteration count) — ZERO plaintext passwords!
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DbUserRecord {
    pub id: String,
    pub username: String,
    pub role_id: String,
    #[serde(default)]
    pub claims: HashMap<String, serde_json::Value>,
    #[serde(default)]
    pub allowed_ips: Vec<String>,
    pub salt_b64: String,
    pub iterations: u32,
    pub stored_key_b64: String,
    pub server_key_b64: String,
    #[serde(default = "default_true")]
    pub active: bool,
    pub created_at: String,
}
