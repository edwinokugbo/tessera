//! Native Plane A Realtime Server-Sent Events (SSE) HTTP Endpoints:
//! - `GET /api/v1/realtime/{table}` — single-table live change stream
//! - `GET /api/v1/realtime?tables=a,b` — multi-table live change stream
//!
//! Security & Operational Guarantees:
//! - Authenticates via Bearer API Key (`realtime:read` or `data:read` scope, honoring CIDR + RPM)
//!   OR authenticated session cookie (`tsr_session`, honoring per-DB CIDR allowlist).
//! - Rejects `_ai_*` system tables and unauthorized tables with `403 Forbidden` BEFORE opening SSE.
//! - Evaluates live Plane A RBAC + `PolicyOp::Select` RLS visibility-transition rules on EVERY
//!   event per subscriber (entering/exiting scope emits sanitized synthetic INSERT/DELETE).
//! - Supports `Last-Event-ID` header / `?last_event_id=` / `?since=` replay, optional typed column
//!   filters (`eq`, `neq`, `gt`, `gte`, `lt`, `lte`, `in`), periodic `: keep-alive` comments,
//!   `event: resync_required` on lag/truncation, and per-DB concurrent subscriber caps.

use std::collections::{HashMap, HashSet, VecDeque};
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::Json;
use axum_extra::extract::CookieJar;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use chrono::Utc;
use futures::stream;
use serde::{Deserialize, Serialize};
use serde_json::json;
use subtle::ConstantTimeEq;
use tokio::sync::broadcast::error::RecvError;

use crate::contracts::{is_system_table, MutationOp, SessionClaims, TableSchema};
use crate::query::{
    filter_event_for_subscriber, ChangeEvent, PlaneAEngine, RealtimeColumnFilter,
    RealtimeSubscription,
};
use crate::server::api_v1::{
    engine_db_id, extract_api_auth_for_engine, hmac_sha256, resolve_client_ip, PeerIp,
};
use crate::server::network::IpAllowlist;
use crate::server::session::SESSION_COOKIE_NAME;
use crate::server::AppState;

/// Reserved query parameter keys not treated as direct PostgREST column filters.
const RESERVED_REALTIME_KEYS: &[&str] = &[
    "tables",
    "events",
    "filter",
    "last_event_id",
    "since",
    "db",
    "sse_token",
];

const SSE_TOKEN_TTL_SECS: i64 = 60;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SseTokenClaims {
    sub: String,
    email: String,
    role_id: String,
    is_admin: bool,
    custom: HashMap<String, serde_json::Value>,
    db: String,
    iat: i64,
    exp: i64,
}

fn mint_sse_token(
    secret: &[u8; 32],
    claims: &SessionClaims,
    db_id: &str,
    ttl_secs: i64,
) -> Result<String, String> {
    let now = Utc::now().timestamp();
    let payload = SseTokenClaims {
        sub: claims.user_id.clone(),
        email: claims.email.clone(),
        role_id: claims.role_id.clone(),
        is_admin: claims.is_admin,
        custom: claims.custom.clone(),
        db: db_id.to_string(),
        iat: now,
        exp: now + ttl_secs,
    };
    let json_bytes =
        serde_json::to_vec(&payload).map_err(|e| format!("SSE token encode failed: {e}"))?;
    let payload_b64 = URL_SAFE_NO_PAD.encode(json_bytes);
    let sig = hmac_sha256(secret, payload_b64.as_bytes());
    let sig_b64 = URL_SAFE_NO_PAD.encode(sig);
    Ok(format!("tsr_sse_{payload_b64}.{sig_b64}"))
}

