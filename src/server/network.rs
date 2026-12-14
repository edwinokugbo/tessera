//! Wave 5 + ITEM-03: Headless DB Network Security, Dual-Layer CIDR IP Whitelisting,
//! Mandatory Remote TLS Guardrail (Rule 10), Real `tokio-rustls` TLS (`SSLRequest -> 'S'`),
//! RFC 5802 `SCRAM-SHA-256` Authentication, Full PostgreSQL Wire Protocol v3 (Simple & Extended
//! Query Protocol), Real PG Type OIDs, RBAC-Sliced `information_schema`/`pg_catalog`,
//! RLS-Enforced SQL DML, and Real `BEGIN`/`COMMIT`/`ROLLBACK` Transactions.

use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::Path;
use std::pin::Pin;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::task::{Context, Poll};

use rustls_pki_types::pem::PemObject;
use rustls_pki_types::{CertificateDer, PrivateKeyDer};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsAcceptor;

use crate::contracts::{RbacGuard, SessionClaims, TesseraError, TesseraResult};
use crate::query::{
    bind_pg_parameters, count_pg_placeholders, describe_pg_statement, error_to_pg_sqlstate,
    execute_pg_statement, split_pg_simple_statements, PgColumnMeta, PgQueryOutput,
    PgStatementOutcome, PgTxState,
};
use crate::server::scram::ScramServerState;
use crate::server::AppState;

/// Hard per-connection cap on named prepared statements (Rule 8 blast-radius containment).
pub const MAX_PREPARED_STMTS: usize = 128;

/// Hard per-connection cap on active bound portals (Rule 8 blast-radius containment).
pub const MAX_PORTALS: usize = 64;

// ============================================================================
// Pure-Rust IPv4 / IPv6 CIDR Allowlist (Dual-Layer IP Whitelisting)
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CidrRule {
    V4 { network: u32, prefix: u8 },
    V6 { network: u128, prefix: u8 },
}

impl CidrRule {
    pub fn parse(raw: &str) -> TesseraResult<Self> {
        let s = raw.trim();
        if s.is_empty() {
            return Err(TesseraError::InvalidInput("Empty IP/CIDR rule".into()));
        }
        let (ip_str, prefix_opt) = match s.split_once('/') {
            Some((a, b)) => (a.trim(), Some(b.trim())),
            None => (s, None),
        };
        let ip: IpAddr = ip_str.parse().map_err(|_| {
            TesseraError::InvalidInput(format!("Invalid IP address in CIDR rule '{raw}'"))
        })?;
        match ip {
            IpAddr::V4(v4) => {
                let prefix = match prefix_opt {
                    Some(p) => p.parse::<u8>().map_err(|_| {
                        TesseraError::InvalidInput(format!("Invalid IPv4 prefix in '{raw}'"))
                    })?,
                    None => 32,
                };
                if prefix > 32 {
                    return Err(TesseraError::InvalidInput(format!(
                        "IPv4 CIDR prefix /{prefix} out of range 0..=32 in '{raw}'"
                    )));
                }
                let mask = if prefix == 0 {
                    0u32
                } else {
                    !0u32 << (32 - prefix)
                };
                Ok(CidrRule::V4 {
                    network: u32::from(v4) & mask,
                    prefix,
                })
            }
            IpAddr::V6(v6) => {
                let prefix = match prefix_opt {
                    Some(p) => p.parse::<u8>().map_err(|_| {
                        TesseraError::InvalidInput(format!("Invalid IPv6 prefix in '{raw}'"))
                    })?,
                    None => 128,
                };
                if prefix > 128 {
                    return Err(TesseraError::InvalidInput(format!(
                        "IPv6 CIDR prefix /{prefix} out of range 0..=128 in '{raw}'"
                    )));
                }
                let mask = if prefix == 0 {
                    0u128
                } else {
                    !0u128 << (128 - prefix)
                };
                Ok(CidrRule::V6 {
                    network: u128::from(v6) & mask,
                    prefix,
                })
            }
        }
    }

    pub fn matches(&self, ip: IpAddr) -> bool {
        let normalized = match ip {
            IpAddr::V6(v6) => v6
                .to_ipv4_mapped()
                .map(IpAddr::V4)
                .unwrap_or(IpAddr::V6(v6)),
            other => other,
        };
        match (self, normalized) {
            (CidrRule::V4 { network, prefix }, IpAddr::V4(v4)) => {
                let mask = if *prefix == 0 {
                    0u32
                } else {
                    !0u32 << (32 - *prefix)
                };
                (u32::from(v4) & mask) == *network
            }
            (CidrRule::V6 { network, prefix }, IpAddr::V6(v6)) => {
                let mask = if *prefix == 0 {
                    0u128
                } else {
                    !0u128 << (128 - *prefix)
                };
                (u128::from(v6) & mask) == *network
            }
            _ => false,
        }
    }
}

/// Composable CIDR IP allowlist enforced at both TCP accept layer and per-API-key/DB-user pinning.
#[derive(Debug, Clone, Default)]
pub struct IpAllowlist {
    rules: Vec<CidrRule>,
}

impl IpAllowlist {
    pub fn parse_list(entries: &[String]) -> TesseraResult<Self> {
        let mut rules = Vec::new();
        for raw in entries {
            for part in raw.split(',') {
                let trimmed = part.trim();
                if !trimmed.is_empty() {
                    rules.push(CidrRule::parse(trimmed)?);
                }
            }
        }
        Ok(Self { rules })
    }

    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    pub fn is_allowed(&self, ip: IpAddr) -> bool {
        if self.rules.is_empty() {
            return true;
        }
        self.rules.iter().any(|r| r.matches(ip))
    }

    pub fn is_allowed_str(&self, ip_str: &str) -> bool {
        if self.rules.is_empty() {
            return true;
        }
        match ip_str.trim().parse::<IpAddr>() {
            Ok(ip) => self.is_allowed(ip),
            Err(_) => false,
        }
    }
}

// ============================================================================
// Rule 10: Mandatory Remote TLS Guardrail & Pure-Rust `tokio-rustls` Loader
// ============================================================================

