//! Pure-Rust RFC 5802 / RFC 7677 SCRAM-SHA-256 Authentication & PBKDF2-HMAC-SHA256.
//!
//! Security invariants:
//! - Zero plaintext passwords stored in `_ai_settings["db_users"]`: only random 16-byte salt,
//!   iteration count (`>= 4096`), `StoredKey`, and `ServerKey` are persisted.
//! - `ClientProof` verification uses constant-time comparison (`subtle::ConstantTimeEq`).
//! - Uses pure-Rust `sha2`, `hmac_sha256`, `base64`, `rand`, and `subtle` (zero C/OpenSSL deps).

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::Json;
use axum_extra::extract::CookieJar;
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use chrono::Utc;
use rand::RngCore;
use serde_json::{json, Value as JsonValue};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::contracts::{TesseraError, TesseraResult};
use crate::server::admin_html::render_admin_nav;
use crate::server::api_v1::hmac_sha256;
use crate::server::handlers::require_admin;
use crate::server::html::{escape_html, render_document};
use crate::server::network::IpAllowlist;
use crate::server::AppState;
use crate::settings::DbUserRecord;

/// Default RFC 7677 PBKDF2-HMAC-SHA256 iteration count.
pub const DEFAULT_SCRAM_ITERATIONS: u32 = 4096;

/// Pure-Rust PBKDF2-HMAC-SHA256 (32-byte DK, RFC 2898 / RFC 7677).
pub fn pbkdf2_hmac_sha256(password: &[u8], salt: &[u8], iterations: u32) -> [u8; 32] {
    let iters = iterations.max(1);
    let mut salt_block = Vec::with_capacity(salt.len() + 4);
    salt_block.extend_from_slice(salt);
    salt_block.extend_from_slice(&1u32.to_be_bytes());

    let mut u = hmac_sha256(password, &salt_block);
    let mut out = u;
    for _ in 1..iters {
        u = hmac_sha256(password, &u);
        for (o, b) in out.iter_mut().zip(u.iter()) {
            *o ^= *b;
        }
    }
    out
}

/// Derives salted SCRAM-SHA-256 `StoredKey` and `ServerKey` from a plaintext password.
/// Returns `(salt_b64, stored_key_b64, server_key_b64)`.
pub fn derive_scram_credentials(password: &str, iterations: u32) -> (String, String, String) {
    let mut salt = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut salt);
    derive_scram_credentials_with_salt(password, &salt, iterations)
}

/// Deterministic helper deriving `(salt_b64, stored_key_b64, server_key_b64)` for a given salt.
pub fn derive_scram_credentials_with_salt(
    password: &str,
    salt: &[u8],
    iterations: u32,
) -> (String, String, String) {
    let salted = pbkdf2_hmac_sha256(password.as_bytes(), salt, iterations);
    let client_key = hmac_sha256(&salted, b"Client Key");
    let stored_key = Sha256::digest(client_key);
    let server_key = hmac_sha256(&salted, b"Server Key");

    (
        B64.encode(salt),
        B64.encode(stored_key),
        B64.encode(server_key),
    )
}

/// Server-side SCRAM-SHA-256 handshake state between `SASLInitialResponse` and `SASLResponse`.
pub struct ScramServerState {
    client_first_bare: String,
    server_first: String,
    combined_nonce: String,
    stored_key: [u8; 32],
    server_key: [u8; 32],
}

