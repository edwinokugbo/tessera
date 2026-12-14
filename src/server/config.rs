//! Server configuration and Gate 5.2 debug-mode loopback bind guardrail.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;

use crate::contracts::{ErrorSinkMode, TesseraError, TesseraResult};

/// Runtime configuration for the embedded Tessera HTTP/HTMX server & dedicated headless DB listener.
#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub host: String,
    pub port: u16,
    pub debug: bool,
    pub unsafe_remote_debug: bool,
    pub error_sinks: Vec<ErrorSinkMode>,
    pub enable_mcp: bool,
    /// When `true`, disables the HTTP UI shell & Plane B completely (pure Plane A DB daemon).
    pub headless: bool,
    /// Optional dedicated PostgreSQL Wire Protocol (`pgwire`) port (defaults to `5433` when headless).
    pub db_port: Option<u16>,
    /// Bind address for `--db-port` (strictly `127.0.0.1` by default — Rule 10).
    pub db_bind: String,
    /// Instance-level TCP accept-layer IPv4/IPv6 CIDR allowlist.
    pub db_allow_ips: Vec<String>,
    /// TLS certificate path required when `--db-bind` is non-loopback (unless `--unsafe-no-tls`).
    pub tls_cert: Option<PathBuf>,
    /// TLS private key path required when `--db-bind` is non-loopback (unless `--unsafe-no-tls`).
    pub tls_key: Option<PathBuf>,
    /// Explicit override allowing plaintext non-loopback `--db-bind` inside encrypted tunnels.
    pub unsafe_no_tls: bool,
    /// Opt-in trust for `X-Forwarded-For` / `X-Real-IP` / `X-Forwarded-Proto` from loopback/private peers.
    pub trust_proxy_headers: bool,
    /// Instance-level allowed CORS origins for `/api/v1/*`, `/storage/v1/*`, and `/public/*`.
    pub cors_origins: Vec<String>,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".to_string(),
            port: 8080,
            debug: false,
            unsafe_remote_debug: false,
            error_sinks: vec![ErrorSinkMode::Log],
            enable_mcp: false,
            headless: false,
            db_port: None,
            db_bind: "127.0.0.1".to_string(),
            db_allow_ips: Vec::new(),
            tls_cert: None,
            tls_key: None,
            unsafe_no_tls: false,
            trust_proxy_headers: false,
            cors_origins: Vec::new(),
        }
    }
}

/// Validates and resolves the HTTP bind address, enforcing **Gate 5.2 (Debug Mode Localhost Lock)**.
///
/// When `cfg.debug && !cfg.unsafe_remote_debug`, any non-loopback address (`0.0.0.0`, `::`,
/// LAN/public IP, or non-localhost hostname) is rejected with `TesseraError::Forbidden`.
pub fn validate_bind_address(cfg: &ServerConfig) -> TesseraResult<SocketAddr> {
    let host_trimmed = cfg.host.trim();
    let ip: IpAddr = if host_trimmed.eq_ignore_ascii_case("localhost") {
        IpAddr::V4(Ipv4Addr::LOCALHOST)
    } else {
        host_trimmed.parse::<IpAddr>().map_err(|_| {
            TesseraError::InvalidInput(format!(
                "Invalid host address '{}': expected an IP address or 'localhost'",
                cfg.host
            ))
        })?
    };

    if cfg.debug && !cfg.unsafe_remote_debug && !ip.is_loopback() {
        return Err(TesseraError::Forbidden(
            "Debug mode refuses to bind to non-loopback address without --unsafe-remote-debug"
                .to_string(),
        ));
    }

    Ok(SocketAddr::new(ip, cfg.port))
}
