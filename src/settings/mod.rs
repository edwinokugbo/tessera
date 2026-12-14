//! Plane A `_ai_settings` Store (Org Particulars, Theme Contract v1 Tokens, CSS Theme Templates,
//! Layouts, Dark Mode, Sidebar Groups, Public Views, Web Plugins, Crons, API Keys & Error Sinks).
//! Owned by Agent 1 (Plane A Core). Zero imports from `ai/`, `skills/`, or `mcp/`.

pub mod extensions;
pub use extensions::{
    ApiKeyRecord, BackupScheduleConfig, BotGuardPlugin, CronActionKind, CronJobConfig,
    DbUserRecord, EmailGatewayPlugin, MessagingGatewayPlugin, NetworkRulesConfig, OAuthPlugin,
    PaymentGatewayPlugin, PublicHomeConfig, PublicHomeFeature, PublicHomeTemplate,
    PublicViewConfig, PublicViewKind, ReactiveTriggerConfig, TriggerActionKind, TriggerEventKind,
    UserDbletOverride, UserUiCustomizationPolicy, WebPluginsConfig, WebhookTriggerConfig,
    PUBLIC_HOME_TEMPLATES,
};

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};

use crate::contracts::{OrgSettings, TesseraResult};
use crate::storage::RedbProvider;

const SETTINGS_TABLE: &str = "_ai_settings";
const SETTINGS_KEY: &str = "org_settings";
const SIDEBAR_GROUPS_KEY: &str = "sidebar_groups";
const APPEARANCE_KEY: &str = "appearance";

/// Curated CSS Theme Template metadata for the Theme & Branding Studio.
#[derive(Debug, Clone, Copy)]
pub struct ThemePresetInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub default_mode: &'static str,
    pub primary: &'static str,
    pub primary_soft: &'static str,
    pub surface: &'static str,
    pub bg_subtle: &'static str,
    pub text: &'static str,
    pub muted: &'static str,
    pub border: &'static str,
    pub radius: &'static str,
    pub sidebar_bg: &'static str,
    pub accent_grad: &'static str,
    pub dark_primary: &'static str,
    pub dark_surface: &'static str,
    pub dark_bg_subtle: &'static str,
    pub dark_text: &'static str,
    pub dark_muted: &'static str,
    pub dark_border: &'static str,
    pub dark_sidebar_bg: &'static str,
}

/// Six curated, zero-CDN production CSS Theme Templates layered onto Theme Contract v1.
pub const THEME_PRESETS: &[ThemePresetInfo] = &[
    ThemePresetInfo {
        id: "minimal-mono",
        name: "Minimal Monochrome",
        description: "Crisp Linear-style monochrome canvas with subtle elevation.",
        default_mode: "light",
        primary: "#18181b",
        primary_soft: "#f4f4f5",
        surface: "#ffffff",
        bg_subtle: "#f8fafc",
        text: "#0f172a",
        muted: "#64748b",
        border: "#e2e8f0",
        radius: "0.5rem",
        sidebar_bg: "#ffffff",
        accent_grad: "linear-gradient(135deg, #18181b 0%, #3f3f46 100%)",
        dark_primary: "#f4f4f5",
        dark_surface: "#18181b",
        dark_bg_subtle: "#09090b",
        dark_text: "#fafafa",
        dark_muted: "#a1a1aa",
        dark_border: "#27272a",
        dark_sidebar_bg: "#111113",
    },
    ThemePresetInfo {
        id: "ocean-enterprise",
        name: "Ocean Enterprise",
        description: "Polished cobalt SaaS dashboard with cool slate surfaces.",
        default_mode: "light",
        primary: "#2563eb",
        primary_soft: "#eff6ff",
        surface: "#ffffff",
        bg_subtle: "#f1f5f9",
        text: "#0f172a",
        muted: "#475569",
        border: "#dbe4f0",
        radius: "0.55rem",
        sidebar_bg: "#f8fafc",
        accent_grad: "linear-gradient(135deg, #2563eb 0%, #1d4ed8 100%)",
        dark_primary: "#60a5fa",
        dark_surface: "#111c33",
        dark_bg_subtle: "#091121",
        dark_text: "#f1f5f9",
        dark_muted: "#94a3b8",
        dark_border: "#1e2e4f",
        dark_sidebar_bg: "#0d1629",
    },
    ThemePresetInfo {
        id: "emerald-ledger",
        name: "Emerald Ledger",
        description: "Refined fintech & ERP palette with forest emerald accents.",
        default_mode: "light",
        primary: "#059669",
        primary_soft: "#ecfdf5",
        surface: "#ffffff",
        bg_subtle: "#f3f7f5",
        text: "#0f1f1a",
        muted: "#4b635b",
        border: "#d8e6df",
        radius: "0.5rem",
        sidebar_bg: "#f8fbf9",
        accent_grad: "linear-gradient(135deg, #059669 0%, #047857 100%)",
        dark_primary: "#34d399",
        dark_surface: "#0f1e1a",
        dark_bg_subtle: "#08120f",
        dark_text: "#ecfdf5",
        dark_muted: "#86a89b",
        dark_border: "#1c362e",
        dark_sidebar_bg: "#0b1714",
    },
    ThemePresetInfo {
        id: "midnight-obsidian",
        name: "Midnight Obsidian (Dark)",
        description: "Sleek dark-first SaaS interface with luminous indigo highlights.",
        default_mode: "dark",
        primary: "#4f46e5",
        primary_soft: "#eef2ff",
        surface: "#ffffff",
        bg_subtle: "#f1f5f9",
        text: "#0f172a",
        muted: "#475569",
        border: "#e2e8f0",
        radius: "0.6rem",
        sidebar_bg: "#f8fafc",
        accent_grad: "linear-gradient(135deg, #6366f1 0%, #4f46e5 100%)",
        dark_primary: "#818cf8",
        dark_surface: "#111827",
        dark_bg_subtle: "#070b14",
        dark_text: "#f1f5f9",
        dark_muted: "#94a3b8",
        dark_border: "#1f2937",
        dark_sidebar_bg: "#0c1220",
    },
    ThemePresetInfo {
        id: "warm-editorial",
        name: "Warm Editorial",
        description: "Warm ivory & burnt terracotta — ideal for clinics and portals.",
        default_mode: "light",
        primary: "#c2410c",
        primary_soft: "#fff7ed",
        surface: "#ffffff",
        bg_subtle: "#faf7f2",
        text: "#292018",
        muted: "#6e5c4f",
        border: "#e8dfd5",
        radius: "0.75rem",
        sidebar_bg: "#fdfbf7",
        accent_grad: "linear-gradient(135deg, #ea580c 0%, #c2410c 100%)",
        dark_primary: "#fb923c",
        dark_surface: "#1f1916",
        dark_bg_subtle: "#14100e",
        dark_text: "#faf5ef",
        dark_muted: "#b5a394",
        dark_border: "#342a24",
        dark_sidebar_bg: "#191411",
    },
    ThemePresetInfo {
        id: "aurora-studio",
        name: "Aurora Studio",
        description: "Vibrant AI-native violet-indigo theme with modern depth.",
        default_mode: "light",
        primary: "#7c3aed",
        primary_soft: "#f5f3ff",
        surface: "#ffffff",
        bg_subtle: "#f5f3ff",
        text: "#1e1b4b",
        muted: "#5b5582",
        border: "#e2dcf8",
        radius: "0.7rem",
        sidebar_bg: "#faf8ff",
        accent_grad: "linear-gradient(135deg, #7c3aed 0%, #4f46e5 100%)",
        dark_primary: "#a78bfa",
        dark_surface: "#17142b",
        dark_bg_subtle: "#0d0b1a",
        dark_text: "#f5f3ff",
        dark_muted: "#a59ec9",
        dark_border: "#2b254d",
        dark_sidebar_bg: "#120f24",
    },
];