impl ScramServerState {
    /// Processes the client's `client-first-message` (`n,,n=user,r=nonce`) and produces
    /// `(state, server_first_message)` for `AuthenticationSASLContinue`.
    pub fn start(
        client_first: &str,
        salt_b64: &str,
        iterations: u32,
        stored_key_b64: &str,
        server_key_b64: &str,
    ) -> TesseraResult<(Self, String)> {
        // Strip GS2 header (`n,,` or `y,,`)
        let client_first_bare = client_first
            .strip_prefix("n,,")
            .or_else(|| client_first.strip_prefix("y,,"))
            .ok_or_else(|| {
                TesseraError::Unauthorized(
                    "Invalid SCRAM GS2 header (expected 'n,,' or 'y,,')".into(),
                )
            })?;

        let mut client_nonce: Option<String> = None;
        for attr in client_first_bare.split(',') {
            if let Some(r) = attr.strip_prefix("r=") {
                if !r.is_empty() {
                    client_nonce = Some(r.to_string());
                }
            }
        }
        let c_nonce = client_nonce.ok_or_else(|| {
            TesseraError::Unauthorized("Missing client nonce in SCRAM client-first-message".into())
        })?;

        let stored_vec = B64
            .decode(stored_key_b64)
            .map_err(|_| TesseraError::Internal("Corrupt SCRAM StoredKey".into()))?;
        let server_vec = B64
            .decode(server_key_b64)
            .map_err(|_| TesseraError::Internal("Corrupt SCRAM ServerKey".into()))?;
        if stored_vec.len() != 32 || server_vec.len() != 32 {
            return Err(TesseraError::Internal(
                "Invalid SCRAM key length in _ai_db_users".into(),
            ));
        }
        let mut stored_key = [0u8; 32];
        let mut server_key = [0u8; 32];
        stored_key.copy_from_slice(&stored_vec);
        server_key.copy_from_slice(&server_vec);

        let mut srv_rand = [0u8; 18];
        rand::thread_rng().fill_bytes(&mut srv_rand);
        let s_nonce = B64.encode(srv_rand);
        let combined_nonce = format!("{c_nonce}{s_nonce}");

        let server_first = format!("r={combined_nonce},s={salt_b64},i={iterations}");

        Ok((
            Self {
                client_first_bare: client_first_bare.to_string(),
                server_first: server_first.clone(),
                combined_nonce,
                stored_key,
                server_key,
            },
            server_first,
        ))
    }

    /// Verifies the client's `client-final-message` (`c=...,r=...,p=...`) in constant time and
    /// returns `server-final-message` (`v=<base64(ServerSignature)>`) on success.
    pub fn finish(&self, client_final: &str) -> TesseraResult<String> {
        let Some((without_proof, proof_b64)) = client_final.rsplit_once(",p=") else {
            return Err(TesseraError::Unauthorized(
                "Malformed SCRAM client-final-message (missing proof)".into(),
            ));
        };

        let mut msg_nonce: Option<&str> = None;
        for part in without_proof.split(',') {
            if let Some(r) = part.strip_prefix("r=") {
                msg_nonce = Some(r);
            }
        }
        if msg_nonce != Some(self.combined_nonce.as_str()) {
            return Err(TesseraError::Unauthorized(
                "SCRAM nonce mismatch in client-final-message".into(),
            ));
        }

        let client_proof = B64
            .decode(proof_b64.trim())
            .map_err(|_| TesseraError::Unauthorized("Invalid base64 SCRAM ClientProof".into()))?;
        if client_proof.len() != 32 {
            return Err(TesseraError::Unauthorized(
                "Invalid SCRAM ClientProof length".into(),
            ));
        }

        let auth_message = format!(
            "{},{},{}",
            self.client_first_bare, self.server_first, without_proof
        );
        let client_sig = hmac_sha256(&self.stored_key, auth_message.as_bytes());

        let mut recovered_client_key = [0u8; 32];
        for i in 0..32 {
            recovered_client_key[i] = client_proof[i] ^ client_sig[i];
        }
        let candidate_stored_key = Sha256::digest(recovered_client_key);

        // Constant-time proof verification (Hardened Requirement #4)
        if !bool::from(candidate_stored_key.as_slice().ct_eq(&self.stored_key)) {
            return Err(TesseraError::Unauthorized(
                "SCRAM-SHA-256 password authentication failed".into(),
            ));
        }

        let server_sig = hmac_sha256(&self.server_key, auth_message.as_bytes());
        Ok(format!("v={}", B64.encode(server_sig)))
    }
}

