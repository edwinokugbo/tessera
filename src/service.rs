//! Cross-Platform System Service Manager (`tessera service install|uninstall|start|stop|status`)
//! for Windows (Task Scheduler `ONSTART`/`ONLOGON`), Linux (`systemd`), and macOS (`launchd`).
//!
//! Also powers the XAMPP-style Service Control Panel inside `/_admin` (`#network-rules` / `#service`).

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Serialize;

use crate::contracts::{TesseraError, TesseraResult};

/// Target OS family for service unit generation and execution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ServicePlatform {
    Windows,
    Linux,
    Macos,
}

impl ServicePlatform {
    pub fn current() -> Self {
        #[cfg(target_os = "windows")]
        {
            Self::Windows
        }
        #[cfg(target_os = "macos")]
        {
            Self::Macos
        }
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            Self::Linux
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Windows => "Windows",
            Self::Linux => "Linux (systemd)",
            Self::Macos => "macOS (launchd)",
        }
    }
}

/// Configuration for registering or controlling a Tessera background service.
#[derive(Debug, Clone)]
pub struct ServiceSpec {
    pub name: String,
    pub exe_path: PathBuf,
    pub db_path: PathBuf,
    pub host: String,
    pub port: u16,
    pub db_port: Option<u16>,
    pub headless: bool,
    pub system_wide: bool,
}

/// Observed state of the named Tessera system service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ServiceStatus {
    pub platform: ServicePlatform,
    pub name: String,
    pub installed: bool,
    pub running: bool,
    pub detail: String,
    pub cli_install_cmd: String,
}

/// Validates a service name to prevent shell/path/unit-name injection.
pub fn validate_service_name(name: &str) -> TesseraResult<String> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed.len() > 48
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        return Err(TesseraError::InvalidInput(
            "Service name must be 1..=48 characters of ASCII letters, digits, '-' or '_'.".into(),
        ));
    }
    Ok(trimmed.to_string())
}

/// Builds the argument vector passed to `tessera serve ...`.
pub fn build_serve_args(spec: &ServiceSpec) -> Vec<String> {
    let mut args = vec![
        "serve".to_string(),
        spec.db_path.display().to_string(),
        "--host".to_string(),
        spec.host.clone(),
        "--port".to_string(),
        spec.port.to_string(),
    ];
    if let Some(dp) = spec.db_port {
        args.push("--db-port".to_string());
        args.push(dp.to_string());
    }
    if spec.headless {
        args.push("--headless".to_string());
    }
    args
}

