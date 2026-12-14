use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, RwLock};

use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use chrono::{DateTime, Duration, Utc};
use rand::RngCore;
use subtle::ConstantTimeEq;
use uuid::Uuid;

use crate::contracts::{
    is_system_table, DatabaseSchema, MutationOp, RbacGuard, RlsPolicy, Role, SessionClaims,
    StorageProvider, TesseraError, TesseraResult, User,
};
use crate::rbac::column_security::{
    effective_column_masks_for_table, schema_without_denied_columns, ColumnMaskMode, ColumnPolicy,
    COLUMN_POLICIES_KEY,
};
use crate::rbac::rls_rewriter::parse_policy_expr;
use crate::storage::RedbProvider;

const SESSION_TTL_HOURS: i64 = 24;
const MAX_SESSIONS: usize = 10_000;

#[derive(Debug, Clone)]
struct SessionEntry {
    claims: SessionClaims,
    created_at: DateTime<Utc>,
    expires_at: DateTime<Utc>,
}

fn dummy_argon2_hash() -> &'static str {
    static DUMMY: OnceLock<String> = OnceLock::new();
    DUMMY.get_or_init(|| {
        let salt = SaltString::generate(&mut OsRng);
        Argon2::default()
            .hash_password(b"tessera-dummy-constant-time-password", &salt)
            .map(|h| h.to_string())
            .unwrap_or_default()
    })
}

/// Plane A authentication, role authorization, session store, RLS & column-security policy manager.
pub struct RbacManager {
    storage: Arc<RedbProvider>,
    setup_token: RwLock<Option<String>>,
    sessions: RwLock<HashMap<String, SessionEntry>>,
    cached_roles: RwLock<Option<HashMap<String, Role>>>,
    cached_policies: RwLock<Option<Vec<RlsPolicy>>>,
    cached_column_policies: RwLock<Option<Vec<ColumnPolicy>>>,
    policy_epoch: AtomicU64,
}

impl RbacManager {
    pub fn new(storage: Arc<RedbProvider>) -> Self {
        Self {
            storage,
            setup_token: RwLock::new(None),
            sessions: RwLock::new(HashMap::new()),
            cached_roles: RwLock::new(None),
            cached_policies: RwLock::new(None),
            cached_column_policies: RwLock::new(None),
            policy_epoch: AtomicU64::new(0),
        }
    }

    /// Monotonic epoch incremented on every role or RLS policy mutation for cache coherence.
    pub fn policy_epoch(&self) -> u64 {
        self.policy_epoch.load(Ordering::Acquire)
    }

    fn bump_policy_epoch(&self) {
        self.policy_epoch.fetch_add(1, Ordering::AcqRel);
    }

    fn ensure_roles_cache(&self) -> TesseraResult<()> {
        if let Ok(guard) = self.cached_roles.read() {
            if guard.is_some() {
                return Ok(());
            }
        }
        let loaded: HashMap<String, Role> = self
            .storage
            .scan_json::<Role>("_ai_roles", "")?
            .into_iter()
            .map(|(_, r)| (r.id.clone(), r))
            .collect();
        if let Ok(mut guard) = self.cached_roles.write() {
            *guard = Some(loaded);
        }
        Ok(())
    }

    fn ensure_policies_cache(&self) -> TesseraResult<()> {
        if let Ok(guard) = self.cached_policies.read() {
            if guard.is_some() {
                return Ok(());
            }
        }
        let mut loaded: Vec<RlsPolicy> = self
            .storage
            .scan_json::<RlsPolicy>("_ai_policies", "")?
            .into_iter()
            .map(|(_, p)| p)
            .collect();
        loaded.sort_by(|a, b| a.id.cmp(&b.id));
        if let Ok(mut guard) = self.cached_policies.write() {
            *guard = Some(loaded);
        }
        Ok(())
    }

    /// Returns `true` if at least one user exists in `_ai_users`.
    pub fn has_any_users(&self) -> TesseraResult<bool> {
        let rows = self.storage.scan_prefix("_ai_users", "")?;
        Ok(!rows.is_empty())
    }

    /// Generates and stores a one-time cryptographic 32-byte hex setup token for first-boot Admin Claim.
    pub fn generate_setup_token(&self) -> String {
        let mut buf = [0u8; 32];
        rand::rngs::OsRng.fill_bytes(&mut buf);
        let token = hex::encode(buf);
        if let Ok(mut guard) = self.setup_token.write() {
            *guard = Some(token.clone());
        }
        token
    }

