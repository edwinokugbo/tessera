//! Cryptographically secure session tokens, HttpOnly/SameSite cookies, and
//! constant-time one-time first-boot setup token verification (Gate 3.7).

use std::collections::HashMap;
use std::sync::RwLock;

use axum::http::HeaderMap;
use axum_extra::extract::cookie::{Cookie, SameSite};
use chrono::{DateTime, Duration, Utc};
use rand::RngCore;
use subtle::ConstantTimeEq;

use crate::contracts::SessionClaims;
use crate::server::ServerConfig;

/// Name of the HTTP session cookie.
pub const SESSION_COOKIE_NAME: &str = "tsr_session";

/// Session lifetime (24 hours).
const SESSION_TTL_HOURS: i64 = 24;

#[derive(Debug, Clone)]
struct SessionEntry {
    claims: SessionClaims,
    expires_at: DateTime<Utc>,
}

/// Thread-safe in-memory session store mapping opaque 256-bit tokens to `SessionClaims`.
#[derive(Default)]
pub struct SessionStore {
    sessions: RwLock<HashMap<String, SessionEntry>>,
}

impl SessionStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a new authenticated session and returns its opaque 64-char hex token.
    pub fn create(&self, claims: SessionClaims) -> String {
        let token = generate_crypto_token();
        let entry = SessionEntry {
            claims,
            expires_at: Utc::now() + Duration::hours(SESSION_TTL_HOURS),
        };
        if let Ok(mut guard) = self.sessions.write() {
            guard.insert(token.clone(), entry);
        }
        token
    }

    /// Resolves a valid, unexpired session token to its `SessionClaims`.
    pub fn get(&self, token: &str) -> Option<SessionClaims> {
        let now = Utc::now();
        let guard = self.sessions.read().ok()?;
        let entry = guard.get(token)?;
        if entry.expires_at > now {
            Some(entry.claims.clone())
        } else {
            None
        }
    }

    /// Revokes a session token (used on `POST /logout`).
    pub fn remove(&self, token: &str) {
        if let Ok(mut guard) = self.sessions.write() {
            guard.remove(token);
        }
    }
}

/// Generates a 256-bit cryptographically random hex token (used for sessions and first-boot setup).
pub fn generate_crypto_token() -> String {
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}

/// Constant-time comparison of two secret tokens to prevent timing side-channels.
pub fn constant_time_token_eq(expected: &str, provided: &str) -> bool {
    let a = expected.as_bytes();
    let b = provided.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    bool::from(a.ct_eq(b))
}

/// Returns `true` if the request arrived over HTTPS (TLS configured or trusted `X-Forwarded-Proto: https`).
pub fn is_https_request(config: &ServerConfig, headers: &HeaderMap) -> bool {
    if config.tls_cert.is_some() && config.tls_key.is_some() {
        return true;
    }
    if config.trust_proxy_headers {
        if let Some(proto) = headers
            .get("x-forwarded-proto")
            .and_then(|v| v.to_str().ok())
        {
            if proto
                .split(',')
                .next()
                .map(str::trim)
                .is_some_and(|p| p.eq_ignore_ascii_case("https"))
            {
                return true;
            }
        }
    }
    false
}

/// Builds the `Set-Cookie` cookie for an authenticated session with mandatory
/// `HttpOnly`, `SameSite=Lax`, and `Path=/` attributes (Gate 3.7).
pub fn build_session_cookie(token: String) -> Cookie<'static> {
    build_session_cookie_with_secure(token, false)
}

/// Builds the `Set-Cookie` cookie for an authenticated session, setting `Secure` when `secure == true`.
pub fn build_session_cookie_with_secure(token: String, secure: bool) -> Cookie<'static> {
    let mut b = Cookie::build((SESSION_COOKIE_NAME, token))
        .path("/")
        .http_only(true)
        .same_site(SameSite::Lax);
    if secure {
        b = b.secure(true);
    }
    b.build()
}

/// Builds a clearing cookie that immediately expires `tsr_session`.
pub fn build_clear_session_cookie() -> Cookie<'static> {
    build_clear_session_cookie_with_secure(false)
}

/// Builds a clearing cookie that immediately expires `tsr_session`, setting `Secure` when `secure == true`.
pub fn build_clear_session_cookie_with_secure(secure: bool) -> Cookie<'static> {
    let mut b = Cookie::build((SESSION_COOKIE_NAME, ""))
        .path("/")
        .http_only(true)
        .same_site(SameSite::Lax);
    if secure {
        b = b.secure(true);
    }
    let mut cookie = b.build();
    cookie.make_removal();
    cookie
}