/// Client-side RFC 5802 SCRAM-SHA-256 helper (used by tests and CLI/verification harnesses).
pub fn scram_client_final(
    client_first_bare: &str,
    server_first: &str,
    password: &str,
) -> TesseraResult<(String, String)> {
    let mut r_val = None;
    let mut s_val = None;
    let mut i_val = None;
    for part in server_first.split(',') {
        if let Some(v) = part.strip_prefix("r=") {
            r_val = Some(v);
        } else if let Some(v) = part.strip_prefix("s=") {
            s_val = Some(v);
        } else if let Some(v) = part.strip_prefix("i=") {
            i_val = v.parse::<u32>().ok();
        }
    }
    let nonce =
        r_val.ok_or_else(|| TesseraError::InvalidInput("Missing r= in server-first".into()))?;
    let salt_b64 =
        s_val.ok_or_else(|| TesseraError::InvalidInput("Missing s= in server-first".into()))?;
    let iters =
        i_val.ok_or_else(|| TesseraError::InvalidInput("Missing i= in server-first".into()))?;
    let salt = B64
        .decode(salt_b64)
        .map_err(|_| TesseraError::InvalidInput("Invalid base64 salt".into()))?;

    let salted = pbkdf2_hmac_sha256(password.as_bytes(), &salt, iters);
    let client_key = hmac_sha256(&salted, b"Client Key");
    let stored_key = Sha256::digest(client_key);
    let server_key = hmac_sha256(&salted, b"Server Key");

    let without_proof = format!("c=biws,r={nonce}");
    let auth_message = format!("{client_first_bare},{server_first},{without_proof}");
    let client_sig = hmac_sha256(&stored_key, auth_message.as_bytes());
    let mut proof = [0u8; 32];
    for i in 0..32 {
        proof[i] = client_key[i] ^ client_sig[i];
    }
    let expected_server_sig = hmac_sha256(&server_key, auth_message.as_bytes());

    let client_final = format!("{without_proof},p={}", B64.encode(proof));
    let expected_server_final = format!("v={}", B64.encode(expected_server_sig));
    Ok((client_final, expected_server_final))
}

// ============================================================================
// Admin UI & API Handlers for Per-DB SCRAM-SHA-256 Users (`/_admin/db-users`)
// ============================================================================

fn wants_json(headers: &HeaderMap) -> bool {
    headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_ascii_lowercase().contains("application/json"))
        .unwrap_or(false)
}

fn parse_form(body: &[u8]) -> HashMap<String, String> {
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

fn render_db_users_page(
    users: &[DbUserRecord],
    roles: &[crate::contracts::Role],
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
                "<div class=\"tsr-alert tsr-alert-error\" role=\"alert\">{}</div>\n",
                escape_html(m)
            )
        })
        .unwrap_or_default();

    let mut role_opts = String::from("<option value=\"admin\">admin</option>\n");
    for r in roles {
        let safe_id = escape_html(&r.id);
        let safe_name = escape_html(&r.name);
        role_opts.push_str(&format!(
            "<option value=\"{safe_id}\">{safe_id} ({safe_name})</option>\n"
        ));
    }

    let mut rows_html = String::new();
    for u in users {
        let ips = if u.allowed_ips.is_empty() {
            "any (subject to DB rules)".to_string()
        } else {
            u.allowed_ips.join(", ")
        };
        let claims_str = serde_json::to_string(&u.claims).unwrap_or_else(|_| "{}".into());
        rows_html.push_str(&format!(
            "<tr>\
<td><code>{}</code></td>\
<td><code>{}</code></td>\
<td><code>{}</code></td>\
<td>{}</td>\
<td>SCRAM-SHA-256 ({} iters)</td>\
<td><form method=\"post\" action=\"/_admin/db-users/{}/delete\"><button type=\"submit\" class=\"secondary\">Revoke</button></form></td>\
</tr>\n",
            escape_html(&u.username),
            escape_html(&u.role_id),
            escape_html(&claims_str),
            escape_html(&ips),
            u.iterations,
            escape_html(&u.id),
        ));
    }
    if rows_html.is_empty() {
        rows_html.push_str(
            "<tr><td colspan=\"6\">No dedicated SCRAM-SHA-256 DB users configured yet.</td></tr>\n",
        );
    }

    let body = format!(
        "<div id=\"tsr-shell\">\n\
{sidebar}\n\
<main id=\"tsr-stage\">\n\
<h1>PostgreSQL Wire (`pgwire`) SCRAM-SHA-256 Users</h1>\n\
<p>Dedicated per-database accounts authenticated via RFC 5802 <code>SCRAM-SHA-256</code>. Only salted derived keys (<code>StoredKey</code> / <code>ServerKey</code>) are persisted &mdash; zero plaintext passwords.</p>\n\
{flash_html}{err_html}\
<article class=\"tsr-card\">\n\
<h2>Create DB User</h2>\n\
<form method=\"post\" action=\"/_admin/db-users\">\n\
<div class=\"tsr-grid\">\n\
<label>Username<input type=\"text\" name=\"username\" placeholder=\"e.g. bi_reader\" required></label>\n\
<label>Password<input type=\"password\" name=\"password\" required></label>\n\
<label>Bound Role<select name=\"role_id\">{role_opts}</select></label>\n\
<label>Allowed CIDRs (optional)<input type=\"text\" name=\"allowed_ips\" placeholder=\"127.0.0.1/32, 10.0.0.0/8\"></label>\n\
</div>\n\
<label>RLS Claims JSON (optional)<input type=\"text\" name=\"claims_json\" placeholder='{{\"tenant\":\"acme\"}}'></label>\n\
<div class=\"tsr-actions\"><button type=\"submit\">Create SCRAM-SHA-256 DB User</button></div>\n\
</form>\n\
</article>\n\
<article>\n\
<h2>Active DB Users</h2>\n\
<table><thead><tr><th>Username</th><th>Role</th><th>RLS Claims</th><th>Allowed IPs</th><th>Auth</th><th>Action</th></tr></thead><tbody>\n\
{rows_html}\
</tbody></table>\n\
</article>\n\
</main>\n\
</div>"
    );
    render_document("Tessera Admin — DB Users", &body)
}