    /// Returns the currently active setup token (if not yet claimed).
    pub fn current_setup_token(&self) -> Option<String> {
        self.setup_token.read().ok().and_then(|g| g.clone())
    }

    /// Claims the root Admin account on first boot using constant-time token comparison (`subtle`)
    /// and Argon2id password hashing. Consumes the token and fails if any user already exists.
    pub fn claim_admin(&self, token: &str, email: &str, password: &str) -> TesseraResult<User> {
        if self.has_any_users()? {
            return Err(TesseraError::Forbidden(
                "Root admin has already been claimed".into(),
            ));
        }

        let email_clean = email.trim().to_ascii_lowercase();
        if email_clean.is_empty() || !email_clean.contains('@') {
            return Err(TesseraError::InvalidInput(
                "A valid admin email address is required".into(),
            ));
        }
        if password.len() < 8 {
            return Err(TesseraError::InvalidInput(
                "Admin password must be at least 8 characters".into(),
            ));
        }

        let expected = self
            .setup_token
            .read()
            .map_err(|_| TesseraError::Internal("Setup token lock poisoned".into()))?
            .clone()
            .ok_or_else(|| {
                TesseraError::Unauthorized("No active first-boot setup token available".into())
            })?;

        let token_matches = expected.len() == token.len()
            && bool::from(expected.as_bytes().ct_eq(token.as_bytes()));
        if !token_matches {
            return Err(TesseraError::Unauthorized("Invalid setup token".into()));
        }

        let admin_role = Role {
            id: "admin".to_string(),
            name: "Administrator".to_string(),
            allowed_tables: vec!["*".to_string()],
            can_write: true,
            can_compile_dblets: true,
            can_use_mcp: true,
        };
        self.create_role(admin_role)?;

        let password_hash = hash_password(password)?;
        let user = User {
            id: Uuid::now_v7().to_string(),
            email: email_clean,
            password_hash,
            role_id: "admin".to_string(),
            claims: HashMap::new(),
            is_admin: true,
            active: true,
        };
        self.storage.put_json("_ai_users", &user.id, &user)?;

        // Consume setup token permanently
        if let Ok(mut guard) = self.setup_token.write() {
            *guard = None;
        }

        Ok(user)
    }

    pub fn create_role(&self, role: Role) -> TesseraResult<()> {
        if role.id.trim().is_empty() {
            return Err(TesseraError::InvalidInput("Role id cannot be empty".into()));
        }
        self.storage.put_json("_ai_roles", &role.id, &role)?;
        if let Ok(mut guard) = self.cached_roles.write() {
            *guard = None;
        }
        self.bump_policy_epoch();
        Ok(())
    }

    pub fn get_role(&self, role_id: &str) -> TesseraResult<Option<Role>> {
        self.ensure_roles_cache()?;
        if let Ok(guard) = self.cached_roles.read() {
            if let Some(ref map) = *guard {
                return Ok(map.get(role_id).cloned());
            }
        }
        self.storage.get_json::<Role>("_ai_roles", role_id)
    }

    pub fn list_roles(&self) -> TesseraResult<Vec<Role>> {
        self.ensure_roles_cache()?;
        if let Ok(guard) = self.cached_roles.read() {
            if let Some(ref map) = *guard {
                let mut roles: Vec<Role> = map.values().cloned().collect();
                roles.sort_by(|a, b| a.id.cmp(&b.id));
                return Ok(roles);
            }
        }
        let mut roles: Vec<Role> = self
            .storage
            .scan_json::<Role>("_ai_roles", "")?
            .into_iter()
            .map(|(_, r)| r)
            .collect();
        roles.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(roles)
    }

