//! ITEM-08: HTTP Object Storage Endpoints (`/api/v1/storage/*`, `/storage/v1/signed/*`,
//! `/storage/v1/public/*`) and Admin Bucket Management UI (`/_admin/storage`).
//!
//! Security Guarantees:
//! - Every object download response sets mandatory Anti-XSS headers:
//!   `X-Content-Type-Options: nosniff`,
//!   `Content-Security-Policy: default-src 'none'; sandbox`,
//!   and `Content-Disposition: attachment; filename="<sanitized>"` for active/dangerous or
//!   non-passive MIME types (especially `text/html`, `image/svg+xml`, JS, XML, or sniffed HTML/SVG).
//! - Private buckets NEVER serve via `/storage/v1/public/*` (`403 Forbidden`).
//! - Signed URLs verify `(db, bucket, normalized_path, exp)` HMAC-SHA256 in constant time.
//! - Admin UI is strictly Admin-gated and Gate 3.6 CSP-compliant (zero inline script/style/on*).

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{FromRequest, Multipart, Path, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::Json;
use axum_extra::extract::CookieJar;
use serde::Deserialize;
use serde_json::json;

use crate::contracts::SessionClaims;
use crate::query::PlaneAEngine;
use crate::server::admin_html::render_admin_nav;
use crate::server::api_v1::{extract_api_auth_for_engine, resolve_client_ip, PeerIp};
use crate::server::handlers::require_admin;
use crate::server::html::escape_html;
use crate::server::network::IpAllowlist;
use crate::server::session::SESSION_COOKIE_NAME;
use crate::server::AppState;
use crate::storage::{
    sanitize_download_filename, should_force_attachment, BucketConfig, BucketUsageSummary,
    StorageOpError, StoredObjectMeta, DEFAULT_MAX_FILE_BYTES, DEFAULT_QUOTA_BYTES,
    DEFAULT_SIGNED_URL_TTL_SECS,
};

/// Strict sandbox CSP forced on EVERY downloaded storage object so active payloads
/// (`text/html`, `image/svg+xml`, JS) can NEVER execute in Tessera's origin.
pub const STORAGE_DOWNLOAD_CSP: &str = "default-src 'none'; sandbox";

/// Hard HTTP upload body cap on storage upload routes (`64 MB`); per-bucket `max_file_bytes`
/// and `quota_bytes` enforce finer limits with `413 Payload Too Large`.
pub const MAX_STORAGE_HTTP_BODY_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Deserialize, Default)]
pub struct StorageQueryParams {
    #[serde(default)]
    pub db: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub prefix: Option<String>,
    #[serde(default)]
    pub exp: Option<i64>,
    #[serde(default)]
    pub sig: Option<String>,
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default)]
    pub format: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
