//! Tessera (`tessera-db`) single-binary CLI entrypoint.
//!
//! Commands:
//! - `tessera init <db_path> [--pack <name_or_path>] [--demo-seed]`
//! - `tessera serve <db_path> [--host 127.0.0.1] [--port 8080] [--debug] [--unsafe-remote-debug] [--error-sink log,email,webhook] [--mcp]`
//! - `tessera import <db_path> --table <name> <input_file> [--format csv|json|ndjson] [--dry-run]`
//! - `tessera export <db_path> [--table <name>] [--full] [--format csv|json|parquet|sql] [--snapshot] [--include-system] [--out <file>]`
//! - `tessera migrate <db_path> [--dir <migrations_dir> | --file <migration.sql>] [--dry-run] [--status] [--name <label>] [--unlock]`

use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use clap::{Parser, Subcommand, ValueEnum};
use tracing_subscriber::EnvFilter;

use tessera_db::ai::HttpInferenceProvider;
use tessera_db::contracts::{
    ErrorSinkMode, ExportFormat, ImportFormat, InferenceProvider, SessionClaims, TesseraError,
    TesseraResult,
};
use tessera_db::io::IoEngine;
use tessera_db::query::PlaneAEngine;
use tessera_db::schema::PackLoader;
use tessera_db::server::{serve, validate_bind_address, AppState, ServerConfig};