    pub fn create_user(
        &self,
        email: &str,
        password: &str,
        role_id: &str,
        claims: HashMap<String, serde_json::Value>,
        is_admin: bool,
    ) -> TesseraResult<User> {
        let email_clean = email.trim().to_ascii_lowercase();
        if email_clean.is_empty() {
            return Err(TesseraError::InvalidInput(
                "User email cannot be empty".into(),
            ));
        }
        if password.is_empty() {
            return Err(TesseraError::InvalidInput(
                "User password cannot be empty".into(),
            ));
        }

        // Enforce unique email
        let existing = self.list_users()?;
        if existing
            .iter()
            .any(|u| u.email.eq_ignore_ascii_case(&email_clean))
        {
            return Err(TesseraError::UniqueViolation {
                table: "_ai_users".into(),
                column: "email".into(),
            });
        }

        // Ensure role exists (create default admin role if needed)
        if self.get_role(role_id)?.is_none() {
            if is_admin && role_id == "admin" {
                self.create_role(Role {
                    id: "admin".to_string(),
                    name: "Administrator".to_string(),
                    allowed_tables: vec!["*".to_string()],
                    can_write: true,
                    can_compile_dblets: true,
                    can_use_mcp: true,
                })?;
            } else {
                return Err(TesseraError::ForeignKeyViolation {
                    table: "_ai_users".into(),
                    column: "role_id".into(),
                    referenced_table: "_ai_roles".into(),
                    detail: format!("Role '{role_id}' does not exist"),
                });
            }
        }

        let password_hash = hash_password(password)?;
        let user = User {
            id: Uuid::now_v7().to_string(),
            email: email_clean,
            password_hash,
            role_id: role_id.to_string(),
            claims,
            is_admin,
            active: true,
        };
        self.storage.put_json("_ai_users", &user.id, &user)?;
        Ok(user)
    }

    pub fn list_users(&self) -> TesseraResult<Vec<User>> {
        let mut users: Vec<User> = self
            .storage
            .scan_json::<User>("_ai_users", "")?
            .into_iter()
            .map(|(_, u)| u)
            .collect();
        users.sort_by(|a, b| a.email.cmp(&b.email));
        Ok(users)
    }

    /// Validates `using_expr` and `check_expr` via `parse_policy_expr` before saving to `_ai_policies`.
    pub fn upsert_policy(&self, policy: RlsPolicy) -> TesseraResult<()> {
        if policy.id.trim().is_empty() {
            return Err(TesseraError::InvalidInput(
                "Policy id cannot be empty".into(),
            ));
        }
        if policy.table_name.trim().is_empty() {
            return Err(TesseraError::InvalidInput(
                "Policy table_name cannot be empty".into(),
            ));
        }
        if is_system_table(&policy.table_name) {
            return Err(TesseraError::Forbidden(format!(
                "Cannot attach user RLS policies to reserved system table '{}'",
                policy.table_name
            )));
        }

        // Strict AST validation before persisting
        parse_policy_expr(&policy.using_expr)?;
        if let Some(ref chk) = policy.check_expr {
            parse_policy_expr(chk)?;
        }

        self.storage.put_json("_ai_policies", &policy.id, &policy)?;
        if let Ok(mut guard) = self.cached_policies.write() {
            *guard = None;
        }
        self.bump_policy_epoch();
        Ok(())
    }

    pub fn delete_policy(&self, id: &str) -> TesseraResult<bool> {
        let deleted = self.storage.delete("_ai_policies", id)?;
        if let Ok(mut guard) = self.cached_policies.write() {
            *guard = None;
        }
        self.bump_policy_epoch();
        Ok(deleted)
    }

    // ========================================================================
    // ITEM-07: Column-Level Security & Masking Policies (`_ai_settings["column_policies"]`)
    // ========================================================================

    pub fn list_column_policies(&self) -> TesseraResult<Vec<ColumnPolicy>> {
        if let Ok(guard) = self.cached_column_policies.read() {
            if let Some(ref cached) = *guard {
                return Ok(cached.clone());
            }
        }
        let mut policies = self
            .storage
            .get_json::<Vec<ColumnPolicy>>("_ai_settings", COLUMN_POLICIES_KEY)?
            .unwrap_or_default();
        policies.sort_by(|a, b| {
            a.table_name
                .cmp(&b.table_name)
                .then(a.column_name.cmp(&b.column_name))
                .then(a.role_id.cmp(&b.role_id))
        });
        if let Ok(mut guard) = self.cached_column_policies.write() {
            *guard = Some(policies.clone());
        }
        Ok(policies)
    }