pub fn validate_db_network_security(
    bind_host: &str,
    tls_cert: Option<&Path>,
    tls_key: Option<&Path>,
    unsafe_no_tls: bool,
) -> TesseraResult<IpAddr> {
    let trimmed = bind_host.trim();
    let ip: IpAddr = if trimmed.eq_ignore_ascii_case("localhost") {
        IpAddr::V4(Ipv4Addr::LOCALHOST)
    } else {
        trimmed.parse::<IpAddr>().map_err(|_| {
            TesseraError::InvalidInput(format!(
                "Invalid --db-bind address '{bind_host}': expected IP address or 'localhost'"
            ))
        })?
    };

    if !ip.is_loopback() && !unsafe_no_tls {
        match (tls_cert, tls_key) {
            (Some(cert), Some(key)) => {
                if !cert.is_file() || !key.is_file() {
                    return Err(TesseraError::InvalidInput(format!(
                        "TLS certificate ('{}') and key ('{}') must exist for non-loopback --db-bind '{}'",
                        cert.display(),
                        key.display(),
                        bind_host
                    )));
                }
            }
            _ => {
                return Err(TesseraError::Forbidden(format!(
                    "Refusing to expose --db-port on non-loopback address '{bind_host}' without TLS (--tls-cert & --tls-key). Pass --unsafe-no-tls ONLY inside an already-encrypted private tunnel."
                )));
            }
        }
    }

    Ok(ip)
}

/// Loads a pure-Rust `tokio_rustls::TlsAcceptor` from PEM certificate chain and private key files.
pub fn load_tls_acceptor(cert_path: &Path, key_path: &Path) -> TesseraResult<Arc<TlsAcceptor>> {
    let cert_bytes = std::fs::read(cert_path).map_err(|e| {
        TesseraError::InvalidInput(format!(
            "Failed to read TLS cert '{}': {e}",
            cert_path.display()
        ))
    })?;
    let key_bytes = std::fs::read(key_path).map_err(|e| {
        TesseraError::InvalidInput(format!(
            "Failed to read TLS key '{}': {e}",
            key_path.display()
        ))
    })?;

    let certs: Vec<CertificateDer<'static>> = CertificateDer::pem_slice_iter(&cert_bytes)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| TesseraError::InvalidInput(format!("Failed to parse PEM certificate: {e}")))?;
    if certs.is_empty() {
        return Err(TesseraError::InvalidInput(
            "TLS certificate PEM file contains no certificates".into(),
        ));
    }

    let key = PrivateKeyDer::from_pem_slice(&key_bytes)
        .map_err(|e| TesseraError::InvalidInput(format!("Failed to parse PEM private key: {e}")))?;

    #[allow(deprecated)]
    let _ = tokio_rustls::rustls::crypto::ring::default_provider().install_default();
    let cfg = tokio_rustls::rustls::ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .map_err(|e| {
            TesseraError::InvalidInput(format!("Invalid TLS certificate/key pair: {e}"))
        })?;

    Ok(Arc::new(TlsAcceptor::from(Arc::new(cfg))))
}

/// Unified async stream supporting plaintext TCP and upgraded `tokio-rustls` TLS sessions.
enum PgStream {
    Plain(TcpStream),
    Tls(Box<tokio_rustls::server::TlsStream<TcpStream>>),
}

impl PgStream {
    fn is_tls(&self) -> bool {
        matches!(self, PgStream::Tls(_))
    }
}

impl AsyncRead for PgStream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        match self.get_mut() {
            PgStream::Plain(s) => Pin::new(s).poll_read(cx, buf),
            PgStream::Tls(s) => Pin::new(s).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for PgStream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        match self.get_mut() {
            PgStream::Plain(s) => Pin::new(s).poll_write(cx, buf),
            PgStream::Tls(s) => Pin::new(s).poll_write(cx, buf),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            PgStream::Plain(s) => Pin::new(s).poll_flush(cx),
            PgStream::Tls(s) => Pin::new(s).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            PgStream::Plain(s) => Pin::new(s).poll_shutdown(cx),
            PgStream::Tls(s) => Pin::new(s).poll_shutdown(cx),
        }
    }
}

// ============================================================================
// Pure-Rust PostgreSQL Wire Protocol v3 (`pgwire`) Listener
// ============================================================================

/// Binds and spawns the dedicated `--db-port` PostgreSQL Wire Protocol v3 (`pgwire`) listener.
/// Automatically loads real `tokio-rustls` TLS when `state.config.tls_cert` & `tls_key` are set.
pub async fn bind_pgwire_listener(
    state: Arc<AppState>,
    bind_ip: IpAddr,
    port: u16,
    instance_allowlist: IpAllowlist,
) -> TesseraResult<(SocketAddr, tokio::task::JoinHandle<()>)> {
    let tls_acceptor = match (&state.config.tls_cert, &state.config.tls_key) {
        (Some(cert), Some(key)) => Some(load_tls_acceptor(cert, key)?),
        _ => None,
    };

    let addr = SocketAddr::new(bind_ip, port);
    let listener = TcpListener::bind(addr).await.map_err(|e| {
        TesseraError::Internal(format!("Failed to bind pgwire --db-port on {addr}: {e}"))
    })?;
    let local_addr = listener.local_addr().unwrap_or(addr);

    let handle = tokio::spawn(async move {
        loop {
            let Ok((stream, peer)) = listener.accept().await else {
                continue;
            };
            // Layer 1: Instance-level TCP accept-layer CIDR firewall (drop before reading bytes!)
            if !instance_allowlist.is_allowed(peer.ip()) {
                tracing::warn!(
                    peer_ip = %peer.ip(),
                    "Dropped unauthorized pgwire connection at TCP accept layer"
                );
                drop(stream);
                continue;
            }
            let st = Arc::clone(&state);
            let tls = tls_acceptor.clone();
            tokio::spawn(async move {
                struct PgConnGuard(Arc<AppState>);
                impl Drop for PgConnGuard {
                    fn drop(&mut self) {
                        self.0
                            .active_pgwire_connections
                            .fetch_sub(1, Ordering::Relaxed);
                    }
                }
                st.active_pgwire_connections.fetch_add(1, Ordering::Relaxed);
                let _guard = PgConnGuard(Arc::clone(&st));
                if let Err(err) = handle_pgwire_conn(stream, peer, st, tls).await {
                    tracing::debug!(peer = %peer, error = %err, "pgwire session closed");
                }
            });
        }
    });

    Ok((local_addr, handle))
}