pub struct SignUrlRequest {
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub expires_in: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct CreateBucketJson {
    name: String,
    #[serde(default, alias = "public")]
    is_public: bool,
    #[serde(default)]
    max_file_bytes: Option<u64>,
    #[serde(default, alias = "max_bucket_bytes")]
    quota_bytes: Option<u64>,
    #[serde(default)]
    allowed_mime_types: Vec<String>,
    #[serde(default)]
    read_roles: Vec<String>,
    #[serde(default)]
    write_roles: Vec<String>,
}

fn resolve_target_engine(
    state: &Arc<AppState>,
    db_param: Option<&str>,
) -> Result<Arc<PlaneAEngine>, Response> {
    match db_param.map(str::trim).filter(|s| !s.is_empty()) {
        Some(name) => state
            .db_registry
            .resolve(Some(name))
            .map(|(_, engine, _)| engine)
            .map_err(|e| {
                (
                    StatusCode::NOT_FOUND,
                    Json(json!({ "error": format!("Database '{name}' not found: {e}") })),
                )
                    .into_response()
            }),
        None => Ok(Arc::clone(&state.engine)),
    }
}

fn storage_error_response(err: StorageOpError) -> Response {
    let (status, code) = match &err {
        StorageOpError::InvalidInput(_) => (StatusCode::BAD_REQUEST, "ERR_INVALID_INPUT"),
        StorageOpError::Forbidden(_) => (StatusCode::FORBIDDEN, "ERR_FORBIDDEN"),
        StorageOpError::NotFound(_) => (StatusCode::NOT_FOUND, "ERR_NOT_FOUND"),
        StorageOpError::PayloadTooLarge(_) => {
            (StatusCode::PAYLOAD_TOO_LARGE, "ERR_PAYLOAD_TOO_LARGE")
        }
        StorageOpError::UnsupportedMediaType(_) => (
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "ERR_UNSUPPORTED_MEDIA_TYPE",
        ),
        StorageOpError::Internal(_) => (StatusCode::INTERNAL_SERVER_ERROR, "ERR_STORAGE"),
    };
    let msg = match err {
        StorageOpError::Internal(_) => "Internal storage error".to_string(),
        other => other.to_string(),
    };
    (status, Json(json!({ "code": code, "error": msg }))).into_response()
}

fn authenticate_storage_caller(
    engine: &PlaneAEngine,
    jwt_secret: &[u8; 32],
    headers: &HeaderMap,
    peer_ip: Option<std::net::IpAddr>,
    trust_proxy_headers: bool,
    jar: &CookieJar,
    accepted_scopes: &[&str],
) -> Result<SessionClaims, Response> {
    if headers.contains_key(header::AUTHORIZATION) {
        let (_key, claims) = extract_api_auth_for_engine(
            engine,
            jwt_secret,
            headers,
            peer_ip,
            trust_proxy_headers,
            accepted_scopes,
        )?;
        return Ok(claims);
    }

    if let Some(cookie) = jar.get(SESSION_COOKIE_NAME) {
        if let Some(claims) = engine.rbac.validate_session(cookie.value()) {
            let net_rules = engine.settings.get_network_rules().unwrap_or_default();
            if !net_rules.allowed_cidrs.is_empty() {
                let ip = resolve_client_ip(peer_ip, headers, trust_proxy_headers);
                let allowed = ip
                    .and_then(|addr| {
                        IpAllowlist::parse_list(&net_rules.allowed_cidrs)
                            .ok()
                            .map(|allow| allow.is_allowed(addr))
                    })
                    .unwrap_or(false);
                if !allowed {
                    return Err((
                        StatusCode::FORBIDDEN,
                        Json(json!({ "error": "Client IP is not in this database's allowlist" })),
                    )
                        .into_response());
                }
            }
            return Ok(claims);
        }
    }

    Err((
        StatusCode::UNAUTHORIZED,
        Json(json!({
            "error": "Missing or invalid authentication. Provide 'Authorization: Bearer <key>' or a valid session cookie."
        })),
    )
        .into_response())
}

fn authenticate_storage_optional(
    engine: &PlaneAEngine,
    jwt_secret: &[u8; 32],
    headers: &HeaderMap,
    peer_ip: Option<std::net::IpAddr>,
    trust_proxy_headers: bool,
    jar: &CookieJar,
    accepted_scopes: &[&str],
) -> Result<Option<SessionClaims>, Response> {
    if headers.contains_key(header::AUTHORIZATION) || jar.get(SESSION_COOKIE_NAME).is_some() {
        authenticate_storage_caller(
            engine,
            jwt_secret,
            headers,
            peer_ip,
            trust_proxy_headers,
            jar,
            accepted_scopes,
        )
        .map(Some)
    } else {
        Ok(None)
    }
}

fn decode_path_candidate(raw: &str) -> String {
    let trimmed = raw.trim();
    urlencoding::decode(trimmed)
        .map(|cow| cow.into_owned())
        .unwrap_or_else(|_| trimmed.to_string())
}

fn build_download_response(
    meta: &StoredObjectMeta,
    payload: Vec<u8>,
    is_public: bool,
    req_headers: &HeaderMap,
) -> Response {
    let etag_value = format!("\"{}\"", meta.sha256_hex);
    let cache_ctrl = if is_public {
        "public, max-age=60"
    } else {
        "private, max-age=60"
    };

    if let Some(inm) = req_headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
    {
        let matches = inm
            .split(',')
            .map(str::trim)
            .any(|tag| tag == etag_value || tag == meta.sha256_hex || tag == "*");
        if matches {
            let mut resp = StatusCode::NOT_MODIFIED.into_response();
            let h = resp.headers_mut();
            if let Ok(v) = HeaderValue::from_str(&etag_value) {
                h.insert(header::ETAG, v);
            }
            h.insert(
                HeaderName::from_static("x-content-type-options"),
                HeaderValue::from_static("nosniff"),
            );
            h.insert(
                header::CONTENT_SECURITY_POLICY,
                HeaderValue::from_static(STORAGE_DOWNLOAD_CSP),
            );
            h.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache_ctrl));
            return resp;
        }
    }

    let safe_name = sanitize_download_filename(&meta.path);
    let disposition = if should_force_attachment(&meta.content_type, &payload) {
        format!("attachment; filename=\"{safe_name}\"")
    } else {
        format!("inline; filename=\"{safe_name}\"")
    };

    let mut resp = (StatusCode::OK, payload).into_response();
    let h = resp.headers_mut();
    if let Ok(v) = HeaderValue::from_str(&meta.content_type) {
        h.insert(header::CONTENT_TYPE, v);
    } else {
        h.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/octet-stream"),
        );
    }
    if let Ok(v) = HeaderValue::from_str(&etag_value) {
        h.insert(header::ETAG, v);
    }
    if let Ok(v) = HeaderValue::from_str(&disposition) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    h.insert(
        HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(STORAGE_DOWNLOAD_CSP),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache_ctrl));
    resp
}

