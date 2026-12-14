//! Wave 4: Authenticated External REST/JSON API (`/api/v1/*`), SHA-256 Per-DB API Keys
//! (`_ai_api_keys`), and Inbound HMAC-SHA256 Webhooks (`/api/v1/webhooks/{trigger_id}`).
//!
//! Security invariants:
//! - API keys are stored strictly as SHA-256 hashes (`tsr_live_...`), compared in constant time.
//! - Every key is bound to a Plane A Role, optional static RLS claims, scopes (`data:read`,
//!   `data:write`, `dblets:read`, `ai:ask`), per-key CIDR IP allowlist, and RPM rate limit.
//! - Every `/api/v1/data/*` and `/api/v1/dblets/*` request runs 100% through Plane A RBAC + RLS.
//! - Inbound webhooks verify RFC 2104 HMAC-SHA256 over `"{timestamp}.{body}"` in constant time
//!   with a strict ±300 second replay protection window.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use axum_extra::extract::CookieJar;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use chrono::Utc;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as JsonValue};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::ai::DbletCompiler;
use crate::contracts::{
    generate_trace_id, normalize_slug, AuditActionType, AuditEvent, DatabaseSchema, Dblet,
    MutationOp, MutationRequest, QueryResult, RbacGuard, ReadOnlyQueryExecutor, RowMap,
    SessionClaims, StorageProvider, TesseraError, TesseraResult,
};
use crate::query::{
    parse_prefer_header, parse_rest_query, BatchOp, ConflictResolution, PlaneAEngine,
    PreferResolution, MAX_BATCH_OPS,
};
use crate::schema::{pk_value_to_string, SchemaRegistry};
use crate::server::admin::{render_admin_page, render_admin_page_tab};
use crate::server::coerce::error_status_code;
use crate::server::handlers::require_admin;
use crate::server::network::IpAllowlist;
use crate::server::public_portal::check_rate_limit;
use crate::server::AppState;
use crate::settings::{ApiKeyRecord, WebhookTriggerConfig};

/// Hard blast-radius payload cap (4 MB) for REST bulk inserts & atomic `/api/v1/batch`.
const MAX_REST_PAYLOAD_BYTES: usize = 4 * 1024 * 1024;

// ============================================================================
// Pure-Rust RFC 2104 HMAC-SHA256 & Constant-Time SHA-256 Key Hashing
// ============================================================================

/// Computes hex-encoded SHA-256 digest of `input`.
pub fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    hex::encode(hasher.finalize())
}

/// Pure-Rust RFC 2104 HMAC-SHA256 over `key` and `msg` (zero external HMAC crate required).
pub fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut k_block = [0u8; BLOCK];
    if key.len() > BLOCK {
        let digest = Sha256::digest(key);
        k_block[..32].copy_from_slice(&digest);
    } else {
        k_block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36u8; BLOCK];
    let mut opad = [0x5cu8; BLOCK];
    for i in 0..BLOCK {
        ipad[i] ^= k_block[i];
        opad[i] ^= k_block[i];
    }

    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(msg);
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    let out = outer.finalize();

    let mut res = [0u8; 32];
    res.copy_from_slice(&out);
    res
}

fn ct_eq_hex(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    bool::from(a.as_bytes().ct_eq(b.as_bytes()))
}

#[derive(Debug, Clone, Copy)]
pub struct PeerIp(pub Option<IpAddr>);

impl<S> axum::extract::FromRequestParts<S> for PeerIp
where
    S: Send + Sync,
{
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        _state: &S,
    ) -> Result<Self, Self::Rejection> {
        let ip = parts
            .extensions
            .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
            .map(|ci| ci.0.ip());
        Ok(PeerIp(ip))
    }
}

pub(crate) fn is_trusted_proxy_peer(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                || (v6.segments()[0] & 0xffc0) == 0xfe80
        }
    }
}

/// Resolves the true client IP from `ConnectInfo<SocketAddr>`, only consulting `X-Forwarded-For`
/// or `X-Real-IP` when `trust_proxy_headers == true` AND the TCP peer is loopback/private.
/// Returns `None` when `ConnectInfo<SocketAddr>` is absent (never falls back to `127.0.0.1`).
pub(crate) fn resolve_client_ip(
    peer_ip: Option<IpAddr>,
    headers: &HeaderMap,
    trust_proxy_headers: bool,
) -> Option<IpAddr> {
    if trust_proxy_headers && peer_ip.is_some_and(is_trusted_proxy_peer) {
        if let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
            let hops: Vec<IpAddr> = xff
                .split(',')
                .filter_map(|s| s.trim().parse::<IpAddr>().ok())
                .collect();
            if let Some(ip) = hops
                .iter()
                .rev()
                .find(|ip| !is_trusted_proxy_peer(**ip))
                .copied()
            {
                return Some(ip);
            }
            if let Some(ip) = hops.last().copied() {
                return Some(ip);
            }
        }
        if let Some(ip) = headers
            .get("x-real-ip")
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .and_then(|s| s.parse::<IpAddr>().ok())
        {
            return Some(ip);
        }
    }
    peer_ip
}

/// Authenticates a bearer API key against a `.tsr` database's `_ai_api_keys` (used by both
/// REST `/api/v1/*` and `pgwire` `--db-port`), enforcing active status and per-key CIDR pinning.
pub fn authenticate_bearer_for_db(
    engine: &PlaneAEngine,
    raw_token: &str,
    client_ip: IpAddr,
) -> Option<SessionClaims> {
    let token = raw_token.trim();
    if token.is_empty() {
        return None;
    }
    let hash = sha256_hex(token);
    let keys = engine.settings.list_api_keys().ok()?;
    let rec = keys
        .into_iter()
        .find(|k| k.active && ct_eq_hex(&k.key_hash, &hash))?;

    if !rec.allowed_ips.is_empty() {
        let allow = IpAllowlist::parse_list(&rec.allowed_ips).ok()?;
        if !allow.is_allowed(client_ip) {
            return None;
        }
    }

    Some(SessionClaims {
        user_id: format!("apikey:{}", rec.id),
        email: format!("{}@apikey.tessera", rec.name),
        role_id: rec.role_id.clone(),
        is_admin: rec.role_id == "admin",
        custom: rec.claims,
    })
}

pub(crate) fn engine_db_id(engine: &PlaneAEngine) -> String {
    engine.storage.path().to_string_lossy().into_owned()
}

pub(crate) fn parse_db_query_param(raw_q: Option<&str>) -> Option<String> {
    let q = raw_q?;
    for pair in q.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == "db" && !v.trim().is_empty() {
                return Some(v.trim().to_string());
            }
        }
    }
    None
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct SpaJwtClaims {
    pub sub: String,
    pub email: String,
    pub role_id: String,
    pub is_admin: bool,
    pub db: String,
    pub iat: i64,
    pub exp: i64,
}

const SPA_JWT_TTL_SECS: i64 = 3600;

fn mint_spa_jwt(
    secret: &[u8; 32],
    claims: &SessionClaims,
    db_id: &str,
    ttl_secs: i64,
) -> TesseraResult<String> {
    let now = Utc::now().timestamp();
    let payload = SpaJwtClaims {
        sub: claims.user_id.clone(),
        email: claims.email.clone(),
        role_id: claims.role_id.clone(),
        is_admin: claims.is_admin,
        db: db_id.to_string(),
        iat: now,
        exp: now + ttl_secs,
    };
    let json_bytes = serde_json::to_vec(&payload)
        .map_err(|e| TesseraError::Internal(format!("JWT encode failed: {e}")))?;
    let payload_b64 = URL_SAFE_NO_PAD.encode(json_bytes);
    let sig = hmac_sha256(secret, payload_b64.as_bytes());
    let sig_b64 = URL_SAFE_NO_PAD.encode(sig);
    Ok(format!("tsr_jwt_{payload_b64}.{sig_b64}"))
}

fn verify_spa_jwt(secret: &[u8; 32], token: &str, expected_db: &str) -> Option<SpaJwtClaims> {
    let rest = token.strip_prefix("tsr_jwt_")?;
    let (payload_b64, sig_b64) = rest.split_once('.')?;
    let expected_sig = hmac_sha256(secret, payload_b64.as_bytes());
    let provided_sig = URL_SAFE_NO_PAD.decode(sig_b64).ok()?;
    if provided_sig.len() != 32 || !bool::from(provided_sig.as_slice().ct_eq(&expected_sig)) {
        return None;
    }
    let payload_bytes = URL_SAFE_NO_PAD.decode(payload_b64).ok()?;
    let claims: SpaJwtClaims = serde_json::from_slice(&payload_bytes).ok()?;
    let now = Utc::now().timestamp();
    if claims.exp <= now || claims.db != expected_db {
        return None;
    }
    Some(claims)
}

pub(crate) fn extract_api_auth_for_engine(
    engine: &PlaneAEngine,
    jwt_secret: &[u8; 32],
    headers: &HeaderMap,
    peer_ip: Option<IpAddr>,
    trust_proxy_headers: bool,
    accepted_scopes: &[&str],
) -> Result<(ApiKeyRecord, SessionClaims), Response> {
    let auth_header = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let raw_token = auth_header
        .strip_prefix("Bearer ")
        .or_else(|| auth_header.strip_prefix("bearer "))
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let Some(token) = raw_token else {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Missing Authorization: Bearer <api_key> header" })),
        )
            .into_response());
    };

    let client_ip = resolve_client_ip(peer_ip, headers, trust_proxy_headers);

    // Layer 1: Per-DB global CIDR allowlist (if configured in `_ai_network_rules`) — fail-closed if IP unknown
    let net_rules = engine.settings.get_network_rules().unwrap_or_default();
    if !net_rules.allowed_cidrs.is_empty() {
        let allowed = client_ip
            .and_then(|ip| {
                IpAllowlist::parse_list(&net_rules.allowed_cidrs)
                    .ok()
                    .map(|a| a.is_allowed(ip))
            })
            .unwrap_or(false);
        if !allowed {
            return Err((
                StatusCode::FORBIDDEN,
                Json(json!({ "error": "Client IP is not permitted by database CIDR allowlist" })),
            )
                .into_response());
        }
    }

    // Path A: Short-lived SPA End-User Bearer JWT (`tsr_jwt_...`)
    if token.starts_with("tsr_jwt_") {
        let db_id = engine_db_id(engine);
        let Some(jwt_claims) = verify_spa_jwt(jwt_secret, token, &db_id) else {
            return Err((
                StatusCode::UNAUTHORIZED,
                Json(json!({ "error": "Invalid or expired Bearer JWT" })),
            )
                .into_response());
        };
        let user = engine
            .rbac
            .list_users()
            .unwrap_or_default()
            .into_iter()
            .find(|u| u.id == jwt_claims.sub && u.active);
        let Some(user) = user else {
            return Err((
                StatusCode::UNAUTHORIZED,
                Json(json!({ "error": "User account is inactive or no longer exists" })),
            )
                .into_response());
        };
        let jwt_scopes = vec![
            "data:read".to_string(),
            "data:write".to_string(),
            "realtime:read".to_string(),
            "storage:read".to_string(),
            "storage:write".to_string(),
            "dblets:read".to_string(),
            "ai:ask".to_string(),
        ];
        let has_scope = jwt_scopes.iter().any(|s| {
            accepted_scopes
                .iter()
                .any(|req_s| s.eq_ignore_ascii_case(req_s))
        });
        if !has_scope {
            return Err((
                StatusCode::FORBIDDEN,
                Json(json!({
                    "error": format!(
                        "Bearer JWT lacks required scope (expected one of: {})",
                        accepted_scopes.join(", ")
                    )
                })),
            )
                .into_response());
        }
        let rec = ApiKeyRecord {
            id: format!("jwt:{}", user.id),
            name: user.email.clone(),
            key_prefix: "tsr_jwt_".to_string(),
            key_hash: String::new(),
            role_id: user.role_id.clone(),
            claims: user.claims.clone(),
            scopes: jwt_scopes,
            allowed_ips: Vec::new(),
            rate_limit_rpm: 600,
            active: true,
            created_at: Utc::now().to_rfc3339(),
        };
        let claims = SessionClaims {
            user_id: user.id,
            email: user.email,
            role_id: user.role_id,
            is_admin: user.is_admin,
            custom: user.claims,
        };
        return Ok((rec, claims));
    }

    let hash = sha256_hex(token);
    let keys = engine.settings.list_api_keys().unwrap_or_default();
    let Some(rec) = keys
        .into_iter()
        .find(|k| k.active && ct_eq_hex(&k.key_hash, &hash))
    else {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Invalid or revoked API key" })),
        )
            .into_response());
    };

    // Layer 2: Per-key IP pinning — fail-closed if IP unknown
    if !rec.allowed_ips.is_empty() {
        let allowed = client_ip
            .map(|ip| {
                let allow = IpAllowlist::parse_list(&rec.allowed_ips).unwrap_or_default();
                allow.is_allowed(ip)
            })
            .unwrap_or(false);
        if !allowed {
            return Err((
                StatusCode::FORBIDDEN,
                Json(json!({ "error": "Client IP is not permitted for this API key" })),
            )
                .into_response());
        }
    }

    // Per-key sliding-window RPM rate limit
    if !check_rate_limit(
        &format!("api:{}", rec.id),
        rec.rate_limit_rpm.max(1) as usize,
    ) {
        return Err((
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({ "error": "API key rate limit exceeded" })),
        )
            .into_response());
    }

    // Scope enforcement
    let has_scope = rec.scopes.iter().any(|s| {
        s == "*"
            || accepted_scopes
                .iter()
                .any(|req_s| s.eq_ignore_ascii_case(req_s))
    });
    if !has_scope {
        return Err((
            StatusCode::FORBIDDEN,
            Json(json!({
                "error": format!(
                    "API key lacks required scope (expected one of: {})",
                    accepted_scopes.join(", ")
                )
            })),
        )
            .into_response());
    }

    let claims = SessionClaims {
        user_id: format!("apikey:{}", rec.id),
        email: format!("{}@apikey.tessera", rec.name),
        role_id: rec.role_id.clone(),
        is_admin: rec.role_id == "admin",
        custom: rec.claims.clone(),
    };
    Ok((rec, claims))
}