/// `GET /_admin/db-users` — Lists per-DB SCRAM-SHA-256 accounts (never exposing keys).
pub async fn admin_db_users_get(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }
    let users = state.engine.settings.list_db_users().unwrap_or_default();
    if wants_json(&headers) {
        let sanitized: Vec<JsonValue> = users
            .iter()
            .map(|u| {
                json!({
                    "id": u.id,
                    "username": u.username,
                    "role_id": u.role_id,
                    "claims": u.claims,
                    "allowed_ips": u.allowed_ips,
                    "iterations": u.iterations,
                    "active": u.active,
                    "created_at": u.created_at,
                })
            })
            .collect();
        return (StatusCode::OK, Json(sanitized)).into_response();
    }
    let roles = state.engine.rbac.list_roles().unwrap_or_default();
    (
        StatusCode::OK,
        Html(render_db_users_page(&users, &roles, None, None)),
    )
        .into_response()
}

/// `POST /_admin/db-users` — Creates a per-DB SCRAM-SHA-256 `pgwire` user (zero plaintext storage).
pub async fn admin_create_db_user(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    jar: CookieJar,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }

    let is_json = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_ascii_lowercase().contains("application/json"))
        .unwrap_or(false);

    let (username, password, role_id, allowed_ips, claims) = if is_json {
        let val: JsonValue = match serde_json::from_slice(&body) {
            Ok(v) => v,
            Err(e) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": format!("Invalid JSON: {e}") })),
                )
                    .into_response();
            }
        };
        let u = val
            .get("username")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let p = val
            .get("password")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let r = val
            .get("role_id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let ips: Vec<String> = val
            .get("allowed_ips")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let claims: HashMap<String, JsonValue> = val
            .get("claims")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        (u, p, r, ips, claims)
    } else {
        let form = parse_form(&body);
        let u = form
            .get("username")
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let p = form.get("password").cloned().unwrap_or_default();
        let r = form
            .get("role_id")
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let ips: Vec<String> = form
            .get("allowed_ips")
            .map(|s| {
                s.split(',')
                    .map(str::trim)
                    .filter(|x| !x.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let claims_raw = form.get("claims_json").map(String::as_str).unwrap_or("");
        let claims: HashMap<String, JsonValue> = if claims_raw.trim().is_empty() {
            HashMap::new()
        } else {
            match serde_json::from_str(claims_raw) {
                Ok(c) => c,
                Err(e) => {
                    let users = state.engine.settings.list_db_users().unwrap_or_default();
                    let roles = state.engine.rbac.list_roles().unwrap_or_default();
                    return (
                        StatusCode::BAD_REQUEST,
                        Html(render_db_users_page(
                            &users,
                            &roles,
                            None,
                            Some(&format!("Invalid claims JSON: {e}")),
                        )),
                    )
                        .into_response();
                }
            }
        };
        (u, p, r, ips, claims)
    };

    if username.is_empty() || password.len() < 8 || role_id.is_empty() {
        let msg = "username, role_id, and password (>= 8 chars) are required";
        if wants_json(&headers) || is_json {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error": msg }))).into_response();
        }
        let users = state.engine.settings.list_db_users().unwrap_or_default();
        let roles = state.engine.rbac.list_roles().unwrap_or_default();
        return (
            StatusCode::BAD_REQUEST,
            Html(render_db_users_page(&users, &roles, None, Some(msg))),
        )
            .into_response();
    }

    if let Err(err) = IpAllowlist::parse_list(&allowed_ips) {
        if wants_json(&headers) || is_json {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": err.to_string() })),
            )
                .into_response();
        }
        let users = state.engine.settings.list_db_users().unwrap_or_default();
        let roles = state.engine.rbac.list_roles().unwrap_or_default();
        return (
            StatusCode::BAD_REQUEST,
            Html(render_db_users_page(
                &users,
                &roles,
                None,
                Some(&err.to_string()),
            )),
        )
            .into_response();
    }

    let (salt_b64, stored_key_b64, server_key_b64) =
        derive_scram_credentials(&password, DEFAULT_SCRAM_ITERATIONS);
    let rec = DbUserRecord {
        id: uuid::Uuid::now_v7().to_string(),
        username: username.clone(),
        role_id,
        claims,
        allowed_ips,
        salt_b64,
        iterations: DEFAULT_SCRAM_ITERATIONS,
        stored_key_b64,
        server_key_b64,
        active: true,
        created_at: Utc::now().to_rfc3339(),
    };
    let created_id = rec.id.clone();

    if let Err(err) = state.engine.settings.upsert_db_user(rec) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": err.to_string() })),
        )
            .into_response();
    }

    if wants_json(&headers) || is_json {
        return (
            StatusCode::CREATED,
            Json(json!({ "id": created_id, "username": username, "auth": "SCRAM-SHA-256" })),
        )
            .into_response();
    }
    let users = state.engine.settings.list_db_users().unwrap_or_default();
    let roles = state.engine.rbac.list_roles().unwrap_or_default();
    (
        StatusCode::CREATED,
        Html(render_db_users_page(
            &users,
            &roles,
            Some(&format!("Created SCRAM-SHA-256 DB user '{username}'.")),
            None,
        )),
    )
        .into_response()
}