// ============================================================================
// Object Upload / Download / List / Delete / Sign HTTP Handlers
// ============================================================================

/// `POST /api/v1/storage/{bucket}/upload` — Authenticated upload (multipart or raw binary;
/// path supplied via `?path=`, `X-Object-Path`, multipart `path` field, or multipart filename).
pub async fn api_storage_upload_named(
    State(state): State<Arc<AppState>>,
    Path(bucket): Path<String>,
    Query(query): Query<StorageQueryParams>,
    jar: CookieJar,
    req: Request,
) -> Response {
    handle_upload(state, bucket, None, query, jar, req).await
}

/// `POST /api/v1/storage/{bucket}/{*path}` — Authenticated direct-path upload (raw or multipart).
pub async fn api_storage_upload_path(
    State(state): State<Arc<AppState>>,
    Path((bucket, raw_path)): Path<(String, String)>,
    Query(query): Query<StorageQueryParams>,
    jar: CookieJar,
    req: Request,
) -> Response {
    handle_upload(state, bucket, Some(raw_path), query, jar, req).await
}

async fn handle_upload(
    state: Arc<AppState>,
    bucket: String,
    route_path: Option<String>,
    query: StorageQueryParams,
    jar: CookieJar,
    req: Request,
) -> Response {
    let engine = match resolve_target_engine(&state, query.db.as_deref()) {
        Ok(e) => e,
        Err(resp) => return resp,
    };
    let headers = req.headers().clone();
    let peer_ip = req
        .extensions()
        .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        .map(|ci| ci.0.ip());
    let claims = match authenticate_storage_caller(
        &engine,
        &state.jwt_secret,
        &headers,
        peer_ip,
        state.config.trust_proxy_headers,
        &jar,
        &["storage:write", "data:write"],
    ) {
        Ok(c) => c,
        Err(resp) => return resp,
    };

    let content_type_hdr = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream")
        .to_string();
    let header_path = headers
        .get("x-object-path")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);

    let (object_path, payload, media_type) = if content_type_hdr
        .to_ascii_lowercase()
        .starts_with("multipart/form-data")
    {
        let mut mp = match Multipart::from_request(req, &state).await {
            Ok(m) => m,
            Err(e) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": format!("Invalid multipart upload: {e}") })),
                )
                    .into_response();
            }
        };
        let mut form_path: Option<String> = None;
        let mut file_name: Option<String> = None;
        let mut file_ct: Option<String> = None;
        let mut file_bytes: Option<Vec<u8>> = None;

        while let Ok(Some(field)) = mp.next_field().await {
            let fname = field.name().unwrap_or("").to_string();
            if fname == "path" {
                if let Ok(txt) = field.text().await {
                    if !txt.trim().is_empty() {
                        form_path = Some(txt);
                    }
                }
            } else if file_bytes.is_none() {
                file_name = field.file_name().map(str::to_string);
                file_ct = field.content_type().map(str::to_string);
                match field.bytes().await {
                    Ok(b) => file_bytes = Some(b.to_vec()),
                    Err(e) => {
                        return (
                            StatusCode::BAD_REQUEST,
                            Json(json!({ "error": format!("Failed to read multipart file: {e}") })),
                        )
                            .into_response();
                    }
                }
            }
        }

        let Some(bytes) = file_bytes else {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "Multipart upload missing file field" })),
            )
                .into_response();
        };
        let resolved_path = route_path
            .or(query.path)
            .or(header_path)
            .or(form_path)
            .or(file_name)
            .unwrap_or_default();
        let ct = file_ct.unwrap_or_else(|| "application/octet-stream".to_string());
        (decode_path_candidate(&resolved_path), bytes, ct)
    } else {
        let bytes = match Bytes::from_request(req, &state).await {
            Ok(b) => b.to_vec(),
            Err(e) => {
                return (
                    StatusCode::PAYLOAD_TOO_LARGE,
                    Json(json!({ "error": format!("Upload body rejected: {e}") })),
                )
                    .into_response();
            }
        };
        let resolved_path = route_path
            .or(query.path)
            .or(header_path)
            .unwrap_or_default();
        (
            decode_path_candidate(&resolved_path),
            bytes,
            content_type_hdr,
        )
    };

    match engine
        .buckets
        .put_object(&bucket, &object_path, &payload, &media_type, &claims)
    {
        Ok(meta) => (
            StatusCode::CREATED,
            Json(json!({
                "status": "ok",
                "object": meta,
            })),
        )
            .into_response(),
        Err(err) => storage_error_response(err),
    }
}