fn extract_api_auth(
    state: &AppState,
    headers: &HeaderMap,
    peer_ip: Option<IpAddr>,
    required_scope: &str,
) -> Result<(ApiKeyRecord, SessionClaims), Response> {
    extract_api_auth_for_engine(
        &state.engine,
        &state.jwt_secret,
        headers,
        peer_ip,
        state.config.trust_proxy_headers,
        &[required_scope],
    )
}

#[derive(Debug, Deserialize)]
pub struct ApiLoginPayload {
    pub email: String,
    pub password: String,
}

/// `POST /api/v1/auth/login` — End-user SPA login minting a 1h HMAC-SHA256 Bearer JWT (`tsr_jwt_...`).
pub async fn api_auth_login(
    State(state): State<Arc<AppState>>,
    peer: PeerIp,
    headers: HeaderMap,
    RawQuery(raw_q): RawQuery,
    body: Bytes,
) -> Response {
    let ip_key = resolve_client_ip(peer.0, &headers, state.config.trust_proxy_headers)
        .map(|ip| ip.to_string())
        .unwrap_or_else(|| "unknown".to_string());
    if !state
        .auth_rate_limiter
        .check(&format!("login:ip:{ip_key}"), 10)
    {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(
                json!({ "error": "Too many login attempts. Please wait a minute and try again." }),
            ),
        )
            .into_response();
    }

    let payload: ApiLoginPayload = match serde_json::from_slice(&body) {
        Ok(p) => p,
        Err(_) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "Invalid JSON body; expected {\"email\": ..., \"password\": ...}" })),
            )
                .into_response();
        }
    };

    let email_norm = payload.email.trim().to_ascii_lowercase();
    if email_norm.is_empty() || payload.password.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Email and password are required" })),
        )
            .into_response();
    }

    if !state
        .auth_rate_limiter
        .check(&format!("login:email:{email_norm}"), 10)
    {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({ "error": "Too many login attempts for this account. Please wait a minute and try again." })),
        )
            .into_response();
    }

    let engine = match parse_db_query_param(raw_q.as_deref()) {
        Some(db_name) => match state.db_registry.resolve(Some(&db_name)) {
            Ok((_name, eng, _io)) => eng,
            Err(err) => {
                return (
                    StatusCode::NOT_FOUND,
                    Json(json!({ "error": format!("Database '{db_name}' not found: {err}") })),
                )
                    .into_response();
            }
        },
        None => Arc::clone(&state.engine),
    };

    let net_rules = engine.settings.get_network_rules().unwrap_or_default();
    if !net_rules.allowed_cidrs.is_empty() {
        let client_ip = resolve_client_ip(peer.0, &headers, state.config.trust_proxy_headers);
        let allowed = client_ip
            .and_then(|ip| {
                IpAllowlist::parse_list(&net_rules.allowed_cidrs)
                    .ok()
                    .map(|a| a.is_allowed(ip))
            })
            .unwrap_or(false);
        if !allowed {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({ "error": "Client IP is not permitted by database CIDR allowlist" })),
            )
                .into_response();
        }
    }

    let claims = match engine.rbac.authenticate(&payload.email, &payload.password) {
        Ok(c) => c,
        Err(_) => {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({ "error": "Invalid email or password" })),
            )
                .into_response();
        }
    };

    let db_id = engine_db_id(&engine);
    let token = match mint_spa_jwt(&state.jwt_secret, &claims, &db_id, SPA_JWT_TTL_SECS) {
        Ok(t) => t,
        Err(err) => {
            return (
                error_status_code(&err),
                Json(json!({ "error": err.to_string() })),
            )
                .into_response()
        }
    };

    (
        StatusCode::OK,
        Json(json!({
            "access_token": token,
            "token_type": "Bearer",
            "expires_in": SPA_JWT_TTL_SECS,
            "user": {
                "id": claims.user_id,
                "email": claims.email,
                "role_id": claims.role_id,
                "is_admin": claims.is_admin
            }
        })),
    )
        .into_response()
}

/// `GET /api/v1/auth/me` — Returns the authenticated user/API-key identity and allowed tables.
pub async fn api_auth_me(
    State(state): State<Arc<AppState>>,
    peer: PeerIp,
    headers: HeaderMap,
    RawQuery(raw_q): RawQuery,
) -> Response {
    let engine = match parse_db_query_param(raw_q.as_deref()) {
        Some(db_name) => match state.db_registry.resolve(Some(&db_name)) {
            Ok((_name, eng, _io)) => eng,
            Err(err) => {
                return (
                    StatusCode::NOT_FOUND,
                    Json(json!({ "error": format!("Database '{db_name}' not found: {err}") })),
                )
                    .into_response();
            }
        },
        None => Arc::clone(&state.engine),
    };

    let (rec, claims) = match extract_api_auth_for_engine(
        &engine,
        &state.jwt_secret,
        &headers,
        peer.0,
        state.config.trust_proxy_headers,
        &[
            "data:read",
            "data:write",
            "dblets:read",
            "realtime:read",
            "storage:read",
            "storage:write",
            "ai:ask",
        ],
    ) {
        Ok(v) => v,
        Err(resp) => return resp,
    };

    let allowed_tables = match engine.rbac.resolve_allowed_tables(&claims) {
        Ok(None) => vec!["*".to_string()],
        Ok(Some(list)) => list,
        Err(err) => {
            return (
                error_status_code(&err),
                Json(json!({ "error": err.to_string() })),
            )
                .into_response();
        }
    };

    let auth_type = if rec.id.starts_with("jwt:") {
        "jwt"
    } else {
        "api_key"
    };

    (
        StatusCode::OK,
        Json(json!({
            "user": {
                "id": claims.user_id,
                "email": claims.email,
                "role_id": claims.role_id,
                "is_admin": claims.is_admin
            },
            "auth_type": auth_type,
            "scopes": rec.scopes,
            "allowed_tables": allowed_tables
        })),
    )
        .into_response()
}

fn is_safe_ident(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

// ============================================================================
// External REST API Endpoints (`/api/v1/*`)
// ============================================================================

/// `GET /api/v1/data/{table}` — PostgREST-grade RLS-enforced table query supporting 12+ typed
/// filter operators, column projection (`?select=`), multi-column sort (`?order=` & legacy
/// `?sort=&dir=`), exact post-RLS counts (`Prefer: count=exact` / `?count=exact`), and keyset
/// cursor pagination (`?after_pk=&limit=`).
pub async fn api_data_list(
    State(state): State<Arc<AppState>>,
    Path(table): Path<String>,
    RawQuery(raw_query): RawQuery,
    peer: PeerIp,
    headers: HeaderMap,
) -> Response {
    let (_, claims) = match extract_api_auth(&state, &headers, peer.0, "data:read") {
        Ok(a) => a,
        Err(resp) => return resp,
    };
    if !is_safe_ident(&table) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Invalid table identifier" })),
        )
            .into_response();
    }

    // Enforce RBAC table access BEFORE schema inspection (prevents table-existence oracle)
    if let Err(err) = state.engine.rbac.authorize_table_read(&claims, &table) {
        return (
            error_status_code(&err),
            Json(json!({ "error_code": err.error_code(), "error": err.to_string() })),
        )
            .into_response();
    }

    let table_schema = match state.engine.schema.get_table(&table) {
        Ok(ts) => ts,
        Err(err) => {
            return (
                error_status_code(&err),
                Json(json!({ "error_code": err.error_code(), "error": err.to_string() })),
            )
                .into_response();
        }
    };

    let prefer_raw = headers.get("prefer").and_then(|v| v.to_str().ok());
    let mut plan = match parse_rest_query(
        &table_schema,
        raw_query.as_deref().unwrap_or(""),
        prefer_raw,
    ) {
        Ok(p) => p,
        Err(err) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error_code": err.error_code(), "error": err.to_string() })),
            )
                .into_response();
        }
    };

    let pk_col = SchemaRegistry::primary_key_column(&table_schema)
        .map(|c| c.name.clone())
        .unwrap_or_else(|| "id".to_string());

    // If keyset cursor pagination is requested and `?select=` omitted the PK column, inject it
    // temporarily so we can compute `next_cursor` deterministically, then strip it from output.
    let mut injected_pk = false;
    let orig_select = plan.select_columns.clone();
    if plan.after_pk_sql.is_some() {
        if let Some(ref mut cols) = plan.select_columns {
            if !cols.iter().any(|c| c.eq_ignore_ascii_case(&pk_col)) {
                cols.push(pk_col.clone());
                injected_pk = true;
            }
        }
    }

    let select_sql = plan.build_select_sql(&table_schema, true);
    let mut res = match state
        .engine
        .query
        .execute_readonly(&select_sql, &claims)
        .await
    {
        Ok(r) => r,
        Err(err) => {
            return (
                error_status_code(&err),
                Json(json!({
                    "error_code": err.error_code(),
                    "error": err.to_string(),
                })),
            )
                .into_response();
        }
    };

    let has_more = res.rows.len() > plan.limit;
    if has_more {
        res.rows.truncate(plan.limit);
        res.total_rows = res.rows.len();
    }

    let next_cursor: Option<String> = if has_more {
        res.rows
            .last()
            .and_then(|r| r.get(&pk_col))
            .map(pk_value_to_string)
    } else {
        None
    };

    if injected_pk {
        if let Some(orig_cols) = orig_select {
            res.columns = orig_cols;
        }
        for row in &mut res.rows {
            row.remove(&pk_col);
        }
    }

    let exact_total: Option<usize> = if plan.count_exact {
        let count_sql = plan.build_count_sql(&table_schema);
        match state
            .engine
            .query
            .execute_readonly(&count_sql, &claims)
            .await
        {
            Ok(cnt_res) => {
                let n = cnt_res
                    .rows
                    .first()
                    .and_then(|r| r.get("cnt").or_else(|| r.values().next()))
                    .and_then(|v| v.as_u64().or_else(|| v.as_i64().map(|i| i.max(0) as u64)))
                    .unwrap_or(0) as usize;
                Some(n)
            }
            Err(err) => {
                return (
                    error_status_code(&err),
                    Json(json!({
                        "error_code": err.error_code(),
                        "error": err.to_string(),
                    })),
                )
                    .into_response();
            }
        }
    } else {
        None
    };

    let mut payload = json!({
        "table": table_schema.name,
        "total_rows": res.total_rows,
        "columns": res.columns,
        "rows": res.rows,
        "next_cursor": next_cursor,
    });
    if let Some(exact) = exact_total {
        payload["exact_count"] = json!(exact);
    }

    let mut response = (StatusCode::OK, Json(payload)).into_response();
    if let Some(exact) = exact_total {
        if let Ok(hv) = HeaderValue::from_str(&exact.to_string()) {
            response
                .headers_mut()
                .insert(HeaderName::from_static("x-total-count"), hv);
        }
        let range_val = if res.rows.is_empty() {
            format!("*/{exact}")
        } else {
            let start = plan.offset;
            let end = start + res.rows.len().saturating_sub(1);
            format!("{start}-{end}/{exact}")
        };
        if let Ok(hv) = HeaderValue::from_str(&range_val) {
            response.headers_mut().insert(header::CONTENT_RANGE, hv);
        }
    }
    response
}