fn verify_sse_token(secret: &[u8; 32], token: &str, expected_db: &str) -> Option<SseTokenClaims> {
    let rest = token.strip_prefix("tsr_sse_")?;
    let (payload_b64, sig_b64) = rest.split_once('.')?;
    let expected_sig = hmac_sha256(secret, payload_b64.as_bytes());
    let provided_sig = URL_SAFE_NO_PAD.decode(sig_b64).ok()?;
    if provided_sig.len() != 32 || !bool::from(provided_sig.as_slice().ct_eq(&expected_sig)) {
        return None;
    }
    let payload_bytes = URL_SAFE_NO_PAD.decode(payload_b64).ok()?;
    let claims: SseTokenClaims = serde_json::from_slice(&payload_bytes).ok()?;
    let now = Utc::now().timestamp();
    if claims.exp <= now || claims.db != expected_db {
        return None;
    }
    Some(claims)
}

/// `POST /api/v1/realtime/token` — Exchanges a Bearer API key or SPA JWT (`realtime:read` or
/// `data:read`) for a short-lived (60s) HMAC-signed `?sse_token=` suitable for native browser
/// `new EventSource(url + "?sse_token=...")`.
pub async fn api_realtime_token(
    State(state): State<Arc<AppState>>,
    peer: PeerIp,
    headers: HeaderMap,
    Query(params): Query<Vec<(String, String)>>,
) -> Response {
    let engine = match resolve_realtime_engine(&state, &params) {
        Ok(eng) => eng,
        Err(resp) => return resp,
    };

    let (_rec, claims) = match extract_api_auth_for_engine(
        &engine,
        &state.jwt_secret,
        &headers,
        peer.0,
        state.config.trust_proxy_headers,
        &["realtime:read", "data:read"],
    ) {
        Ok(v) => v,
        Err(resp) => return resp,
    };

    let db_id = engine_db_id(&engine);
    let token = match mint_sse_token(&state.jwt_secret, &claims, &db_id, SSE_TOKEN_TTL_SECS) {
        Ok(t) => t,
        Err(err) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": err })),
            )
                .into_response();
        }
    };

    (
        StatusCode::OK,
        Json(json!({
            "sse_token": token,
            "expires_in": SSE_TOKEN_TTL_SECS
        })),
    )
        .into_response()
}

/// `GET /api/v1/realtime/{table}` — single-table realtime SSE stream.
pub async fn api_realtime_table(
    State(state): State<Arc<AppState>>,
    Path(table): Path<String>,
    peer: PeerIp,
    headers: HeaderMap,
    jar: CookieJar,
    Query(params): Query<Vec<(String, String)>>,
) -> Response {
    handle_realtime_stream(state, vec![table], peer.0, headers, jar, params).await
}

/// `GET /api/v1/realtime?tables=invoices,vendors` — multi-table realtime SSE stream.
pub async fn api_realtime_multi(
    State(state): State<Arc<AppState>>,
    peer: PeerIp,
    headers: HeaderMap,
    jar: CookieJar,
    Query(params): Query<Vec<(String, String)>>,
) -> Response {
    let tables: Vec<String> = params
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("tables"))
        .map(|(_, v)| {
            v.split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();

    if tables.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "error": "Provide at least one table via /api/v1/realtime/{table} or ?tables=t1,t2"
            })),
        )
            .into_response();
    }
    handle_realtime_stream(state, tables, peer.0, headers, jar, params).await
}