/// Renders a Linux `systemd` `.service` unit file.
pub fn render_systemd_unit(spec: &ServiceSpec) -> String {
    let args_str = build_serve_args(spec)
        .into_iter()
        .map(|a| {
            if a.contains(' ') {
                format!("\"{a}\"")
            } else {
                a
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    let work_dir = spec
        .db_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .display()
        .to_string();

    format!(
        "[Unit]\n\
Description=Tessera Living Database ({name})\n\
After=network-online.target\n\
Wants=network-online.target\n\
\n\
[Service]\n\
Type=simple\n\
WorkingDirectory={work_dir}\n\
ExecStart={exe} {args_str}\n\
Restart=always\n\
RestartSec=5\n\
\n\
[Install]\n\
WantedBy={target}\n",
        name = spec.name,
        exe = spec.exe_path.display(),
        target = if spec.system_wide {
            "multi-user.target"
        } else {
            "default.target"
        }
    )
}

/// Renders a macOS `launchd` `.plist` manifest.
pub fn render_launchd_plist(spec: &ServiceSpec) -> String {
    let mut prog_args = vec![xml_escape(&spec.exe_path.display().to_string())];
    for a in build_serve_args(spec) {
        prog_args.push(xml_escape(&a));
    }
    let args_xml = prog_args
        .into_iter()
        .map(|a| format!("        <string>{a}</string>"))
        .collect::<Vec<_>>()
        .join("\n");
    let label = format!("dev.tessera.{}", spec.name);
    let log_dir = spec
        .db_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("/tmp"));

    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
<plist version=\"1.0\">\n\
<dict>\n\
    <key>Label</key>\n\
    <string>{label}</string>\n\
    <key>ProgramArguments</key>\n\
    <array>\n\
{args_xml}\n\
    </array>\n\
    <key>RunAtLoad</key>\n\
    <true/>\n\
    <key>KeepAlive</key>\n\
    <true/>\n\
    <key>StandardOutPath</key>\n\
    <string>{out_log}</string>\n\
    <key>StandardErrorPath</key>\n\
    <string>{err_log}</string>\n\
</dict>\n\
</plist>\n",
        out_log = xml_escape(&log_dir.join(format!("{}.out.log", spec.name)).display().to_string()),
        err_log = xml_escape(&log_dir.join(format!("{}.err.log", spec.name)).display().to_string()),
    )
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Builds the copyable `tessera service install ...` CLI command for any OS.
pub fn format_cli_install_cmd(spec: &ServiceSpec) -> String {
    let mut cmd = format!(
        "tessera service install --name {} --db \"{}\" --host {} --port {}",
        spec.name,
        spec.db_path.display(),
        spec.host,
        spec.port
    );
    if let Some(dp) = spec.db_port {
        cmd.push_str(&format!(" --db-port {dp}"));
    }
    if spec.headless {
        cmd.push_str(" --headless");
    }
    cmd.push_str(" --start");
    cmd
}

fn windows_task_name(name: &str) -> String {
    format!("Tessera-{name}")
}

fn systemd_unit_path(name: &str, system_wide: bool) -> TesseraResult<PathBuf> {
    if system_wide {
        Ok(PathBuf::from(format!(
            "/etc/systemd/system/tessera-{name}.service"
        )))
    } else {
        let home = std::env::var_os("HOME")
            .ok_or_else(|| TesseraError::Internal("HOME environment variable is not set".into()))?;
        Ok(PathBuf::from(home)
            .join(".config/systemd/user")
            .join(format!("tessera-{name}.service")))
    }
}

fn launchd_plist_path(name: &str, system_wide: bool) -> TesseraResult<PathBuf> {
    if system_wide {
        Ok(PathBuf::from(format!(
            "/Library/LaunchDaemons/dev.tessera.{name}.plist"
        )))
    } else {
        let home = std::env::var_os("HOME")
            .ok_or_else(|| TesseraError::Internal("HOME environment variable is not set".into()))?;
        Ok(PathBuf::from(home)
            .join("Library/LaunchAgents")
            .join(format!("dev.tessera.{name}.plist")))
    }
}

fn run_cmd_capture(program: &str, args: &[&str]) -> TesseraResult<(bool, String)> {
    let out = Command::new(program)
        .args(args)
        .output()
        .map_err(|e| TesseraError::Internal(format!("Failed to execute '{program}': {e}")))?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    let combined = match (stdout.is_empty(), stderr.is_empty()) {
        (true, true) => String::new(),
        (false, true) => stdout,
        (true, false) => stderr,
        (false, false) => format!("{stdout}\n{stderr}"),
    };
    Ok((out.status.success(), combined))
}

/// Installs (and optionally starts) Tessera as an OS-managed background service.
pub fn install_service(spec: &ServiceSpec, start_now: bool) -> TesseraResult<String> {
    let clean_name = validate_service_name(&spec.name)?;
    let mut spec = spec.clone();
    spec.name = clean_name;

    match ServicePlatform::current() {
        ServicePlatform::Windows => {
            let task_name = windows_task_name(&spec.name);
            let args_joined = build_serve_args(&spec)
                .into_iter()
                .map(|a| {
                    if a.contains(' ') {
                        format!("\"{a}\"")
                    } else {
                        a
                    }
                })
                .collect::<Vec<_>>()
                .join(" ");
            let tr = format!("\"{}\" {}", spec.exe_path.display(), args_joined);
            let schedule = if spec.system_wide {
                "ONSTART"
            } else {
                "ONLOGON"
            };
            let mut cmd_args = vec![
                "/Create",
                "/TN",
                task_name.as_str(),
                "/SC",
                schedule,
                "/TR",
                tr.as_str(),
                "/F",
            ];
            if spec.system_wide {
                cmd_args.extend(["/RU", "SYSTEM"]);
            }
            let (ok, out) = run_cmd_capture("schtasks.exe", &cmd_args)?;
            if !ok {
                return Err(TesseraError::Internal(format!(
                    "Failed to register Windows scheduled service '{task_name}': {out}"
                )));
            }
            if start_now {
                let _ = start_service(&spec.name, spec.system_wide);
            }
            Ok(format!(
                "Installed Windows background service '{task_name}' (trigger: {schedule})."
            ))
        }
        ServicePlatform::Linux => {
            let unit_path = systemd_unit_path(&spec.name, spec.system_wide)?;
            if let Some(parent) = unit_path.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| TesseraError::Internal(e.to_string()))?;
            }
            std::fs::write(&unit_path, render_systemd_unit(&spec))
                .map_err(|e| TesseraError::Internal(e.to_string()))?;
            let unit_name = format!("tessera-{}.service", spec.name);
            let mut reload_args = Vec::new();
            let mut enable_args = Vec::new();
            if !spec.system_wide {
                reload_args.push("--user");
                enable_args.push("--user");
            }
            reload_args.push("daemon-reload");
            enable_args.push("enable");
            if start_now {
                enable_args.push("--now");
            }
            enable_args.push(&unit_name);
            let _ = run_cmd_capture("systemctl", &reload_args);
            let (ok, out) = run_cmd_capture("systemctl", &enable_args)?;
            if !ok {
                return Err(TesseraError::Internal(format!(
                    "Failed to enable systemd service '{unit_name}': {out}"
                )));
            }
            Ok(format!(
                "Installed systemd service '{}' at '{}'.",
                unit_name,
                unit_path.display()
            ))
        }
        ServicePlatform::Macos => {
            let plist_path = launchd_plist_path(&spec.name, spec.system_wide)?;
            if let Some(parent) = plist_path.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| TesseraError::Internal(e.to_string()))?;
            }
            std::fs::write(&plist_path, render_launchd_plist(&spec))
                .map_err(|e| TesseraError::Internal(e.to_string()))?;
            if start_now {
                let path_str = plist_path.display().to_string();
                let (ok, out) = run_cmd_capture("launchctl", &["load", "-w", &path_str])?;
                if !ok {
                    return Err(TesseraError::Internal(format!(
                        "Failed to load launchd agent '{}': {out}",
                        plist_path.display()
                    )));
                }
            }
            Ok(format!(
                "Installed macOS launchd service at '{}'.",
                plist_path.display()
            ))
        }
    }
}