#[derive(Debug, Parser)]
#[command(
    name = "tessera",
    version,
    about = "Tessera — The AI-first embedded database that compiles your schema into a live web application."
)]
struct Cli {
    /// Optional database access key / encryption passphrase (also reads `TESSERA_DB_KEY`).
    #[arg(long, global = true)]
    db_key: Option<String>,
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Initialize a blank-slate `.tsr` database (optionally loading an opt-in `.tsrpack` starter pack).
    Init {
        /// Path to the `.tsr` database file to initialize.
        db_path: PathBuf,
        /// Optional industry starter pack name or directory path.
        #[arg(long)]
        pack: Option<String>,
        /// Optional: load the starter pack's `demo_seed.sql` rows.
        #[arg(long, default_value_t = false)]
        demo_seed: bool,
        /// When `--db-key` is supplied, store an access-lock gate only without encrypting values on disk.
        #[arg(long, default_value_t = false)]
        lock_only: bool,
    },
    /// Start the embedded Tessera engine, Admin Manager, Admin DB Browser, and Thin Frontend Shell.
    Serve {
        /// Path to the `.tsr` database file.
        db_path: PathBuf,
        /// Host address to bind the HTTP UI/API server (defaults to 127.0.0.1).
        #[arg(long, alias = "bind", default_value = "127.0.0.1")]
        host: String,
        /// Port to bind the HTTP UI/API server (defaults to 8080).
        #[arg(long, default_value_t = 8080)]
        port: u16,
        /// Enable local diagnostic drawer on errors (locks bind to loopback unless --unsafe-remote-debug).
        #[arg(long, default_value_t = false)]
        debug: bool,
        /// Override the loopback-only safety lock when running with --debug.
        #[arg(long, default_value_t = false)]
        unsafe_remote_debug: bool,
        /// Diagnostic error sinks (comma-separated: log,email,webhook).
        #[arg(long, value_delimiter = ',', default_values_t = vec![CliErrorSink::Log])]
        error_sink: Vec<CliErrorSink>,
        /// Enable opt-in RBAC/RLS-governed MCP JSON-RPC bridge at `/_mcp`.
        #[arg(long, default_value_t = false)]
        mcp: bool,
        /// Pure Plane A headless database mode (disables HTTP UI shell and Plane B completely).
        #[arg(long, alias = "no-ui", default_value_t = false)]
        headless: bool,
        /// Dedicated PostgreSQL Wire Protocol (`pgwire`) DB port (e.g. 5433; auto-enabled in --headless).
        #[arg(long)]
        db_port: Option<u16>,
        /// Bind address for `--db-port` (defaults to 127.0.0.1; non-loopback requires TLS unless --unsafe-no-tls).
        #[arg(long, default_value = "127.0.0.1")]
        db_bind: String,
        /// Comma-separated IPv4/IPv6 CIDR allowlist enforced at the TCP accept layer (e.g. 127.0.0.1/32,10.0.0.0/8).
        #[arg(long, value_delimiter = ',')]
        db_allow_ips: Vec<String>,
        /// TLS certificate PEM path required when exposing `--db-port` beyond loopback.
        #[arg(long)]
        tls_cert: Option<PathBuf>,
        /// TLS private key PEM path required when exposing `--db-port` beyond loopback.
        #[arg(long)]
        tls_key: Option<PathBuf>,
        /// Explicit override allowing plaintext non-loopback `--db-bind` inside private tunnels.
        #[arg(long, default_value_t = false)]
        unsafe_no_tls: bool,
        /// Optional path to a dedicated 32-byte/passphrase master key file for `_ai_vault` AEAD encryption.
        #[arg(long)]
        vault_key_file: Option<PathBuf>,
        /// Trust `X-Forwarded-For` / `X-Real-IP` / `X-Forwarded-Proto` when sent by a loopback/private reverse proxy.
        #[arg(long, default_value_t = false)]
        trust_proxy: bool,
        /// Comma-separated allowed CORS origins for `/api/v1/*`, `/storage/v1/*`, and `/public/*` (e.g. http://127.0.0.1:5173).
        #[arg(long, value_delimiter = ',')]
        cors_origins: Vec<String>,
    },
    /// Import rows or a `.sql` schema+data dump into Tessera inside ACID transactions (supports `--dry-run`).
    Import {
        /// Path to the `.tsr` database file.
        db_path: PathBuf,
        /// Target table name (required for CSV/JSON/NDJSON; omit for `.sql` schema+data dumps).
        #[arg(long)]
        table: Option<String>,
        /// Input file path (SQL, CSV, JSON, or NDJSON).
        input_file: PathBuf,
        /// Input data format (auto-detected from file extension if omitted).
        #[arg(long)]
        format: Option<CliImportFormat>,
        /// Validate every row against schema, FKs, and CHECK constraints without committing.
        #[arg(long, default_value_t = false)]
        dry_run: bool,
    },
    /// Deterministically export a table, portable SQL dump, or hot `.tsr` binary snapshot.
    Export {
        /// Path to the `.tsr` database file.
        db_path: PathBuf,
        /// Export a single user table.
        #[arg(long)]
        table: Option<String>,
        /// Export the full database as a portable SQL dump.
        #[arg(long, default_value_t = false)]
        full: bool,
        /// Output format for table or full export.
        #[arg(long)]
        format: Option<CliExportFormat>,
        /// Take a crash-safe hot binary `.tsr` snapshot.
        #[arg(long, default_value_t = false)]
        snapshot: bool,
        /// Include `_ai_dblets`, `_ai_policies`, and `_ai_settings` in `--full --format=sql` dumps.
        #[arg(long, default_value_t = false)]
        include_system: bool,
        /// Output file path (defaults to stdout for text/binary table dumps, required or derived for --snapshot).
        #[arg(long, short = 'o')]
        out: Option<PathBuf>,
    },
    /// Preview or apply versioned, checksum-verified SQL schema migrations (`ALTER TABLE`, `DROP TABLE`, `CREATE VIEW`).
    Migrate {
        /// Path to the `.tsr` database file.
        db_path: PathBuf,
        /// Directory of `.sql` migration files applied in sorted filename order.
        #[arg(long)]
        dir: Option<PathBuf>,
        /// Single `.sql` migration file to preview or apply.
        #[arg(long)]
        file: Option<PathBuf>,
        /// Optional explicit migration label (defaults to filename stem).
        #[arg(long)]
        name: Option<String>,
        /// Preview structural diff & destructive warnings without mutating disk.
        #[arg(long, default_value_t = false)]
        dry_run: bool,
        /// Print the applied migrations ledger (`_ai_meta["migrations"]`) and exit.
        #[arg(long, default_value_t = false)]
        status: bool,
        /// Explicitly permit migrating a locked schema (records an immutable audit event).
        #[arg(long, default_value_t = false)]
        unlock: bool,
    },
    /// Compact a `.tsr` database file online (`VACUUM`), reclaiming freed pages.
    Vacuum {
        /// Path to the `.tsr` database file.
        db_path: PathBuf,
    },
    /// Create a verified rotating hot `.tsr` backup snapshot with SHA-256 manifest.
    Backup {
        /// Path to the `.tsr` database file.
        db_path: PathBuf,
        /// Destination directory for rotating snapshots.
        #[arg(long, default_value = "backups")]
        out_dir: PathBuf,
        /// Number of newest snapshots to retain (1..=365).
        #[arg(long, default_value_t = 7)]
        retain: usize,
        /// Verify SHA-256 checksum & snapshot readability (always enforced before rotation).
        #[arg(long, default_value_t = true)]
        verify: bool,
    },
    /// Install, start, stop, or inspect Tessera as a background OS service (Windows, Linux systemd, macOS launchd).
    Service {
        #[command(subcommand)]
        action: ServiceAction,
    },
}