async fn handle_realtime_stream(
    state: Arc<AppState>,
    raw_tables: Vec<String>,
    peer_ip: Option<std::net::IpAddr>,
    headers: HeaderMap,
    jar: CookieJar,
    params: Vec<(String, String)>,
) -> Response {
    // 1. Resolve target database engine (strictly Rule 9 per-DB isolated)
    let engine = match resolve_realtime_engine(&state, &params) {
        Ok(eng) => eng,
        Err(resp) => return resp,
    };

    // 2. Authenticate via Bearer API Key / SPA JWT (`realtime:read` | `data:read`), `?sse_token=`, OR `tsr_session` cookie
    let claims = match authenticate_realtime_subscriber(
        &engine,
        &state.jwt_secret,
        &headers,
        peer_ip,
        state.config.trust_proxy_headers,
        &jar,
        &params,
    ) {
        Ok(c) => c,
        Err(resp) => return resp,
    };

    // 3. Validate every requested table BEFORE opening the SSE stream
    let mut table_schemas: Vec<TableSchema> = Vec::with_capacity(raw_tables.len());
    let mut subscribed_tables_lower: HashSet<String> = HashSet::with_capacity(raw_tables.len());
    for tbl in &raw_tables {
        if is_system_table(tbl) {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({
                    "error": format!("Realtime subscriptions on reserved system table '{tbl}' are prohibited")
                })),
            )
                .into_response();
        }
        if let Err(err) = engine.rbac.authorize_table_read(&claims, tbl) {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({ "error": err.to_string(), "code": err.error_code() })),
            )
                .into_response();
        }
        let schema = match engine.schema.get_table(tbl) {
            Ok(s) => s,
            Err(err) => {
                return (
                    StatusCode::NOT_FOUND,
                    Json(json!({ "error": err.to_string(), "code": err.error_code() })),
                )
                    .into_response();
            }
        };
        subscribed_tables_lower.insert(schema.name.to_ascii_lowercase());
        table_schemas.push(schema);
    }

    // 4. Parse `?events=INSERT,UPDATE,DELETE` filter
    let allowed_ops = match parse_events_param(&params) {
        Ok(ops) => ops,
        Err(msg) => {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error": msg }))).into_response();
        }
    };

    // 5. Parse optional typed column filters (`?filter=col=eq.val` and/or `?col=eq.val`)
    let column_filters = match parse_realtime_column_filters(&table_schemas, &params) {
        Ok(f) => f,
        Err(msg) => {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error": msg }))).into_response();
        }
    };

    // 6. Parse `Last-Event-ID` header (fallback: `?last_event_id=` or `?since=`)
    let last_event_id = match parse_last_event_id(&headers, &params) {
        Ok(seq) => seq,
        Err(msg) => {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error": msg }))).into_response();
        }
    };

    // 7. Acquire per-DB subscriber slot + race-free replay snapshot
    let subscription = match engine.realtime.subscribe_with_replay(last_event_id) {
        Ok(sub) => sub,
        Err(err) => {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                Json(json!({ "error": err.to_string(), "code": err.error_code() })),
            )
                .into_response();
        }
    };

    // 8. Stream SSE events with per-subscriber Plane A RLS visibility-transition filtering
    let stream_state = SseStreamState {
        engine: Arc::clone(&engine),
        claims,
        subscribed_tables_lower,
        allowed_ops,
        column_filters,
        replay_queue: VecDeque::from(subscription.replay_events),
        pending_resync_truncated: subscription.replay_truncated,
        last_sent_seq: last_event_id.unwrap_or(0),
        receiver: subscription.receiver,
        _permit: subscription._permit,
    };

    let event_stream = stream::unfold(stream_state, |mut st| async move {
        // First: if requested Last-Event-ID fell behind the replay ring buffer, emit resync_required
        if st.pending_resync_truncated {
            st.pending_resync_truncated = false;
            let payload = json!({
                "reason": "replay_truncated",
                "latest_seq": st.engine.realtime.latest_seq(),
            });
            let ev = Event::default()
                .event("resync_required")
                .data(payload.to_string());
            return Some((Ok::<Event, Infallible>(ev), st));
        }

        // Second: drain any replayed missed events through live RBAC + RLS filter
        while let Some(ev) = st.replay_queue.pop_front() {
            if ev.seq <= st.last_sent_seq {
                continue;
            }
            if let Some(sse_ev) = format_filtered_sse(&st, &ev) {
                st.last_sent_seq = ev.seq;
                return Some((Ok::<Event, Infallible>(sse_ev), st));
            }
        }

        // Third: await live committed events from broadcast channel
        loop {
            match st.receiver.recv().await {
                Ok(ev) => {
                    if ev.seq <= st.last_sent_seq {
                        continue;
                    }
                    if let Some(sse_ev) = format_filtered_sse(&st, &ev) {
                        st.last_sent_seq = ev.seq;
                        return Some((Ok::<Event, Infallible>(sse_ev), st));
                    }
                }
                Err(RecvError::Lagged(skipped)) => {
                    let payload = json!({
                        "reason": "lagged",
                        "skipped": skipped,
                        "latest_seq": st.engine.realtime.latest_seq(),
                    });
                    let ev = Event::default()
                        .event("resync_required")
                        .data(payload.to_string());
                    return Some((Ok::<Event, Infallible>(ev), st));
                }
                Err(RecvError::Closed) => return None,
            }
        }
    });

    let mut resp = Sse::new(event_stream)
        .keep_alive(
            KeepAlive::new()
                .interval(Duration::from_secs(15))
                .text("keep-alive"),
        )
        .into_response();

    resp.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-cache, no-transform"),
    );
    resp.headers_mut().insert(
        HeaderName::from_static("x-accel-buffering"),
        HeaderValue::from_static("no"),
    );
    resp
}