/// Starts an already-installed Tessera service.
pub fn start_service(name: &str, system_wide: bool) -> TesseraResult<String> {
    let clean = validate_service_name(name)?;
    match ServicePlatform::current() {
        ServicePlatform::Windows => {
            let tn = windows_task_name(&clean);
            let (ok, out) = run_cmd_capture("schtasks.exe", &["/Run", "/TN", &tn])?;
            if !ok {
                return Err(TesseraError::Internal(format!(
                    "Failed to start '{tn}': {out}"
                )));
            }
            Ok(format!("Started Windows service '{tn}'."))
        }
        ServicePlatform::Linux => {
            let unit = format!("tessera-{clean}.service");
            let args: Vec<&str> = if system_wide {
                vec!["start", &unit]
            } else {
                vec!["--user", "start", &unit]
            };
            let (ok, out) = run_cmd_capture("systemctl", &args)?;
            if !ok {
                return Err(TesseraError::Internal(format!(
                    "Failed to start '{unit}': {out}"
                )));
            }
            Ok(format!("Started systemd service '{unit}'."))
        }
        ServicePlatform::Macos => {
            let plist = launchd_plist_path(&clean, system_wide)?;
            let p = plist.display().to_string();
            let (ok, out) = run_cmd_capture("launchctl", &["load", "-w", &p])?;
            if !ok {
                return Err(TesseraError::Internal(format!(
                    "Failed to start '{p}': {out}"
                )));
            }
            Ok(format!("Started launchd service 'dev.tessera.{clean}'."))
        }
    }
}