/// `GET /api/v1/storage/{bucket}` and `GET /api/v1/storage/{bucket}/list` — Lists objects in bucket.
pub async fn api_storage_list(
    State(state): State<Arc<AppState>>,
    Path(bucket): Path<String>,
    Query(query): Query<StorageQueryParams>,
    peer: PeerIp,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    let engine = match resolve_target_engine(&state, query.db.as_deref()) {
        Ok(e) => e,
        Err(resp) => return resp,
    };

    let bucket_cfg = match engine.buckets.get_bucket(&bucket) {
        Ok(b) => b,
        Err(err) => return storage_error_response(err),
    };

    let claims = if bucket_cfg.is_public {
        match authenticate_storage_optional(
            &engine,
            &state.jwt_secret,
            &headers,
            peer.0,
            state.config.trust_proxy_headers,
            &jar,
            &["storage:read", "data:read"],
        ) {
            Ok(c) => c,
            Err(resp) => return resp,
        }
    } else {
        match authenticate_storage_caller(
            &engine,
            &state.jwt_secret,
            &headers,
            peer.0,
            state.config.trust_proxy_headers,
            &jar,
            &["storage:read", "data:read"],
        ) {
            Ok(c) => Some(c),
            Err(resp) => return resp,
        }
    };

    match engine
        .buckets
        .list_objects(&bucket, query.prefix.as_deref(), claims.as_ref())
    {
        Ok(objects) => (
            StatusCode::OK,
            Json(json!({
                "bucket": bucket_cfg.name,
                "is_public": bucket_cfg.is_public,
                "count": objects.len(),
                "objects": objects,
            })),
        )
            .into_response(),
        Err(err) => storage_error_response(err),
    }
}

/// `GET /api/v1/storage/{bucket}/object/{*path}` and `GET /api/v1/storage/{bucket}/{*path}` —
/// Downloads an object (accepts valid signed token `?exp=&sig=`/`?exp=&token=`, authenticated caller,
/// or anonymous access on public buckets) with mandatory Anti-XSS headers & `ETag`/`304`.
pub async fn api_storage_download(
    State(state): State<Arc<AppState>>,
    Path((bucket, raw_path)): Path<(String, String)>,
    Query(query): Query<StorageQueryParams>,
    peer: PeerIp,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    let engine = match resolve_target_engine(&state, query.db.as_deref()) {
        Ok(e) => e,
        Err(resp) => return resp,
    };
    let path = decode_path_candidate(&raw_path);

    let bucket_cfg = match engine.buckets.get_bucket(&bucket) {
        Ok(b) => b,
        Err(err) => return storage_error_response(err),
    };

    // Check optional signed URL query params first (`?exp=&sig=` or `?exp=&token=`)
    let signed_sig = query.sig.as_deref().or(query.token.as_deref());
    if let Some(sig) = signed_sig {
        let Some(exp) = query.exp else {
            return storage_error_response(StorageOpError::Forbidden(
                "Signed URL missing 'exp' parameter".into(),
            ));
        };
        if let Err(err) = engine
            .buckets
            .verify_signed_token(&bucket_cfg.name, &path, exp, sig)
        {
            return storage_error_response(err);
        }
        return match engine
            .buckets
            .get_object(&bucket_cfg.name, &path, None, true)
        {
            Ok((meta, payload)) => {
                build_download_response(&meta, payload, bucket_cfg.is_public, &headers)
            }
            Err(err) => storage_error_response(err),
        };
    }

    let claims = if bucket_cfg.is_public {
        match authenticate_storage_optional(
            &engine,
            &state.jwt_secret,
            &headers,
            peer.0,
            state.config.trust_proxy_headers,
            &jar,
            &["storage:read", "data:read"],
        ) {
            Ok(c) => c,
            Err(resp) => return resp,
        }
    } else {
        match authenticate_storage_caller(
            &engine,
            &state.jwt_secret,
            &headers,
            peer.0,
            state.config.trust_proxy_headers,
            &jar,
            &["storage:read", "data:read"],
        ) {
            Ok(c) => Some(c),
            Err(resp) => return resp,
        }
    };

    match engine
        .buckets
        .get_object(&bucket_cfg.name, &path, claims.as_ref(), false)
    {
        Ok((meta, payload)) => {
            build_download_response(&meta, payload, bucket_cfg.is_public, &headers)
        }
        Err(err) => storage_error_response(err),
    }
}

