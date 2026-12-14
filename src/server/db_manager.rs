//! Multi-Database Registry (`1 Database = 1 isolated .tsr file` in a workspace directory).
//!
//! Preserves Tessera's single-file `.tsr` portability & crash isolation while giving Admins
//! a traditional multi-database (`DB -> Table -> Rows`) workflow inside `/_admin/browser`.
//! Strictly enforces `PathBuf` + lowercase slug normalization (Gate 7.4) with zero path traversal.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use crate::contracts::{normalize_slug, TesseraError, TesseraResult};
use crate::io::IoEngine;
use crate::query::PlaneAEngine;
use crate::schema::PackLoader;

/// Lightweight metadata for a `.tsr` database file inside the server's data directory.
#[derive(Debug, Clone)]
pub struct DbEntryInfo {
    pub name: String,
    pub filename: String,
    pub size_bytes: u64,
    pub is_primary: bool,
}

type MountedDb = (Arc<PlaneAEngine>, Arc<IoEngine>);

/// Manages the primary `.tsr` database plus sibling `.tsr` databases in the same workspace folder.
pub struct DbRegistry {
    data_dir: PathBuf,
    primary_name: String,
    primary_engine: Arc<PlaneAEngine>,
    primary_io: Arc<IoEngine>,
    mounted: RwLock<HashMap<String, MountedDb>>,
    db_key: Option<String>,
}

impl DbRegistry {
    /// Initializes a `DbRegistry` anchored to `primary_engine`'s parent directory.
    pub fn new(primary_engine: Arc<PlaneAEngine>, primary_io: Arc<IoEngine>) -> Self {
        let primary_path = primary_engine.storage.path().to_path_buf();
        let data_dir = primary_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        Self::with_workspace_root(primary_engine, primary_io, data_dir)
    }

    /// Initializes a `DbRegistry` anchored to an explicit `workspace_root` directory
    /// (supports direct `*.tsr` files and 1-level subfolder grouping like `data/hms/hms.tsr`).
    pub fn with_workspace_root(
        primary_engine: Arc<PlaneAEngine>,
        primary_io: Arc<IoEngine>,
        workspace_root: PathBuf,
    ) -> Self {
        let primary_path = primary_engine.storage.path().to_path_buf();
        let primary_name = Self::slug_for_path(&workspace_root, &primary_path);

        let mut mounted = HashMap::new();
        mounted.insert(
            primary_name.clone(),
            (Arc::clone(&primary_engine), Arc::clone(&primary_io)),
        );

        Self {
            data_dir: workspace_root,
            primary_name,
            primary_engine,
            primary_io,
            mounted: RwLock::new(mounted),
            db_key: None,
        }
    }