    pub fn upsert_column_policy(&self, mut policy: ColumnPolicy) -> TesseraResult<()> {
        policy.table_name = policy.table_name.trim().to_string();
        policy.column_name = policy.column_name.trim().to_string();
        policy.role_id = policy.role_id.trim().to_string();
        if policy.id.trim().is_empty()
            || policy.table_name.is_empty()
            || policy.column_name.is_empty()
            || policy.role_id.is_empty()
        {
            return Err(TesseraError::InvalidInput(
                "Column policy id, table_name, column_name, and role_id are required".into(),
            ));
        }
        if is_system_table(&policy.table_name) {
            return Err(TesseraError::Forbidden(format!(
                "Cannot attach column policies to reserved system table '{}'",
                policy.table_name
            )));
        }
        let mut all = self.list_column_policies()?;
        if let Some(existing) = all.iter_mut().find(|p| {
            p.id == policy.id
                || (p.table_name.eq_ignore_ascii_case(&policy.table_name)
                    && p.column_name.eq_ignore_ascii_case(&policy.column_name)
                    && p.role_id.eq_ignore_ascii_case(&policy.role_id))
        }) {
            *existing = policy;
        } else {
            all.push(policy);
        }
        self.storage
            .put_json("_ai_settings", COLUMN_POLICIES_KEY, &all)?;
        if let Ok(mut guard) = self.cached_column_policies.write() {
            *guard = None;
        }
        self.bump_policy_epoch();
        Ok(())
    }

    pub fn delete_column_policy(&self, id: &str) -> TesseraResult<bool> {
        let mut all = self.list_column_policies()?;
        let before = all.len();
        all.retain(|p| p.id != id);
        let removed = all.len() < before;
        if removed {
            self.storage
                .put_json("_ai_settings", COLUMN_POLICIES_KEY, &all)?;
            if let Ok(mut guard) = self.cached_column_policies.write() {
                *guard = None;
            }
            self.bump_policy_epoch();
        }
        Ok(removed)
    }

    pub fn effective_column_masks(
        &self,
        table: &str,
        claims: &SessionClaims,
    ) -> TesseraResult<HashMap<String, ColumnMaskMode>> {
        if claims.is_admin || is_system_table(table) {
            return Ok(HashMap::new());
        }
        let all = self.list_column_policies()?;
        Ok(effective_column_masks_for_table(&all, table, claims))
    }

    /// Issues an opaque random session token mapped to `claims` with a 24h TTL and bounded store.
    pub fn create_session(&self, claims: SessionClaims) -> String {
        self.create_session_with_ttl(claims, Duration::hours(SESSION_TTL_HOURS))
    }

    /// Issues an opaque random session token mapped to `claims` with an explicit TTL.
    pub fn create_session_with_ttl(&self, claims: SessionClaims, ttl: Duration) -> String {
        let mut buf = [0u8; 32];
        rand::rngs::OsRng.fill_bytes(&mut buf);
        let token = hex::encode(buf);
        let now = Utc::now();
        let entry = SessionEntry {
            claims,
            created_at: now,
            expires_at: now + ttl,
        };
        if let Ok(mut map) = self.sessions.write() {
            map.retain(|_, e| e.expires_at > now);
            while map.len() >= MAX_SESSIONS {
                if let Some(oldest_key) = map
                    .iter()
                    .min_by_key(|(_, e)| e.created_at)
                    .map(|(k, _)| k.clone())
                {
                    map.remove(&oldest_key);
                } else {
                    break;
                }
            }
            map.insert(token.clone(), entry);
        }
        token
    }

    /// Returns the number of currently stored session entries.
    pub fn session_count(&self) -> usize {
        self.sessions.read().map(|m| m.len()).unwrap_or(0)
    }

    /// Looks up active, unexpired session claims for a session cookie/token.
    /// Expired sessions are rejected and removed.
    pub fn validate_session(&self, session_token: &str) -> Option<SessionClaims> {
        let now = Utc::now();
        if let Ok(guard) = self.sessions.read() {
            match guard.get(session_token) {
                Some(entry) if entry.expires_at > now => return Some(entry.claims.clone()),
                None => return None,
                Some(_) => {}
            }
        } else {
            return None;
        }
        if let Ok(mut guard) = self.sessions.write() {
            if let Some(entry) = guard.get(session_token) {
                if entry.expires_at > now {
                    return Some(entry.claims.clone());
                }
                guard.remove(session_token);
            }
        }
        None
    }

    /// Revokes an active session token.
    pub fn revoke_session(&self, session_token: &str) {
        if let Ok(mut map) = self.sessions.write() {
            map.remove(session_token);
        }
    }

    /// Resolves the effective allowed table list for `claims` strictly from their assigned Role.
    /// Returns `Ok(None)` ONLY for wildcard (`"*"`) roles (or bootstrap `admin` before roles exist).
    /// Even if `claims.is_admin == true`, assigning a user to a restricted custom role strictly
    /// enforces that role's `allowed_tables`.
    pub fn resolve_allowed_tables(
        &self,
        claims: &SessionClaims,
    ) -> TesseraResult<Option<Vec<String>>> {
        if let Some(role) = self.get_role(&claims.role_id)? {
            if role.allowed_tables.iter().any(|t| t == "*") {
                return Ok(None);
            }
            return Ok(Some(role.allowed_tables));
        }
        if claims.is_admin && claims.role_id == "admin" {
            return Ok(None);
        }
        Err(TesseraError::Forbidden(format!(
            "Role '{}' does not exist",
            claims.role_id
        )))
    }