/// `DELETE /api/v1/storage/{bucket}/object/{*path}` and `DELETE /api/v1/storage/{bucket}/{*path}` —
/// Deletes an object (owner or Admin only) and atomically GCs unreferenced 256 KB chunks.
pub async fn api_storage_delete(
    State(state): State<Arc<AppState>>,
    Path((bucket, raw_path)): Path<(String, String)>,
    Query(query): Query<StorageQueryParams>,
    peer: PeerIp,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    let engine = match resolve_target_engine(&state, query.db.as_deref()) {
        Ok(e) => e,
        Err(resp) => return resp,
    };
    let claims = match authenticate_storage_caller(
        &engine,
        &state.jwt_secret,
        &headers,
        peer.0,
        state.config.trust_proxy_headers,
        &jar,
        &["storage:write", "data:write"],
    ) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    let path = decode_path_candidate(&raw_path);

    match engine.buckets.delete_object(&bucket, &path, &claims) {
        Ok(true) => (
            StatusCode::OK,
            Json(json!({ "status": "deleted", "bucket": bucket, "path": path })),
        )
            .into_response(),
        Ok(false) => storage_error_response(StorageOpError::NotFound(format!(
            "Object '{bucket}/{path}' not found"
        ))),
        Err(err) => storage_error_response(err),
    }
}

/// `POST /api/v1/storage/{bucket}/sign` — Signs `{ path, expires_in }` from JSON body.
pub async fn api_storage_sign_body(
    State(state): State<Arc<AppState>>,
    Path(bucket): Path<String>,
    Query(query): Query<StorageQueryParams>,
    peer: PeerIp,
    headers: HeaderMap,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    let req: SignUrlRequest = if body.is_empty() {
        SignUrlRequest::default()
    } else {
        match serde_json::from_slice(&body) {
            Ok(r) => r,
            Err(e) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": format!("Invalid sign request JSON: {e}") })),
                )
                    .into_response();
            }
        }
    };
    let path = req.path.or(query.path.clone()).unwrap_or_default();
    handle_sign(
        state,
        bucket,
        path,
        req.expires_in,
        query.db,
        peer.0,
        headers,
        jar,
    )
    .await
}