/// Stops a running Tessera service.
pub fn stop_service(name: &str, system_wide: bool) -> TesseraResult<String> {
    let clean = validate_service_name(name)?;
    match ServicePlatform::current() {
        ServicePlatform::Windows => {
            let tn = windows_task_name(&clean);
            let (ok, out) = run_cmd_capture("schtasks.exe", &["/End", "/TN", &tn])?;
            if !ok {
                return Err(TesseraError::Internal(format!(
                    "Failed to stop '{tn}': {out}"
                )));
            }
            Ok(format!("Stopped Windows service '{tn}'."))
        }
        ServicePlatform::Linux => {
            let unit = format!("tessera-{clean}.service");
            let args: Vec<&str> = if system_wide {
                vec!["stop", &unit]
            } else {
                vec!["--user", "stop", &unit]
            };
            let (ok, out) = run_cmd_capture("systemctl", &args)?;
            if !ok {
                return Err(TesseraError::Internal(format!(
                    "Failed to stop '{unit}': {out}"
                )));
            }
            Ok(format!("Stopped systemd service '{unit}'."))
        }
        ServicePlatform::Macos => {
            let plist = launchd_plist_path(&clean, system_wide)?;
            let p = plist.display().to_string();
            let (ok, out) = run_cmd_capture("launchctl", &["unload", "-w", &p])?;
            if !ok {
                return Err(TesseraError::Internal(format!(
                    "Failed to stop '{p}': {out}"
                )));
            }
            Ok(format!("Stopped launchd service 'dev.tessera.{clean}'."))
        }
    }
}

/// Stops and removes a Tessera service registration.
pub fn uninstall_service(name: &str, system_wide: bool) -> TesseraResult<String> {
    let clean = validate_service_name(name)?;
    let _ = stop_service(&clean, system_wide);
    match ServicePlatform::current() {
        ServicePlatform::Windows => {
            let tn = windows_task_name(&clean);
            let (ok, out) = run_cmd_capture("schtasks.exe", &["/Delete", "/TN", &tn, "/F"])?;
            if !ok {
                return Err(TesseraError::Internal(format!(
                    "Failed to delete '{tn}': {out}"
                )));
            }
            Ok(format!("Uninstalled Windows service '{tn}'."))
        }
        ServicePlatform::Linux => {
            let unit = format!("tessera-{clean}.service");
            let args: Vec<&str> = if system_wide {
                vec!["disable", &unit]
            } else {
                vec!["--user", "disable", &unit]
            };
            let _ = run_cmd_capture("systemctl", &args);
            let path = systemd_unit_path(&clean, system_wide)?;
            if path.exists() {
                std::fs::remove_file(&path).map_err(|e| TesseraError::Internal(e.to_string()))?;
            }
            Ok(format!("Uninstalled systemd service '{unit}'."))
        }
        ServicePlatform::Macos => {
            let path = launchd_plist_path(&clean, system_wide)?;
            if path.exists() {
                std::fs::remove_file(&path).map_err(|e| TesseraError::Internal(e.to_string()))?;
            }
            Ok(format!(
                "Uninstalled launchd service 'dev.tessera.{clean}'."
            ))
        }
    }
}