struct SseStreamState {
    engine: Arc<PlaneAEngine>,
    claims: SessionClaims,
    subscribed_tables_lower: HashSet<String>,
    allowed_ops: Vec<MutationOp>,
    column_filters: Vec<RealtimeColumnFilter>,
    replay_queue: VecDeque<Arc<ChangeEvent>>,
    pending_resync_truncated: bool,
    last_sent_seq: u64,
    receiver: tokio::sync::broadcast::Receiver<Arc<ChangeEvent>>,
    _permit: crate::query::realtime::SubscriberPermit,
}

fn format_filtered_sse(st: &SseStreamState, ev: &ChangeEvent) -> Option<Event> {
    let delivery = filter_event_for_subscriber(
        &st.engine,
        &st.claims,
        ev,
        &st.subscribed_tables_lower,
        &st.allowed_ops,
        &st.column_filters,
    )?;
    let data = serde_json::to_string(&delivery).ok()?;
    Some(
        Event::default()
            .id(delivery.seq.to_string())
            .event(delivery.event_name())
            .data(data),
    )
}

fn resolve_realtime_engine(
    state: &AppState,
    params: &[(String, String)],
) -> Result<Arc<PlaneAEngine>, Response> {
    let db_param = params
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("db"))
        .map(|(_, v)| v.trim())
        .filter(|s| !s.is_empty());

    let Some(db_name) = db_param else {
        return Ok(Arc::clone(&state.engine));
    };

    match state.db_registry.resolve(Some(db_name)) {
        Ok((_name, engine, _io)) => Ok(engine),
        Err(err) => Err((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": format!("Database '{db_name}' not found: {err}") })),
        )
            .into_response()),
    }
}