/// `POST /api/v1/storage/{bucket}/sign/{*path}` — Signs explicit object path directly.
pub async fn api_storage_sign_path(
    State(state): State<Arc<AppState>>,
    Path((bucket, raw_path)): Path<(String, String)>,
    Query(query): Query<StorageQueryParams>,
    peer: PeerIp,
    headers: HeaderMap,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    let req: SignUrlRequest = if body.is_empty() {
        SignUrlRequest::default()
    } else {
        serde_json::from_slice(&body).unwrap_or_default()
    };
    handle_sign(
        state,
        bucket,
        raw_path,
        req.expires_in,
        query.db,
        peer.0,
        headers,
        jar,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn handle_sign(
    state: Arc<AppState>,
    bucket: String,
    raw_path: String,
    expires_in: Option<u64>,
    db_param: Option<String>,
    peer_ip: Option<std::net::IpAddr>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    let engine = match resolve_target_engine(&state, db_param.as_deref()) {
        Ok(e) => e,
        Err(resp) => return resp,
    };
    let claims = match authenticate_storage_caller(
        &engine,
        &state.jwt_secret,
        &headers,
        peer_ip,
        state.config.trust_proxy_headers,
        &jar,
        &["storage:read", "data:read"],
    ) {
        Ok(c) => c,
        Err(resp) => return resp,
    };

    let path = decode_path_candidate(&raw_path);
    let ttl = expires_in.unwrap_or(DEFAULT_SIGNED_URL_TTL_SECS);
    match engine
        .buckets
        .issue_signed_token(&bucket, &path, ttl, &claims)
    {
        Ok(tok) => {
            let db_suffix = db_param
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|d| format!("&db={}", urlencoding::encode(d)))
                .unwrap_or_default();
            let signed_url = format!(
                "/storage/v1/signed/{}/{}?exp={}&sig={}{}",
                tok.bucket, tok.path, tok.exp, tok.sig, db_suffix
            );
            let object_url = format!(
                "/api/v1/storage/{}/object/{}?exp={}&token={}{}",
                tok.bucket, tok.path, tok.exp, tok.sig, db_suffix
            );
            (
                StatusCode::OK,
                Json(json!({
                    "signed_url": signed_url,
                    "object_url": object_url,
                    "bucket": tok.bucket,
                    "path": tok.path,
                    "exp": tok.exp,
                    "expires_at": tok.expires_at,
                    "sig": tok.sig,
                    "token": tok.sig,
                })),
            )
                .into_response()
        }
        Err(err) => storage_error_response(err),
    }
}

/// `GET /storage/v1/signed/{bucket}/{*path}?exp=<ts>&sig=<hex>` — Stateless constant-time HMAC
/// download endpoint (zero session cookie required; rejects missing, expired, or tampered tokens).
pub async fn public_storage_signed_download(
    State(state): State<Arc<AppState>>,
    Path((bucket, raw_path)): Path<(String, String)>,
    Query(query): Query<StorageQueryParams>,
    headers: HeaderMap,
) -> Response {
    let engine = match resolve_target_engine(&state, query.db.as_deref()) {
        Ok(e) => e,
        Err(resp) => return resp,
    };
    let path = decode_path_candidate(&raw_path);
    let Some(exp) = query.exp else {
        return storage_error_response(StorageOpError::Forbidden(
            "Missing 'exp' parameter on signed URL".into(),
        ));
    };
    let Some(sig) = query.sig.as_deref().or(query.token.as_deref()) else {
        return storage_error_response(StorageOpError::Forbidden(
            "Missing 'sig' parameter on signed URL".into(),
        ));
    };

    if let Err(err) = engine.buckets.verify_signed_token(&bucket, &path, exp, sig) {
        return storage_error_response(err);
    }

    match engine.buckets.get_object(&bucket, &path, None, true) {
        Ok((meta, payload)) => build_download_response(&meta, payload, false, &headers),
        Err(err) => storage_error_response(err),
    }
}

/// `GET /storage/v1/public/{bucket}/{*path}` — Anonymous download strictly for `is_public == true`
/// buckets; private buckets are ALWAYS rejected with `403 Forbidden`.
pub async fn public_storage_download(
    State(state): State<Arc<AppState>>,
    Path((bucket, raw_path)): Path<(String, String)>,
    Query(query): Query<StorageQueryParams>,
    headers: HeaderMap,
) -> Response {
    let engine = match resolve_target_engine(&state, query.db.as_deref()) {
        Ok(e) => e,
        Err(resp) => return resp,
    };
    let path = decode_path_candidate(&raw_path);

    let bucket_cfg = match engine.buckets.get_bucket(&bucket) {
        Ok(b) => b,
        Err(err) => return storage_error_response(err),
    };
    if !bucket_cfg.is_public {
        return storage_error_response(StorageOpError::Forbidden(format!(
            "Bucket '{}' is private and cannot be accessed via /storage/v1/public",
            bucket_cfg.name
        )));
    }

    match engine
        .buckets
        .get_object(&bucket_cfg.name, &path, None, false)
    {
        Ok((meta, payload)) => build_download_response(&meta, payload, true, &headers),
        Err(err) => storage_error_response(err),
    }
}

// ============================================================================
// Admin UI & API (`/_admin/storage`, `/_admin/storage/buckets`) — Gate 3.6 CSP
// ============================================================================

fn wants_json(headers: &HeaderMap, format_param: Option<&str>) -> bool {
    if format_param
        .map(|f| f.eq_ignore_ascii_case("json"))
        .unwrap_or(false)
    {
        return true;
    }
    headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_ascii_lowercase().contains("application/json"))
        .unwrap_or(false)
}

fn parse_form_body(body: &[u8]) -> HashMap<String, String> {
    let mut map = HashMap::new();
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
            map.insert(k.into_owned(), v.into_owned());
        }
    }
    map
}

fn split_csv_list(raw: Option<&String>) -> Vec<String> {
    raw.map(|s| {
        s.split(',')
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty())
            .collect()
    })
    .unwrap_or_default()
}