/// `POST /api/v1/data/{table}` — Atomic ACID single-row `INSERT`, bulk JSON array insert (up to
/// 1,000 rows), or `ON CONFLICT` upsert (`?on_conflict=col1,col2` with
/// `Prefer: resolution=merge-duplicates` or `resolution=ignore-duplicates`).
pub async fn api_data_insert(
    State(state): State<Arc<AppState>>,
    Path(table): Path<String>,
    RawQuery(raw_query): RawQuery,
    peer: PeerIp,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let (_, claims) = match extract_api_auth(&state, &headers, peer.0, "data:write") {
        Ok(a) => a,
        Err(resp) => return resp,
    };
    if body.len() > MAX_REST_PAYLOAD_BYTES {
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(json!({
                "error_code": "ERR_INVALID_INPUT",
                "error": format!("Request payload exceeds maximum 4 MB limit ({MAX_REST_PAYLOAD_BYTES} bytes)"),
            })),
        )
            .into_response();
    }

    let prefer_raw = headers.get("prefer").and_then(|v| v.to_str().ok());
    let prefer = parse_prefer_header(prefer_raw);

    if let Err(err) = state
        .engine
        .rbac
        .authorize_mutation(&claims, &table, MutationOp::Insert)
    {
        return (
            error_status_code(&err),
            Json(json!({ "error_code": err.error_code(), "error": err.to_string() })),
        )
            .into_response();
    }

    let on_conflict: Vec<String> = match raw_query.as_deref() {
        Some(rq) if !rq.trim().is_empty() => {
            let table_schema = match state.engine.schema.get_table(&table) {
                Ok(ts) => ts,
                Err(err) => {
                    return (
                        error_status_code(&err),
                        Json(json!({ "error_code": err.error_code(), "error": err.to_string() })),
                    )
                        .into_response();
                }
            };
            match parse_rest_query(&table_schema, rq, prefer_raw) {
                Ok(p) => p.on_conflict,
                Err(err) => {
                    return (
                        StatusCode::BAD_REQUEST,
                        Json(json!({ "error_code": err.error_code(), "error": err.to_string() })),
                    )
                        .into_response();
                }
            }
        }
        _ => Vec::new(),
    };

    let parsed: JsonValue = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": format!("Invalid JSON body: {e}") })),
            )
                .into_response();
        }
    };

    let is_upsert = prefer.resolution != PreferResolution::None || !on_conflict.is_empty();

    match parsed {
        JsonValue::Object(map) if !is_upsert => {
            let row: RowMap = map.into_iter().collect();
            let req = MutationRequest {
                table,
                op: MutationOp::Insert,
                row,
                primary_key: None,
            };
            match state.engine.mutate(&claims, req) {
                Ok(res) => (StatusCode::CREATED, Json(res)).into_response(),
                Err(err) => (
                    error_status_code(&err),
                    Json(json!({ "error_code": err.error_code(), "error": err.to_string() })),
                )
                    .into_response(),
            }
        }
        JsonValue::Object(map) => {
            let row: RowMap = map.into_iter().collect();
            let resolution = match prefer.resolution {
                PreferResolution::IgnoreDuplicates => ConflictResolution::IgnoreDuplicates,
                PreferResolution::MergeDuplicates | PreferResolution::None => {
                    ConflictResolution::MergeDuplicates
                }
            };
            match state.engine.upsert_rows_atomic(
                &claims,
                &table,
                vec![row],
                &on_conflict,
                resolution,
            ) {
                Ok(res) => {
                    let status = if res.inserted > 0 {
                        StatusCode::CREATED
                    } else {
                        StatusCode::OK
                    };
                    (status, Json(res)).into_response()
                }
                Err(err) => (
                    error_status_code(&err),
                    Json(json!({ "error_code": err.error_code(), "error": err.to_string() })),
                )
                    .into_response(),
            }
        }
        JsonValue::Array(items) => {
            if items.is_empty() {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": "JSON array must contain at least one row object" })),
                )
                    .into_response();
            }
            if items.len() > MAX_BATCH_OPS {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({
                        "error_code": "ERR_INVALID_INPUT",
                        "error": format!("Bulk array insert capped at {MAX_BATCH_OPS} rows per request (got {})", items.len()),
                    })),
                )
                    .into_response();
            }
            let mut rows = Vec::with_capacity(items.len());
            for (idx, item) in items.into_iter().enumerate() {
                let JsonValue::Object(map) = item else {
                    return (
                        StatusCode::BAD_REQUEST,
                        Json(
                            json!({ "error": format!("Row at index {idx} must be a JSON object") }),
                        ),
                    )
                        .into_response();
                };
                rows.push(map.into_iter().collect());
            }
            let resolution = match prefer.resolution {
                PreferResolution::MergeDuplicates => ConflictResolution::MergeDuplicates,
                PreferResolution::IgnoreDuplicates => ConflictResolution::IgnoreDuplicates,
                PreferResolution::None => {
                    if !on_conflict.is_empty() {
                        ConflictResolution::MergeDuplicates
                    } else {
                        ConflictResolution::Error
                    }
                }
            };
            match state
                .engine
                .upsert_rows_atomic(&claims, &table, rows, &on_conflict, resolution)
            {
                Ok(res) => {
                    let status = if res.inserted > 0 {
                        StatusCode::CREATED
                    } else {
                        StatusCode::OK
                    };
                    (status, Json(res)).into_response()
                }
                Err(err) => (
                    error_status_code(&err),
                    Json(json!({ "error_code": err.error_code(), "error": err.to_string() })),
                )
                    .into_response(),
            }
        }
        _ => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Request body must be a JSON object or array of objects" })),
        )
            .into_response(),
    }
}

/// `PUT` / `PATCH /api/v1/data/{table}/{pk}` — Atomic ACID partial `UPDATE` via Plane A with
/// RBAC + RLS `USING` & `WITH CHECK`.
pub async fn api_data_update(
    State(state): State<Arc<AppState>>,
    Path((table, pk)): Path<(String, String)>,
    peer: PeerIp,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let (_, claims) = match extract_api_auth(&state, &headers, peer.0, "data:write") {
        Ok(a) => a,
        Err(resp) => return resp,
    };
    let row: RowMap = match serde_json::from_slice(&body) {
        Ok(r) => r,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": format!("Invalid JSON object: {e}") })),
            )
                .into_response();
        }
    };
    let req = MutationRequest {
        table,
        op: MutationOp::Update,
        row,
        primary_key: Some(JsonValue::String(pk)),
    };
    match state.engine.mutate(&claims, req) {
        Ok(res) => (StatusCode::OK, Json(res)).into_response(),
        Err(err) => (
            error_status_code(&err),
            Json(json!({ "error_code": err.error_code(), "error": err.to_string() })),
        )
            .into_response(),
    }
}

/// `PATCH /api/v1/data/{table}?<filters>` — Atomic filtered bulk `PATCH` strictly enforcing
/// RBAC, `SELECT` RLS (candidate matching), and `UPDATE` `USING` + `WITH CHECK` on every row.
pub async fn api_data_patch_filtered(
    State(state): State<Arc<AppState>>,
    Path(table): Path<String>,
    RawQuery(raw_query): RawQuery,
    peer: PeerIp,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let (_, claims) = match extract_api_auth(&state, &headers, peer.0, "data:write") {
        Ok(a) => a,
        Err(resp) => return resp,
    };
    if body.len() > MAX_REST_PAYLOAD_BYTES {
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(json!({ "error": "Request payload exceeds 4 MB limit" })),
        )
            .into_response();
    }
    if let Err(err) = state
        .engine
        .rbac
        .authorize_mutation(&claims, &table, MutationOp::Update)
    {
        return (
            error_status_code(&err),
            Json(json!({ "error_code": err.error_code(), "error": err.to_string() })),
        )
            .into_response();
    }
    let table_schema = match state.engine.schema.get_table(&table) {
        Ok(ts) => ts,
        Err(err) => {
            return (
                error_status_code(&err),
                Json(json!({ "error_code": err.error_code(), "error": err.to_string() })),
            )
                .into_response();
        }
    };
    let plan = match parse_rest_query(&table_schema, raw_query.as_deref().unwrap_or(""), None) {
        Ok(p) => p,
        Err(err) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error_code": err.error_code(), "error": err.to_string() })),
            )
                .into_response();
        }
    };
    if plan.filters.is_empty() && !plan.confirm_all {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "error_code": "ERR_INVALID_INPUT",
                "error": "Filtered PATCH requires at least one filter query parameter (or ?confirm_all=true)",
            })),
        )
            .into_response();
    }

    let patch: RowMap = match serde_json::from_slice(&body) {
        Ok(r) => r,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": format!("Invalid JSON patch object: {e}") })),
            )
                .into_response();
        }
    };

    let pk_col = SchemaRegistry::primary_key_column(&table_schema)
        .map(|c| c.name.clone())
        .unwrap_or_else(|| "id".to_string());
    let pk_sql = plan.build_matching_pk_sql(&table_schema);
    let matched = match state.engine.query.execute_readonly(&pk_sql, &claims).await {
        Ok(r) => r,
        Err(err) => {
            return (
                error_status_code(&err),
                Json(json!({ "error_code": err.error_code(), "error": err.to_string() })),
            )
                .into_response();
        }
    };

    let pks: Vec<String> = matched
        .rows
        .iter()
        .filter_map(|r| r.get(&pk_col).map(pk_value_to_string))
        .collect();

    match state
        .engine
        .update_rows_by_pks(&claims, &table_schema.name, &pks, &patch)
    {
        Ok(rows) => (
            StatusCode::OK,
            Json(json!({
                "table": table_schema.name,
                "op": "UPDATE",
                "affected_rows": rows.len(),
                "rows": rows,
            })),
        )
            .into_response(),
        Err(err) => (
            error_status_code(&err),
            Json(json!({ "error_code": err.error_code(), "error": err.to_string() })),
        )
            .into_response(),
    }
}