/// Looks up a curated CSS Theme Template by ID (defaults to `minimal-mono`).
pub fn find_theme_preset(id: &str) -> &'static ThemePresetInfo {
    THEME_PRESETS
        .iter()
        .find(|p| p.id.eq_ignore_ascii_case(id.trim()))
        .unwrap_or(&THEME_PRESETS[0])
}

/// Per-database visual appearance & branding configuration stored in `_ai_settings["appearance"]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeAppearance {
    #[serde(default = "default_preset")]
    pub preset: String,
    /// `"light"`, `"dark"`, or `"auto"` (follows OS preference).
    #[serde(default = "default_color_mode")]
    pub color_mode: String,
    /// `"sidebar"`, `"topnav"`, or `"compact"`.
    #[serde(default = "default_layout_mode")]
    pub layout_mode: String,
    #[serde(default)]
    pub brand_tagline: Option<String>,
}

fn default_preset() -> String {
    "minimal-mono".to_string()
}

fn default_color_mode() -> String {
    "light".to_string()
}

fn default_layout_mode() -> String {
    "sidebar".to_string()
}

impl Default for ThemeAppearance {
    fn default() -> Self {
        Self {
            preset: default_preset(),
            color_mode: default_color_mode(),
            layout_mode: default_layout_mode(),
            brand_tagline: None,
        }
    }
}

/// Persistent store for per-database organization particulars, Theme Contract v1 tokens,
/// CSS theme presets, layouts, dark mode, inference config, error-sink targets, and sidebar groups.
pub struct SettingsStore {
    storage: Arc<RedbProvider>,
    cached_settings: RwLock<Option<OrgSettings>>,
    cached_sidebar_groups: RwLock<Option<HashMap<String, String>>>,
    cached_appearance: RwLock<Option<ThemeAppearance>>,
}

impl SettingsStore {
    pub fn new(storage: Arc<RedbProvider>) -> Self {
        Self {
            storage,
            cached_settings: RwLock::new(None),
            cached_sidebar_groups: RwLock::new(None),
            cached_appearance: RwLock::new(None),
        }
    }

    /// Reads the stored `OrgSettings`, or returns clean monochrome defaults when unconfigured.
    pub fn get(&self) -> TesseraResult<OrgSettings> {
        if let Ok(guard) = self.cached_settings.read() {
            if let Some(ref cached) = *guard {
                return Ok(cached.clone());
            }
        }
        let resolved = self
            .storage
            .get_json::<OrgSettings>(SETTINGS_TABLE, SETTINGS_KEY)?
            .unwrap_or_default();
        if let Ok(mut guard) = self.cached_settings.write() {
            *guard = Some(resolved.clone());
        }
        Ok(resolved)
    }

    /// Persists updated `OrgSettings` atomically into `_ai_settings`.
    pub fn save(&self, settings: &OrgSettings) -> TesseraResult<()> {
        self.storage
            .put_json(SETTINGS_TABLE, SETTINGS_KEY, settings)?;
        if let Ok(mut guard) = self.cached_settings.write() {
            *guard = Some(settings.clone());
        }
        Ok(())
    }