fn render_admin_storage_html(
    summaries: &[BucketUsageSummary],
    chunk_count: usize,
    flash: Option<&str>,
    error: Option<&str>,
) -> String {
    let sidebar = render_admin_nav("admin");
    let flash_html = flash
        .map(|m| format!("<div class=\"tsr-alert\">{}</div>\n", escape_html(m)))
        .unwrap_or_default();
    let err_html = error
        .map(|m| {
            format!(
                "<div class=\"tsr-alert tsr-alert-error\">{}</div>\n",
                escape_html(m)
            )
        })
        .unwrap_or_default();

    let mut rows_html = String::new();
    if summaries.is_empty() {
        rows_html.push_str(
            "<tr><td colspan=\"7\">No object storage buckets created for this database yet.</td></tr>",
        );
    } else {
        for s in summaries {
            let b = &s.bucket;
            let vis_badge = if b.is_public {
                "<span class=\"tsr-badge\" data-status=\"active\">Public</span>"
            } else {
                "<span class=\"tsr-badge\" data-status=\"pending\">Private</span>"
            };
            let mimes = if b.allowed_mime_types.is_empty() {
                "Any safe MIME".to_string()
            } else {
                b.allowed_mime_types.join(", ")
            };
            let roles = format!(
                "R: {} / W: {}",
                if b.read_roles.is_empty() {
                    "owner/admin".to_string()
                } else {
                    b.read_roles.join(",")
                },
                if b.write_roles.is_empty() {
                    "authenticated".to_string()
                } else {
                    b.write_roles.join(",")
                }
            );
            rows_html.push_str(&format!(
                "<tr><td><code>{}</code></td><td>{}</td><td>{}</td><td>{} / {} B</td><td>{} B</td><td>{}<br><small>{}</small></td><td>\
                 <form method=\"post\" action=\"/_admin/storage/buckets/{}/toggle\"><button class=\"tsr-btn\" type=\"submit\">Toggle Visibility</button></form> \
                 <form method=\"post\" action=\"/_admin/storage/buckets/{}/delete\"><button class=\"tsr-btn\" type=\"submit\">Delete</button></form>\
                 </td></tr>\n",
                escape_html(&b.name),
                vis_badge,
                s.object_count,
                s.used_bytes,
                b.quota_bytes,
                b.max_file_bytes,
                escape_html(&mimes),
                escape_html(&roles),
                escape_html(&b.name),
                escape_html(&b.name),
            ));
        }
    }

    format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>Object Storage Buckets - Tessera Admin</title>\n\
         <link rel=\"stylesheet\" href=\"/assets/tessera.css\">\n\
         <link rel=\"stylesheet\" href=\"/assets/theme.css\">\n\
         </head>\n<body>\n<div class=\"tsr-shell\">\n{sidebar}\n\
         <main class=\"tsr-main\">\n\
         <header class=\"tsr-topbar\"><div><h1>Per-DB Object Storage Buckets</h1>\
         <p class=\"tsr-muted\">Portable 256 KB content-addressed deduplicated blobs inside this <code>.tsr</code> file &middot; Unique chunks: <strong>{chunk_count}</strong></p></div>\
         <div><a class=\"tsr-btn\" href=\"/_admin\">Back to Admin</a></div></header>\n\
         {flash_html}{err_html}\
         <section class=\"tsr-card\">\n\
         <h2>Create / Update Bucket</h2>\n\
         <form method=\"post\" action=\"/_admin/storage/buckets\" class=\"tsr-grid\">\n\
         <label>Bucket Name<input name=\"name\" required placeholder=\"e.g. invoices-pdfs\"></label>\n\
         <label>Visibility<select name=\"is_public\"><option value=\"false\">Private (RBAC / Signed URLs)</option><option value=\"true\">Public (Anonymous Read)</option></select></label>\n\
         <label>Max File Bytes<input type=\"number\" name=\"max_file_bytes\" value=\"{DEFAULT_MAX_FILE_BYTES}\"></label>\n\
         <label>Bucket Quota Bytes<input type=\"number\" name=\"quota_bytes\" value=\"{DEFAULT_QUOTA_BYTES}\"></label>\n\
         <label>Allowed MIME Types (CSV)<input name=\"allowed_mime_types\" placeholder=\"image/*,application/pdf,text/plain\"></label>\n\
         <label>Read Roles (CSV, optional)<input name=\"read_roles\" placeholder=\"finance,auditor\"></label>\n\
         <label>Write Roles (CSV, optional)<input name=\"write_roles\" placeholder=\"finance\"></label>\n\
         <div><button class=\"tsr-btn tsr-btn-primary\" type=\"submit\">Save Bucket</button></div>\n\
         </form>\n\
         </section>\n\
         <section class=\"tsr-card\">\n\
         <h2>Active Buckets</h2>\n\
         <table class=\"tsr-table\">\n\
         <thead><tr><th>Bucket</th><th>Visibility</th><th>Objects</th><th>Usage / Quota</th><th>Max File</th><th>MIME &amp; Roles</th><th>Actions</th></tr></thead>\n\
         <tbody>{rows_html}</tbody>\n\
         </table>\n\
         </section>\n\
         </main>\n</div>\n</body>\n</html>"
    )
}

/// `GET /_admin/storage` — Admin Object Storage dashboard (HTML or JSON).
pub async fn admin_storage_get(
    State(state): State<Arc<AppState>>,
    Query(query): Query<StorageQueryParams>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }
    let summaries = state
        .engine
        .buckets
        .list_bucket_summaries()
        .unwrap_or_default();
    let chunks = state.engine.buckets.chunk_count().unwrap_or(0);

    if wants_json(&headers, query.format.as_deref()) {
        return (
            StatusCode::OK,
            Json(json!({
                "unique_chunks": chunks,
                "buckets": summaries,
            })),
        )
            .into_response();
    }

    (
        StatusCode::OK,
        Html(render_admin_storage_html(&summaries, chunks, None, None)),
    )
        .into_response()
}