fn authenticate_realtime_subscriber(
    engine: &PlaneAEngine,
    jwt_secret: &[u8; 32],
    headers: &HeaderMap,
    peer_ip: Option<std::net::IpAddr>,
    trust_proxy_headers: bool,
    jar: &CookieJar,
    params: &[(String, String)],
) -> Result<SessionClaims, Response> {
    // Path A: Authorization: Bearer <api_key | tsr_jwt_...> (requires `realtime:read`, `data:read`, or `*`)
    if headers.contains_key(header::AUTHORIZATION) {
        let (_rec, claims) = extract_api_auth_for_engine(
            engine,
            jwt_secret,
            headers,
            peer_ip,
            trust_proxy_headers,
            &["realtime:read", "data:read"],
        )?;
        return Ok(claims);
    }

    // Path B: Short-lived `?sse_token=tsr_sse_...` for native browser EventSource
    if let Some((_, raw_sse_token)) = params
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("sse_token"))
    {
        let net_rules = engine.settings.get_network_rules().unwrap_or_default();
        if !net_rules.allowed_cidrs.is_empty() {
            let client_ip = resolve_client_ip(peer_ip, headers, trust_proxy_headers);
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
                    Json(json!({
                        "error": "Client IP is not permitted by database CIDR allowlist"
                    })),
                )
                    .into_response());
            }
        }

        let db_id = engine_db_id(engine);
        let Some(sse_claims) = verify_sse_token(jwt_secret, raw_sse_token.trim(), &db_id) else {
            return Err((
                StatusCode::UNAUTHORIZED,
                Json(json!({ "error": "Invalid or expired sse_token" })),
            )
                .into_response());
        };

        if !sse_claims.sub.starts_with("apikey:") {
            let user = engine
                .rbac
                .list_users()
                .unwrap_or_default()
                .into_iter()
                .find(|u| u.id == sse_claims.sub && u.active);
            let Some(user) = user else {
                return Err((
                    StatusCode::UNAUTHORIZED,
                    Json(json!({ "error": "User account is inactive or no longer exists" })),
                )
                    .into_response());
            };
            return Ok(SessionClaims {
                user_id: user.id,
                email: user.email,
                role_id: user.role_id,
                is_admin: user.is_admin,
                custom: user.claims,
            });
        }

        return Ok(SessionClaims {
            user_id: sse_claims.sub,
            email: sse_claims.email,
            role_id: sse_claims.role_id,
            is_admin: sse_claims.is_admin,
            custom: sse_claims.custom,
        });
    }

    // Path C: Authenticated `tsr_session` cookie (also enforces per-DB CIDR allowlist!)
    if let Some(cookie) = jar.get(SESSION_COOKIE_NAME) {
        let net_rules = engine.settings.get_network_rules().unwrap_or_default();
        if !net_rules.allowed_cidrs.is_empty() {
            let client_ip = resolve_client_ip(peer_ip, headers, trust_proxy_headers);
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
                    Json(json!({
                        "error": "Client IP is not permitted by database CIDR allowlist"
                    })),
                )
                    .into_response());
            }
        }
        if let Some(claims) = engine.rbac.validate_session(cookie.value()) {
            return Ok(claims);
        }
    }

    Err((
        StatusCode::UNAUTHORIZED,
        Json(json!({
            "error": "Authentication required: supply Authorization: Bearer <api_key> or tsr_session cookie"
        })),
    )
        .into_response())
}

fn parse_events_param(params: &[(String, String)]) -> Result<Vec<MutationOp>, String> {
    let mut ops = Vec::new();
    let raw = params
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("events"))
        .map(|(_, v)| v.as_str());

    let Some(raw_val) = raw else {
        return Ok(vec![
            MutationOp::Insert,
            MutationOp::Update,
            MutationOp::Delete,
        ]);
    };

    let mut push_unique = |op: MutationOp| {
        if !ops.contains(&op) {
            ops.push(op);
        }
    };

    for part in raw_val.split(',') {
        let token = part.trim().to_ascii_uppercase();
        if token.is_empty() {
            continue;
        }
        match token.as_str() {
            "INSERT" => push_unique(MutationOp::Insert),
            "UPDATE" => push_unique(MutationOp::Update),
            "DELETE" => push_unique(MutationOp::Delete),
            "*" | "ALL" => {
                push_unique(MutationOp::Insert);
                push_unique(MutationOp::Update);
                push_unique(MutationOp::Delete);
            }
            other => {
                return Err(format!(
                    "Invalid event type '{other}' in ?events=; expected INSERT, UPDATE, DELETE"
                ));
            }
        }
    }
    if ops.is_empty() {
        return Err(
            "?events= parameter must specify at least one of INSERT, UPDATE, DELETE".into(),
        );
    }
    Ok(ops)
}