/// `DELETE /api/v1/data/{table}?<filters>` — Atomic filtered `DELETE` requiring at least one
/// filter unless `?confirm_all=true`, strictly enforcing RBAC, RLS, and reverse FK integrity.
pub async fn api_data_delete_filtered(
    State(state): State<Arc<AppState>>,
    Path(table): Path<String>,
    RawQuery(raw_query): RawQuery,
    peer: PeerIp,
    headers: HeaderMap,
) -> Response {
    let (_, claims) = match extract_api_auth(&state, &headers, peer.0, "data:write") {
        Ok(a) => a,
        Err(resp) => return resp,
    };
    if let Err(err) = state
        .engine
        .rbac
        .authorize_mutation(&claims, &table, MutationOp::Delete)
    {
        return (
            error_status_code(&err),
            Json(json!({ "error_code": err.error_code(), "error": err.to_string() })),
        )
            .into_response();
    }
    let table_schema = match state.engine.schema.get_table(&table) {
        Ok(ts) => ts,
        Err(err) => {
            return (
                error_status_code(&err),
                Json(json!({ "error_code": err.error_code(), "error": err.to_string() })),
            )
                .into_response();
        }
    };
    let plan = match parse_rest_query(&table_schema, raw_query.as_deref().unwrap_or(""), None) {
        Ok(p) => p,
        Err(err) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error_code": err.error_code(), "error": err.to_string() })),
            )
                .into_response();
        }
    };
    if plan.filters.is_empty() && !plan.confirm_all {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "error_code": "ERR_INVALID_INPUT",
                "error": "Filtered DELETE requires at least one filter query parameter (or ?confirm_all=true)",
            })),
        )
            .into_response();
    }

    let pk_col = SchemaRegistry::primary_key_column(&table_schema)
        .map(|c| c.name.clone())
        .unwrap_or_else(|| "id".to_string());
    let pk_sql = plan.build_matching_pk_sql(&table_schema);
    let matched = match state.engine.query.execute_readonly(&pk_sql, &claims).await {
        Ok(r) => r,
        Err(err) => {
            return (
                error_status_code(&err),
                Json(json!({ "error_code": err.error_code(), "error": err.to_string() })),
            )
                .into_response();
        }
    };

    let pks: Vec<String> = matched
        .rows
        .iter()
        .filter_map(|r| r.get(&pk_col).map(pk_value_to_string))
        .collect();

    match state
        .engine
        .delete_rows_by_pks(&claims, &table_schema.name, &pks)
    {
        Ok(rows) => (
            StatusCode::OK,
            Json(json!({
                "table": table_schema.name,
                "op": "DELETE",
                "affected_rows": rows.len(),
                "rows": rows,
            })),
        )
            .into_response(),
        Err(err) => (
            error_status_code(&err),
            Json(json!({ "error_code": err.error_code(), "error": err.to_string() })),
        )
            .into_response(),
    }
}

/// `POST /api/v1/batch` — Executes an ordered JSON array of multi-table mutations (`insert`,
/// `update`, `upsert`, `delete`, capped at 1,000 ops / 4 MB) inside a **single `redb` ACID
/// transaction**. Any single RBAC/RLS/FK/CHECK/UNIQUE failure rolls back the entire batch and
/// returns the failing `step_index` and `error_code`.
pub async fn api_batch(
    State(state): State<Arc<AppState>>,
    peer: PeerIp,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let (_, claims) = match extract_api_auth(&state, &headers, peer.0, "data:write") {
        Ok(a) => a,
        Err(resp) => return resp,
    };
    if body.len() > MAX_REST_PAYLOAD_BYTES {
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(json!({
                "error_code": "ERR_INVALID_INPUT",
                "error": format!("Batch payload exceeds maximum 4 MB limit ({MAX_REST_PAYLOAD_BYTES} bytes)"),
            })),
        )
            .into_response();
    }

    let parsed: JsonValue = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": format!("Invalid JSON batch payload: {e}") })),
            )
                .into_response();
        }
    };

    let ops_val = match parsed {
        JsonValue::Array(arr) => JsonValue::Array(arr),
        JsonValue::Object(mut obj) => match obj.remove("operations") {
            Some(arr @ JsonValue::Array(_)) => arr,
            _ => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": "Batch payload must be a JSON array or {\"operations\": [...]}" })),
                )
                    .into_response();
            }
        },
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "Batch payload must be a JSON array or {\"operations\": [...]}" })),
            )
                .into_response();
        }
    };

    let ops: Vec<BatchOp> = match serde_json::from_value(ops_val) {
        Ok(o) => o,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": format!("Malformed batch operation: {e}") })),
            )
                .into_response();
        }
    };

    match state.engine.mutate_batch_atomic(&claims, ops) {
        Ok(res) => (StatusCode::OK, Json(res)).into_response(),
        Err(batch_err) => (
            error_status_code(&batch_err.error),
            Json(json!({
                "step_index": batch_err.step_index,
                "error_code": batch_err.error.error_code(),
                "error": batch_err.error.to_string(),
            })),
        )
            .into_response(),
    }
}

/// `DELETE /api/v1/data/{table}/{pk}` — Atomic ACID `DELETE` via Plane A with RBAC + RLS + reverse FK checks.
pub async fn api_data_delete(
    State(state): State<Arc<AppState>>,
    Path((table, pk)): Path<(String, String)>,
    peer: PeerIp,
    headers: HeaderMap,
) -> Response {
    let (_, claims) = match extract_api_auth(&state, &headers, peer.0, "data:write") {
        Ok(a) => a,
        Err(resp) => return resp,
    };
    let req = MutationRequest {
        table,
        op: MutationOp::Delete,
        row: RowMap::new(),
        primary_key: Some(JsonValue::String(pk)),
    };
    match state.engine.mutate(&claims, req) {
        Ok(res) => (StatusCode::OK, Json(res)).into_response(),
        Err(err) => (
            error_status_code(&err),
            Json(json!({ "error_code": err.error_code(), "error": err.to_string() })),
        )
            .into_response(),
    }
}

/// `GET /api/v1/dblets/{slug}` — `<5ms` zero-AI JSON hydration of a compiled DBlet with full RLS.
fn query_flag_true(raw_q: Option<&str>, key: &str) -> bool {
    let Some(raw) = raw_q else { return false };
    raw.split('&').any(|pair| {
        let mut it = pair.splitn(2, '=');
        let k = it.next().unwrap_or("");
        let v = it.next().unwrap_or("");
        k.eq_ignore_ascii_case(key)
            && matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes")
    })
}

fn build_dblet_ui_spec(dblet: &Dblet, res: &QueryResult, schema: &DatabaseSchema) -> JsonValue {
    let frag = scraper::Html::parse_fragment(&dblet.html_template);
    let title = scraper::Selector::parse("h1, h2, h3")
        .ok()
        .and_then(|sel| frag.select(&sel).next())
        .map(|el| el.text().collect::<String>().trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| dblet.prompt_text.clone());

    let form_sel = scraper::Selector::parse("form").ok();
    let table_sel = scraper::Selector::parse("table").ok();
    let kpi_sel = scraper::Selector::parse(".tsr-kpi").ok();

    let form_el = form_sel.as_ref().and_then(|s| frag.select(s).next());
    let mut mutate_table: Option<String> = None;
    let mut fields: Vec<JsonValue> = Vec::new();

    if let Some(form) = form_el {
        let action = form
            .value()
            .attr("action")
            .or_else(|| form.value().attr("hx-post"))
            .unwrap_or("");
        if let Some(tbl) = action.trim().strip_prefix("/mutate/") {
            let clean = tbl.split(['?', '/']).next().unwrap_or("").trim();
            if is_safe_ident(clean) {
                mutate_table = Some(clean.to_string());
            }
        }
        let table_def = mutate_table
            .as_deref()
            .and_then(|t| schema.tables.iter().find(|td| td.name == t));

        if let Ok(ctrl_sel) = scraper::Selector::parse("input, select, textarea") {
            for ctrl in form.select(&ctrl_sel) {
                let Some(name) = ctrl.value().attr("name") else {
                    continue;
                };
                let name = name.trim();
                if name.is_empty() || name.starts_with('_') {
                    continue;
                }
                let tag = ctrl.value().name();
                let input_type = if tag == "select" {
                    "select"
                } else if tag == "textarea" {
                    "textarea"
                } else {
                    ctrl.value().attr("type").unwrap_or("text")
                };
                if input_type.eq_ignore_ascii_case("submit")
                    || input_type.eq_ignore_ascii_case("button")
                {
                    continue;
                }
                let mut options: Vec<String> = Vec::new();
                if tag == "select" {
                    if let Ok(opt_sel) = scraper::Selector::parse("option") {
                        for opt in ctrl.select(&opt_sel) {
                            let val = opt
                                .value()
                                .attr("value")
                                .map(str::to_string)
                                .unwrap_or_else(|| {
                                    opt.text().collect::<String>().trim().to_string()
                                });
                            if !val.is_empty() {
                                options.push(val);
                            }
                        }
                    }
                }
                let col_def = table_def.and_then(|td| td.columns.iter().find(|c| c.name == name));
                let required = ctrl.value().attr("required").is_some()
                    || col_def.is_some_and(|c| !c.nullable && c.default_expr.is_none());
                let placeholder = ctrl.value().attr("placeholder").unwrap_or("").to_string();
                fields.push(json!({
                    "name": name,
                    "input_type": input_type,
                    "required": required,
                    "placeholder": placeholder,
                    "options": options,
                }));
            }
        }
    }

    let kind = if form_el.is_some() {
        "form"
    } else if table_sel
        .as_ref()
        .is_some_and(|s| frag.select(s).next().is_some())
    {
        "table"
    } else if kpi_sel
        .as_ref()
        .is_some_and(|s| frag.select(s).next().is_some())
    {
        "kpi_grid"
    } else {
        "report"
    };

    json!({
        "kind": kind,
        "title": title,
        "mutate_table": mutate_table,
        "mutate_endpoint": mutate_table.as_ref().map(|t| format!("/api/v1/data/{t}")),
        "fields": fields,
        "columns": res.columns,
        "rows": res.rows,
    })
}