/// `POST /_admin/storage` and `POST /_admin/storage/buckets` — Create or update a storage bucket.
pub async fn admin_storage_upsert_bucket(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    let admin = match require_admin(&state, &jar) {
        Ok(c) => c,
        Err(resp) => return resp,
    };

    let is_json = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_ascii_lowercase().contains("application/json"))
        .unwrap_or(false);

    let cfg = if is_json {
        match serde_json::from_slice::<CreateBucketJson>(&body) {
            Ok(p) => BucketConfig {
                name: p.name,
                is_public: p.is_public,
                max_file_bytes: p.max_file_bytes.unwrap_or(DEFAULT_MAX_FILE_BYTES),
                quota_bytes: p.quota_bytes.unwrap_or(DEFAULT_QUOTA_BYTES),
                allowed_mime_types: p.allowed_mime_types,
                read_roles: p.read_roles,
                write_roles: p.write_roles,
                created_at: String::new(),
            },
            Err(e) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": format!("Invalid bucket JSON: {e}") })),
                )
                    .into_response();
            }
        }
    } else {
        let form = parse_form_body(&body);
        BucketConfig {
            name: form.get("name").cloned().unwrap_or_default(),
            is_public: matches!(
                form.get("is_public")
                    .or_else(|| form.get("public"))
                    .map(|s| s.trim().to_ascii_lowercase())
                    .as_deref(),
                Some("true" | "1" | "yes" | "on")
            ),
            max_file_bytes: form
                .get("max_file_bytes")
                .and_then(|s| s.trim().parse::<u64>().ok())
                .unwrap_or(DEFAULT_MAX_FILE_BYTES),
            quota_bytes: form
                .get("quota_bytes")
                .or_else(|| form.get("max_bucket_bytes"))
                .and_then(|s| s.trim().parse::<u64>().ok())
                .unwrap_or(DEFAULT_QUOTA_BYTES),
            allowed_mime_types: split_csv_list(form.get("allowed_mime_types")),
            read_roles: split_csv_list(form.get("read_roles")),
            write_roles: split_csv_list(form.get("write_roles")),
            created_at: String::new(),
        }
    };

    match state.engine.buckets.upsert_bucket(cfg, Some(admin.user_id)) {
        Ok(saved) => {
            if is_json || wants_json(&headers, None) {
                (
                    StatusCode::CREATED,
                    Json(json!({ "status": "ok", "bucket": saved })),
                )
                    .into_response()
            } else {
                Redirect::to("/_admin/storage").into_response()
            }
        }
        Err(err) => {
            if is_json || wants_json(&headers, None) {
                storage_error_response(err)
            } else {
                let summaries = state
                    .engine
                    .buckets
                    .list_bucket_summaries()
                    .unwrap_or_default();
                let chunks = state.engine.buckets.chunk_count().unwrap_or(0);
                (
                    StatusCode::BAD_REQUEST,
                    Html(render_admin_storage_html(
                        &summaries,
                        chunks,
                        None,
                        Some(&err.to_string()),
                    )),
                )
                    .into_response()
            }
        }
    }
}

/// `POST /_admin/storage/buckets/{name}/toggle` — Toggle public/private visibility.
pub async fn admin_storage_toggle_bucket(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    let admin = match require_admin(&state, &jar) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    match state
        .engine
        .buckets
        .toggle_bucket_public(&name, Some(admin.user_id))
    {
        Ok(bucket) => {
            if wants_json(&headers, None) {
                (
                    StatusCode::OK,
                    Json(json!({ "status": "ok", "bucket": bucket })),
                )
                    .into_response()
            } else {
                Redirect::to("/_admin/storage").into_response()
            }
        }
        Err(err) => storage_error_response(err),
    }
}

/// `POST /_admin/storage/buckets/{name}/delete` — Delete bucket + GC unreferenced chunks.
pub async fn admin_storage_delete_bucket(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    let admin = match require_admin(&state, &jar) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    match state
        .engine
        .buckets
        .delete_bucket(&name, Some(admin.user_id))
    {
        Ok(deleted) => {
            if wants_json(&headers, None) {
                (
                    StatusCode::OK,
                    Json(json!({ "status": "ok", "deleted": deleted })),
                )
                    .into_response()
            } else {
                Redirect::to("/_admin/storage").into_response()
            }
        }
        Err(err) => storage_error_response(err),
    }
}