fn parse_realtime_column_filters(
    table_schemas: &[TableSchema],
    params: &[(String, String)],
) -> Result<Vec<RealtimeColumnFilter>, String> {
    let mut raw_pairs: Vec<(String, String)> = Vec::new();

    for (k, v) in params {
        if k.eq_ignore_ascii_case("filter") {
            // Support `?filter=status=eq.paid` or `?filter=status=eq.paid;amount=gte.100`
            for clause in v.split(';') {
                let c = clause.trim();
                if c.is_empty() {
                    continue;
                }
                let Some((col, expr)) = c.split_once('=') else {
                    return Err(format!(
                        "Invalid ?filter= clause '{c}': expected '<column>=<op>.<value>'"
                    ));
                };
                raw_pairs.push((col.trim().to_string(), expr.trim().to_string()));
            }
        } else if !RESERVED_REALTIME_KEYS
            .iter()
            .any(|rk| rk.eq_ignore_ascii_case(k))
        {
            raw_pairs.push((k.clone(), v.clone()));
        }
    }

    let mut parsed = Vec::with_capacity(raw_pairs.len());
    for (col, expr) in raw_pairs {
        // Validate against the primary table schema (or matching table in multi-table mode)
        let mut matched: Option<RealtimeColumnFilter> = None;
        let mut last_err: Option<String> = None;
        for schema in table_schemas {
            match RealtimeColumnFilter::parse(schema, &col, &expr) {
                Ok(f) => {
                    matched = Some(f);
                    break;
                }
                Err(e) => last_err = Some(e.to_string()),
            }
        }
        match matched {
            Some(f) => parsed.push(f),
            None => {
                return Err(
                    last_err.unwrap_or_else(|| format!("Invalid realtime filter '{col}={expr}'"))
                );
            }
        }
    }
    Ok(parsed)
}

fn parse_last_event_id(
    headers: &HeaderMap,
    params: &[(String, String)],
) -> Result<Option<u64>, String> {
    if let Some(hv) = headers.get("last-event-id") {
        let s = hv
            .to_str()
            .map_err(|_| "Invalid non-UTF-8 Last-Event-ID header".to_string())?
            .trim();
        if !s.is_empty() {
            let seq = s
                .parse::<u64>()
                .map_err(|_| format!("Invalid Last-Event-ID '{s}': expected unsigned integer"))?;
            return Ok(Some(seq));
        }
    }

    for key in ["last_event_id", "since"] {
        if let Some((_, val)) = params.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)) {
            let s = val.trim();
            if !s.is_empty() {
                let seq = s.parse::<u64>().map_err(|_| {
                    format!("Invalid ?{key}='{s}': expected unsigned integer sequence ID")
                })?;
                return Ok(Some(seq));
            }
        }
    }

    Ok(None)
}

// Keep unused-import lints happy if RealtimeSubscription is only used via field access
const _: fn(RealtimeSubscription) = |_| {};

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn sse_token_rejects_expired_and_tampered_tokens() {
        let dir = tempdir().unwrap();
        let db_path = dir.path().join("sse_unit.tsr");
        let engine = PlaneAEngine::open(&db_path).unwrap();
        let db_id = engine_db_id(&engine);
        let secret = [42u8; 32];
        let claims = SessionClaims {
            user_id: "u-1".into(),
            email: "u@acme.test".into(),
            role_id: "sales".into(),
            is_admin: false,
            custom: HashMap::new(),
        };

        let valid = mint_sse_token(&secret, &claims, &db_id, 60).unwrap();
        assert!(valid.starts_with("tsr_sse_"));
        assert!(verify_sse_token(&secret, &valid, &db_id).is_some());

        // Tampered signature
        let tampered = format!("{valid}x");
        assert!(verify_sse_token(&secret, &tampered, &db_id).is_none());

        // Wrong DB
        assert!(verify_sse_token(&secret, &valid, "other.tsr").is_none());

        // Expired token (-10s)
        let expired = mint_sse_token(&secret, &claims, &db_id, -10).unwrap();
        assert!(verify_sse_token(&secret, &expired, &db_id).is_none());
    }
}