    /// Reads per-DB sidebar group overrides (`dblet.id -> group name`), cached in memory.
    pub fn get_sidebar_groups(&self) -> TesseraResult<HashMap<String, String>> {
        if let Ok(guard) = self.cached_sidebar_groups.read() {
            if let Some(ref cached) = *guard {
                return Ok(cached.clone());
            }
        }
        let resolved = self
            .storage
            .get_json::<HashMap<String, String>>(SETTINGS_TABLE, SIDEBAR_GROUPS_KEY)?
            .unwrap_or_default();
        if let Ok(mut guard) = self.cached_sidebar_groups.write() {
            *guard = Some(resolved.clone());
        }
        Ok(resolved)
    }

    /// Assigns (or clears) a custom sidebar menu group for a DBlet inside this `.tsr` database.
    pub fn set_dblet_group(&self, dblet_id: &str, group: Option<&str>) -> TesseraResult<()> {
        let mut map = self.get_sidebar_groups()?;
        match group.map(str::trim).filter(|g| !g.is_empty()) {
            Some(g) => {
                let clean: String = g.chars().take(40).collect();
                map.insert(dblet_id.to_string(), clean);
            }
            None => {
                map.remove(dblet_id);
            }
        }
        self.storage
            .put_json(SETTINGS_TABLE, SIDEBAR_GROUPS_KEY, &map)?;
        if let Ok(mut guard) = self.cached_sidebar_groups.write() {
            *guard = Some(map);
        }
        Ok(())
    }

    /// Reads per-DB appearance configuration (CSS template preset, dark mode, layout, tagline).
    pub fn get_appearance(&self) -> TesseraResult<ThemeAppearance> {
        if let Ok(guard) = self.cached_appearance.read() {
            if let Some(ref cached) = *guard {
                return Ok(cached.clone());
            }
        }
        let resolved = self
            .storage
            .get_json::<ThemeAppearance>(SETTINGS_TABLE, APPEARANCE_KEY)?
            .unwrap_or_default();
        if let Ok(mut guard) = self.cached_appearance.write() {
            *guard = Some(resolved.clone());
        }
        Ok(resolved)
    }