struct PreparedStmt {
    sql: String,
    param_oids: Vec<i32>,
}

struct BoundPortal {
    bound_sql: String,
    cached_output: Option<PgQueryOutput>,
    row_cursor: usize,
}

async fn handle_pgwire_conn(
    tcp: TcpStream,
    peer: SocketAddr,
    state: Arc<AppState>,
    tls_acceptor: Option<Arc<TlsAcceptor>>,
) -> io::Result<()> {
    let mut stream = PgStream::Plain(tcp);

    // 1. Read StartupMessage (handling optional SSLRequest -> 'S' TLS upgrade or 'N')
    let params = loop {
        let len = stream.read_i32().await?;
        if !(8..=65536).contains(&len) {
            return Ok(());
        }
        let code = stream.read_i32().await?;
        if code == 80877103 {
            // SSLRequest
            if let Some(ref acceptor) = tls_acceptor {
                if !stream.is_tls() {
                    stream.write_all(b"S").await?;
                    stream.flush().await?;
                    let raw_tcp = match stream {
                        PgStream::Plain(s) => s,
                        PgStream::Tls(_) => unreachable!(),
                    };
                    let tls_stream = acceptor
                        .accept(raw_tcp)
                        .await
                        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
                    stream = PgStream::Tls(Box::new(tls_stream));
                    continue;
                }
            }
            stream.write_all(b"N").await?;
            stream.flush().await?;
            continue;
        }
        if code == 80877102 {
            // CancelRequest: acknowledge by closing cleanly
            return Ok(());
        }
        if code != 196608 {
            send_pg_error(&mut stream, "0A000", "Unsupported protocol version").await?;
            return Ok(());
        }
        // Hardened Requirement #3: enforce TLS for non-loopback peers when TLS is configured!
        if tls_acceptor.is_some() && !stream.is_tls() && !is_loopback_ip(peer.ip()) {
            send_pg_error(
                &mut stream,
                "28000",
                "TLS encryption is required for non-loopback connections",
            )
            .await?;
            return Ok(());
        }
        let body_len = (len - 8) as usize;
        let mut buf = vec![0u8; body_len];
        stream.read_exact(&mut buf).await?;
        break parse_startup_params(&buf);
    };

    let username = params
        .iter()
        .find(|(k, _)| k == "user")
        .map(|(_, v)| v.clone())
        .unwrap_or_default();
    let requested_db = params
        .iter()
        .find(|(k, _)| k == "database")
        .map(|(_, v)| v.as_str());

    // Resolve database engine (supports multi-DB workspace routing!)
    let (db_name, engine) = match requested_db {
        Some(db) if !db.is_empty() && !db.eq_ignore_ascii_case("postgres") => state
            .db_registry
            .resolve(Some(db))
            .map(|(n, eng, _)| (n, eng))
            .unwrap_or_else(|_| {
                (
                    state.db_registry.primary_name().to_string(),
                    Arc::clone(&state.engine),
                )
            }),
        _ => (
            state.db_registry.primary_name().to_string(),
            Arc::clone(&state.engine),
        ),
    };

    // Layer 2: Per-DB `_ai_network_rules` CIDR allowlist check
    let db_rules = engine.settings.get_network_rules().unwrap_or_default();
    if let Ok(db_allow) = IpAllowlist::parse_list(&db_rules.allowed_cidrs) {
        if !db_allow.is_allowed(peer.ip()) {
            send_pg_error(
                &mut stream,
                "28000",
                "Client IP address is not permitted by this database's CIDR allowlist",
            )
            .await?;
            return Ok(());
        }
    }

    // 2. Authenticate: SCRAM-SHA-256 for `_ai_db_users` OR Cleartext fallback for `_ai_users`/API key
    let claims: SessionClaims = if let Ok(Some(db_user)) =
        engine.settings.get_db_user_by_username(&username)
    {
        if !db_user.allowed_ips.is_empty() {
            let allow = IpAllowlist::parse_list(&db_user.allowed_ips).unwrap_or_default();
            if !allow.is_allowed(peer.ip()) {
                send_pg_error(
                    &mut stream,
                    "28000",
                    "Client IP is not permitted for this database user",
                )
                .await?;
                return Ok(());
            }
        }

        // Send AuthenticationSASL ('R', code 10, "SCRAM-SHA-256\0\0")
        let mut sasl_init_req = Vec::new();
        let mech_payload = b"SCRAM-SHA-256\0\0";
        sasl_init_req.push(b'R');
        sasl_init_req.extend_from_slice(&((4 + 4 + mech_payload.len()) as i32).to_be_bytes());
        sasl_init_req.extend_from_slice(&10i32.to_be_bytes());
        sasl_init_req.extend_from_slice(mech_payload);
        stream.write_all(&sasl_init_req).await?;
        stream.flush().await?;

        // Expect SASLInitialResponse ('p')
        let tag1 = stream.read_u8().await?;
        let len1 = stream.read_i32().await?;
        if tag1 != b'p' || !(4..=8192).contains(&len1) {
            send_pg_error(&mut stream, "28P01", "Expected SASLInitialResponse").await?;
            return Ok(());
        }
        let mut buf1 = vec![0u8; (len1 - 4) as usize];
        stream.read_exact(&mut buf1).await?;

        let Some((mech_name, rest)) = read_cstr(&buf1) else {
            send_pg_error(&mut stream, "28P01", "Malformed SASLInitialResponse").await?;
            return Ok(());
        };
        if mech_name != "SCRAM-SHA-256" || rest.len() < 4 {
            send_pg_error(
                &mut stream,
                "28P01",
                "Unsupported SASL mechanism (expected SCRAM-SHA-256)",
            )
            .await?;
            return Ok(());
        }
        let init_resp_len = i32::from_be_bytes([rest[0], rest[1], rest[2], rest[3]]);
        if init_resp_len <= 0 || (init_resp_len as usize) > rest.len() - 4 {
            send_pg_error(&mut stream, "28P01", "Invalid SCRAM client-first-message").await?;
            return Ok(());
        }
        let client_first =
            String::from_utf8_lossy(&rest[4..4 + init_resp_len as usize]).to_string();

        let (scram_state, server_first) = match ScramServerState::start(
            &client_first,
            &db_user.salt_b64,
            db_user.iterations,
            &db_user.stored_key_b64,
            &db_user.server_key_b64,
        ) {
            Ok(v) => v,
            Err(e) => {
                send_pg_error(&mut stream, "28P01", &e.to_string()).await?;
                return Ok(());
            }
        };

        // Send AuthenticationSASLContinue ('R', code 11, server_first)
        let mut sasl_cont = Vec::new();
        sasl_cont.push(b'R');
        sasl_cont.extend_from_slice(&((4 + 4 + server_first.len()) as i32).to_be_bytes());
        sasl_cont.extend_from_slice(&11i32.to_be_bytes());
        sasl_cont.extend_from_slice(server_first.as_bytes());
        stream.write_all(&sasl_cont).await?;
        stream.flush().await?;

        // Expect SASLResponse ('p', client-final-message)
        let tag2 = stream.read_u8().await?;
        let len2 = stream.read_i32().await?;
        if tag2 != b'p' || !(4..=8192).contains(&len2) {
            send_pg_error(&mut stream, "28P01", "Expected SASLResponse").await?;
            return Ok(());
        }
        let mut buf2 = vec![0u8; (len2 - 4) as usize];
        stream.read_exact(&mut buf2).await?;
        let client_final = String::from_utf8_lossy(&buf2).to_string();

        let server_final = match scram_state.finish(&client_final) {
            Ok(sf) => sf,
            Err(_) => {
                send_pg_error(&mut stream, "28P01", "SCRAM-SHA-256 authentication failed").await?;
                return Ok(());
            }
        };

        // Send AuthenticationSASLFinal ('R', code 12, server_final)
        let mut sasl_fin = Vec::new();
        sasl_fin.push(b'R');
        sasl_fin.extend_from_slice(&((4 + 4 + server_final.len()) as i32).to_be_bytes());
        sasl_fin.extend_from_slice(&12i32.to_be_bytes());
        sasl_fin.extend_from_slice(server_final.as_bytes());
        stream.write_all(&sasl_fin).await?;
        stream.flush().await?;

        SessionClaims {
            user_id: format!("dbuser:{}", db_user.id),
            email: db_user.username,
            role_id: db_user.role_id.clone(),
            is_admin: db_user.role_id == "admin",
            custom: db_user.claims,
        }
    } else {
        // Fallback: AuthenticationCleartextPassword ('R', code 3) for `_ai_users` / API keys
        let mut auth_req = Vec::with_capacity(9);
        auth_req.push(b'R');
        auth_req.extend_from_slice(&8i32.to_be_bytes());
        auth_req.extend_from_slice(&3i32.to_be_bytes());
        stream.write_all(&auth_req).await?;
        stream.flush().await?;

        let msg_type = stream.read_u8().await?;
        if msg_type != b'p' {
            send_pg_error(
                &mut stream,
                "28P01",
                "Expected password authentication message",
            )
            .await?;
            return Ok(());
        }
        let pw_len = stream.read_i32().await?;
        if !(4..=4096).contains(&pw_len) {
            return Ok(());
        }
        let mut pw_buf = vec![0u8; (pw_len - 4) as usize];
        stream.read_exact(&mut pw_buf).await?;
        let password = String::from_utf8_lossy(&pw_buf)
            .trim_end_matches('\0')
            .to_string();

        match engine.rbac.authenticate(&username, &password) {
            Ok(c) => c,
            Err(_) => {
                if let Some(api_claims) =
                    crate::server::api_v1::authenticate_bearer_for_db(&engine, &password, peer.ip())
                {
                    api_claims
                } else {
                    send_pg_error(&mut stream, "28P01", "password authentication failed").await?;
                    return Ok(());
                }
            }
        }
    };

    // 3. Send AuthenticationOk + ParameterStatus + BackendKeyData + ReadyForQuery
    let mut ok_buf = Vec::new();
    ok_buf.push(b'R');
    ok_buf.extend_from_slice(&8i32.to_be_bytes());
    ok_buf.extend_from_slice(&0i32.to_be_bytes());
    append_param_status(&mut ok_buf, "server_version", "16.0 (Tessera Plane A)");
    append_param_status(&mut ok_buf, "server_encoding", "UTF8");
    append_param_status(&mut ok_buf, "client_encoding", "UTF8");
    append_param_status(&mut ok_buf, "standard_conforming_strings", "on");
    append_param_status(&mut ok_buf, "DateStyle", "ISO, MDY");
    append_param_status(&mut ok_buf, "TimeZone", "UTC");
    append_param_status(&mut ok_buf, "integer_datetimes", "on");
    // BackendKeyData ('K')
    ok_buf.push(b'K');
    ok_buf.extend_from_slice(&12i32.to_be_bytes());
    ok_buf.extend_from_slice(&1i32.to_be_bytes());
    ok_buf.extend_from_slice(&0i32.to_be_bytes());
    append_ready_for_query(&mut ok_buf, b'I');
    stream.write_all(&ok_buf).await?;
    stream.flush().await?;

    // 4. PostgreSQL v3 Simple + Extended Query Protocol Loop with Real ACID Transactions
    let mut tx_state = PgTxState::new();
    let mut prepared_stmts: HashMap<String, PreparedStmt> = HashMap::new();
    let mut portals: HashMap<String, BoundPortal> = HashMap::new();
    let mut out: Vec<u8> = Vec::with_capacity(4096);
    let mut in_extended_error = false;

    while let Ok(tag) = stream.read_u8().await {
        let mlen = stream.read_i32().await?;
        if !(4..=4_194_304).contains(&mlen) {
            break;
        }
        let mut payload = vec![0u8; (mlen - 4) as usize];
        stream.read_exact(&mut payload).await?;

        match tag {
            b'X' => break, // Terminate (tx_state drops -> uncommitted BEGIN rolled back cleanly!)

            // Simple Query ('Q')
            b'Q' => {
                in_extended_error = false;
                let raw_sql = String::from_utf8_lossy(&payload)
                    .trim_end_matches('\0')
                    .trim()
                    .to_string();
                let stmts = split_pg_simple_statements(&raw_sql);
                if stmts.is_empty() {
                    append_empty_query(&mut out);
                } else {
                    for stmt_sql in stmts {
                        match execute_pg_statement(
                            &engine,
                            &db_name,
                            &stmt_sql,
                            &claims,
                            &mut tx_state,
                        )
                        .await
                        {
                            Ok(PgStatementOutcome::Empty) => append_empty_query(&mut out),
                            Ok(PgStatementOutcome::Command(cmd)) => {
                                append_command_complete(&mut out, &cmd);
                            }
                            Ok(PgStatementOutcome::Rows(qr)) => {
                                append_row_description(&mut out, &qr.columns);
                                append_all_data_rows(&mut out, &qr);
                                append_command_complete(&mut out, &qr.command_tag);
                            }
                            Err(err) => {
                                let code = pg_sqlstate_for_error(&err);
                                append_pg_error(&mut out, code, &err.to_string());
                                break;
                            }
                        }
                    }
                }
                append_ready_for_query(&mut out, tx_state.status_byte());
                stream.write_all(&out).await?;
                stream.flush().await?;
                out.clear();
            }

            // Extended Query: Parse ('P')
            b'P' => {
                if in_extended_error {
                    continue;
                }
                match parse_parse_msg(&payload) {
                    Ok((stmt_name, sql, param_oids)) => {
                        if !stmt_name.is_empty()
                            && !prepared_stmts.contains_key(&stmt_name)
                            && prepared_stmts.len() >= MAX_PREPARED_STMTS
                        {
                            append_pg_error(
                                &mut out,
                                "54000",
                                &format!(
                                    "Prepared statement limit ({MAX_PREPARED_STMTS}) exceeded"
                                ),
                            );
                            in_extended_error = true;
                        } else {
                            prepared_stmts.insert(stmt_name, PreparedStmt { sql, param_oids });
                            append_simple_tag(&mut out, b'1'); // ParseComplete
                        }
                    }
                    Err(msg) => {
                        append_pg_error(&mut out, "08P01", &msg);
                        in_extended_error = true;
                    }
                }
            }

            // Extended Query: Bind ('B')
            b'B' => {
                if in_extended_error {
                    continue;
                }
                match parse_bind_msg(&payload) {
                    Ok((portal_name, stmt_name, param_vals)) => {
                        if !portal_name.is_empty()
                            && !portals.contains_key(&portal_name)
                            && portals.len() >= MAX_PORTALS
                        {
                            append_pg_error(
                                &mut out,
                                "54000",
                                &format!("Portal limit ({MAX_PORTALS}) exceeded"),
                            );
                            in_extended_error = true;
                            continue;
                        }
                        let Some(stmt) = prepared_stmts.get(&stmt_name) else {
                            append_pg_error(
                                &mut out,
                                "26000",
                                &format!("Prepared statement '{stmt_name}' does not exist"),
                            );
                            in_extended_error = true;
                            continue;
                        };
                        match bind_pg_parameters(&stmt.sql, &param_vals, &stmt.param_oids) {
                            Ok(bound_sql) => {
                                portals.insert(
                                    portal_name,
                                    BoundPortal {
                                        bound_sql,
                                        cached_output: None,
                                        row_cursor: 0,
                                    },
                                );
                                append_simple_tag(&mut out, b'2'); // BindComplete
                            }
                            Err(err) => {
                                append_pg_error(
                                    &mut out,
                                    pg_sqlstate_for_error(&err),
                                    &err.to_string(),
                                );
                                in_extended_error = true;
                            }
                        }
                    }
                    Err(msg) => {
                        append_pg_error(&mut out, "08P01", &msg);
                        in_extended_error = true;
                    }
                }
            }

            // Extended Query: Describe ('D')
            b'D' => {
                if in_extended_error {
                    continue;
                }
                if payload.is_empty() {
                    append_pg_error(&mut out, "08P01", "Empty Describe message");
                    in_extended_error = true;
                    continue;
                }
                let kind = payload[0];
                let name = read_cstr(&payload[1..])
                    .map(|(s, _)| s.to_string())
                    .unwrap_or_default();

                match kind {
                    b'S' => {
                        let Some(stmt) = prepared_stmts.get(&name) else {
                            append_pg_error(
                                &mut out,
                                "26000",
                                &format!("Prepared statement '{name}' does not exist"),
                            );
                            in_extended_error = true;
                            continue;
                        };
                        let n_params = stmt.param_oids.len().max(count_pg_placeholders(&stmt.sql));
                        let mut oids = stmt.param_oids.clone();
                        oids.resize(n_params, 25); // default TEXT OID for unspecified params
                        append_parameter_description(&mut out, &oids);

                        match describe_pg_statement(&engine, &db_name, &stmt.sql, &claims).await {
                            Ok(Some(cols)) => append_row_description(&mut out, &cols),
                            Ok(None) => append_simple_tag(&mut out, b'n'), // NoData
                            Err(err) => {
                                append_pg_error(
                                    &mut out,
                                    pg_sqlstate_for_error(&err),
                                    &err.to_string(),
                                );
                                in_extended_error = true;
                            }
                        }
                    }
                    b'P' => {
                        let Some(portal) = portals.get(&name) else {
                            append_pg_error(
                                &mut out,
                                "34000",
                                &format!("Portal '{name}' does not exist"),
                            );
                            in_extended_error = true;
                            continue;
                        };
                        match describe_pg_statement(&engine, &db_name, &portal.bound_sql, &claims)
                            .await
                        {
                            Ok(Some(cols)) => append_row_description(&mut out, &cols),
                            Ok(None) => append_simple_tag(&mut out, b'n'), // NoData
                            Err(err) => {
                                append_pg_error(
                                    &mut out,
                                    pg_sqlstate_for_error(&err),
                                    &err.to_string(),
                                );
                                in_extended_error = true;
                            }
                        }
                    }
                    _ => {
                        append_pg_error(
                            &mut out,
                            "08P01",
                            "Invalid Describe target (expected S or P)",
                        );
                        in_extended_error = true;
                    }
                }
            }

            // Extended Query: Execute ('E')
            b'E' => {
                if in_extended_error {
                    continue;
                }
                let Some((portal_name, rest)) = read_cstr(&payload) else {
                    append_pg_error(&mut out, "08P01", "Malformed Execute message");
                    in_extended_error = true;
                    continue;
                };
                if rest.len() < 4 {
                    append_pg_error(&mut out, "08P01", "Missing max_rows in Execute");
                    in_extended_error = true;
                    continue;
                }
                let max_rows = i32::from_be_bytes([rest[0], rest[1], rest[2], rest[3]]);
                let portal_key = portal_name.to_string();

                let Some(portal) = portals.get_mut(&portal_key) else {
                    append_pg_error(
                        &mut out,
                        "34000",
                        &format!("Portal '{portal_key}' does not exist"),
                    );
                    in_extended_error = true;
                    continue;
                };

                if portal.cached_output.is_none() {
                    match execute_pg_statement(
                        &engine,
                        &db_name,
                        &portal.bound_sql,
                        &claims,
                        &mut tx_state,
                    )
                    .await
                    {
                        Ok(PgStatementOutcome::Empty) => {
                            append_empty_query(&mut out);
                            continue;
                        }
                        Ok(PgStatementOutcome::Command(cmd)) => {
                            append_command_complete(&mut out, &cmd);
                            continue;
                        }
                        Ok(PgStatementOutcome::Rows(qr)) => {
                            portal.cached_output = Some(qr);
                            portal.row_cursor = 0;
                        }
                        Err(err) => {
                            append_pg_error(
                                &mut out,
                                pg_sqlstate_for_error(&err),
                                &err.to_string(),
                            );
                            in_extended_error = true;
                            continue;
                        }
                    }
                }

                if let Some(ref qr) = portal.cached_output {
                    let remaining = qr.rows.len().saturating_sub(portal.row_cursor);
                    let to_emit = if max_rows > 0 {
                        (max_rows as usize).min(remaining)
                    } else {
                        remaining
                    };
                    let end = portal.row_cursor + to_emit;
                    for row in &qr.rows[portal.row_cursor..end] {
                        append_json_data_row(&mut out, &qr.columns, row);
                    }
                    portal.row_cursor = end;
                    if portal.row_cursor < qr.rows.len() {
                        append_simple_tag(&mut out, b's'); // PortalSuspended
                    } else {
                        let cmd_tag = qr.command_tag.clone();
                        portal.cached_output = None;
                        portal.row_cursor = 0;
                        append_command_complete(&mut out, &cmd_tag);
                    }
                }
            }

            // Extended Query: Close ('C')
            b'C' => {
                if in_extended_error {
                    continue;
                }
                if payload.is_empty() {
                    append_pg_error(&mut out, "08P01", "Empty Close message");
                    in_extended_error = true;
                    continue;
                }
                let kind = payload[0];
                let name = read_cstr(&payload[1..])
                    .map(|(s, _)| s.to_string())
                    .unwrap_or_default();
                match kind {
                    b'S' => {
                        prepared_stmts.remove(&name);
                        append_simple_tag(&mut out, b'3'); // CloseComplete
                    }
                    b'P' => {
                        portals.remove(&name);
                        append_simple_tag(&mut out, b'3'); // CloseComplete
                    }
                    _ => {
                        append_pg_error(&mut out, "08P01", "Invalid Close target");
                        in_extended_error = true;
                    }
                }
            }

            // Extended Query: Flush ('H')
            b'H' => {
                if !out.is_empty() {
                    stream.write_all(&out).await?;
                    stream.flush().await?;
                    out.clear();
                }
            }

            // Extended Query: Sync ('S')
            b'S' => {
                in_extended_error = false;
                append_ready_for_query(&mut out, tx_state.status_byte());
                stream.write_all(&out).await?;
                stream.flush().await?;
                out.clear();
            }

            other => {
                append_pg_error(
                    &mut out,
                    "0A000",
                    &format!("Unsupported pgwire frontend message tag '0x{other:02x}'"),
                );
                append_ready_for_query(&mut out, tx_state.status_byte());
                stream.write_all(&out).await?;
                stream.flush().await?;
                out.clear();
            }
        }
    }

    Ok(())
}