/// `POST /_admin/db-users/{id}/delete` — Revokes and deletes a per-DB `pgwire` user.
pub async fn admin_delete_db_user(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    if let Err(resp) = require_admin(&state, &jar) {
        return resp;
    }
    let deleted = state.engine.settings.delete_db_user(&id).unwrap_or(false);
    if wants_json(&headers) {
        return (StatusCode::OK, Json(json!({ "deleted": deleted }))).into_response();
    }
    Redirect::to("/_admin/db-users").into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scram_sha256_rfc5802_exchange_verifies_valid_and_rejects_wrong_or_tampered_proof() {
        let (salt_b64, stored_b64, server_b64) =
            derive_scram_credentials("S3cretPass!", DEFAULT_SCRAM_ITERATIONS);

        let client_first_bare = "n=pg_app,r=rOprNGfwEbeRWgbNEkqO";
        let client_first = format!("n,,{client_first_bare}");

        let (state, server_first) = ScramServerState::start(
            &client_first,
            &salt_b64,
            DEFAULT_SCRAM_ITERATIONS,
            &stored_b64,
            &server_b64,
        )
        .unwrap();

        // Valid password produces exact matching ServerSignature
        let (client_final, expected_server_final) =
            scram_client_final(client_first_bare, &server_first, "S3cretPass!").unwrap();
        let actual_server_final = state.finish(&client_final).unwrap();
        assert_eq!(actual_server_final, expected_server_final);

        // Wrong password MUST be rejected
        let (bad_final, _) =
            scram_client_final(client_first_bare, &server_first, "WrongPassword!").unwrap();
        assert!(state.finish(&bad_final).is_err());

        // Tampered proof MUST be rejected
        let tampered = format!("{client_final}X");
        assert!(state.finish(&tampered).is_err());
    }
}