pub async fn api_dblet_json(
    State(state): State<Arc<AppState>>,
    Path(slug): Path<String>,
    peer: PeerIp,
    headers: HeaderMap,
    RawQuery(raw_q): RawQuery,
) -> Response {
    let engine = match parse_db_query_param(raw_q.as_deref()) {
        Some(db_name) => match state.db_registry.resolve(Some(&db_name)) {
            Ok((_name, eng, _io)) => eng,
            Err(err) => {
                return (
                    StatusCode::NOT_FOUND,
                    Json(json!({ "error": format!("Database '{db_name}' not found: {err}") })),
                )
                    .into_response();
            }
        },
        None => Arc::clone(&state.engine),
    };

    let (_, claims) = match extract_api_auth_for_engine(
        &engine,
        &state.jwt_secret,
        &headers,
        peer.0,
        state.config.trust_proxy_headers,
        &["dblets:read"],
    ) {
        Ok(a) => a,
        Err(resp) => return resp,
    };
    let include_html = query_flag_true(raw_q.as_deref(), "include_html");
    let include_spec = query_flag_true(raw_q.as_deref(), "include_spec");

    let norm = normalize_slug(&slug);
    let dblet = match engine.get_dblet_by_slug(&norm, &claims.role_id) {
        Ok(Some(d)) => d,
        Ok(None) if claims.is_admin => match engine
            .list_all_dblets()
            .ok()
            .and_then(|all| all.into_iter().find(|d| d.slug == norm))
        {
            Some(d) => d,
            None => {
                return (
                    StatusCode::NOT_FOUND,
                    Json(json!({ "error": format!("DBlet '{norm}' not found") })),
                )
                    .into_response();
            }
        },
        _ => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": format!("DBlet '{norm}' not found for role") })),
            )
                .into_response();
        }
    };

    match engine
        .query
        .execute_readonly(&dblet.bound_sql, &claims)
        .await
    {
        Ok(res) => {
            let _ = engine.increment_dblet_hit(&dblet.id);
            let mut body = json!({
                "slug": dblet.slug,
                "title": dblet.prompt_text,
                "role_id": dblet.role_id,
                "schema_version": dblet.schema_version,
                "total_rows": res.total_rows,
                "columns": res.columns,
                "rows": res.rows,
            });
            if include_html {
                match state.templates.render_dblet(&dblet, &res, &claims) {
                    Ok(html) => {
                        body["rendered_html"] = json!(html);
                    }
                    Err(err) => {
                        return (
                            StatusCode::INTERNAL_SERVER_ERROR,
                            Json(
                                json!({ "error_code": err.error_code(), "error": err.to_string() }),
                            ),
                        )
                            .into_response();
                    }
                }
            }
            if include_spec {
                let schema = engine.schema.get_schema().unwrap_or_default();
                body["ui_spec"] = build_dblet_ui_spec(&dblet, &res, &schema);
            }
            (StatusCode::OK, Json(body)).into_response()
        }
        Err(err) => (
            error_status_code(&err),
            Json(json!({ "error_code": err.error_code(), "error": err.to_string() })),
        )
            .into_response(),
    }
}

#[derive(Debug, Deserialize)]
pub struct ApiCompilePayload {
    pub prompt: String,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default = "default_true_flag")]
    pub include_spec: bool,
    #[serde(default)]
    pub include_html: bool,
}

fn default_true_flag() -> bool {
    true
}

/// `POST /api/v1/compile` — Compile (or return cached `<5ms`) a natural-language UI DBlet
/// for external React/SPA frontends (`ui_spec` JSON + optional `rendered_html`), enforcing
/// Plane A RBAC, LogicalPlan RLS, Column Masking, and Theme Contract v1.
pub async fn api_compile(
    State(state): State<Arc<AppState>>,
    peer: PeerIp,
    headers: HeaderMap,
    RawQuery(raw_q): RawQuery,
    Json(payload): Json<ApiCompilePayload>,
) -> Response {
    let engine = match parse_db_query_param(raw_q.as_deref()) {
        Some(db_name) => match state.db_registry.resolve(Some(&db_name)) {
            Ok((_name, eng, _io)) => eng,
            Err(err) => {
                return (
                    StatusCode::NOT_FOUND,
                    Json(json!({ "error": format!("Database '{db_name}' not found: {err}") })),
                )
                    .into_response();
            }
        },
        None => Arc::clone(&state.engine),
    };

    let (_, claims) = match extract_api_auth_for_engine(
        &engine,
        &state.jwt_secret,
        &headers,
        peer.0,
        state.config.trust_proxy_headers,
        &["ai:ask"],
    ) {
        Ok(a) => a,
        Err(resp) => return resp,
    };

    let prompt_clean = payload.prompt.trim();
    if prompt_clean.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "prompt is required" })),
        )
            .into_response();
    }

    let schema = match engine.schema.get_schema() {
        Ok(s) => s,
        Err(err) => {
            return (
                error_status_code(&err),
                Json(json!({ "error": err.to_string() })),
            )
                .into_response();
        }
    };

    let mode_norm = payload
        .mode
        .as_deref()
        .map(|m| m.trim().to_ascii_lowercase())
        .unwrap_or_else(|| "auto".to_string());
    let effective_prompt = match mode_norm.as_str() {
        "form" => format!("Generate an interactive form for: {prompt_clean}"),
        "view" => format!("Generate a clean read-only table/dashboard view for: {prompt_clean}"),
        _ => prompt_clean.to_string(),
    };

    // Fast-path cache check (<5ms, 0 LLM tokens) matching same role, schema_version, and prompt
    let cached = engine.list_all_dblets().ok().and_then(|all| {
        all.into_iter().find(|d| {
            d.role_id == claims.role_id
                && d.schema_version == schema.schema_version
                && d.prompt_text.trim().eq_ignore_ascii_case(prompt_clean)
        })
    });

    let (dblet, cache_hit) = if let Some(hit) = cached {
        (hit, true)
    } else {
        let Some(inference) = state.inference.read().await.clone() else {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({ "error": "Plane B inference provider is not configured" })),
            )
                .into_response();
        };
        let compiler = DbletCompiler::new(
            inference,
            Arc::clone(&engine.query) as Arc<dyn ReadOnlyQueryExecutor>,
            Arc::clone(&engine.rbac) as Arc<dyn RbacGuard>,
        );
        let mut compiled = match compiler.compile(&schema, &claims, &effective_prompt).await {
            Ok(d) => d,
            Err(err) => {
                return (
                    error_status_code(&err),
                    Json(json!({ "error_code": err.error_code(), "error": err.to_string() })),
                )
                    .into_response();
            }
        };
        compiled.prompt_text = prompt_clean.to_string();
        (compiled, false)
    };

    let res = match engine
        .query
        .execute_readonly(&dblet.bound_sql, &claims)
        .await
    {
        Ok(r) => r,
        Err(err) => {
            return (
                error_status_code(&err),
                Json(json!({ "error_code": err.error_code(), "error": err.to_string() })),
            )
                .into_response();
        }
    };

    let rendered_html = match state.templates.render_dblet(&dblet, &res, &claims) {
        Ok(h) => h,
        Err(err) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error_code": err.error_code(), "error": err.to_string() })),
            )
                .into_response();
        }
    };

    if !cache_hit {
        if let Err(err) = engine.save_dblet(&dblet) {
            return (
                error_status_code(&err),
                Json(json!({ "error": err.to_string() })),
            )
                .into_response();
        }
    } else {
        let _ = engine.increment_dblet_hit(&dblet.id);
    }

    let mut body = json!({
        "slug": dblet.slug,
        "title": dblet.prompt_text,
        "cache_hit": cache_hit,
        "role_id": dblet.role_id,
        "schema_version": dblet.schema_version,
        "total_rows": res.total_rows,
        "columns": res.columns,
        "rows": res.rows,
    });
    if payload.include_spec {
        body["ui_spec"] = build_dblet_ui_spec(&dblet, &res, &schema);
    }
    if payload.include_html {
        body["rendered_html"] = json!(rendered_html);
    }

    (StatusCode::OK, Json(body)).into_response()
}

#[derive(Debug, Deserialize)]
pub struct ApiAskPayload {
    pub prompt: String,
}

/// `POST /api/v1/ask` — Opt-in natural-language query endpoint (requires explicit `ai:ask` scope).
pub async fn api_ask(
    State(state): State<Arc<AppState>>,
    peer: PeerIp,
    headers: HeaderMap,
    Json(payload): Json<ApiAskPayload>,
) -> Response {
    let (_, claims) = match extract_api_auth(&state, &headers, peer.0, "ai:ask") {
        Ok(a) => a,
        Err(resp) => return resp,
    };
    if payload.prompt.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "prompt is required" })),
        )
            .into_response();
    }
    let Some(inference) = state.inference.read().await.clone() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "Plane B inference provider is not configured" })),
        )
            .into_response();
    };
    let schema = match state.engine.schema.get_schema() {
        Ok(s) => s,
        Err(err) => {
            return (
                error_status_code(&err),
                Json(json!({ "error": err.to_string() })),
            )
                .into_response();
        }
    };
    let compiler = DbletCompiler::new(
        inference,
        Arc::clone(&state.engine.query) as Arc<dyn ReadOnlyQueryExecutor>,
        Arc::clone(&state.engine.rbac) as Arc<dyn RbacGuard>,
    );
    let dblet = match compiler.compile(&schema, &claims, &payload.prompt).await {
        Ok(d) => d,
        Err(err) => {
            return (
                error_status_code(&err),
                Json(json!({ "error_code": err.error_code(), "error": err.to_string() })),
            )
                .into_response();
        }
    };
    match state
        .engine
        .query
        .execute_readonly(&dblet.bound_sql, &claims)
        .await
    {
        Ok(res) => (
            StatusCode::OK,
            Json(json!({
                "slug": dblet.slug,
                "bound_sql": dblet.bound_sql,
                "total_rows": res.total_rows,
                "columns": res.columns,
                "rows": res.rows,
            })),
        )
            .into_response(),
        Err(err) => (
            error_status_code(&err),
            Json(json!({ "error_code": err.error_code(), "error": err.to_string() })),
        )
            .into_response(),
    }
}

// ============================================================================
// Inbound HMAC-SHA256 Webhooks (`/api/v1/webhooks/{trigger_id}`)
// ============================================================================

/// `POST /api/v1/webhooks/{trigger_id}` — Verifies `X-Tessera-Timestamp` (±300s replay window)
/// and `X-Tessera-Signature: sha256=<hex(HMAC-SHA256(secret, "{ts}.{body}"))>` in constant time,
/// then inserts the validated JSON payload atomically into `target_table` + `_ai_audit`.
pub async fn api_webhook_receive(
    State(state): State<Arc<AppState>>,
    Path(trigger_id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let hooks = state
        .engine
        .settings
        .list_webhook_triggers()
        .unwrap_or_default();
    let Some(mut hook) = hooks.into_iter().find(|h| h.id == trigger_id && h.active) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Webhook trigger not found or inactive" })),
        )
            .into_response();
    };

    // 1. Replay-window protection (±300 seconds)
    let ts_raw = headers
        .get("x-tessera-timestamp")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .unwrap_or("");
    let Ok(ts_secs) = ts_raw.parse::<i64>() else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Missing or invalid X-Tessera-Timestamp header" })),
        )
            .into_response();
    };
    let now_secs = Utc::now().timestamp();
    if (now_secs - ts_secs).abs() > 300 {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Webhook timestamp outside 5-minute replay window" })),
        )
            .into_response();
    }

    // 2. Constant-time HMAC-SHA256 verification over "{ts}.{body}"
    let sig_raw = headers
        .get("x-tessera-signature")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .unwrap_or("");
    let provided_hex = sig_raw.strip_prefix("sha256=").unwrap_or(sig_raw);

    let mut signed_msg = Vec::with_capacity(ts_raw.len() + 1 + body.len());
    signed_msg.extend_from_slice(ts_raw.as_bytes());
    signed_msg.push(b'.');
    signed_msg.extend_from_slice(&body);
    let expected_hex = hex::encode(hmac_sha256(hook.secret.as_bytes(), &signed_msg));

    if !ct_eq_hex(&expected_hex, &provided_hex.to_ascii_lowercase()) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Invalid HMAC-SHA256 webhook signature" })),
        )
            .into_response();
    }

    // 3. Parse JSON object and validate against Plane A fixed schema
    let mut row: RowMap = match serde_json::from_slice(&body) {
        Ok(r) => r,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": format!("Webhook payload must be a JSON object: {e}") })),
            )
                .into_response();
        }
    };

    let table_schema = match state.engine.schema.get_table(&hook.target_table) {
        Ok(ts) => ts,
        Err(err) => {
            return (
                error_status_code(&err),
                Json(json!({ "error_code": err.error_code(), "error": err.to_string() })),
            )
                .into_response();
        }
    };
    let pk = match state
        .engine
        .schema
        .validate_insert_fast(&table_schema.name, &mut row)
    {
        Ok(pk) => pk,
        Err(err) => {
            return (
                error_status_code(&err),
                Json(json!({ "error_code": err.error_code(), "error": err.to_string() })),
            )
                .into_response();
        }
    };

    let commit_res = (|| -> TesseraResult<()> {
        let mut tx = state.engine.storage.begin_tx()?;
        let row_bytes = serde_json::to_vec(&row)
            .map_err(|e| TesseraError::Storage(format!("Serialize webhook row: {e}")))?;
        tx.put(&table_schema.name, &pk, &row_bytes)?;
        state
            .engine
            .indexes
            .index_row_in_tx(tx.as_mut(), &table_schema, &pk, &row)?;
        let audit = AuditEvent::new(
            generate_trace_id(),
            Some(format!("webhook:{}", hook.id)),
            AuditActionType::TriggerRun,
            json!({
                "source": "inbound_webhook",
                "trigger_id": hook.id,
                "target_table": table_schema.name,
                "pk": pk,
            }),
        );
        let audit_bytes = serde_json::to_vec(&audit)
            .map_err(|e| TesseraError::Storage(format!("Serialize webhook audit: {e}")))?;
        tx.put("_ai_audit", &audit.id, &audit_bytes)?;
        state.engine.storage.commit_tx(tx)
    })();

    if let Err(err) = commit_res {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": err.to_string() })),
        )
            .into_response();
    }

    state.engine.query.invalidate_table(&table_schema.name);
    state
        .engine
        .publish_change(crate::query::PendingChange::insert(
            &table_schema.name,
            &pk,
            row,
        ));
    hook.deliveries_count = hook.deliveries_count.saturating_add(1);
    let _ = state.engine.settings.upsert_webhook_trigger(hook);

    (
        StatusCode::CREATED,
        Json(json!({ "status": "accepted", "pk": pk })),
    )
        .into_response()
}