/// Queries live registration & running state of a Tessera service.
pub fn query_service_status(spec: &ServiceSpec) -> ServiceStatus {
    let platform = ServicePlatform::current();
    let cli_install_cmd = format_cli_install_cmd(spec);
    let clean = match validate_service_name(&spec.name) {
        Ok(c) => c,
        Err(e) => {
            return ServiceStatus {
                platform,
                name: spec.name.clone(),
                installed: false,
                running: false,
                detail: e.to_string(),
                cli_install_cmd,
            }
        }
    };

    match platform {
        ServicePlatform::Windows => {
            let tn = windows_task_name(&clean);
            match run_cmd_capture("schtasks.exe", &["/Query", "/TN", &tn, "/FO", "LIST", "/V"]) {
                Ok((true, out)) => {
                    let running = out.lines().any(|l| {
                        let low = l.to_ascii_lowercase();
                        low.contains("status:") && low.contains("running")
                    });
                    ServiceStatus {
                        platform,
                        name: tn,
                        installed: true,
                        running,
                        detail: if running {
                            "Registered & Running".into()
                        } else {
                            "Registered (Idle/Stopped)".into()
                        },
                        cli_install_cmd,
                    }
                }
                _ => ServiceStatus {
                    platform,
                    name: tn,
                    installed: false,
                    running: false,
                    detail: "Not installed as a Windows background service".into(),
                    cli_install_cmd,
                },
            }
        }
        ServicePlatform::Linux => {
            let unit = format!("tessera-{clean}.service");
            let path_exists = systemd_unit_path(&clean, spec.system_wide)
                .map(|p| p.exists())
                .unwrap_or(false);
            let args: Vec<&str> = if spec.system_wide {
                vec!["is-active", &unit]
            } else {
                vec!["--user", "is-active", &unit]
            };
            let running = run_cmd_capture("systemctl", &args)
                .map(|(ok, out)| ok && out.trim() == "active")
                .unwrap_or(false);
            ServiceStatus {
                platform,
                name: unit,
                installed: path_exists,
                running,
                detail: match (path_exists, running) {
                    (true, true) => "Installed & active (systemd)".into(),
                    (true, false) => "Installed (inactive)".into(),
                    (false, _) => "Not installed as a systemd service".into(),
                },
                cli_install_cmd,
            }
        }
        ServicePlatform::Macos => {
            let label = format!("dev.tessera.{clean}");
            let path_exists = launchd_plist_path(&clean, spec.system_wide)
                .map(|p| p.exists())
                .unwrap_or(false);
            let running = run_cmd_capture("launchctl", &["list", &label])
                .map(|(ok, _)| ok)
                .unwrap_or(false);
            ServiceStatus {
                platform,
                name: label,
                installed: path_exists,
                running,
                detail: match (path_exists, running) {
                    (true, true) => "Installed & loaded (launchd)".into(),
                    (true, false) => "Installed (unloaded)".into(),
                    (false, _) => "Not installed as a launchd service".into(),
                },
                cli_install_cmd,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_valid_systemd_and_launchd_and_validates_names() {
        assert!(validate_service_name("tessera-prod_1").is_ok());
        assert!(validate_service_name("../evil").is_err());
        assert!(validate_service_name("bad name").is_err());

        let spec = ServiceSpec {
            name: "tessera".into(),
            exe_path: PathBuf::from("/usr/local/bin/tessera"),
            db_path: PathBuf::from("/var/lib/tessera/app.tsr"),
            host: "127.0.0.1".into(),
            port: 8090,
            db_port: Some(5433),
            headless: false,
            system_wide: true,
        };
        let unit = render_systemd_unit(&spec);
        assert!(unit.contains("ExecStart=/usr/local/bin/tessera serve /var/lib/tessera/app.tsr --host 127.0.0.1 --port 8090 --db-port 5433"));
        assert!(unit.contains("WantedBy=multi-user.target"));

        let plist = render_launchd_plist(&spec);
        assert!(plist.contains("<string>dev.tessera.tessera</string>"));
        assert!(plist.contains("<string>--db-port</string>"));
        assert!(plist.contains("<string>5433</string>"));
    }
}