    /// Verifies that `claims` is authorized to read from `table`.
    pub fn authorize_table_read(&self, claims: &SessionClaims, table: &str) -> TesseraResult<()> {
        if is_system_table(table) {
            if claims.is_admin {
                return Ok(());
            }
            return Err(TesseraError::RlsDenied {
                table: table.to_string(),
                role_id: claims.role_id.clone(),
                reason: format!("Access to system table '{table}' is restricted"),
            });
        }
        match self.resolve_allowed_tables(claims)? {
            None => Ok(()),
            Some(list) => {
                if list.iter().any(|t| t.eq_ignore_ascii_case(table)) {
                    Ok(())
                } else {
                    Err(TesseraError::Forbidden(format!(
                        "Role '{}' is not authorized to access table '{table}'",
                        claims.role_id
                    )))
                }
            }
        }
    }
}

impl RbacGuard for RbacManager {
    fn authenticate(&self, email: &str, password: &str) -> TesseraResult<SessionClaims> {
        let target_email = email.trim().to_ascii_lowercase();
        let users = self.list_users()?;
        let Some(user) = users
            .into_iter()
            .find(|u| u.email.eq_ignore_ascii_case(&target_email))
        else {
            // Equalize timing for unknown emails by running Argon2id against a dummy hash.
            if let Ok(parsed) = PasswordHash::new(dummy_argon2_hash()) {
                let _ = Argon2::default().verify_password(password.as_bytes(), &parsed);
            }
            return Err(TesseraError::Unauthorized(
                "Invalid email or password".into(),
            ));
        };

        let parsed_hash = PasswordHash::new(&user.password_hash)
            .map_err(|_| TesseraError::Unauthorized("Invalid email or password".into()))?;
        Argon2::default()
            .verify_password(password.as_bytes(), &parsed_hash)
            .map_err(|_| TesseraError::Unauthorized("Invalid email or password".into()))?;

        if !user.active {
            return Err(TesseraError::Unauthorized("Account is inactive".into()));
        }

        Ok(SessionClaims {
            user_id: user.id,
            email: user.email,
            role_id: user.role_id,
            is_admin: user.is_admin,
            custom: user.claims,
        })
    }

    /// Returns ONLY `CREATE TABLE` DDL statements for tables permitted to `claims`'s role.
    /// NEVER emits `_ai_*` system tables and NEVER emits live row data (Gate 3.3).
    fn slice_schema_for_role(
        &self,
        schema: &DatabaseSchema,
        claims: &SessionClaims,
    ) -> TesseraResult<String> {
        let allowed_tables = self.resolve_allowed_tables(claims)?;

        let mut ddls = Vec::new();
        for tbl in &schema.tables {
            if is_system_table(&tbl.name) {
                continue;
            }
            let permitted = match &allowed_tables {
                None => true,
                Some(list) => list
                    .iter()
                    .any(|allowed| allowed == "*" || allowed.eq_ignore_ascii_case(&tbl.name)),
            };
            if permitted {
                let masks = self.effective_column_masks(&tbl.name, claims)?;
                let effective_tbl = schema_without_denied_columns(tbl, &masks);
                ddls.push(format!("{};", effective_tbl.ddl.trim_end_matches(';')));
            }
        }
        Ok(ddls.join("\n\n"))
    }

    fn authorize_mutation(
        &self,
        claims: &SessionClaims,
        table: &str,
        _op: MutationOp,
    ) -> TesseraResult<()> {
        if is_system_table(table) {
            return Err(TesseraError::RlsDenied {
                table: table.to_string(),
                role_id: claims.role_id.clone(),
                reason: "Mutations on system tables are restricted".into(),
            });
        }
        let allowed_tables = self.resolve_allowed_tables(claims)?;
        if !claims.is_admin {
            let role = self.get_role(&claims.role_id)?.ok_or_else(|| {
                TesseraError::Forbidden(format!("Role '{}' does not exist", claims.role_id))
            })?;
            if !role.can_write {
                return Err(TesseraError::Forbidden(format!(
                    "Role '{}' does not have write permissions",
                    claims.role_id
                )));
            }
        }
        if let Some(list) = allowed_tables {
            if !list.iter().any(|t| t.eq_ignore_ascii_case(table)) {
                return Err(TesseraError::Forbidden(format!(
                    "Role '{}' is not authorized to mutate table '{table}'",
                    claims.role_id
                )));
            }
        }
        Ok(())
    }