// ============================================================================
// Admin Management Handlers (`/_admin/api-keys`, `/_admin/webhooks`, `/_admin/network-rules`)
// ============================================================================

fn parse_form_multi(body: &[u8]) -> HashMap<String, Vec<String>> {
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    let Ok(text) = std::str::from_utf8(body) else {
        return map;
    };
    for pair in text.split('&') {
        if pair.is_empty() {
            continue;
        }
        let mut parts = pair.splitn(2, '=');
        let raw_k = parts.next().unwrap_or("").replace('+', " ");
        let raw_v = parts.next().unwrap_or("").replace('+', " ");
        if let (Ok(k), Ok(v)) = (urlencoding::decode(&raw_k), urlencoding::decode(&raw_v)) {
            map.entry(k.into_owned()).or_default().push(v.into_owned());
        }
    }
    map
}

fn form_first(map: &HashMap<String, Vec<String>>, key: &str) -> String {
    map.get(key)
        .and_then(|v| v.first())
        .cloned()
        .unwrap_or_default()
}

/// `POST /_admin/api-keys` — Generates a new `tsr_live_...` API key, persists only its SHA-256 hash,
/// and displays the plaintext key ONCE in the flash banner.
pub async fn admin_create_api_key(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }
    let multi = parse_form_multi(&body);
    let name = form_first(&multi, "name");
    let role_id = form_first(&multi, "role_id");
    if name.trim().is_empty() || role_id.trim().is_empty() {
        return render_admin_page(
            &state,
            StatusCode::BAD_REQUEST,
            None,
            Some("API key name and role_id are required."),
        );
    }

    let scopes = multi
        .get("scope")
        .cloned()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| vec!["data:read".into(), "dblets:read".into()]);

    let allowed_ips: Vec<String> = form_first(&multi, "allowed_ips")
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect();
    if let Err(err) = IpAllowlist::parse_list(&allowed_ips) {
        return render_admin_page(
            &state,
            StatusCode::BAD_REQUEST,
            None,
            Some(&err.to_string()),
        );
    }

    let rate_limit_rpm = form_first(&multi, "rate_limit_rpm")
        .trim()
        .parse::<u32>()
        .unwrap_or(120)
        .clamp(1, 10_000);

    let claims_raw = form_first(&multi, "claims_json");
    let claims: HashMap<String, JsonValue> = if claims_raw.trim().is_empty() {
        HashMap::new()
    } else {
        match serde_json::from_str(&claims_raw) {
            Ok(c) => c,
            Err(e) => {
                return render_admin_page(
                    &state,
                    StatusCode::BAD_REQUEST,
                    None,
                    Some(&format!("Invalid API key claims JSON: {e}")),
                );
            }
        }
    };

    let mut rnd = [0u8; 24];
    rand::rngs::OsRng.fill_bytes(&mut rnd);
    let plaintext = format!("tsr_live_{}", hex::encode(rnd));
    let prefix = plaintext.chars().take(16).collect::<String>();
    let key_hash = sha256_hex(&plaintext);

    let rec = ApiKeyRecord {
        id: format!("key-{}", uuid::Uuid::now_v7()),
        name: name.trim().to_string(),
        key_prefix: prefix,
        key_hash,
        role_id: role_id.trim().to_string(),
        claims,
        scopes,
        allowed_ips,
        rate_limit_rpm,
        active: true,
        created_at: Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string(),
    };
    if let Err(err) = state.engine.settings.upsert_api_key(rec) {
        return render_admin_page(
            &state,
            StatusCode::INTERNAL_SERVER_ERROR,
            None,
            Some(&err.to_string()),
        );
    }

    render_admin_page_tab(
        &state,
        StatusCode::OK,
        "automation",
        Some("API key created."),
        None,
        Some(("New API Key", &plaintext)),
    )
}

/// `POST /_admin/api-keys/{id}/delete` — Revokes and deletes an API key.
pub async fn admin_delete_api_key(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    jar: CookieJar,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }
    let _ = state.engine.settings.delete_api_key(&id);
    render_admin_page_tab(
        &state,
        StatusCode::OK,
        "automation",
        Some("API key revoked."),
        None,
        None,
    )
}

/// `POST /_admin/webhooks` — Creates an inbound HMAC-SHA256 webhook trigger for a target table.
pub async fn admin_create_webhook(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }
    let multi = parse_form_multi(&body);
    let name = form_first(&multi, "name");
    let target_table = form_first(&multi, "target_table");
    if name.trim().is_empty() || target_table.trim().is_empty() {
        return render_admin_page(
            &state,
            StatusCode::BAD_REQUEST,
            None,
            Some("Webhook name and target table are required."),
        );
    }
    let id = normalize_slug(&name);
    let secret = {
        let provided = form_first(&multi, "secret");
        if provided.trim().is_empty() {
            let mut rnd = [0u8; 24];
            rand::rngs::OsRng.fill_bytes(&mut rnd);
            format!("whsec_{}", hex::encode(rnd))
        } else {
            provided.trim().to_string()
        }
    };
    let hook = WebhookTriggerConfig {
        id: id.clone(),
        name: name.trim().to_string(),
        target_table: target_table.trim().to_string(),
        secret: secret.clone(),
        active: true,
        deliveries_count: 0,
    };
    let _ = state.engine.settings.upsert_webhook_trigger(hook);
    render_admin_page_tab(
        &state,
        StatusCode::OK,
        "automation",
        Some(&format!("Inbound webhook '/api/v1/webhooks/{id}' created.")),
        None,
        Some(("Webhook Signing Secret", &secret)),
    )
}

/// `POST /_admin/webhooks/{id}/delete` — Deletes an inbound webhook trigger.
pub async fn admin_delete_webhook(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    jar: CookieJar,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }
    let _ = state.engine.settings.delete_webhook_trigger(&id);
    render_admin_page_tab(
        &state,
        StatusCode::OK,
        "automation",
        Some("Inbound webhook deleted."),
        None,
        None,
    )
}

