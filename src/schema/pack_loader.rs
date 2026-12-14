use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::contracts::{
    normalize_asset_path, normalize_slug, Dblet, RlsPolicy, Role, StarterPack, TesseraError,
    TesseraResult,
};

/// Metadata & SQL body of an opt-in schema template discovered under `packs/templates/*.sql`.
#[derive(Debug, Clone)]
pub struct SchemaTemplate {
    pub id: String,
    pub title: String,
    pub category: String,
    pub description: String,
    pub tables: Vec<String>,
    pub ddl_sql: String,
}

#[derive(Debug, Deserialize)]
struct PackManifest {
    name: String,
    version: String,
}

/// Loads opt-in `.tsrpack` industry starter packs using cross-platform normalized paths (Gate 7.4).
pub struct PackLoader;

impl PackLoader {
    /// Loads a starter pack directory containing `manifest.json`, `schema.sql`, `roles.json`,
    /// `policies.json`, `dblets.json`, and optional `demo_seed.sql`.
    pub fn load_from_dir(dir: &Path) -> TesseraResult<StarterPack> {
        if !dir.is_dir() {
            return Err(TesseraError::NotFound(format!(
                "Starter pack directory '{}' does not exist",
                dir.display()
            )));
        }

        let manifest_path = dir.join(normalize_asset_path("manifest.json")?);
        let schema_path = dir.join(normalize_asset_path("schema.sql")?);
        let roles_path = dir.join(normalize_asset_path("roles.json")?);
        let policies_path = dir.join(normalize_asset_path("policies.json")?);
        let dblets_path = dir.join(normalize_asset_path("dblets.json")?);
        let seed_path = dir.join(normalize_asset_path("demo_seed.sql")?);

        let manifest_raw = std::fs::read_to_string(&manifest_path).map_err(|e| {
            TesseraError::InvalidInput(format!(
                "Failed to read starter pack manifest '{}': {}",
                manifest_path.display(),
                e
            ))
        })?;
        let manifest: PackManifest = serde_json::from_str(&manifest_raw).map_err(|e| {
            TesseraError::InvalidInput(format!("Invalid starter pack manifest JSON: {e}"))
        })?;

        let schema_sql = std::fs::read_to_string(&schema_path).map_err(|e| {
            TesseraError::InvalidInput(format!(
                "Failed to read starter pack schema '{}': {}",
                schema_path.display(),
                e
            ))
        })?;

        let roles: Vec<Role> = if roles_path.exists() {
            let raw = std::fs::read_to_string(&roles_path).map_err(|e| {
                TesseraError::InvalidInput(format!("Failed to read roles.json: {e}"))
            })?;
            serde_json::from_str(&raw).map_err(|e| {
                TesseraError::InvalidInput(format!("Invalid roles.json in starter pack: {e}"))
            })?
        } else {
            Vec::new()
        };

        let policies: Vec<RlsPolicy> = if policies_path.exists() {
            let raw = std::fs::read_to_string(&policies_path).map_err(|e| {
                TesseraError::InvalidInput(format!("Failed to read policies.json: {e}"))
            })?;
            serde_json::from_str(&raw).map_err(|e| {
                TesseraError::InvalidInput(format!("Invalid policies.json in starter pack: {e}"))
            })?
        } else {
            Vec::new()
        };

        let dblets: Vec<Dblet> = if dblets_path.exists() {
            let raw = std::fs::read_to_string(&dblets_path).map_err(|e| {
                TesseraError::InvalidInput(format!("Failed to read dblets.json: {e}"))
            })?;
            serde_json::from_str(&raw).map_err(|e| {
                TesseraError::InvalidInput(format!("Invalid dblets.json in starter pack: {e}"))
            })?
        } else {
            Vec::new()
        };

        let demo_seed_sql = if seed_path.exists() {
            Some(std::fs::read_to_string(&seed_path).map_err(|e| {
                TesseraError::InvalidInput(format!("Failed to read demo_seed.sql: {e}"))
            })?)
        } else {
            None
        };

        Ok(StarterPack {
            name: manifest.name,
            version: manifest.version,
            schema_sql,
            roles,
            policies,
            dblets,
            demo_seed_sql,
        })
    }