// ============================================================================
// Wire Frame Parsers & Encoders
// ============================================================================

fn pg_sqlstate_for_error(err: &TesseraError) -> &'static str {
    if err.to_string().contains("current transaction is aborted") {
        return "25P02";
    }
    error_to_pg_sqlstate(err)
}

fn read_cstr(buf: &[u8]) -> Option<(&str, &[u8])> {
    let nul = buf.iter().position(|&b| b == 0)?;
    let s = std::str::from_utf8(&buf[..nul]).ok()?;
    Some((s, &buf[nul + 1..]))
}

fn read_i16_be(buf: &[u8]) -> Option<(i16, &[u8])> {
    if buf.len() < 2 {
        return None;
    }
    Some((i16::from_be_bytes([buf[0], buf[1]]), &buf[2..]))
}

fn read_i32_be(buf: &[u8]) -> Option<(i32, &[u8])> {
    if buf.len() < 4 {
        return None;
    }
    Some((
        i32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]),
        &buf[4..],
    ))
}

fn parse_parse_msg(payload: &[u8]) -> Result<(String, String, Vec<i32>), String> {
    let (stmt_name, rest) = read_cstr(payload).ok_or("Malformed Parse statement name")?;
    let (sql, rest) = read_cstr(rest).ok_or("Malformed Parse SQL")?;
    let (n_params, mut rest) = read_i16_be(rest).ok_or("Missing Parse param count")?;
    if n_params < 0 {
        return Err("Negative parameter count in Parse".into());
    }
    let mut oids = Vec::with_capacity(n_params as usize);
    for _ in 0..n_params {
        let (oid, next) = read_i32_be(rest).ok_or("Truncated Parse param OID")?;
        oids.push(oid);
        rest = next;
    }
    Ok((stmt_name.to_string(), sql.to_string(), oids))
}