/// `POST /_admin/network-rules` — Saves per-DB CIDR IP allowlist & remote TLS rules (`_ai_network_rules`).
pub async fn admin_save_network_rules(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }
    let multi = parse_form_multi(&body);
    let cidrs: Vec<String> = form_first(&multi, "allowed_cidrs")
        .split([',', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect();
    if let Err(err) = IpAllowlist::parse_list(&cidrs) {
        return render_admin_page(
            &state,
            StatusCode::BAD_REQUEST,
            None,
            Some(&err.to_string()),
        );
    }
    let cors_origins: Vec<String> = form_first(&multi, "allowed_cors_origins")
        .split([',', '\n'])
        .map(|s| s.trim().trim_end_matches('/'))
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect();
    for origin in &cors_origins {
        if origin != "*" {
            let valid = reqwest::Url::parse(origin).ok().is_some_and(|u| {
                matches!(u.scheme(), "http" | "https")
                    && u.host_str().is_some()
                    && (u.path().is_empty() || u.path() == "/")
                    && u.query().is_none()
                    && u.fragment().is_none()
            });
            if !valid {
                return render_admin_page(
                    &state,
                    StatusCode::BAD_REQUEST,
                    None,
                    Some(&format!(
                        "Invalid CORS origin '{origin}': expected '*', or scheme://host[:port] (e.g. http://127.0.0.1:5173)"
                    )),
                );
            }
        }
    }
    let require_tls = matches!(
        form_first(&multi, "require_tls_for_remote")
            .to_ascii_lowercase()
            .as_str(),
        "true" | "1" | "on" | "yes"
    );
    let rules = crate::settings::NetworkRulesConfig {
        allowed_cidrs: cidrs,
        require_tls_for_remote: require_tls,
        allowed_cors_origins: cors_origins,
    };
    let _ = state.engine.settings.save_network_rules(&rules);
    render_admin_page_tab(
        &state,
        StatusCode::OK,
        "security",
        Some("Per-DB CIDR network rules saved."),
        None,
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    use crate::contracts::{Dblet, DbletOutputFormat, PolicyOp, RlsPolicy, Role};
    use crate::server::{build_router, ServerConfig};

    #[test]
    fn hmac_sha256_matches_rfc4231_test_vector_2() {
        // RFC 4231 Test Case 2: key = "Jefe", data = "what do ya want for nothing?"
        let mac = hmac_sha256(b"Jefe", b"what do ya want for nothing?");
        assert_eq!(
            hex::encode(mac),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[tokio::test]
    async fn external_rest_api_enforces_sha256_key_scopes_ip_pinning_and_rls() {
        let dir = tempfile::tempdir().unwrap();
        let engine = Arc::new(PlaneAEngine::open(dir.path().join("api.tsr")).unwrap());
        engine
            .schema
            .apply_ddl(
                "CREATE TABLE invoices (id TEXT PRIMARY KEY, owner_id TEXT NOT NULL, amount REAL NOT NULL CHECK (amount > 0));",
            )
            .unwrap();
        engine
            .rbac
            .create_role(Role {
                id: "svc_billing".into(),
                name: "Billing Service".into(),
                allowed_tables: vec!["invoices".into()],
                can_write: true,
                can_compile_dblets: false,
                can_use_mcp: false,
            })
            .unwrap();
        engine
            .rbac
            .upsert_policy(RlsPolicy {
                id: "pol-own".into(),
                table_name: "invoices".into(),
                role_id: "svc_billing".into(),
                operation: PolicyOp::Select,
                using_expr: "owner_id = :auth_tenant".into(),
                check_expr: None,
                description: None,
            })
            .unwrap();

        let mut tx = engine.storage.begin_tx().unwrap();
        for (id, owner, amt) in [("inv-a", "tenant-a", 100.0), ("inv-b", "tenant-b", 200.0)] {
            let mut r = RowMap::new();
            r.insert("id".into(), json!(id));
            r.insert("owner_id".into(), json!(owner));
            r.insert("amount".into(), json!(amt));
            tx.put("invoices", id, &serde_json::to_vec(&r).unwrap())
                .unwrap();
        }
        engine.storage.commit_tx(tx).unwrap();

        // Save compiled DBlet for fast-path JSON hydration
        engine
            .save_dblet(&Dblet {
                id: "dbl-api-inv".into(),
                slug: "tenant-invoices".into(),
                role_id: "svc_billing".into(),
                prompt_text: "Tenant Invoices".into(),
                bound_sql: "SELECT id, amount FROM invoices".into(),
                html_template: "<article class=\"tsr-card\"></article>".into(),
                output_format: DbletOutputFormat::Html,
                is_pinned: false,
                hit_count: 0,
                schema_version: 1,
            })
            .unwrap();

        let raw_key = "tsr_live_testkey_0123456789abcdef";
        let mut custom_claims = HashMap::new();
        custom_claims.insert("tenant".into(), json!("tenant-a"));
        engine
            .settings
            .upsert_api_key(ApiKeyRecord {
                id: "k1".into(),
                name: "Tenant A Bot".into(),
                key_prefix: "tsr_live_testkey".into(),
                key_hash: sha256_hex(raw_key),
                role_id: "svc_billing".into(),
                claims: custom_claims,
                scopes: vec!["data:read".into(), "dblets:read".into()],
                allowed_ips: vec!["127.0.0.1/32".into()],
                rate_limit_rpm: 120,
                active: true,
                created_at: "2026-01-01T00:00:00Z".into(),
            })
            .unwrap();

        let state = Arc::new(AppState::new(
            Arc::clone(&engine),
            ServerConfig::default(),
            None,
        ));
        let app = build_router(state);

        // 1. Missing bearer -> 401
        let unauth = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/data/invoices")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

        // 2. Wrong IP (per-key CIDR pinned to 127.0.0.1/32) -> 403
        let mut bad_req = Request::builder()
            .uri("/api/v1/data/invoices")
            .header("authorization", format!("Bearer {raw_key}"))
            .body(Body::empty())
            .unwrap();
        bad_req
            .extensions_mut()
            .insert(axum::extract::ConnectInfo(std::net::SocketAddr::from((
                [203, 0, 113, 99],
                12345,
            ))));
        let bad_ip = app.clone().oneshot(bad_req).await.unwrap();
        assert_eq!(bad_ip.status(), StatusCode::FORBIDDEN);

        // 2b. Absent ConnectInfo fails closed -> 403, and spoofed X-Forwarded-For is ignored -> 403
        let spoof_req = Request::builder()
            .uri("/api/v1/data/invoices")
            .header("authorization", format!("Bearer {raw_key}"))
            .header("x-forwarded-for", "127.0.0.1")
            .body(Body::empty())
            .unwrap();
        let spoof_ip = app.clone().oneshot(spoof_req).await.unwrap();
        assert_eq!(spoof_ip.status(), StatusCode::FORBIDDEN);

        // 3. Valid key + matching ConnectInfo returns ONLY tenant-a rows (RLS enforced!)
        let mut ok_req = Request::builder()
            .uri("/api/v1/data/invoices")
            .header("authorization", format!("Bearer {raw_key}"))
            .body(Body::empty())
            .unwrap();
        ok_req
            .extensions_mut()
            .insert(axum::extract::ConnectInfo(std::net::SocketAddr::from((
                [127, 0, 0, 1],
                12345,
            ))));
        let ok = app.clone().oneshot(ok_req).await.unwrap();
        assert_eq!(ok.status(), StatusCode::OK);
        let body_str =
            String::from_utf8(ok.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
        assert!(body_str.contains("inv-a"));
        assert!(!body_str.contains("inv-b"));

        // 4. Write attempt without `data:write` scope -> 403
        let denied_write = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/data/invoices")
                    .header("authorization", format!("Bearer {raw_key}"))
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"owner_id":"tenant-a","amount":50}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(denied_write.status(), StatusCode::FORBIDDEN);

        // 5. Fast-path `<5ms` DBlet JSON hydration obeys RLS!
        let mut dblet_req = Request::builder()
            .uri("/api/v1/dblets/tenant-invoices")
            .header("authorization", format!("Bearer {raw_key}"))
            .body(Body::empty())
            .unwrap();
        dblet_req
            .extensions_mut()
            .insert(axum::extract::ConnectInfo(std::net::SocketAddr::from((
                [127, 0, 0, 1],
                12345,
            ))));
        let dblet_resp = app.oneshot(dblet_req).await.unwrap();
        assert_eq!(dblet_resp.status(), StatusCode::OK);
        let db_str = String::from_utf8(
            dblet_resp
                .into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes()
                .to_vec(),
        )
        .unwrap();
        assert!(db_str.contains("inv-a"));
        assert!(!db_str.contains("inv-b"));
    }

    #[tokio::test]
    async fn inbound_hmac_webhook_enforces_signature_replay_window_and_acid_insert() {
        let dir = tempfile::tempdir().unwrap();
        let engine = Arc::new(PlaneAEngine::open(dir.path().join("wh.tsr")).unwrap());
        engine
            .schema
            .apply_ddl("CREATE TABLE events (id TEXT PRIMARY KEY, kind TEXT NOT NULL, amount REAL NOT NULL CHECK (amount > 0));")
            .unwrap();
        engine
            .settings
            .upsert_webhook_trigger(WebhookTriggerConfig {
                id: "stripe-paid".into(),
                name: "Stripe Paid".into(),
                target_table: "events".into(),
                secret: "whsec_super_secret".into(),
                active: true,
                deliveries_count: 0,
            })
            .unwrap();

        let state = Arc::new(AppState::new(
            Arc::clone(&engine),
            ServerConfig::default(),
            None,
        ));
        let app = build_router(state);

        let payload = r#"{"kind":"payment_succeeded","amount":199.5}"#;
        let now_ts = Utc::now().timestamp().to_string();
        let stale_ts = (Utc::now().timestamp() - 600).to_string();

        // 1. Stale timestamp (>5 min replay window) -> 401
        let stale_sig = format!(
            "sha256={}",
            hex::encode(hmac_sha256(
                b"whsec_super_secret",
                format!("{stale_ts}.{payload}").as_bytes()
            ))
        );
        let stale_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/webhooks/stripe-paid")
                    .header("x-tessera-timestamp", &stale_ts)
                    .header("x-tessera-signature", &stale_sig)
                    .body(Body::from(payload))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(stale_resp.status(), StatusCode::UNAUTHORIZED);

        // 2. Forged HMAC signature -> 401
        let bad_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/webhooks/stripe-paid")
                    .header("x-tessera-timestamp", &now_ts)
                    .header("x-tessera-signature", "sha256=deadbeef")
                    .body(Body::from(payload))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(bad_resp.status(), StatusCode::UNAUTHORIZED);

        // 3. Valid HMAC-SHA256 within replay window -> 201 + atomic row commit!
        let good_sig = format!(
            "sha256={}",
            hex::encode(hmac_sha256(
                b"whsec_super_secret",
                format!("{now_ts}.{payload}").as_bytes()
            ))
        );
        let ok_resp = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/webhooks/stripe-paid")
                    .header("x-tessera-timestamp", &now_ts)
                    .header("x-tessera-signature", &good_sig)
                    .body(Body::from(payload))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(ok_resp.status(), StatusCode::CREATED);
        assert_eq!(engine.storage.scan_rows("events").unwrap().len(), 1);
    }

    #[tokio::test]
    async fn cors_preflight_and_headers_enforced_fail_closed() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("cors.tsr");
        let engine = Arc::new(PlaneAEngine::open(&db_path).unwrap());
        engine
            .schema
            .apply_ddl("CREATE TABLE invoices (id INT PRIMARY KEY, total REAL);")
            .unwrap();
        engine
            .rbac
            .create_role(Role {
                id: "reader".into(),
                name: "Reader".into(),
                allowed_tables: vec!["invoices".into()],
                can_write: false,
                can_compile_dblets: false,
                can_use_mcp: false,
            })
            .unwrap();
        engine
            .settings
            .upsert_api_key(ApiKeyRecord {
                id: "k-cors".into(),
                name: "cors-key".into(),
                key_prefix: "tsr_live_cors".into(),
                key_hash: sha256_hex("tsr_live_cors_secret"),
                role_id: "reader".into(),
                claims: HashMap::new(),
                scopes: vec!["data:read".into()],
                allowed_ips: Vec::new(),
                rate_limit_rpm: 120,
                active: true,
                created_at: Utc::now().to_rfc3339(),
            })
            .unwrap();

        // Allow http://127.0.0.1:5173 via ServerConfig and https://spa.example.com via NetworkRulesConfig
        engine
            .settings
            .save_network_rules(&crate::settings::NetworkRulesConfig {
                allowed_cidrs: Vec::new(),
                require_tls_for_remote: false,
                allowed_cors_origins: vec!["https://spa.example.com".into()],
            })
            .unwrap();

        let cfg = ServerConfig {
            cors_origins: vec!["http://127.0.0.1:5173".into()],
            ..Default::default()
        };
        let state = Arc::new(AppState::new(Arc::clone(&engine), cfg, None));
        let app = build_router(state);

        // 1. OPTIONS preflight for allowed CLI origin -> 204 + full CORS headers
        let preflight_ok = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("OPTIONS")
                    .uri("/api/v1/data/invoices")
                    .header("origin", "http://127.0.0.1:5173")
                    .header("access-control-request-method", "GET")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(preflight_ok.status(), StatusCode::NO_CONTENT);
        assert_eq!(
            preflight_ok
                .headers()
                .get("access-control-allow-origin")
                .unwrap(),
            "http://127.0.0.1:5173"
        );
        assert_eq!(preflight_ok.headers().get("vary").unwrap(), "Origin");
        assert!(preflight_ok
            .headers()
            .get("access-control-expose-headers")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("X-Total-Count"));

        // 2. GET with per-DB NetworkRules origin -> 200 + Access-Control-Allow-Origin + Expose-Headers
        let get_ok = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri("/api/v1/data/invoices")
                    .header("origin", "https://spa.example.com")
                    .header("authorization", "Bearer tsr_live_cors_secret")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(get_ok.status(), StatusCode::OK);
        assert_eq!(
            get_ok.headers().get("access-control-allow-origin").unwrap(),
            "https://spa.example.com"
        );
        assert!(get_ok
            .headers()
            .get("access-control-expose-headers")
            .is_some());

        // 3. Disallowed origin -> fail-closed (no Access-Control-Allow-Origin)
        let preflight_bad = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("OPTIONS")
                    .uri("/api/v1/data/invoices")
                    .header("origin", "https://evil.attacker")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert!(preflight_bad
            .headers()
            .get("access-control-allow-origin")
            .is_none());

        let get_bad = app
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri("/api/v1/data/invoices")
                    .header("origin", "https://evil.attacker")
                    .header("authorization", "Bearer tsr_live_cors_secret")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(get_bad.status(), StatusCode::OK);
        assert!(get_bad
            .headers()
            .get("access-control-allow-origin")
            .is_none());
    }

    #[tokio::test]
    async fn spa_jwt_auth_login_me_rls_crud_and_rate_limit() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("spa_jwt.tsr");
        let engine = Arc::new(PlaneAEngine::open(&db_path).unwrap());
        engine
            .schema
            .apply_ddl(
                "CREATE TABLE invoices (id INT PRIMARY KEY, owner TEXT NOT NULL, total REAL);",
            )
            .unwrap();
        engine
            .rbac
            .create_role(Role {
                id: "sales".into(),
                name: "Sales".into(),
                allowed_tables: vec!["invoices".into()],
                can_write: true,
                can_compile_dblets: false,
                can_use_mcp: false,
            })
            .unwrap();
        engine
            .rbac
            .upsert_policy(RlsPolicy {
                id: "pol-sales-select".into(),
                table_name: "invoices".into(),
                role_id: "sales".into(),
                operation: PolicyOp::Select,
                using_expr: "owner = :auth_uid".into(),
                check_expr: None,
                description: None,
            })
            .unwrap();
        engine
            .rbac
            .upsert_policy(RlsPolicy {
                id: "pol-sales-insert".into(),
                table_name: "invoices".into(),
                role_id: "sales".into(),
                operation: PolicyOp::Insert,
                using_expr: "owner = :auth_uid".into(),
                check_expr: Some("owner = :auth_uid".into()),
                description: None,
            })
            .unwrap();
        let alice_user = engine
            .rbac
            .create_user(
                "alice@acme.test",
                "AlicePass123!",
                "sales",
                HashMap::new(),
                false,
            )
            .unwrap();
        let bob_user = engine
            .rbac
            .create_user(
                "bob@acme.test",
                "BobPass123!",
                "sales",
                HashMap::new(),
                false,
            )
            .unwrap();

        let state = Arc::new(AppState::new(
            Arc::clone(&engine),
            ServerConfig::default(),
            None,
        ));
        let app = build_router(state);

        // 1. Login as Alice
        let login_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/auth/login")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"email":"alice@acme.test","password":"AlicePass123!"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(login_resp.status(), StatusCode::OK);
        let login_json: JsonValue =
            serde_json::from_slice(&login_resp.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        let alice_jwt = login_json["access_token"].as_str().unwrap().to_string();
        assert!(alice_jwt.starts_with("tsr_jwt_"));
        assert_eq!(login_json["token_type"], "Bearer");
        assert_eq!(login_json["expires_in"], 3600);
        assert_eq!(login_json["user"]["email"], "alice@acme.test");

        // 2. GET /api/v1/auth/me with Alice's JWT
        let me_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri("/api/v1/auth/me")
                    .header("authorization", format!("Bearer {alice_jwt}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(me_resp.status(), StatusCode::OK);
        let me_json: JsonValue =
            serde_json::from_slice(&me_resp.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert_eq!(me_json["auth_type"], "jwt");
        assert_eq!(me_json["user"]["email"], "alice@acme.test");
        assert_eq!(me_json["allowed_tables"], json!(["invoices"]));

        // 3. RLS-enforced CRUD: Alice inserts her own invoice (201) and is blocked from inserting Bob's (403)
        let insert_alice = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/data/invoices")
                    .header("authorization", format!("Bearer {alice_jwt}"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({"id": 1, "owner": alice_user.id, "total": 100.0}).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(insert_alice.status(), StatusCode::CREATED);

        let insert_bob_as_alice = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/data/invoices")
                    .header("authorization", format!("Bearer {alice_jwt}"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({"id": 2, "owner": bob_user.id, "total": 200.0}).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(insert_bob_as_alice.status(), StatusCode::FORBIDDEN);

        // Login as Bob and insert Bob's row, then verify Alice only sees her own row
        let bob_login = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/auth/login")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"email":"bob@acme.test","password":"BobPass123!"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        let bob_json: JsonValue =
            serde_json::from_slice(&bob_login.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        let bob_jwt = bob_json["access_token"].as_str().unwrap().to_string();

        let insert_bob = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/data/invoices")
                    .header("authorization", format!("Bearer {bob_jwt}"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({"id": 2, "owner": bob_user.id, "total": 200.0}).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(insert_bob.status(), StatusCode::CREATED);

        let list_alice = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri("/api/v1/data/invoices")
                    .header("authorization", format!("Bearer {alice_jwt}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(list_alice.status(), StatusCode::OK);
        let list_json: JsonValue =
            serde_json::from_slice(&list_alice.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        let rows = list_json["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["owner"], alice_user.id);

        // 4. Tampered JWT rejected with 401
        let tampered_jwt = format!("{alice_jwt}tamper");
        let bad_me = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri("/api/v1/auth/me")
                    .header("authorization", format!("Bearer {tampered_jwt}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(bad_me.status(), StatusCode::UNAUTHORIZED);

        // 5. Rate limiting on repeated wrong passwords -> 429 on 11th attempt
        for i in 0..11 {
            let mut req = Request::builder()
                .method("POST")
                .uri("/api/v1/auth/login")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"email":"ratelimit@acme.test","password":"wrong"}"#,
                ))
                .unwrap();
            req.extensions_mut()
                .insert(axum::extract::ConnectInfo(std::net::SocketAddr::from((
                    [10, 0, 0, 50],
                    12345,
                ))));
            let resp = app.clone().oneshot(req).await.unwrap();
            if i < 10 {
                assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
            } else {
                assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
            }
        }
    }

    #[tokio::test]
    async fn api_dblet_and_compile_return_ui_spec_and_rendered_html_with_rls() {
        use crate::ai::MockInferenceProvider;

        let dir = tempfile::tempdir().unwrap();
        let engine = Arc::new(PlaneAEngine::open(dir.path().join("compile_api.tsr")).unwrap());
        engine
            .schema
            .apply_ddl(
                "CREATE TABLE invoices (id TEXT PRIMARY KEY, owner_id TEXT NOT NULL, amount REAL NOT NULL, status TEXT NOT NULL)",
            )
            .unwrap();
        engine
            .rbac
            .create_role(Role {
                id: "finance_mgr".into(),
                name: "Finance Manager".into(),
                allowed_tables: vec!["invoices".into()],
                can_write: true,
                can_compile_dblets: true,
                can_use_mcp: false,
            })
            .unwrap();
        let alice = engine
            .rbac
            .create_user(
                "alice@acme.test",
                "AlicePass123!",
                "finance_mgr",
                HashMap::new(),
                false,
            )
            .unwrap();
        engine
            .rbac
            .upsert_policy(RlsPolicy {
                id: "pol-inv-self".into(),
                table_name: "invoices".into(),
                operation: PolicyOp::Select,
                role_id: "finance_mgr".into(),
                using_expr: "owner_id = :auth_uid".into(),
                check_expr: None,
                description: None,
            })
            .unwrap();

        let admin_claims = SessionClaims {
            user_id: "admin".into(),
            email: "admin@acme.test".into(),
            role_id: "admin".into(),
            is_admin: true,
            custom: HashMap::new(),
        };
        engine
            .mutate(
                &admin_claims,
                MutationRequest {
                    table: "invoices".into(),
                    op: MutationOp::Insert,
                    row: RowMap::from([
                        ("id".into(), json!("inv-a")),
                        ("owner_id".into(), json!(alice.id)),
                        ("amount".into(), json!(450.0)),
                        ("status".into(), json!("pending")),
                    ]),
                    primary_key: None,
                },
            )
            .unwrap();
        engine
            .mutate(
                &admin_claims,
                MutationRequest {
                    table: "invoices".into(),
                    op: MutationOp::Insert,
                    row: RowMap::from([
                        ("id".into(), json!("inv-b")),
                        ("owner_id".into(), json!("other-user")),
                        ("amount".into(), json!(999.0)),
                        ("status".into(), json!("overdue")),
                    ]),
                    primary_key: None,
                },
            )
            .unwrap();

        let mock_ai = Arc::new(MockInferenceProvider::with_scripted_drafts(vec![
            crate::contracts::CompiledDbletDraft {
                slug: "unpaid-invoices-api".into(),
                title: "Unpaid Invoices".into(),
                bound_sql: "SELECT id, amount, status FROM invoices WHERE status != 'paid'".into(),
                html_template: "<article class=\"tsr-card\"><h2>Unpaid Invoices</h2><table><thead><tr><th>ID</th><th>Amount</th><th>Status</th></tr></thead><tbody>{% for r in rows %}<tr><td>{{ r.id }}</td><td>{{ r.amount }}</td><td><span class=\"tsr-badge\" data-status=\"{{ r.status }}\">{{ r.status }}</span></td></tr>{% endfor %}</tbody></table></article>".into(),
            },
        ]));
        let state = Arc::new(AppState::new(
            Arc::clone(&engine),
            ServerConfig::default(),
            Some(mock_ai),
        ));
        let app = build_router(state);

        // Login Alice to obtain Bearer JWT
        let login_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/auth/login")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"email":"alice@acme.test","password":"AlicePass123!"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(login_resp.status(), StatusCode::OK);
        let login_json: JsonValue =
            serde_json::from_slice(&login_resp.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        let jwt = login_json["access_token"].as_str().unwrap().to_string();

        // 1. First POST /api/v1/compile compiles via Plane B & caches DBlet, enforcing RLS
        let compile1 = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/compile")
                    .header("authorization", format!("Bearer {jwt}"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"prompt":"Show all unpaid invoices","mode":"view","include_spec":true,"include_html":true}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(compile1.status(), StatusCode::OK);
        let c1_json: JsonValue =
            serde_json::from_slice(&compile1.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert_eq!(c1_json["cache_hit"], json!(false));
        assert!(c1_json["rendered_html"].as_str().unwrap().contains("inv-a"));
        assert!(!c1_json["rendered_html"].as_str().unwrap().contains("inv-b"));
        assert_eq!(c1_json["ui_spec"]["kind"], json!("table"));
        let slug = c1_json["slug"].as_str().unwrap().to_string();

        // 2. Second POST /api/v1/compile hits cache (<5ms, 0 LLM tokens)
        let compile2 = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/compile")
                    .header("authorization", format!("Bearer {jwt}"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"prompt":"Show all unpaid invoices","mode":"view","include_spec":true,"include_html":false}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(compile2.status(), StatusCode::OK);
        let c2_json: JsonValue =
            serde_json::from_slice(&compile2.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert_eq!(c2_json["cache_hit"], json!(true));
        assert!(c2_json.get("rendered_html").is_none());

        // 3. GET /api/v1/dblets/{slug}?include_html=true&include_spec=true returns both
        let dblet_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!(
                        "/api/v1/dblets/{slug}?include_html=true&include_spec=true"
                    ))
                    .header("authorization", format!("Bearer {jwt}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(dblet_resp.status(), StatusCode::OK);
        let d_json: JsonValue =
            serde_json::from_slice(&dblet_resp.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert!(d_json["rendered_html"].as_str().unwrap().contains("inv-a"));
        assert!(!d_json["rendered_html"].as_str().unwrap().contains("inv-b"));
        assert_eq!(d_json["ui_spec"]["kind"], json!("table"));

        // 4. API key without `ai:ask` scope is blocked from /api/v1/compile -> 403
        let read_only_key = "tsr_live_rokey_0123456789abcdef";
        engine
            .settings
            .upsert_api_key(ApiKeyRecord {
                id: "ro-key".into(),
                name: "RO Key".into(),
                key_prefix: "tsr_live_rokey".into(),
                key_hash: sha256_hex(read_only_key),
                role_id: "finance_mgr".into(),
                claims: HashMap::new(),
                scopes: vec!["data:read".into(), "dblets:read".into()],
                allowed_ips: Vec::new(),
                rate_limit_rpm: 60,
                active: true,
                created_at: "2026-01-01T00:00:00Z".into(),
            })
            .unwrap();
        let forbidden = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/compile")
                    .header("authorization", format!("Bearer {read_only_key}"))
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"prompt":"Show all unpaid invoices"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(forbidden.status(), StatusCode::FORBIDDEN);
    }
}