#[derive(Debug, Subcommand)]
enum ServiceAction {
    /// Register Tessera as a system/user background service.
    Install {
        /// Path to the `.tsr` database file.
        #[arg(long)]
        db: PathBuf,
        /// Service identifier (alphanumeric, `-`, `_`).
        #[arg(long, default_value = "tessera")]
        name: String,
        /// Host address for the HTTP UI/API server.
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        /// Port for the HTTP UI/API server.
        #[arg(long, default_value_t = 8080)]
        port: u16,
        /// Optional PostgreSQL Wire Protocol (`pgwire`) port (e.g. 5433).
        #[arg(long)]
        db_port: Option<u16>,
        /// Run in pure Plane A headless database mode.
        #[arg(long, default_value_t = false)]
        headless: bool,
        /// Register machine-wide (requires root/Administrator); defaults to user-level auto-start.
        #[arg(long, default_value_t = false)]
        system: bool,
        /// Start the service immediately after installing.
        #[arg(long, default_value_t = true)]
        start: bool,
    },
    /// Start an installed Tessera background service.
    Start {
        #[arg(long, default_value = "tessera")]
        name: String,
        #[arg(long, default_value_t = false)]
        system: bool,
    },
    /// Stop a running Tessera background service.
    Stop {
        #[arg(long, default_value = "tessera")]
        name: String,
        #[arg(long, default_value_t = false)]
        system: bool,
    },
    /// Stop and remove a Tessera background service registration.
    Uninstall {
        #[arg(long, default_value = "tessera")]
        name: String,
        #[arg(long, default_value_t = false)]
        system: bool,
    },
    /// Show live installation and running status of a Tessera service.
    Status {
        #[arg(long, default_value = "tessera")]
        name: String,
        #[arg(long, default_value_t = false)]
        system: bool,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliErrorSink {
    Log,
    Email,
    Webhook,
}

impl std::fmt::Display for CliErrorSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CliErrorSink::Log => write!(f, "log"),
            CliErrorSink::Email => write!(f, "email"),
            CliErrorSink::Webhook => write!(f, "webhook"),
        }
    }
}