fn parse_bind_msg(payload: &[u8]) -> Result<(String, String, Vec<Option<String>>), String> {
    let (portal_name, rest) = read_cstr(payload).ok_or("Malformed Bind portal name")?;
    let (stmt_name, rest) = read_cstr(rest).ok_or("Malformed Bind statement name")?;
    let (n_fmt, mut rest) = read_i16_be(rest).ok_or("Missing Bind param format count")?;
    if n_fmt < 0 {
        return Err("Negative param format count in Bind".into());
    }
    for _ in 0..n_fmt {
        let (_, next) = read_i16_be(rest).ok_or("Truncated Bind param format code")?;
        rest = next;
    }

    let (n_vals, mut rest) = read_i16_be(rest).ok_or("Missing Bind param value count")?;
    if n_vals < 0 {
        return Err("Negative param value count in Bind".into());
    }
    let mut values = Vec::with_capacity(n_vals as usize);
    for _ in 0..n_vals {
        let (vlen, next) = read_i32_be(rest).ok_or("Truncated Bind param length")?;
        rest = next;
        if vlen < 0 {
            values.push(None);
        } else {
            let ulen = vlen as usize;
            if rest.len() < ulen {
                return Err("Truncated Bind param bytes".into());
            }
            let s = String::from_utf8_lossy(&rest[..ulen]).to_string();
            values.push(Some(s));
            rest = &rest[ulen..];
        }
    }
    Ok((portal_name.to_string(), stmt_name.to_string(), values))
}