    /// Persists updated per-DB `ThemeAppearance` atomically into `_ai_settings`.
    pub fn save_appearance(&self, appearance: &ThemeAppearance) -> TesseraResult<()> {
        let normalized = ThemeAppearance {
            preset: find_theme_preset(&appearance.preset).id.to_string(),
            color_mode: match appearance.color_mode.trim().to_ascii_lowercase().as_str() {
                "dark" => "dark".to_string(),
                "auto" => "auto".to_string(),
                _ => "light".to_string(),
            },
            layout_mode: match appearance.layout_mode.trim().to_ascii_lowercase().as_str() {
                "topnav" => "topnav".to_string(),
                "compact" => "compact".to_string(),
                _ => "sidebar".to_string(),
            },
            brand_tagline: appearance
                .brand_tagline
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.chars().take(120).collect()),
        };
        self.storage
            .put_json(SETTINGS_TABLE, APPEARANCE_KEY, &normalized)?;
        if let Ok(mut guard) = self.cached_appearance.write() {
            *guard = Some(normalized);
        }
        Ok(())
    }

    /// Emits Theme Contract v1 CSS Custom Properties (`:root { --tsr-*: ...; }`),
    /// active CSS Theme Template tokens (light & dark mode), and any optional `custom_css`.
    pub fn render_theme_css(&self) -> TesseraResult<String> {
        let settings = self.get()?;
        let appearance = self.get_appearance()?;
        let preset = find_theme_preset(&appearance.preset);
        let t = &settings.theme;

        let primary = sanitize_css_value(&t.primary);
        let surface = sanitize_css_value(&t.surface);
        let text = sanitize_css_value(&t.text);
        let border = sanitize_css_value(&t.border);
        let radius = sanitize_css_value(&t.radius);
        let font = sanitize_css_value(&t.font);

        let dark_primary = if !primary.eq_ignore_ascii_case(preset.primary)
            && !primary.eq_ignore_ascii_case("#18181b")
        {
            primary.as_str()
        } else {
            preset.dark_primary
        };

        let dark_btn_text = dark_btn_text_for_hex(dark_primary);
        let mut css = format!(
            ":root {{\n\
  --tsr-primary: {primary};\n\
  --tsr-primary-soft: {};\n\
  --tsr-surface: {surface};\n\
  --tsr-bg-subtle: {};\n\
  --tsr-text: {text};\n\
  --tsr-muted: {};\n\
  --tsr-border: {border};\n\
  --tsr-radius: {radius};\n\
  --tsr-font: {font};\n\
  --tsr-sidebar-bg: {};\n\
  --tsr-accent-grad: {};\n\
  --tsr-btn-text: #ffffff;\n\
}}\n\
:root[data-theme=\"dark\"] {{\n\
  --tsr-primary: {dark_primary};\n\
  --tsr-primary-soft: color-mix(in srgb, {dark_primary} 16%, transparent);\n\
  --tsr-surface: {};\n\
  --tsr-bg-subtle: {};\n\
  --tsr-text: {};\n\
  --tsr-muted: {};\n\
  --tsr-border: {};\n\
  --tsr-sidebar-bg: {};\n\
  --tsr-btn-text: {dark_btn_text};\n\
}}\n",
            preset.primary_soft,
            preset.bg_subtle,
            preset.muted,
            preset.sidebar_bg,
            preset.accent_grad,
            preset.dark_surface,
            preset.dark_bg_subtle,
            preset.dark_text,
            preset.dark_muted,
            preset.dark_border,
            preset.dark_sidebar_bg,
        );

        if appearance.color_mode == "auto" {
            css.push_str(&format!(
                "@media (prefers-color-scheme: dark) {{\n\
  :root:not([data-theme=\"light\"]) {{\n\
    --tsr-primary: {dark_primary};\n\
    --tsr-primary-soft: color-mix(in srgb, {dark_primary} 16%, transparent);\n\
    --tsr-surface: {};\n\
    --tsr-bg-subtle: {};\n\
    --tsr-text: {};\n\
    --tsr-muted: {};\n\
    --tsr-border: {};\n\
    --tsr-sidebar-bg: {};\n\
    --tsr-btn-text: {dark_btn_text};\n\
  }}\n\
  :root:not([data-theme=\"light\"]) .tsr-card,:root:not([data-theme=\"light\"]) .tsr-kpi,:root:not([data-theme=\"light\"]) article,:root:not([data-theme=\"light\"]) table{{box-shadow:0 2px 10px rgba(0,0,0,.28)}}\n\
  :root:not([data-theme=\"light\"]) .tsr-alert-error{{border-color:#7f1d1d;background:#2a1215;color:#fecaca}}\n\
  :root:not([data-theme=\"light\"]) [data-status=\"paid\"],:root:not([data-theme=\"light\"]) [data-status=\"active\"]{{background:#064e3b;color:#a7f3d0;border-color:#065f46}}\n\
  :root:not([data-theme=\"light\"]) [data-status=\"overdue\"]{{background:#450a0a;color:#fecaca;border-color:#7f1d1d}}\n\
  :root:not([data-theme=\"light\"]) [data-status=\"pending\"]{{background:#451a03;color:#fde68a;border-color:#78350f}}\n\
  :root:not([data-theme=\"light\"]) [data-status=\"inactive\"]{{background:#1f2937;color:#d1d5db;border-color:#374151}}\n\
  :root:not([data-theme=\"light\"]) button[data-tsr-danger]{{color:#fca5a5;border-color:#7f1d1d}}\n\
  :root:not([data-theme=\"light\"]) #tsr-nav details .tsr-actions button:hover{{background:rgba(239,68,68,.18);color:#fecaca;border-color:#7f1d1d}}\n\
  :root:not([data-theme=\"light\"]) [data-tsr-brand-mark]{{color:#ffffff}}\n\
}}\n",
                preset.dark_surface,
                preset.dark_bg_subtle,
                preset.dark_text,
                preset.dark_muted,
                preset.dark_border,
                preset.dark_sidebar_bg,
            ));
        }

        if let Some(ref custom) = settings.custom_css {
            let trimmed = custom.trim();
            if !trimmed.is_empty() {
                // Prevent breaking out of an inline `<style>` tag if ever embedded.
                let safe_custom = trimmed.replace("</style", "/* blocked */");
                css.push('\n');
                css.push_str(&safe_custom);
                css.push('\n');
            }
        }

        // Dynamic dark-mode calibration, layout modes, branded auth hero, and table popovers
        css.push_str(
            "\n:root[data-theme=\"dark\"] .tsr-card,:root[data-theme=\"dark\"] .tsr-kpi,:root[data-theme=\"dark\"] article,:root[data-theme=\"dark\"] table{box-shadow:0 2px 10px rgba(0,0,0,.28)}\n\
:root[data-theme=\"dark\"] .tsr-alert-error{border-color:#7f1d1d;background:#2a1215;color:#fecaca}\n\
:root[data-theme=\"dark\"] [data-status=\"paid\"],:root[data-theme=\"dark\"] [data-status=\"active\"]{background:#064e3b;color:#a7f3d0;border-color:#065f46}\n\
:root[data-theme=\"dark\"] [data-status=\"overdue\"]{background:#450a0a;color:#fecaca;border-color:#7f1d1d}\n\
:root[data-theme=\"dark\"] [data-status=\"pending\"]{background:#451a03;color:#fde68a;border-color:#78350f}\n\
:root[data-theme=\"dark\"] [data-status=\"inactive\"]{background:#1f2937;color:#d1d5db;border-color:#374151}\n\
#tsr-stage[data-tsr-auth]{max-width:440px;margin:4rem auto;padding:1.5rem}\n\
#tsr-stage[data-tsr-auth] .tsr-card{padding:1.75rem;box-shadow:0 12px 32px rgba(15,23,42,.08)}\n\
:root[data-layout=\"topnav\"] #tsr-shell{grid-template-columns:1fr;grid-template-rows:auto 1fr}\n\
:root[data-layout=\"topnav\"] #tsr-sidebar{flex-direction:row;flex-wrap:wrap;align-items:center;justify-content:space-between;border-right:0;border-bottom:1px solid var(--tsr-border);padding:.7rem 1.25rem;gap:.85rem;position:sticky;top:0;z-index:40}\n\
:root[data-layout=\"topnav\"] #tsr-nav{flex-direction:row;flex-wrap:wrap;align-items:center;gap:.45rem}\n\
:root[data-layout=\"topnav\"] #tsr-nav hr{display:none}\n\
:root[data-layout=\"topnav\"] #tsr-nav details{position:relative}\n\
:root[data-layout=\"topnav\"] #tsr-nav details[open]>div{position:absolute;top:calc(100% + .35rem);left:0;min-width:220px;background:var(--tsr-surface);border:1px solid var(--tsr-border);border-radius:var(--tsr-radius);padding:.4rem;box-shadow:0 12px 28px rgba(15,23,42,.14);z-index:55}\n\
:root[data-layout=\"topnav\"] #tsr-sidebar>:last-child{margin-top:0;padding-top:0;border-top:0;flex-direction:row;align-items:center}\n\
:root[data-layout=\"topnav\"] #tsr-stage{margin:0 auto}\n\
:root[data-layout=\"topnav\"] #tsr-prompt-bar{left:50%;width:min(760px,calc(100vw - 2rem))}\n\
:root[data-layout=\"compact\"] body{font-size:13.5px}\n\
:root[data-layout=\"compact\"] th,:root[data-layout=\"compact\"] td{padding:.38rem .55rem}\n\
:root[data-layout=\"compact\"] .tsr-card,:root[data-layout=\"compact\"] .tsr-kpi,:root[data-layout=\"compact\"] article{padding:.75rem .95rem}\n\
:root[data-layout=\"compact\"] #tsr-stage{padding:1rem 1rem 12rem 1rem}\n\
thead th{position:relative}\n\
thead th details{display:inline-block;position:relative;border:0;padding:0;margin:0;background:transparent}\n\
thead th details>summary{padding:.1rem .32rem;font-size:.75rem;border-radius:var(--tsr-radius);border:1px solid var(--tsr-border);list-style:none}\n\
thead th details[open]>form{position:absolute;top:calc(100% + .25rem);left:0;z-index:45;min-width:210px;background:var(--tsr-surface);border:1px solid var(--tsr-border);border-radius:var(--tsr-radius);padding:.5rem;box-shadow:0 10px 24px rgba(15,23,42,.16);text-transform:none;letter-spacing:0;font-weight:400}\n\
[data-tsr-th-wrap]{display:inline-flex;align-items:center;gap:.3rem;width:100%;justify-content:space-between}\n\
[data-tsr-sort-btn]{background:transparent;border:0;color:inherit;padding:0;font:inherit;font-weight:600;text-transform:uppercase;letter-spacing:.03em;cursor:pointer}\n\
[data-tsr-sort-btn]:hover{color:var(--tsr-primary);opacity:1}\n\
[data-tsr-filter-btn]{background:transparent;border:1px solid transparent;color:var(--tsr-muted);padding:.05rem .32rem;font-size:.75rem;border-radius:var(--tsr-radius);line-height:1.2}\n\
[data-tsr-filter-btn]:hover,[data-tsr-filter-btn][data-active=\"true\"]{background:var(--tsr-primary-soft,var(--tsr-bg-subtle));color:var(--tsr-primary);border-color:var(--tsr-primary)}\n\
[data-tsr-filter-pop]{position:absolute;top:calc(100% + .25rem);left:0;z-index:48;min-width:230px;background:var(--tsr-surface);border:1px solid var(--tsr-border);border-radius:var(--tsr-radius);padding:.5rem;box-shadow:0 12px 28px rgba(15,23,42,.16);display:flex;flex-direction:column;gap:.35rem;text-transform:none;letter-spacing:0;font-weight:400;color:var(--tsr-text)}\n\
[data-tsr-filter-pop][hidden]{display:none}\n\
[data-tsr-filter-pop] input{font-size:.82rem;padding:.35rem .5rem}\n\
[data-tsr-filter-pop] small{font-size:.72rem;color:var(--tsr-muted)}\n\
[data-tsr-pager]{display:flex;flex-wrap:wrap;align-items:center;justify-content:space-between;gap:.5rem;margin:-.4rem 0 1rem 0;padding:.45rem .65rem;background:var(--tsr-surface);border:1px solid var(--tsr-border);border-radius:var(--tsr-radius);font-size:.82rem;color:var(--tsr-muted)}\n\
[data-tsr-pager][hidden]{display:none}\n\
[data-tsr-pager] select{width:auto;padding:.2rem .45rem;font-size:.8rem}\n\
[data-tsr-pager] button{padding:.22rem .6rem;font-size:.8rem}\n\
[data-tsr-home]{max-width:1160px;margin:0 auto;padding:1.25rem 1.25rem 4rem 1.25rem;display:flex;flex-direction:column;gap:1.5rem}\n\
[data-tsr-home-nav]{display:flex;flex-wrap:wrap;align-items:center;justify-content:space-between;gap:1rem;padding:.85rem 1.15rem;background:var(--tsr-surface);border:1px solid var(--tsr-border);border-radius:var(--tsr-radius)}\n\
[data-tsr-home-links]{display:flex;flex-wrap:wrap;align-items:center;gap:.85rem}\n\
[data-tsr-home-links] a{color:var(--tsr-text);text-decoration:none;font-size:.9rem;font-weight:500}\n\
[data-tsr-home-links] a:hover{color:var(--tsr-primary)}\n\
[data-tsr-home-cta]{display:inline-flex;align-items:center;justify-content:center;padding:.55rem 1.05rem;border-radius:var(--tsr-radius);background:var(--tsr-primary);color:var(--tsr-btn-text,#fff);text-decoration:none;font-weight:600;font-size:.9rem;border:1px solid var(--tsr-primary)}\n\
[data-tsr-home-cta]:hover{opacity:.92;color:var(--tsr-btn-text,#fff)}\n\
[data-tsr-home-cta-alt]{display:inline-flex;align-items:center;justify-content:center;padding:.55rem 1.05rem;border-radius:var(--tsr-radius);background:var(--tsr-surface);color:var(--tsr-text);text-decoration:none;font-weight:500;font-size:.9rem;border:1px solid var(--tsr-border)}\n\
[data-tsr-home-cta-alt]:hover{border-color:var(--tsr-primary);color:var(--tsr-primary)}\n\
[data-tsr-hero]{padding:3rem 2rem;border-radius:var(--tsr-radius);background:linear-gradient(135deg,var(--tsr-primary-soft,var(--tsr-bg-subtle)) 0%,var(--tsr-surface) 75%);border:1px solid var(--tsr-border);display:flex;flex-direction:column;gap:1rem}\n\
[data-tsr-hero] h1{font-size:clamp(1.85rem,3.4vw,2.75rem);line-height:1.15;letter-spacing:-.025em;margin:0}\n\
[data-tsr-hero] p{font-size:1.05rem;color:var(--tsr-muted);max-width:62ch;margin:0}\n\
[data-tsr-home][data-home-tpl=\"minimal-editorial\"]{max-width:780px}\n\
[data-tsr-home][data-home-tpl=\"minimal-editorial\"] [data-tsr-hero]{align-items:center;text-align:center;padding:3.5rem 2rem}\n\
[data-tsr-home][data-home-tpl=\"minimal-editorial\"] [data-tsr-hero] .tsr-actions{justify-content:center}\n\
[data-tsr-home][data-home-tpl=\"live-dashboard\"] [data-tsr-hero]{padding:1.6rem 1.5rem}\n\
[data-tsr-home][data-home-tpl=\"service-portal\"] [data-tsr-hero]{padding:2rem 1.75rem}\n\
[data-tsr-home-footer]{margin-top:1.5rem;padding-top:1.25rem;border-top:1px solid var(--tsr-border);display:flex;flex-wrap:wrap;justify-content:space-between;align-items:center;gap:.75rem;color:var(--tsr-muted);font-size:.85rem}\n\
:root[data-theme=\"dark\"] #tsr-nav details .tsr-actions button:hover{background:rgba(239,68,68,.18);color:#fecaca;border-color:#7f1d1d}\n\
label:has(> input[type=\"checkbox\"]),label:has(> input[type=\"radio\"]){flex-direction:row;align-items:center;gap:.45rem;cursor:pointer;font-weight:500}\n\
input[type=\"checkbox\"],input[type=\"radio\"]{width:auto}\n\
.tsr-actions form,td form,th form,#tsr-sidebar form{margin-bottom:0}\n\
.tsr-actions>input:not([type=\"checkbox\"]):not([type=\"radio\"]):not([type=\"submit\"]),.tsr-actions>select{flex:1 1 180px;width:auto;min-width:140px}\n\
.tsr-grid>article,.tsr-grid>.tsr-card{margin-bottom:0}\n\
@media(min-width:901px){:root:not([data-layout=\"topnav\"]) #tsr-sidebar{position:sticky;top:0;max-height:100vh;overflow-y:auto}}\n\
a[data-tsr-btn]{display:inline-flex;align-items:center;justify-content:center;gap:.35rem;padding:.42rem .8rem;border-radius:var(--tsr-radius);border:1px solid var(--tsr-border);background:var(--tsr-surface);color:var(--tsr-text);font-size:.875rem;font-weight:500;text-decoration:none;line-height:1.3}\n\
a[data-tsr-btn]:hover{border-color:var(--tsr-primary);color:var(--tsr-primary);text-decoration:none}\n\
a[data-tsr-btn=\"primary\"]{background:var(--tsr-primary);border-color:var(--tsr-primary);color:var(--tsr-btn-text,#fff)}\n\
a[data-tsr-btn=\"primary\"]:hover{opacity:.92;color:var(--tsr-btn-text,#fff)}\n\
a[data-tsr-btn][data-tsr-full=\"1\"]{width:100%}\n\
a[data-tsr-btn][data-tsr-size=\"icon\"],button[data-tsr-size=\"icon\"],summary[data-tsr-size=\"icon\"]{padding:0;width:2rem;height:2rem;display:inline-flex;align-items:center;justify-content:center;flex:0 0 auto}\n\
[data-tsr-size=\"icon\"] svg{width:15px;height:15px;min-width:15px;min-height:15px;display:block}\n\
[data-tsr-tabs]{display:flex;flex-wrap:wrap;gap:.35rem;padding:.45rem;background:var(--tsr-surface);border:1px solid var(--tsr-border);border-radius:var(--tsr-radius);margin-bottom:1rem;position:sticky;top:.5rem;z-index:30;box-shadow:0 4px 12px rgba(15,23,42,.06)}\n\
[data-tsr-tabs] button{background:transparent;color:var(--tsr-muted);border-color:transparent;padding:.38rem .75rem;font-size:.85rem}\n\
[data-tsr-tabs] button:hover{color:var(--tsr-text);background:var(--tsr-bg-subtle);opacity:1}\n\
[data-tsr-tabs] button[aria-selected=\"true\"]{background:var(--tsr-primary);color:var(--tsr-btn-text,#fff);border-color:var(--tsr-primary)}\n\
[data-tsr-panel][hidden]{display:none}\n\
.tsr-kpi-link{text-decoration:none;color:inherit;display:block;transition:border-color .14s ease,transform .14s ease}\n\
.tsr-kpi-link:hover{text-decoration:none;transform:translateY(-1px)}\n\
.tsr-kpi-link:hover .tsr-kpi{border-color:var(--tsr-primary)}\n\
[data-tsr-table-wrap]{width:100%;overflow-x:auto;-webkit-overflow-scrolling:touch;border:1px solid var(--tsr-border);border-radius:var(--tsr-radius);background:var(--tsr-surface);margin-bottom:1rem}\n\
[data-tsr-table-wrap=\"scroll\"]{max-height:70vh;overflow-y:auto}\n\
[data-tsr-table-wrap]>table{border:0;border-radius:0;margin-bottom:0}\n\
[data-tsr-table-wrap] thead th{position:sticky;top:0;z-index:6;box-shadow:0 1px 0 var(--tsr-border);white-space:nowrap}\n\
[data-tsr-table-wrap]:has(thead th details[open]),[data-tsr-table-wrap]:has([data-tsr-filter-pop]:not([hidden])){min-height:220px}\n\
thead th:nth-last-child(-n+2) [data-tsr-filter-pop],thead th:nth-last-child(-n+2) details[open]>form{left:auto;right:0}\n\
button[data-tsr-danger]{background:transparent;color:#b91c1c;border-color:#fca5a5}\n\
button[data-tsr-danger]:hover{background:#dc2626;color:#fff;border-color:#dc2626;opacity:1}\n\
:root[data-theme=\"dark\"] button[data-tsr-danger]{color:#fca5a5;border-color:#7f1d1d}\n\
:root[data-theme=\"dark\"] button[data-tsr-danger]:hover{background:#dc2626;color:#fff;border-color:#dc2626}\n\
:root[data-theme=\"dark\"] [data-tsr-brand-mark]{color:#ffffff}\n\
[data-tsr-view-bar]{display:flex;flex-wrap:wrap;align-items:center;justify-content:space-between;gap:.65rem;padding:.75rem 1rem;background:var(--tsr-surface);border:1px solid var(--tsr-border);border-radius:var(--tsr-radius);margin-bottom:1rem}\n\
[data-tsr-view-bar] h2{margin:0;font-size:1.05rem}\n\
[data-tsr-view-bar] details{margin-top:0;padding:.3rem .6rem;position:relative}\n\
[data-tsr-view-bar] details[open]>form{position:absolute;right:0;top:calc(100% + .35rem);min-width:260px;z-index:45;background:var(--tsr-surface);border:1px solid var(--tsr-border);border-radius:var(--tsr-radius);padding:.75rem;box-shadow:0 12px 28px rgba(15,23,42,.16)}\n\
#tsr-nav summary::before{content:\"▸\";display:inline-block;margin-right:.35rem;transition:transform .14s ease}\n\
#tsr-nav details[open]>summary::before{transform:rotate(90deg)}\n\
#tsr-prompt-bar{left:calc(252px + (100vw - 252px)/2);width:min(760px,calc(100vw - 292px))}\n\
#tsr-stage{position:relative}\n\
#tsr-stage[data-tsr-no-prompt]{padding-bottom:3rem}\n\
#tsr-stage[aria-busy=\"true\"]::before{content:\"\";position:fixed;top:0;left:0;right:0;height:3px;z-index:99;background:linear-gradient(90deg,transparent,var(--tsr-primary),transparent);background-size:40% 100%;animation:tsr-busy-bar 1.1s linear infinite}\n\
@keyframes tsr-busy-bar{0%{background-position:-40% 0}100%{background-position:140% 0}}\n\
button[data-tsr-cancelling=\"true\"]{background:#b91c1c;border-color:#b91c1c;color:#fff}\n\
button[data-tsr-mini]{padding:.15rem .45rem;font-size:.75rem;line-height:1.2}\n\
[data-tsr-secret-banner]{border-left:4px solid var(--tsr-primary);background:var(--tsr-primary-soft,var(--tsr-bg-subtle))}\n\
td details[open]>form{position:fixed;right:1.5rem;top:50%;transform:translateY(-50%);width:min(460px,92vw);max-height:82vh;overflow-y:auto;z-index:65;box-shadow:0 20px 50px rgba(0,0,0,.28);padding:1.25rem;background:var(--tsr-surface);border:1px solid var(--tsr-border);border-radius:var(--tsr-radius)}\n\
#tsr-stage[data-tsr-public-stage]{max-width:860px;margin:0 auto;padding:1.5rem 1.25rem 3.5rem}\n\
#tsr-stage[data-tsr-public-stage]>header .tsr-actions{justify-content:space-between}\n\
[data-tsr-cmd-result]>summary{display:flex;align-items:center;justify-content:space-between;gap:.5rem}\n\
.tsr-actions[data-tsr-split=\"1\"]{justify-content:space-between;margin-bottom:.75rem}\n\
.tsr-actions[data-tsr-center=\"1\"]{justify-content:center;margin-top:.75rem}\n\
.tsr-actions[data-tsr-subnav=\"1\"]{margin-bottom:.75rem}\n\
details[data-tsr-filter-box=\"1\"]{margin-bottom:1rem}details[data-tsr-filter-box=\"1\"] form{margin-top:.65rem}\n\
details[data-tsr-details-form=\"1\"] form{margin-top:.75rem}\n\
p[data-tsr-flush=\"1\"]{margin:0}\n\
@media(max-width:900px){#tsr-shell{grid-template-columns:1fr}#tsr-sidebar{position:static;max-height:none;border-right:0;border-bottom:1px solid var(--tsr-border);padding:.85rem 1rem;gap:.65rem}#tsr-nav{flex-direction:row;flex-wrap:wrap;gap:.3rem}#tsr-nav hr{display:none}#tsr-nav details{flex:1 1 180px}#tsr-sidebar>:last-child{margin-top:0;padding-top:.5rem;flex-direction:row;flex-wrap:wrap;align-items:center;justify-content:space-between}#tsr-stage{padding:1rem 1rem 11.5rem 1rem}#tsr-prompt-bar{left:50%;width:calc(100vw - 1.5rem);bottom:.75rem}[data-tsr-tabs]{overflow-x:auto;flex-wrap:nowrap;-webkit-overflow-scrolling:touch}[data-tsr-tabs] button{flex:0 0 auto;white-space:nowrap}}\n\
@media(max-width:600px){.tsr-grid{grid-template-columns:1fr}#tsr-prompt-bar{padding:.5rem .6rem;border-radius:.9rem}#tsr-prompt-bar footer small,#tsr-prompt-bar footer .tsr-badge{display:none}#tsr-prompt-bar select{min-width:110px}[data-tsr-hero]{padding:1.75rem 1.25rem}}\n",
        );

        Ok(css)
    }
}