    /// Attaches an optional DB access key used when mounting sibling `.tsr` files in the workspace.
    pub fn with_db_key(mut self, db_key: Option<String>) -> Self {
        self.db_key = db_key.and_then(|s| {
            let trimmed = s.trim().to_string();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            }
        });
        self
    }

    fn slug_for_path(data_dir: &std::path::Path, file_path: &std::path::Path) -> String {
        let stem = file_path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(normalize_slug)
            .unwrap_or_else(|| "default".to_string());
        if let Ok(rel) = file_path.strip_prefix(data_dir) {
            let comps: Vec<_> = rel.components().collect();
            if comps.len() == 2 {
                let sub = comps[0].as_os_str().to_string_lossy();
                let sub_slug = normalize_slug(&sub);
                if !sub_slug.is_empty() && sub_slug != stem {
                    return normalize_slug(&format!("{sub_slug}-{stem}"));
                }
            }
        }
        stem
    }

    pub fn data_dir(&self) -> &PathBuf {
        &self.data_dir
    }

    pub fn primary_name(&self) -> &str {
        &self.primary_name
    }

    /// Discovers all `.tsr` database files inside `self.data_dir` and 1-level subfolders.
    pub fn list_databases(&self) -> Vec<DbEntryInfo> {
        let mut out = Vec::new();
        let mut seen = std::collections::HashSet::new();

        for (name, path, filename, size_bytes) in self.collect_tsr_entries() {
            if !seen.insert(name.clone()) {
                continue;
            }
            let _ = path;
            out.push(DbEntryInfo {
                is_primary: name == self.primary_name,
                name,
                filename,
                size_bytes,
            });
        }

        if !seen.contains(&self.primary_name) {
            let p = self.primary_engine.storage.path();
            let size_bytes = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
            out.push(DbEntryInfo {
                name: self.primary_name.clone(),
                filename: format!("{}.tsr", self.primary_name),
                size_bytes,
                is_primary: true,
            });
        }

        out.sort_by(|a, b| b.is_primary.cmp(&a.is_primary).then(a.name.cmp(&b.name)));
        out
    }

    fn collect_tsr_entries(&self) -> Vec<(String, PathBuf, String, u64)> {
        let mut items = Vec::new();
        let Ok(entries) = std::fs::read_dir(&self.data_dir) else {
            return items;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() {
                if Self::is_tsr_file(&path) {
                    if let Some(item) = self.entry_from_path(&path, None) {
                        items.push(item);
                    }
                }
            } else if path.is_dir() {
                let dir_name = entry.file_name().to_string_lossy().to_string();
                if dir_name.starts_with('.') || dir_name.ends_with("_backups") {
                    continue;
                }
                if let Ok(sub_entries) = std::fs::read_dir(&path) {
                    for sub in sub_entries.flatten() {
                        let sp = sub.path();
                        if sp.is_file() && Self::is_tsr_file(&sp) {
                            if let Some(item) = self.entry_from_path(&sp, Some(&dir_name)) {
                                items.push(item);
                            }
                        }
                    }
                }
            }
        }
        items
    }

    fn is_tsr_file(path: &std::path::Path) -> bool {
        path.extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("tsr"))
            .unwrap_or(false)
    }

    fn entry_from_path(
        &self,
        path: &std::path::Path,
        sub_dir: Option<&str>,
    ) -> Option<(String, PathBuf, String, u64)> {
        let stem = path.file_stem()?.to_str()?;
        let stem_slug = normalize_slug(stem);
        let name = match sub_dir {
            Some(sub) => {
                let sub_slug = normalize_slug(sub);
                if !sub_slug.is_empty() && sub_slug != stem_slug {
                    normalize_slug(&format!("{sub_slug}-{stem_slug}"))
                } else {
                    stem_slug
                }
            }
            None => stem_slug,
        };
        let leaf = path.file_name()?.to_str()?.to_string();
        let filename = match sub_dir {
            Some(sub) => format!("{sub}/{leaf}"),
            None => leaf,
        };
        let size_bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        Some((name, path.to_path_buf(), filename, size_bytes))
    }

    /// Resolves `db_name` (defaulting to primary) to `(resolved_name, engine, io)`.
    /// Opens sibling `.tsr` files on demand and caches them safely inside `mounted`.
    pub fn resolve(
        &self,
        db_name: Option<&str>,
    ) -> TesseraResult<(String, Arc<PlaneAEngine>, Arc<IoEngine>)> {
        let requested = db_name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(normalize_slug);

        let target = match requested {
            None => {
                return Ok((
                    self.primary_name.clone(),
                    Arc::clone(&self.primary_engine),
                    Arc::clone(&self.primary_io),
                ));
            }
            Some(ref n) if n == &self.primary_name => {
                return Ok((
                    self.primary_name.clone(),
                    Arc::clone(&self.primary_engine),
                    Arc::clone(&self.primary_io),
                ));
            }
            Some(n) => n,
        };

        if let Ok(guard) = self.mounted.read() {
            if let Some((eng, io)) = guard.get(&target) {
                return Ok((target, Arc::clone(eng), Arc::clone(io)));
            }
        }

        let target_path = self.find_tsr_path_by_slug(&target).ok_or_else(|| {
            TesseraError::NotFound(format!(
                "Database '{target}' not found in '{}'",
                self.data_dir.display()
            ))
        })?;

        let eng = Arc::new(PlaneAEngine::open_with_key(
            &target_path,
            self.db_key.as_deref(),
            false,
            true,
        )?);
        let io = Arc::new(IoEngine::new(Arc::clone(&eng)));
        if let Ok(mut guard) = self.mounted.write() {
            guard.insert(target.clone(), (Arc::clone(&eng), Arc::clone(&io)));
        }
        Ok((target, eng, io))
    }

    /// Creates a brand-new isolated `.tsr` database file inside `self.data_dir`.
    /// Optionally loads an opt-in `.tsrpack` starter pack or a `packs/templates/*.sql` template.
    pub fn create_database(
        &self,
        raw_name: &str,
        template_or_pack: Option<&str>,
    ) -> TesseraResult<String> {
        self.create_database_with_key(raw_name, template_or_pack, None, true)
    }

    /// Creates a brand-new isolated `.tsr` database file with an optional access key / encryption.
    pub fn create_database_with_key(
        &self,
        raw_name: &str,
        template_or_pack: Option<&str>,
        db_key: Option<&str>,
        encrypt: bool,
    ) -> TesseraResult<String> {
        let trimmed = raw_name.trim().trim_end_matches(".tsr");
        if trimmed.is_empty() {
            return Err(TesseraError::InvalidInput(
                "Database name cannot be empty".into(),
            ));
        }
        if trimmed.contains('/') || trimmed.contains('\\') || trimmed.contains("..") {
            return Err(TesseraError::InvalidInput(
                "Database name must not contain path separators or '..'".into(),
            ));
        }

        let safe_name = normalize_slug(trimmed);
        if safe_name.is_empty() {
            return Err(TesseraError::InvalidInput(
                "Database name contains no valid alphanumeric characters".into(),
            ));
        }

        if self.find_tsr_path_by_slug(&safe_name).is_some() {
            return Err(TesseraError::InvalidInput(format!(
                "Database '{safe_name}.tsr' already exists"
            )));
        }

        let path = self.data_dir.join(format!("{safe_name}.tsr"));
        let eng = Arc::new(PlaneAEngine::open_with_key(&path, db_key, true, encrypt)?);

        if let Some(opt) = template_or_pack.map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(tpl_id) = opt.strip_prefix("template:") {
                let tpl = PackLoader::load_schema_template(tpl_id)?;
                eng.schema.apply_ddl(&tpl.ddl_sql)?;
            } else if let Some(pack_id) = opt.strip_prefix("pack:") {
                let resolved = PackLoader::resolve_pack_path(pack_id)?;
                let pack = PackLoader::load_from_dir(&resolved)?;
                eng.apply_starter_pack(&pack, false)?;
            } else if let Ok(tpl) = PackLoader::load_schema_template(opt) {
                eng.schema.apply_ddl(&tpl.ddl_sql)?;
            } else if let Ok(resolved) = PackLoader::resolve_pack_path(opt) {
                let pack = PackLoader::load_from_dir(&resolved)?;
                eng.apply_starter_pack(&pack, false)?;
            }
        }

        eng.flush()?;
        let io = Arc::new(IoEngine::new(Arc::clone(&eng)));
        if let Ok(mut guard) = self.mounted.write() {
            guard.insert(safe_name.clone(), (eng, io));
        }
        Ok(safe_name)
    }

    /// Flushes WALs for all mounted `.tsr` databases cleanly on graceful shutdown (Gate 2.4).
    pub fn flush_all(&self) -> TesseraResult<()> {
        self.primary_engine.flush()?;
        if let Ok(guard) = self.mounted.read() {
            for (name, (eng, _)) in guard.iter() {
                if name != &self.primary_name {
                    let _ = eng.flush();
                }
            }
        }
        Ok(())
    }

    fn find_tsr_path_by_slug(&self, slug: &str) -> Option<PathBuf> {
        let direct = self.data_dir.join(format!("{slug}.tsr"));
        if direct.is_file() {
            return Some(direct);
        }
        self.collect_tsr_entries()
            .into_iter()
            .find(|(name, _, _, _)| name == slug)
            .map(|(_, path, _, _)| path)
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn create_list_and_resolve_isolated_tsr_databases() {
        let dir = TempDir::new().unwrap();
        let primary_path = dir.path().join("main.tsr");
        let eng = Arc::new(PlaneAEngine::open(&primary_path).unwrap());
        let io = Arc::new(IoEngine::new(Arc::clone(&eng)));
        let reg = DbRegistry::new(eng, io);

        // Rejects path traversal
        assert!(reg.create_database("../escape", None).is_err());

        // Create a second isolated database with an ERP template
        let created = reg
            .create_database("Clinic Ops", Some("template:hms-patients-clinic"))
            .unwrap();
        assert_eq!(created, "clinic-ops");
        assert!(dir.path().join("clinic-ops.tsr").is_file());

        let dbs = reg.list_databases();
        assert_eq!(dbs.len(), 2);
        assert!(dbs.iter().any(|d| d.name == "main" && d.is_primary));
        assert!(dbs.iter().any(|d| d.name == "clinic-ops" && !d.is_primary));

        let (resolved_name, clinic_eng, _) = reg.resolve(Some("clinic-ops")).unwrap();
        assert_eq!(resolved_name, "clinic-ops");
        let schema = clinic_eng.schema.get_schema().unwrap();
        assert!(schema.tables.iter().any(|t| t.name == "patients"));
        assert!(reg.flush_all().is_ok());
    }

    #[test]
    fn three_tier_workspace_scoping_discovers_subfolders_or_isolates_groups() {
        let dir = tempfile::tempdir().unwrap();
        let hms_dir = dir.path().join("hms");
        let erp_dir = dir.path().join("erp");
        std::fs::create_dir_all(&hms_dir).unwrap();
        std::fs::create_dir_all(&erp_dir).unwrap();

        let hms_eng = Arc::new(PlaneAEngine::open(hms_dir.join("hms.tsr")).unwrap());
        let hms_acct = Arc::new(PlaneAEngine::open(hms_dir.join("account.tsr")).unwrap());
        let erp_eng = Arc::new(PlaneAEngine::open(erp_dir.join("erp.tsr")).unwrap());
        drop(hms_acct);
        drop(erp_eng);

        // Tier 3: Workspace root (`data/`) discovers all 3 across subfolders
        let io = Arc::new(IoEngine::new(Arc::clone(&hms_eng)));
        let ws_reg = DbRegistry::with_workspace_root(
            Arc::clone(&hms_eng),
            Arc::clone(&io),
            dir.path().to_path_buf(),
        );
        let ws_names: Vec<String> = ws_reg
            .list_databases()
            .into_iter()
            .map(|d| d.name)
            .collect();
        assert!(ws_names.contains(&"hms".to_string()));
        assert!(ws_names.contains(&"hms-account".to_string()));
        assert!(ws_names.contains(&"erp".to_string()));

        // Tier 2 / Tier 1: Launching anchored to `data/hms/hms.tsr` sees ONLY `hms` and `account`
        let hms_reg = DbRegistry::new(Arc::clone(&hms_eng), io);
        let hms_names: Vec<String> = hms_reg
            .list_databases()
            .into_iter()
            .map(|d| d.name)
            .collect();
        assert!(hms_names.contains(&"hms".to_string()));
        assert!(hms_names.contains(&"account".to_string()));
        assert!(!hms_names.contains(&"erp".to_string()));
    }
}