fn parse_startup_params(buf: &[u8]) -> Vec<(String, String)> {
    let parts: Vec<&[u8]> = buf.split(|&b| b == 0).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < parts.len() {
        let k = String::from_utf8_lossy(parts[i]).to_string();
        if k.is_empty() {
            break;
        }
        let v = String::from_utf8_lossy(parts[i + 1]).to_string();
        out.push((k, v));
        i += 2;
    }
    out
}

fn append_simple_tag(out: &mut Vec<u8>, tag: u8) {
    out.push(tag);
    out.extend_from_slice(&4i32.to_be_bytes());
}

fn append_empty_query(out: &mut Vec<u8>) {
    append_simple_tag(out, b'I');
}

fn append_param_status(out: &mut Vec<u8>, key: &str, val: &str) {
    let len = 4 + key.len() + 1 + val.len() + 1;
    out.push(b'S');
    out.extend_from_slice(&(len as i32).to_be_bytes());
    out.extend_from_slice(key.as_bytes());
    out.push(0);
    out.extend_from_slice(val.as_bytes());
    out.push(0);
}

fn append_ready_for_query(out: &mut Vec<u8>, status: u8) {
    out.push(b'Z');
    out.extend_from_slice(&5i32.to_be_bytes());
    out.push(status);
}