fn dark_btn_text_for_hex(hex: &str) -> &'static str {
    let clean = hex.trim().trim_start_matches('#');
    let (r, g, b) = if clean.len() == 6 {
        let r = u8::from_str_radix(&clean[0..2], 16).unwrap_or(24);
        let g = u8::from_str_radix(&clean[2..4], 16).unwrap_or(24);
        let b = u8::from_str_radix(&clean[4..6], 16).unwrap_or(27);
        (r, g, b)
    } else if clean.len() == 3 {
        let r = u8::from_str_radix(&clean[0..1], 16).unwrap_or(1) * 17;
        let g = u8::from_str_radix(&clean[1..2], 16).unwrap_or(1) * 17;
        let b = u8::from_str_radix(&clean[2..3], 16).unwrap_or(1) * 17;
        (r, g, b)
    } else {
        return "#ffffff";
    };
    let to_lin = |c: u8| {
        let s = c as f64 / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    let lum = 0.2126 * to_lin(r) + 0.7152 * to_lin(g) + 0.0722 * to_lin(b);
    if lum > 0.179 {
        "#09090b"
    } else {
        "#ffffff"
    }
}

fn sanitize_css_value(raw: &str) -> String {
    raw.chars()
        .filter(|&c| !matches!(c, '{' | '}' | ';' | '\r' | '\n' | '<' | '>'))
        .collect::<String>()
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::THEME_CSS_VARS;
    use tempfile::tempdir;

    #[test]
    fn settings_defaults_save_and_render_theme_css() {
        let dir = tempdir().unwrap();
        let storage = Arc::new(RedbProvider::open(dir.path().join("settings.tsr")).unwrap());
        let store = SettingsStore::new(storage);

        let mut settings = store.get().unwrap();
        assert_eq!(settings.org_name, "Tessera");

        settings.org_name = "Acme Ltd".into();
        settings.theme.primary = "#0f766e".into();
        settings.custom_css = Some(".tsr-card { box-shadow: none; }".into());
        store.save(&settings).unwrap();

        let reloaded = store.get().unwrap();
        assert_eq!(reloaded.org_name, "Acme Ltd");

        let css = store.render_theme_css().unwrap();
        for var in THEME_CSS_VARS {
            assert!(css.contains(var), "missing CSS token {var}");
        }
        assert!(css.contains("#0f766e"));
        assert!(css.contains(".tsr-card { box-shadow: none; }"));

        // Per-DB sidebar menu groups round-trip and clear cleanly
        assert!(store.get_sidebar_groups().unwrap().is_empty());
        store
            .set_dblet_group("dblet-1", Some("Month-End Close"))
            .unwrap();
        assert_eq!(
            store
                .get_sidebar_groups()
                .unwrap()
                .get("dblet-1")
                .map(String::as_str),
            Some("Month-End Close")
        );
        store.set_dblet_group("dblet-1", None).unwrap();
        assert!(!store.get_sidebar_groups().unwrap().contains_key("dblet-1"));

        // Per-DB CSS Theme Templates, layouts, dark mode & branding tagline
        let default_app = store.get_appearance().unwrap();
        assert_eq!(default_app.preset, "minimal-mono");
        assert_eq!(default_app.color_mode, "light");
        assert_eq!(default_app.layout_mode, "sidebar");

        store
            .save_appearance(&ThemeAppearance {
                preset: "midnight-obsidian".into(),
                color_mode: "auto".into(),
                layout_mode: "topnav".into(),
                brand_tagline: Some("Executive Finance Portal".into()),
            })
            .unwrap();
        let saved_app = store.get_appearance().unwrap();
        assert_eq!(saved_app.preset, "midnight-obsidian");
        assert_eq!(saved_app.color_mode, "auto");
        assert_eq!(saved_app.layout_mode, "topnav");
        assert_eq!(
            saved_app.brand_tagline.as_deref(),
            Some("Executive Finance Portal")
        );

        let dark_css = store.render_theme_css().unwrap();
        assert!(dark_css.contains(":root[data-theme=\"dark\"]"));
        assert!(dark_css.contains("prefers-color-scheme: dark"));
        assert!(dark_css.contains("#111827"));
    }
}