impl From<CliErrorSink> for ErrorSinkMode {
    fn from(v: CliErrorSink) -> Self {
        match v {
            CliErrorSink::Log => ErrorSinkMode::Log,
            CliErrorSink::Email => ErrorSinkMode::Email,
            CliErrorSink::Webhook => ErrorSinkMode::Webhook,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliImportFormat {
    Sql,
    Csv,
    Json,
    Ndjson,
    Xlsx,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliExportFormat {
    Csv,
    Json,
    Parquet,
    Sql,
    Xlsx,
}

impl From<CliExportFormat> for ExportFormat {
    fn from(v: CliExportFormat) -> Self {
        match v {
            CliExportFormat::Csv => ExportFormat::Csv,
            CliExportFormat::Json => ExportFormat::Json,
            CliExportFormat::Parquet => ExportFormat::Parquet,
            CliExportFormat::Sql => ExportFormat::Sql,
            CliExportFormat::Xlsx => ExportFormat::Csv,
        }
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .try_init();

    let cli = Cli::parse();
    match run(cli).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("tessera error [{}]: {}", err.error_code(), err);
            ExitCode::FAILURE
        }
    }
}

async fn run(cli: Cli) -> TesseraResult<()> {
    let db_key = cli.db_key.or_else(|| {
        std::env::var("TESSERA_DB_KEY")
            .ok()
            .filter(|v| !v.trim().is_empty())
    });
    match cli.command {
        Commands::Init {
            db_path,
            pack,
            demo_seed,
            lock_only,
        } => {
            let engine =
                PlaneAEngine::open_with_key(&db_path, db_key.as_deref(), true, !lock_only)?;
            if let Some(pack_arg) = pack {
                let resolved = PackLoader::resolve_pack_path(&pack_arg)?;
                let starter_pack = PackLoader::load_from_dir(&resolved)?;
                engine.apply_starter_pack(&starter_pack, demo_seed)?;
                println!(
                    "Initialized '{}' with starter pack '{}' v{} (demo_seed={}).",
                    db_path.display(),
                    starter_pack.name,
                    starter_pack.version,
                    demo_seed
                );
            } else {
                println!(
                    "Initialized blank-slate Tessera database at '{}'.",
                    db_path.display()
                );
            }
            engine.flush()?;
            Ok(())
        }

        Commands::Serve {
            db_path,
            host,
            port,
            debug,
            unsafe_remote_debug,
            error_sink,
            mcp,
            headless,
            db_port,
            db_bind,
            db_allow_ips,
            tls_cert,
            tls_key,
            unsafe_no_tls,
            vault_key_file,
            trust_proxy,
            cors_origins,
        } => {
            let config = ServerConfig {
                host,
                port,
                debug,
                unsafe_remote_debug,
                error_sinks: error_sink.into_iter().map(Into::into).collect(),
                enable_mcp: mcp,
                headless,
                db_port,
                db_bind,
                db_allow_ips,
                tls_cert,
                tls_key,
                unsafe_no_tls,
                trust_proxy_headers: trust_proxy,
                cors_origins,
            };
            // Validate Gate 5.2 loopback lock & Rule 10 DB TLS guardrails before opening state.
            if !config.headless {
                let _addr = validate_bind_address(&config)?;
            }
            if config.headless || config.db_port.is_some() {
                let _db_ip = tessera_db::server::network::validate_db_network_security(
                    &config.db_bind,
                    config.tls_cert.as_deref(),
                    config.tls_key.as_deref(),
                    config.unsafe_no_tls,
                )?;
            }

            // Support serving either a single `.tsr` file OR a workspace directory (with 1-level subfolders).
            let explicit_workspace_root = if db_path.is_dir() {
                Some(db_path.clone())
            } else {
                None
            };
            let resolved_db_path = if db_path.is_dir() {
                let mut candidates: Vec<PathBuf> = Vec::new();
                if let Ok(entries) = std::fs::read_dir(&db_path) {
                    for entry in entries.flatten() {
                        let p = entry.path();
                        if p.is_file()
                            && p.extension()
                                .and_then(|ext| ext.to_str())
                                .map(|ext| ext.eq_ignore_ascii_case("tsr"))
                                .unwrap_or(false)
                        {
                            candidates.push(p);
                        } else if p.is_dir() {
                            let dname = entry.file_name().to_string_lossy().to_string();
                            if !dname.starts_with('.') && !dname.ends_with("_backups") {
                                if let Ok(sub) = std::fs::read_dir(&p) {
                                    for se in sub.flatten() {
                                        let sp = se.path();
                                        if sp.is_file()
                                            && sp
                                                .extension()
                                                .and_then(|ext| ext.to_str())
                                                .map(|ext| ext.eq_ignore_ascii_case("tsr"))
                                                .unwrap_or(false)
                                        {
                                            candidates.push(sp);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                candidates.sort();
                candidates
                    .into_iter()
                    .next()
                    .unwrap_or_else(|| db_path.join("default.tsr"))
            } else {
                db_path
            };

            let engine = Arc::new(PlaneAEngine::open_with_key(
                &resolved_db_path,
                db_key.as_deref(),
                false,
                true,
            )?);
            if let Some(ref key_path) = vault_key_file {
                engine.vault.unlock_from_key_file(key_path)?;
            }
            // Pure headless mode skips Plane B completely (zero AI initialization).
            let inference: Option<Arc<dyn InferenceProvider>> = if config.headless {
                None
            } else {
                engine.settings.get()?.inference.map(|mut cfg| {
                    if let Some(ref raw_key) = cfg.api_key {
                        if let Ok(resolved) = engine.vault.resolve_secret(raw_key) {
                            cfg.api_key = Some(resolved);
                        }
                    }
                    Arc::new(HttpInferenceProvider::new(cfg)) as Arc<dyn InferenceProvider>
                })
            };

            let state = match explicit_workspace_root {
                Some(ws_root) => Arc::new(AppState::with_workspace_root_and_db_key(
                    engine, config, inference, ws_root, db_key,
                )),
                None => {
                    let ws_root = resolved_db_path
                        .parent()
                        .filter(|p| !p.as_os_str().is_empty())
                        .map(PathBuf::from)
                        .unwrap_or_else(|| PathBuf::from("."));
                    Arc::new(AppState::with_workspace_root_and_db_key(
                        engine, config, inference, ws_root, db_key,
                    ))
                }
            };
            serve(state).await
        }

        Commands::Import {
            db_path,
            table,
            input_file,
            format,
            dry_run,
        } => {
            let started = std::time::Instant::now();
            let is_sql = matches!(format, Some(CliImportFormat::Sql))
                || (format.is_none()
                    && input_file
                        .extension()
                        .and_then(|s| s.to_str())
                        .map(|s| s.eq_ignore_ascii_case("sql"))
                        .unwrap_or(false));

            let engine = Arc::new(PlaneAEngine::open_with_key(
                &db_path,
                db_key.as_deref(),
                false,
                true,
            )?);
            let io = IoEngine::new(Arc::clone(&engine));
            let report = if is_sql {
                io.import_sql_file(&input_file, dry_run)?
            } else {
                let tbl = table.ok_or_else(|| {
                    TesseraError::InvalidInput(
                        "--table <name> is required for CSV/JSON/NDJSON imports".into(),
                    )
                })?;
                let is_xlsx = matches!(format, Some(CliImportFormat::Xlsx))
                    || (format.is_none()
                        && input_file
                            .extension()
                            .and_then(|s| s.to_str())
                            .map(|s| {
                                s.eq_ignore_ascii_case("xlsx")
                                    || s.eq_ignore_ascii_case("xls")
                                    || s.eq_ignore_ascii_case("ods")
                            })
                            .unwrap_or(false));
                let bytes = std::fs::read(&input_file).map_err(|e| {
                    TesseraError::ImportExport(format!(
                        "Failed to read import file '{}': {e}",
                        input_file.display()
                    ))
                })?;
                if is_xlsx {
                    io.import_table_xlsx(&tbl, &bytes, dry_run)?
                } else {
                    let fmt = match format {
                        Some(CliImportFormat::Csv) => ImportFormat::Csv,
                        Some(CliImportFormat::Json) => ImportFormat::Json,
                        Some(CliImportFormat::Ndjson) => ImportFormat::Ndjson,
                        Some(CliImportFormat::Sql) | Some(CliImportFormat::Xlsx) => unreachable!(),
                        None => detect_import_format(&input_file)?,
                    };
                    io.import_table(&tbl, fmt, &bytes, dry_run)?
                }
            };
            engine.flush()?;
            let elapsed = started.elapsed().as_secs_f64();
            let rps = if elapsed > 0.0 {
                (report.rows_committed as f64) / elapsed
            } else {
                0.0
            };

            println!(
                "Import ({}) into '{}': processed={}, committed={}, errors={}, elapsed={:.2}s ({:.0} rows/s)",
                if report.dry_run { "dry-run" } else { "commit" },
                report.table,
                report.rows_processed,
                report.rows_committed,
                report.errors.len(),
                elapsed,
                rps
            );
            for row_err in report.errors.iter().take(25) {
                eprintln!(
                    "  Row {}: [{}] {}",
                    row_err.row_number, row_err.error_code, row_err.message
                );
            }
            if report.errors.len() > 25 {
                eprintln!("  ... and {} more errors", report.errors.len() - 25);
            }
            if !report.errors.is_empty() && !is_sql {
                return Err(TesseraError::ImportExport(format!(
                    "{} row(s) failed validation during import into '{}'",
                    report.errors.len(),
                    report.table
                )));
            }
            Ok(())
        }

        Commands::Export {
            db_path,
            table,
            full,
            format,
            snapshot,
            include_system,
            out,
        } => {
            let engine = Arc::new(PlaneAEngine::open_with_key(
                &db_path,
                db_key.as_deref(),
                false,
                true,
            )?);
            let io = IoEngine::new(Arc::clone(&engine));

            if snapshot {
                let dest = out.unwrap_or_else(|| {
                    let mut p = db_path.clone();
                    let name = p
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("tessera.tsr");
                    p.set_file_name(format!("{name}.snapshot"));
                    p
                });
                io.export_snapshot(&dest)?;
                println!("Hot snapshot written to '{}'.", dest.display());
                return Ok(());
            }

            let data: Vec<u8> = if full || matches!(format, Some(CliExportFormat::Sql)) {
                io.export_full_sql(include_system)?.into_bytes()
            } else if let Some(tbl) = table {
                let fmt: ExportFormat = format.map(Into::into).unwrap_or(ExportFormat::Csv);
                let cli_admin = SessionClaims {
                    user_id: "cli-admin".to_string(),
                    email: "cli@localhost".to_string(),
                    role_id: "admin".to_string(),
                    is_admin: true,
                    custom: HashMap::new(),
                };
                if matches!(format, Some(CliExportFormat::Xlsx)) {
                    io.export_table_xlsx(&tbl, &cli_admin).await?
                } else {
                    io.export_table(&tbl, fmt, &cli_admin).await?
                }
            } else {
                return Err(TesseraError::InvalidInput(
                    "Specify --table <name>, --full, or --snapshot for `tessera export`".into(),
                ));
            };

            if let Some(out_path) = out {
                std::fs::write(&out_path, &data).map_err(|e| {
                    TesseraError::ImportExport(format!(
                        "Failed to write export to '{}': {e}",
                        out_path.display()
                    ))
                })?;
                println!(
                    "Export written to '{}' ({} bytes).",
                    out_path.display(),
                    data.len()
                );
            } else {
                let mut stdout = std::io::stdout().lock();
                stdout.write_all(&data).map_err(|e| {
                    TesseraError::ImportExport(format!("Failed writing stdout: {e}"))
                })?;
            }
            Ok(())
        }
        Commands::Migrate {
            db_path,
            dir,
            file,
            name,
            dry_run,
            status,
            unlock,
        } => {
            let engine = PlaneAEngine::open_with_key(&db_path, db_key.as_deref(), false, true)?;
            if status {
                let ledger = engine.schema.list_migrations()?;
                if ledger.is_empty() {
                    println!("No migrations applied yet on '{}'.", db_path.display());
                } else {
                    for m in ledger {
                        let short_sha: String = m.sql_sha256.chars().take(12).collect();
                        println!(
                            "v{:03}  {}  [{}]  {}  ({})",
                            m.version, m.name, short_sha, m.applied_at, m.summary
                        );
                    }
                }
                return Ok(());
            }

            let mut targets: Vec<(String, PathBuf)> = Vec::new();
            if let Some(f) = file {
                let label = name.unwrap_or_else(|| {
                    f.file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("migration")
                        .to_string()
                });
                targets.push((label, f));
            } else if let Some(d) = dir {
                let mut entries: Vec<PathBuf> = std::fs::read_dir(&d)
                    .map_err(|e| {
                        TesseraError::InvalidInput(format!(
                            "Failed to read migrations directory '{}': {e}",
                            d.display()
                        ))
                    })?
                    .filter_map(|e| e.ok().map(|ent| ent.path()))
                    .filter(|p| {
                        p.is_file()
                            && p.extension()
                                .and_then(|ext| ext.to_str())
                                .is_some_and(|ext| ext.eq_ignore_ascii_case("sql"))
                    })
                    .collect();
                entries.sort();
                for p in entries {
                    let label = p
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("migration")
                        .to_string();
                    targets.push((label, p));
                }
            } else {
                return Err(TesseraError::InvalidInput(
                    "Specify --file <migration.sql>, --dir <migrations_dir>, or --status".into(),
                ));
            }

            for (label, path) in targets {
                let sql = std::fs::read_to_string(&path).map_err(|e| {
                    TesseraError::InvalidInput(format!(
                        "Failed to read migration file '{}': {e}",
                        path.display()
                    ))
                })?;
                if dry_run {
                    let diff = engine.schema.preview_migration(&label, &sql)?;
                    if diff.already_applied {
                        println!("[DRY-RUN] {label}: already applied (idempotent no-op)");
                    } else {
                        println!(
                            "[DRY-RUN] {label}: {} (sha256={})",
                            diff.summary_line(),
                            &diff.sql_sha256[..12.min(diff.sql_sha256.len())]
                        );
                        for w in &diff.destructive_warnings {
                            println!("  WARNING: {w}");
                        }
                    }
                } else {
                    let outcome = engine.schema.apply_migration(&label, &sql, unlock)?;
                    if outcome.already_applied {
                        println!(
                            "[SKIP] {} (v{}) already applied",
                            outcome.record.name, outcome.record.version
                        );
                    } else {
                        println!(
                            "[APPLIED] v{:03} {} — {}",
                            outcome.record.version, outcome.record.name, outcome.record.summary
                        );
                    }
                }
            }
            engine.flush()?;
            Ok(())
        }

        Commands::Vacuum { db_path } => {
            let engine = PlaneAEngine::open_with_key(&db_path, db_key.as_deref(), false, true)?;
            let report = engine.storage.compact()?;
            println!(
                "VACUUM '{}': {} -> {} bytes (reclaimed {} bytes, compacted={})",
                db_path.display(),
                report.before_bytes,
                report.after_bytes,
                report.reclaimed_bytes,
                report.compacted
            );
            Ok(())
        }

        Commands::Backup {
            db_path,
            out_dir,
            retain,
            verify: _,
        } => {
            let dest = tessera_db::storage::validate_backup_dir(&out_dir.to_string_lossy())?;
            let engine = PlaneAEngine::open_with_key(&db_path, db_key.as_deref(), false, true)?;
            let res = tessera_db::storage::BackupManager::run_rotating_backup(
                &engine.storage,
                &dest,
                retain,
            )?;
            println!(
                "Backup verified: {} ({} bytes, sha256={}, pruned {} old)",
                res.path,
                res.size_bytes,
                res.sha256_hex,
                res.pruned_files.len()
            );
            Ok(())
        }

        Commands::Service { action } => {
            let exe_path =
                std::env::current_exe().map_err(|e| TesseraError::Internal(e.to_string()))?;
            match action {
                ServiceAction::Install {
                    db,
                    name,
                    host,
                    port,
                    db_port,
                    headless,
                    system,
                    start,
                } => {
                    let abs_db = if db.is_absolute() {
                        db
                    } else {
                        std::env::current_dir()
                            .map_err(|e| TesseraError::Internal(e.to_string()))?
                            .join(db)
                    };
                    let spec = tessera_db::service::ServiceSpec {
                        name,
                        exe_path,
                        db_path: abs_db,
                        host,
                        port,
                        db_port,
                        headless,
                        system_wide: system,
                    };
                    let msg = tessera_db::service::install_service(&spec, start)?;
                    println!("{msg}");
                }
                ServiceAction::Start { name, system } => {
                    let msg = tessera_db::service::start_service(&name, system)?;
                    println!("{msg}");
                }
                ServiceAction::Stop { name, system } => {
                    let msg = tessera_db::service::stop_service(&name, system)?;
                    println!("{msg}");
                }
                ServiceAction::Uninstall { name, system } => {
                    let msg = tessera_db::service::uninstall_service(&name, system)?;
                    println!("{msg}");
                }
                ServiceAction::Status { name, system } => {
                    let spec = tessera_db::service::ServiceSpec {
                        name,
                        exe_path,
                        db_path: PathBuf::from("app.tsr"),
                        host: "127.0.0.1".into(),
                        port: 8080,
                        db_port: None,
                        headless: false,
                        system_wide: system,
                    };
                    let st = tessera_db::service::query_service_status(&spec);
                    println!(
                        "Service '{}' ({}): installed={}, running={} — {}",
                        st.name,
                        st.platform.label(),
                        st.installed,
                        st.running,
                        st.detail
                    );
                }
            }
            Ok(())
        }
    }
}

fn detect_import_format(path: &std::path::Path) -> TesseraResult<ImportFormat> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "csv" => Ok(ImportFormat::Csv),
        "json" => Ok(ImportFormat::Json),
        "ndjson" | "jsonl" => Ok(ImportFormat::Ndjson),
        _ => Err(TesseraError::InvalidInput(format!(
            "Could not detect import format from '{}'; specify --format csv|json|ndjson",
            path.display()
        ))),
    }
}