fn append_command_complete(out: &mut Vec<u8>, tag: &str) {
    let len = 4 + tag.len() + 1;
    out.push(b'C');
    out.extend_from_slice(&(len as i32).to_be_bytes());
    out.extend_from_slice(tag.as_bytes());
    out.push(0);
}

fn append_parameter_description(out: &mut Vec<u8>, oids: &[i32]) {
    let mut body = Vec::with_capacity(2 + oids.len() * 4);
    body.extend_from_slice(&(oids.len() as i16).to_be_bytes());
    for oid in oids {
        body.extend_from_slice(&oid.to_be_bytes());
    }
    out.push(b't');
    out.extend_from_slice(&((body.len() + 4) as i32).to_be_bytes());
    out.extend_from_slice(&body);
}

fn append_row_description(out: &mut Vec<u8>, columns: &[PgColumnMeta]) {
    let mut body = Vec::new();
    body.extend_from_slice(&(columns.len() as i16).to_be_bytes());
    for col in columns {
        body.extend_from_slice(col.name.as_bytes());
        body.push(0);
        body.extend_from_slice(&0i32.to_be_bytes()); // table OID
        body.extend_from_slice(&0i16.to_be_bytes()); // attr num
        body.extend_from_slice(&col.type_oid.to_be_bytes()); // Real PG Type OID!
        body.extend_from_slice(&col.type_len.to_be_bytes()); // Real typlen
        body.extend_from_slice(&(-1i32).to_be_bytes()); // typemod
        body.extend_from_slice(&0i16.to_be_bytes()); // text format
    }
    out.push(b'T');
    out.extend_from_slice(&((body.len() + 4) as i32).to_be_bytes());
    out.extend_from_slice(&body);
}

fn append_all_data_rows(out: &mut Vec<u8>, qr: &PgQueryOutput) {
    for row in &qr.rows {
        append_json_data_row(out, &qr.columns, row);
    }
}

fn append_json_data_row(
    out: &mut Vec<u8>,
    columns: &[PgColumnMeta],
    row: &crate::contracts::RowMap,
) {
    let vals: Vec<Option<String>> = columns
        .iter()
        .map(|c| match row.get(&c.name) {
            None | Some(serde_json::Value::Null) => None,
            Some(serde_json::Value::Bool(b)) => Some(if *b { "t" } else { "f" }.to_string()),
            Some(serde_json::Value::String(s)) => Some(s.clone()),
            Some(v) => Some(v.to_string()),
        })
        .collect();
    append_data_row(out, &vals);
}

fn append_data_row(out: &mut Vec<u8>, vals: &[Option<String>]) {
    let mut body = Vec::new();
    body.extend_from_slice(&(vals.len() as i16).to_be_bytes());
    for v in vals {
        match v {
            None => body.extend_from_slice(&(-1i32).to_be_bytes()),
            Some(s) => {
                body.extend_from_slice(&(s.len() as i32).to_be_bytes());
                body.extend_from_slice(s.as_bytes());
            }
        }
    }
    out.push(b'D');
    out.extend_from_slice(&((body.len() + 4) as i32).to_be_bytes());
    out.extend_from_slice(&body);
}

fn append_pg_error(out: &mut Vec<u8>, sqlstate: &str, message: &str) {
    let mut body = Vec::new();
    body.push(b'S');
    body.extend_from_slice(b"ERROR\0");
    body.push(b'C');
    body.extend_from_slice(sqlstate.as_bytes());
    body.push(0);
    body.push(b'M');
    body.extend_from_slice(message.as_bytes());
    body.push(0);
    body.push(0);

    out.push(b'E');
    out.extend_from_slice(&((body.len() + 4) as i32).to_be_bytes());
    out.extend_from_slice(&body);
}

async fn send_pg_error(stream: &mut PgStream, sqlstate: &str, message: &str) -> io::Result<()> {
    let mut frame = Vec::new();
    append_pg_error(&mut frame, sqlstate, message);
    stream.write_all(&frame).await?;
    stream.flush().await
}