    fn get_rls_policies(&self, table: Option<&str>) -> TesseraResult<Vec<RlsPolicy>> {
        self.ensure_policies_cache()?;
        if let Ok(guard) = self.cached_policies.read() {
            if let Some(ref all) = *guard {
                return Ok(match table {
                    Some(t) => all
                        .iter()
                        .filter(|p| p.table_name.eq_ignore_ascii_case(t))
                        .cloned()
                        .collect(),
                    None => all.clone(),
                });
            }
        }
        let mut policies: Vec<RlsPolicy> = self
            .storage
            .scan_json::<RlsPolicy>("_ai_policies", "")?
            .into_iter()
            .map(|(_, p)| p)
            .filter(|p| match table {
                Some(t) => p.table_name.eq_ignore_ascii_case(t),
                None => true,
            })
            .collect();
        policies.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(policies)
    }
}

fn hash_password(password: &str) -> TesseraResult<String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| TesseraError::Internal(format!("Password hashing failed: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::{ColumnDef, DataType, TableSchema};
    use tempfile::tempdir;

    #[test]
    fn first_boot_claim_auth_sessions_and_schema_slicing() {
        let dir = tempdir().unwrap();
        let storage = Arc::new(RedbProvider::open(dir.path().join("auth.tsr")).unwrap());
        let rbac = RbacManager::new(storage);

        assert!(!rbac.has_any_users().unwrap());
        let token = rbac.generate_setup_token();

        // Wrong token fails
        assert!(rbac
            .claim_admin("wrong-token", "admin@acme.test", "StrongPass123!")
            .is_err());

        // Valid token claims admin and consumes token
        let admin = rbac
            .claim_admin(&token, "admin@acme.test", "StrongPass123!")
            .unwrap();
        assert!(admin.is_admin);
        assert!(rbac.has_any_users().unwrap());
        assert!(rbac
            .claim_admin(&token, "admin2@acme.test", "StrongPass123!")
            .is_err());

        // Authenticate works
        let claims = rbac
            .authenticate("admin@acme.test", "StrongPass123!")
            .unwrap();
        assert!(claims.is_admin);
        assert!(rbac.authenticate("admin@acme.test", "wrong").is_err());

        let sess = rbac.create_session(claims.clone());
        assert_eq!(
            rbac.validate_session(&sess).unwrap().user_id,
            claims.user_id
        );
        rbac.revoke_session(&sess);
        assert!(rbac.validate_session(&sess).is_none());

        // Role + schema slicing
        rbac.create_role(Role {
            id: "viewer".into(),
            name: "Viewer".into(),
            allowed_tables: vec!["invoices".into()],
            can_write: false,
            can_compile_dblets: true,
            can_use_mcp: false,
        })
        .unwrap();

        let viewer_claims = SessionClaims {
            user_id: "u2".into(),
            email: "v@acme.test".into(),
            role_id: "viewer".into(),
            is_admin: false,
            custom: HashMap::new(),
        };

        let db_schema = DatabaseSchema {
            schema_version: 1,
            locked: true,
            tables: vec![
                TableSchema {
                    name: "invoices".into(),
                    columns: vec![ColumnDef {
                        name: "id".into(),
                        data_type: DataType::Text,
                        nullable: false,
                        primary_key: true,
                        unique: true,
                        default_expr: None,
                    }],
                    foreign_keys: vec![],
                    check_constraints: vec![],
                    ddl: "CREATE TABLE invoices (id TEXT PRIMARY KEY)".into(),
                },
                TableSchema {
                    name: "payroll".into(),
                    columns: vec![],
                    foreign_keys: vec![],
                    check_constraints: vec![],
                    ddl: "CREATE TABLE payroll (id TEXT PRIMARY KEY)".into(),
                },
            ],
        };

        let sliced = rbac
            .slice_schema_for_role(&db_schema, &viewer_claims)
            .unwrap();
        assert!(sliced.contains("CREATE TABLE invoices"));
        assert!(!sliced.contains("payroll"));
        assert!(!sliced.contains("_ai_"));

        assert!(rbac
            .authorize_mutation(&viewer_claims, "invoices", MutationOp::Insert)
            .is_err());
    }
}