    /// Resolves a CLI `--pack=<name|path>` argument to a local starter pack directory.
    pub fn resolve_pack_path(pack_arg: &str) -> TesseraResult<PathBuf> {
        let direct = Path::new(pack_arg);
        if direct.is_dir() {
            return Ok(direct.to_path_buf());
        }

        let normalized = normalize_asset_path(pack_arg)?;
        let mut candidates = vec![PathBuf::from("packs").join(&normalized)];

        if let Ok(cwd) = std::env::current_dir() {
            candidates.push(cwd.join("packs").join(&normalized));
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(exe_dir) = exe.parent() {
                candidates.push(exe_dir.join("packs").join(&normalized));
            }
        }
        candidates.push(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("packs")
                .join(&normalized),
        );

        for candidate in candidates {
            if candidate.is_dir() {
                return Ok(candidate);
            }
        }

        Err(TesseraError::NotFound(format!(
            "Starter pack '{pack_arg}' not found"
        )))
    }

    /// Resolves the opt-in `packs/templates` directory if present on disk.
    fn resolve_templates_dir() -> Option<PathBuf> {
        let mut candidates = vec![PathBuf::from("packs").join("templates")];
        if let Ok(cwd) = std::env::current_dir() {
            candidates.push(cwd.join("packs").join("templates"));
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(exe_dir) = exe.parent() {
                candidates.push(exe_dir.join("packs").join("templates"));
            }
        }
        candidates.push(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("packs")
                .join("templates"),
        );
        candidates.into_iter().find(|p| p.is_dir())
    }

    /// Discovers all opt-in `.sql` ERP/HMS table templates from `packs/templates/`.
    pub fn list_schema_templates() -> Vec<SchemaTemplate> {
        let Some(dir) = Self::resolve_templates_dir() else {
            return Vec::new();
        };
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return Vec::new();
        };

        let mut templates = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("sql") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let Ok(ddl_sql) = std::fs::read_to_string(&path) else {
                continue;
            };
            templates.push(parse_schema_template(stem, ddl_sql));
        }

        templates.sort_by(|a, b| a.category.cmp(&b.category).then(a.title.cmp(&b.title)));
        templates
    }

    /// Loads a single opt-in schema template by its normalized slug ID.
    pub fn load_schema_template(template_id: &str) -> TesseraResult<SchemaTemplate> {
        let norm = normalize_slug(template_id);
        Self::list_schema_templates()
            .into_iter()
            .find(|t| t.id == norm)
            .ok_or_else(|| TesseraError::NotFound(format!("Schema template '{norm}' not found")))
    }
}

fn parse_schema_template(stem: &str, ddl_sql: String) -> SchemaTemplate {
    let id = normalize_slug(stem);
    let mut title = id.replace('-', " ");
    let mut category = "General".to_string();
    let mut description = String::new();
    let mut tables = Vec::new();

    for line in ddl_sql.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("-- @title:") {
            title = rest.trim().to_string();
        } else if let Some(rest) = trimmed.strip_prefix("-- @category:") {
            category = rest.trim().to_string();
        } else if let Some(rest) = trimmed.strip_prefix("-- @description:") {
            description = rest.trim().to_string();
        } else {
            let upper = trimmed.to_ascii_uppercase();
            if let Some(rest) = upper.strip_prefix("CREATE TABLE ") {
                let offset = trimmed.len() - rest.len();
                let raw_name = trimmed[offset..]
                    .split(|c: char| c.is_whitespace() || c == '(')
                    .next()
                    .unwrap_or("")
                    .trim_matches(['"', '`']);
                if !raw_name.is_empty() {
                    tables.push(raw_name.to_string());
                }
            }
        }
    }

    SchemaTemplate {
        id,
        title,
        category,
        description,
        tables,
        ddl_sql,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use tempfile::TempDir;

    use super::*;
    use crate::schema::SchemaRegistry;
    use crate::storage::RedbProvider;

    #[test]
    fn all_bundled_erp_and_hms_templates_parse_into_schema_registry() {
        let templates = PackLoader::list_schema_templates();
        assert!(
            templates.len() >= 8,
            "expected at least 8 ERP/HMS templates, found {}",
            templates.len()
        );

        let dir = TempDir::new().unwrap();
        let storage = Arc::new(RedbProvider::open(dir.path().join("tpl.tsr")).unwrap());
        let registry = SchemaRegistry::new(storage);

        for tpl in templates {
            assert!(!tpl.tables.is_empty(), "template {} has no tables", tpl.id);
            let updated = registry
                .apply_ddl(&tpl.ddl_sql)
                .unwrap_or_else(|e| panic!("template '{}' failed apply_ddl: {e}", tpl.id));
            for tbl_name in &tpl.tables {
                assert!(
                    updated.tables.iter().any(|t| t.name == *tbl_name),
                    "template '{}' did not register table '{}'",
                    tpl.id,
                    tbl_name
                );
            }
        }
    }
}