/// Helper to check whether an IPv4/IPv6 address is loopback.
pub fn is_loopback_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback(),
        IpAddr::V6(v6) => v6 == Ipv6Addr::LOCALHOST || v6.is_loopback(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    use crate::contracts::{Role, RowMap, StorageProvider};
    use crate::query::PlaneAEngine;
    use crate::server::ServerConfig;

    #[test]
    fn cidr_allowlist_matches_ipv4_ipv6_and_rejects_outside() {
        let list = IpAllowlist::parse_list(&[
            "127.0.0.1/32, 10.0.0.0/8".into(),
            "203.0.113.42".into(),
            "::1/128".into(),
        ])
        .unwrap();

        assert!(list.is_allowed("127.0.0.1".parse().unwrap()));
        assert!(list.is_allowed("10.24.5.9".parse().unwrap()));
        assert!(list.is_allowed("203.0.113.42".parse().unwrap()));
        assert!(list.is_allowed("::1".parse().unwrap()));
        assert!(!list.is_allowed("192.168.1.5".parse().unwrap()));
        assert!(!list.is_allowed("203.0.113.43".parse().unwrap()));
    }

    #[test]
    fn remote_db_bind_requires_tls_unless_unsafe_override() {
        assert!(validate_db_network_security("127.0.0.1", None, None, false).is_ok());
        assert!(validate_db_network_security("localhost", None, None, false).is_ok());
        assert!(validate_db_network_security("::1", None, None, false).is_ok());

        let err = validate_db_network_security("0.0.0.0", None, None, false).unwrap_err();
        assert_eq!(err.error_code(), "ERR_FORBIDDEN");

        let lan_err = validate_db_network_security("192.168.1.10", None, None, false).unwrap_err();
        assert_eq!(lan_err.error_code(), "ERR_FORBIDDEN");

        assert!(validate_db_network_security("0.0.0.0", None, None, true).is_ok());
    }

    #[tokio::test]
    async fn pgwire_loopback_authenticates_executes_select_and_blocks_unauthorized_table() {
        let dir = tempfile::tempdir().unwrap();
        let engine = Arc::new(PlaneAEngine::open(dir.path().join("pg.tsr")).unwrap());
        engine
            .schema
            .apply_ddl(
                "CREATE TABLE invoices (id TEXT PRIMARY KEY, amount REAL NOT NULL);\n\
                 CREATE TABLE payroll (id TEXT PRIMARY KEY, salary REAL NOT NULL);",
            )
            .unwrap();
        let mut r = RowMap::new();
        r.insert("id".into(), serde_json::json!("inv-1"));
        r.insert("amount".into(), serde_json::json!(750.0));
        let mut tx = engine.storage.begin_tx().unwrap();
        tx.put("invoices", "inv-1", &serde_json::to_vec(&r).unwrap())
            .unwrap();
        engine.storage.commit_tx(tx).unwrap();

        engine
            .rbac
            .create_role(Role {
                id: "analyst".into(),
                name: "Analyst".into(),
                allowed_tables: vec!["invoices".into()],
                can_write: false,
                can_compile_dblets: false,
                can_use_mcp: false,
            })
            .unwrap();
        engine
            .rbac
            .create_user(
                "analyst@acme.test",
                "supersecret123",
                "analyst",
                HashMap::new(),
                false,
            )
            .unwrap();

        let state = Arc::new(AppState::new(
            Arc::clone(&engine),
            ServerConfig::default(),
            None,
        ));
        let allow = IpAllowlist::parse_list(&["127.0.0.1/32".into()]).unwrap();
        let (addr, handle) = bind_pgwire_listener(state, IpAddr::V4(Ipv4Addr::LOCALHOST), 0, allow)
            .await
            .unwrap();

        let mut client = TcpStream::connect(addr).await.unwrap();
        let mut startup = Vec::new();
        startup.extend_from_slice(&196608i32.to_be_bytes());
        startup.extend_from_slice(b"user\0analyst@acme.test\0database\0pg\0\0");
        let total_len = (startup.len() + 4) as i32;
        client.write_all(&total_len.to_be_bytes()).await.unwrap();
        client.write_all(&startup).await.unwrap();

        let tag = client.read_u8().await.unwrap();
        assert_eq!(tag, b'R');
        let _len = client.read_i32().await.unwrap();
        assert_eq!(client.read_i32().await.unwrap(), 3);

        let pw = b"supersecret123\0";
        client.write_all(b"p").await.unwrap();
        client
            .write_all(&((pw.len() + 4) as i32).to_be_bytes())
            .await
            .unwrap();
        client.write_all(pw).await.unwrap();

        loop {
            let t = client.read_u8().await.unwrap();
            let l = client.read_i32().await.unwrap() as usize;
            let mut b = vec![0u8; l - 4];
            client.read_exact(&mut b).await.unwrap();
            if t == b'Z' {
                break;
            }
        }

        let q1 = b"SELECT id, amount FROM invoices\0";
        client.write_all(b"Q").await.unwrap();
        client
            .write_all(&((q1.len() + 4) as i32).to_be_bytes())
            .await
            .unwrap();
        client.write_all(q1).await.unwrap();

        let mut saw_row = false;
        loop {
            let t = client.read_u8().await.unwrap();
            let l = client.read_i32().await.unwrap() as usize;
            let mut b = vec![0u8; l - 4];
            client.read_exact(&mut b).await.unwrap();
            if t == b'D' {
                let s = String::from_utf8_lossy(&b);
                if s.contains("inv-1") {
                    saw_row = true;
                }
            }
            if t == b'Z' {
                break;
            }
        }
        assert!(saw_row, "pgwire SELECT must return authorized rows");

        let q2 = b"SELECT * FROM payroll\0";
        client.write_all(b"Q").await.unwrap();
        client
            .write_all(&((q2.len() + 4) as i32).to_be_bytes())
            .await
            .unwrap();
        client.write_all(q2).await.unwrap();

        let mut saw_denied = false;
        loop {
            let t = client.read_u8().await.unwrap();
            let l = client.read_i32().await.unwrap() as usize;
            let mut b = vec![0u8; l - 4];
            client.read_exact(&mut b).await.unwrap();
            if t == b'E' && String::from_utf8_lossy(&b).contains("42501") {
                saw_denied = true;
            }
            if t == b'Z' {
                break;
            }
        }
        assert!(
            saw_denied,
            "pgwire must enforce Plane A RBAC and reject unauthorized tables with 42501"
        );

        handle.abort();
    }
}
