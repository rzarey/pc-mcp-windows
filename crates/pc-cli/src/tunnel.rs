//! Native Tailscale Funnel controller for exposing ONLY the MCP loopback port
//! over HTTPS (`https://<node>.ts.net`) — never the loopback admin plane.
//!
//! Lifecycle:
//! - Automatically starts `tailscale funnel --bg <mcp_port>` when `pc` boots.
//! - Synchronously disables `tailscale funnel --https=443 off` on `Ctrl+C`, `q`,
//!   or `Drop` so zero public exposure remains when `pc` exits (while keeping
//!   the host `tailscaled` VPN daemon untouched).
//! - Can be toggled ON/OFF live from the TUI via `[t]` without restarting `pc`.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use pc_core::{PcState, pc_info, pc_warn};
use serde::{Deserialize, Serialize};

use crate::CliResult;

/// Supported HTTPS tunnel providers (Tailscale Funnel, Tailscale Serve, or local-only).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TunnelProvider {
    /// Auto-start Tailscale Funnel when `tailscale` is available.
    Auto,
    /// Explicitly require Tailscale Funnel (`tailscale funnel --bg <port>`).
    Tailscale,
    /// Private Tailscale Serve (`tailscale serve --bg <port>`, tailnet-only HTTPS).
    TailscaleServe,
    /// Local loopback only (no public tunnel).
    None,
}

impl TunnelProvider {
    pub fn parse_str(value: &str) -> CliResult<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "auto" => Ok(Self::Auto),
            "tailscale" | "ts" | "funnel" => Ok(Self::Tailscale),
            "tailscale-serve" | "serve" | "ts-serve" => Ok(Self::TailscaleServe),
            "none" | "off" | "local" => Ok(Self::None),
            _ => Err(format!(
                "invalid --tunnel value '{value}'; expected one of: auto, tailscale, tailscale-serve, none"
            )),
        }
    }
}

/// Binary discovery result for Tailscale.
#[derive(Debug, Clone, Default)]
pub struct DetectedTunnelProviders {
    pub tailscale_bin: Option<PathBuf>,
}

/// Snapshot of the managed tunnel state exposed to `/admin/status` and the TUI.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TunnelSnapshot {
    pub running: bool,
    pub provider: Option<String>,
    pub status: String,
    pub available: bool,
}

/// Public endpoint & admin-isolation verification report.
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct TunnelVerification {
    pub public_origin: String,
    pub healthz_ok: bool,
    pub healthz_status: Option<u16>,
    pub admin_isolated: bool,
    pub notes: Vec<String>,
}

struct TunnelRuntime {
    tailscale_bin: Option<PathBuf>,
    running: bool,
    active_mode: Option<TunnelProvider>,
    last_status: String,
    last_mcp_port: u16,
}

/// Thread-safe Tailscale Funnel controller shared by the daemon, admin IPC, and TUI.
pub struct TunnelController {
    state: Arc<PcState>,
    runtime: Mutex<TunnelRuntime>,
}

impl std::fmt::Debug for TunnelController {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let snap = self.snapshot();
        f.debug_struct("TunnelController")
            .field("running", &snap.running)
            .field("provider", &snap.provider)
            .field("status", &snap.status)
            .finish()
    }
}

impl TunnelController {
    /// Creates a new controller in standby mode.
    #[must_use]
    pub fn new(state: Arc<PcState>) -> Self {
        let detected = detect_providers();
        let last_status = if detected.tailscale_bin.is_some() {
            "standby (press [t] to start Tailscale Funnel)".to_string()
        } else {
            "local only (install tailscale for HTTPS Funnel)".to_string()
        };
        let last_mcp_port = state.current_config().listen_mcp.port();
        Self {
            state,
            runtime: Mutex::new(TunnelRuntime {
                tailscale_bin: detected.tailscale_bin,
                running: false,
                active_mode: None,
                last_status,
                last_mcp_port,
            }),
        }
    }

    /// Starts Tailscale Funnel or private Tailscale Serve for `mcp_port` (never exposes `listen_admin`).
    pub fn start(&self, provider: TunnelProvider, mcp_port: u16) -> CliResult<String> {
        if provider == TunnelProvider::None {
            self.stop_sync();
            return Ok("Local loopback only (--tunnel none)".to_string());
        }

        let target_mode = match provider {
            TunnelProvider::TailscaleServe => TunnelProvider::TailscaleServe,
            TunnelProvider::Auto | TunnelProvider::Tailscale => TunnelProvider::Tailscale,
            TunnelProvider::None => unreachable!(),
        };

        // Tear down any active tunnel of a different mode before switching.
        let needs_stop = {
            let guard = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            guard.running && guard.active_mode != Some(target_mode)
        };
        if needs_stop {
            self.stop_sync();
        }

        let detected = detect_providers();
        let bin = detected.tailscale_bin.ok_or_else(|| {
            "tailscale binary not found in PATH; install Tailscale or pass --tunnel none"
                .to_string()
        })?;

        let subcmd = match target_mode {
            TunnelProvider::TailscaleServe => "serve",
            _ => "funnel",
        };
        let label = match target_mode {
            TunnelProvider::TailscaleServe => "Tailscale Serve (private tailnet)",
            _ => "Tailscale Funnel",
        };

        let port_str = mcp_port.to_string();
        let output = Command::new(&bin)
            .args([subcmd, "--bg", &port_str])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .map_err(|err| format!("failed to run `tailscale {subcmd} --bg {mcp_port}`: {err}"))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!(
                "tailscale {subcmd} failed (status {}): {}",
                output.status,
                stderr.trim()
            ));
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let discovered = extract_tailscale_origin(&stdout)
            .or_else(|| extract_tailscale_origin(&stderr))
            .or_else(|| detect_tailscale_dns_origin_sync(&bin));

        if let Some(origin) = discovered {
            set_public_origin_if_unset(&self.state, &origin);
        }

        let origin_display = self
            .state
            .current_config()
            .public_origin
            .clone()
            .unwrap_or_else(|| "https://<node>.ts.net".to_string());

        let status_msg = format!("{subcmd} active ({origin_display})");
        {
            let mut guard = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            guard.tailscale_bin = Some(bin);
            guard.running = true;
            guard.active_mode = Some(target_mode);
            guard.last_status = status_msg.clone();
            guard.last_mcp_port = mcp_port;
        }

        pc_info!("started {label}: port={mcp_port} origin={origin_display}");
        Ok(format!("{label} active -> {origin_display}"))
    }

    /// Synchronously closes the active Tailscale Funnel or Serve route.
    /// Safe to call multiple times (idempotent) and used on `Ctrl+C`, `q`, and `Drop`.
    pub fn stop_sync(&self) {
        let (bin, mode) = {
            let mut guard = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            if !guard.running {
                return;
            }
            let prev_mode = guard.active_mode;
            guard.running = false;
            guard.active_mode = None;
            guard.last_status = "stopped (press [t] to start Tailscale Funnel)".to_string();
            (guard.tailscale_bin.clone(), prev_mode)
        };

        let subcmd = match mode {
            Some(TunnelProvider::TailscaleServe) => "serve",
            _ => "funnel",
        };

        if let Some(bin) = bin {
            match Command::new(&bin)
                .args([subcmd, "--https=443", "off"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
            {
                Ok(status) if status.success() => {
                    pc_info!("closed Tailscale {subcmd} cleanly on shutdown");
                }
                Ok(status) => {
                    pc_warn!("tailscale {subcmd} --https=443 off exited non-zero: {status}");
                }
                Err(err) => {
                    pc_warn!("failed to invoke tailscale {subcmd} --https=443 off: {err}");
                }
            }
        }
    }

    /// Switches tunnel mode explicitly (`funnel`, `serve`, or `off`) from Admin IPC or MCP panel.
    pub fn set_mode(&self, mode: &str, mcp_port: u16) -> CliResult<(bool, String)> {
        let port = if mcp_port > 0 {
            mcp_port
        } else {
            self.runtime.lock().unwrap_or_else(|e| e.into_inner()).last_mcp_port
        };
        match mode.trim().to_ascii_lowercase().as_str() {
            "off" | "none" | "local" => {
                self.stop_sync();
                let snap = self.snapshot();
                Ok((snap.running, snap.status))
            }
            "serve" | "tailscale-serve" => {
                let msg = self.start(TunnelProvider::TailscaleServe, port)?;
                Ok((true, msg))
            }
            "funnel" | "tailscale" => {
                let msg = self.start(TunnelProvider::Tailscale, port)?;
                Ok((true, msg))
            }
            other => Err(format!(
                "invalid tunnel mode '{other}'; expected funnel, serve, or off"
            )),
        }
    }

    /// Toggles Tailscale Funnel ON or OFF from the TUI or Admin IPC.
    pub fn toggle(&self, mcp_port: u16) -> CliResult<(bool, String)> {
        let is_running = self.runtime.lock().unwrap_or_else(|e| e.into_inner()).running;
        if is_running {
            self.stop_sync();
            let snap = self.snapshot();
            return Ok((snap.running, snap.status));
        }
        let port = if mcp_port > 0 {
            mcp_port
        } else {
            self.runtime.lock().unwrap_or_else(|e| e.into_inner()).last_mcp_port
        };
        let msg = self.start(TunnelProvider::Tailscale, port)?;
        Ok((true, msg))
    }

    /// Status helper matching Admin IPC `(active, status_text)`.
    pub fn status_snapshot(&self) -> (bool, String) {
        let snap = self.snapshot();
        (snap.running, snap.status)
    }

    /// Returns a point-in-time snapshot of the tunnel status.
    #[must_use]
    pub fn snapshot(&self) -> TunnelSnapshot {
        let guard = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
        let available = guard.tailscale_bin.is_some() || find_in_path("tailscale").is_some();
        TunnelSnapshot {
            running: guard.running,
            provider: match (guard.running, guard.active_mode) {
                (true, Some(TunnelProvider::TailscaleServe)) => Some("tailscale-serve".to_string()),
                (true, _) => Some("tailscale".to_string()),
                (false, _) => None,
            },
            status: guard.last_status.clone(),
            available,
        }
    }
}

impl Drop for TunnelController {
    fn drop(&mut self) {
        self.stop_sync();
    }
}

/// Detects whether `tailscale` is available in `PATH` or `~/.local/bin`.
#[must_use]
pub fn detect_providers() -> DetectedTunnelProviders {
    DetectedTunnelProviders {
        tailscale_bin: find_in_path("tailscale"),
    }
}

/// Prints Tailscale Funnel setup instructions for `pc doctor`.
#[must_use]
pub fn guide_instructions(provider: TunnelProvider, mcp_port: u16, admin_port: u16) -> String {
    match provider {
        TunnelProvider::None => format!(
            "Tunnel disabled (--tunnel none). Local MCP listens on http://127.0.0.1:{mcp_port}."
        ),
        TunnelProvider::TailscaleServe => format!(
            "Tailscale Serve (private tailnet HTTPS, exposes ONLY MCP port {mcp_port}, never admin port {admin_port}):\n  \
             Run `pc up --tunnel tailscale-serve` to expose MCP privately inside your tailnet."
        ),
        TunnelProvider::Auto | TunnelProvider::Tailscale => {
            #[cfg(windows)]
            {
                format!(
                    "Tailscale Funnel setup (exposes ONLY MCP port {mcp_port}, never admin port {admin_port}):\n  \
                     1. tailscale.exe up --hostname=pc\n  \
                     2. tailscale.exe funnel --bg {mcp_port}\n  \
                     3. Set public_origin = \"https://<node>.ts.net\" in %APPDATA%\\pc\\config.toml\n  \
                     4. Run `pc.exe` — Tailscale Funnel auto-starts and closes automatically on Ctrl+C / q."
                )
            }
            #[cfg(not(windows))]
            {
                format!(
                    "Tailscale Funnel setup (exposes ONLY MCP port {mcp_port}, never admin port {admin_port}):\n  \
                     1. sudo tailscale up --hostname=pc\n  \
                     2. sudo tailscale set --operator=$USER\n  \
                     3. Set public_origin = \"https://<node>.ts.net\" in ~/.config/pc/config.toml\n  \
                     4. Run `pc` — Tailscale Funnel auto-starts and closes automatically on Ctrl+C / q."
                )
            }
        }
    }
}

/// Extracts a `https://<node>.ts.net` origin from a command output line.
#[must_use]
pub fn extract_tailscale_origin(line: &str) -> Option<String> {
    for token in line.split_whitespace() {
        let cleaned = token.trim_matches(|c: char| {
            matches!(c, '|' | '"' | '\'' | '(' | ')' | '[' | ']' | '<' | '>' | ',' | ';')
        });
        if cleaned.starts_with("https://")
            && let Some((scheme, host, port)) = pc_core::util::url_scheme_host_port(cleaned)
            && scheme == "https"
            && host.ends_with(".ts.net")
        {
            return Some(match port {
                Some(p) if p != 443 => format!("https://{host}:{p}"),
                _ => format!("https://{host}"),
            });
        }
    }
    None
}

/// Queries `tailscale status --json` synchronously to discover `.Self.DNSName`.
fn detect_tailscale_dns_origin_sync(bin: &Path) -> Option<String> {
    let output = Command::new(bin)
        .args(["status", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let parsed: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
    let dns = parsed
        .get("Self")
        .and_then(|s| s.get("DNSName"))
        .and_then(|v| v.as_str())?
        .trim_end_matches('.');
    if dns.ends_with(".ts.net") {
        Some(format!("https://{dns}"))
    } else {
        None
    }
}

fn set_public_origin_if_unset(state: &PcState, origin: &str) {
    let current = state.current_config();
    if current.public_origin.is_some() {
        return;
    }
    let mut updated = current.as_ref().clone();
    updated.public_origin = Some(origin.to_string());
    state.reload_config(updated);
    pc_info!("auto-detected Tailscale public_origin: {origin}");
}

/// Validates that `public_origin` is a well-formed HTTPS URL without embedded credentials.
/// Returns `(normalized_origin, host)`.
pub fn validate_public_origin(public_origin: &str) -> CliResult<(String, String)> {
    let trimmed = public_origin.trim();
    if let Some((_, rest)) = trimmed.split_once("://") {
        let authority = rest.split('/').next().unwrap_or("");
        if authority.contains('@') {
            return Err("public_origin must not contain embedded credentials".to_string());
        }
    }
    let (scheme, host, port) = pc_core::util::url_scheme_host_port(trimmed)
        .ok_or_else(|| format!("invalid public_origin URL '{public_origin}'"))?;
    if scheme != "https" {
        return Err(format!("public_origin must use https:// (got '{scheme}')"));
    }
    if host.is_empty() {
        return Err("public_origin must include a hostname".to_string());
    }
    let normalized = match port {
        Some(p) if p != 443 => format!("https://{host}:{p}"),
        _ => format!("https://{host}"),
    };
    Ok((normalized, host))
}

/// Verifies public HTTPS `/healthz` reachability and confirms the admin control plane
/// is NOT reachable via the public origin or public admin port.
pub fn verify_public_endpoint(
    public_origin: &str,
    admin_addr: SocketAddr,
) -> CliResult<TunnelVerification> {
    let (origin_clean, base_host) = validate_public_origin(public_origin)?;
    let mut notes = Vec::new();

    let mut admin_isolated = admin_addr.ip().is_loopback();
    if !admin_isolated {
        notes.push(format!(
            "CRITICAL: listen_admin ({admin_addr}) is NOT a loopback address!"
        ));
    }

    let Some(curl_bin) = find_in_path("curl") else {
        notes.push("`curl` not found in PATH; skipped live HTTPS probe".to_string());
        return Ok(TunnelVerification {
            public_origin: origin_clean,
            healthz_ok: false,
            healthz_status: None,
            admin_isolated,
            notes,
        });
    };

    let healthz_url = format!("{origin_clean}/healthz");
    let healthz_status = probe_http_status(&curl_bin, &healthz_url, 5);
    let healthz_ok = healthz_status == Some(200);
    match healthz_status {
        Some(200) => notes.push(format!("PASS: {healthz_url} returned HTTP 200")),
        Some(code) => notes.push(format!(
            "WARN: {healthz_url} returned HTTP {code} (expected 200)"
        )),
        None => notes.push(format!("WARN: could not reach {healthz_url}")),
    }

    let public_admin_path = format!("{origin_clean}/admin/status");
    match probe_http_status(&curl_bin, &public_admin_path, 4) {
        Some(200) => {
            admin_isolated = false;
            notes.push(format!(
                "CRITICAL: {public_admin_path} returned HTTP 200; admin plane is exposed!"
            ));
        }
        Some(code) => notes.push(format!(
            "PASS: {public_admin_path} blocked/not exposed (HTTP {code})"
        )),
        None => notes.push(format!("PASS: {public_admin_path} unreachable")),
    }

    let host = base_host.as_str();
    if host != "localhost" && host != "127.0.0.1" && host != "::1" {
        let admin_port_url = format!("https://{host}:{}/admin/status", admin_addr.port());
        match probe_http_status(&curl_bin, &admin_port_url, 2) {
            Some(200) => {
                admin_isolated = false;
                notes.push(format!(
                    "CRITICAL: {admin_port_url} returned HTTP 200; admin port is publicly exposed!"
                ));
            }
            Some(code) => notes.push(format!(
                "PASS: {admin_port_url} did not expose admin plane (HTTP {code})"
            )),
            None => notes.push(format!(
                "PASS: admin port {} is not publicly reachable on {host}",
                admin_addr.port()
            )),
        }
    }

    Ok(TunnelVerification {
        public_origin: origin_clean,
        healthz_ok,
        healthz_status,
        admin_isolated,
        notes,
    })
}

#[cfg(windows)]
const CURL_DISCARD: &str = "NUL";
#[cfg(not(windows))]
const CURL_DISCARD: &str = "/dev/null";

fn probe_http_status(curl_bin: &Path, target_url: &str, max_time_secs: u64) -> Option<u16> {
    let output = Command::new(curl_bin)
        .args([
            "-sS",
            "-o",
            CURL_DISCARD,
            "-w",
            "%{http_code}",
            "--max-time",
            &max_time_secs.to_string(),
            target_url,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let code_str = String::from_utf8_lossy(&output.stdout);
    let code = code_str.trim().parse::<u16>().ok()?;
    if code == 0 { None } else { Some(code) }
}

/// Finds an executable binary on `PATH`.
///
/// Unix also checks `~/.local/bin`. Windows also checks `{name}.exe`,
/// `C:\Program Files\Tailscale\tailscale.exe` when looking up Tailscale, and `%LOCALAPPDATA%\pc\bin`.
#[must_use]
pub fn find_in_path(binary: &str) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let path_var = std::env::var_os("PATH");
        let local_app_data = std::env::var_os("LOCALAPPDATA");
        first_existing_file(&windows_lookup_candidates(
            binary,
            path_var.as_deref(),
            local_app_data.as_deref(),
        ))
    }
    #[cfg(not(windows))]
    {
        let path_var = std::env::var_os("PATH")?;
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(binary);
            if is_executable_file(&candidate) {
                return Some(candidate);
            }
        }
        if let Some(home) = std::env::var_os("HOME") {
            let local_bin = PathBuf::from(home).join(".local/bin").join(binary);
            if is_executable_file(&local_bin) {
                return Some(local_bin);
            }
        }
        None
    }
}

#[cfg(windows)]
const TAILSCALE_DEFAULT_EXE: &str = r"C:\Program Files\Tailscale\tailscale.exe";

#[cfg(windows)]
fn windows_binary_names(binary: &str) -> Vec<String> {
    let exe_suffix = binary
        .get(binary.len().saturating_sub(4)..)
        .is_some_and(|suffix| suffix.eq_ignore_ascii_case(".exe"));
    if exe_suffix {
        vec![binary.to_string()]
    } else {
        vec![format!("{binary}.exe"), binary.to_string()]
    }
}

#[cfg(windows)]
fn is_tailscale_query(binary: &str) -> bool {
    binary.eq_ignore_ascii_case("tailscale") || binary.eq_ignore_ascii_case("tailscale.exe")
}

#[cfg(windows)]
fn windows_lookup_candidates(
    binary: &str,
    path_var: Option<&std::ffi::OsStr>,
    local_app_data: Option<&std::ffi::OsStr>,
) -> Vec<PathBuf> {
    let names = windows_binary_names(binary);
    let mut out = Vec::new();
    if let Some(path_var) = path_var.filter(|value| !value.is_empty()) {
        for dir in std::env::split_paths(path_var) {
            for name in &names {
                out.push(dir.join(name));
            }
        }
    }
    if is_tailscale_query(binary) {
        out.push(PathBuf::from(TAILSCALE_DEFAULT_EXE));
    }
    if let Some(local) = local_app_data.filter(|value| !value.is_empty()) {
        let bin = PathBuf::from(local).join("pc").join("bin");
        for name in &names {
            out.push(bin.join(name));
        }
    }
    out
}

#[cfg(windows)]
fn first_existing_file(candidates: &[PathBuf]) -> Option<PathBuf> {
    candidates
        .iter()
        .find(|path| is_executable_file(path))
        .cloned()
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tunnel_provider_parses_tailscale_only() {
        assert_eq!(TunnelProvider::parse_str("auto"), Ok(TunnelProvider::Auto));
        assert_eq!(
            TunnelProvider::parse_str("tailscale"),
            Ok(TunnelProvider::Tailscale)
        );
        assert_eq!(
            TunnelProvider::parse_str("tailscale-serve"),
            Ok(TunnelProvider::TailscaleServe)
        );
        assert_eq!(
            TunnelProvider::parse_str("serve"),
            Ok(TunnelProvider::TailscaleServe)
        );
        assert_eq!(TunnelProvider::parse_str("none"), Ok(TunnelProvider::None));
        assert!(TunnelProvider::parse_str("cloudflared").is_err());
    }

    #[test]
    fn validates_public_origin_https_only() {
        assert_eq!(
            validate_public_origin("https://ireddragonicy.tailb7d731.ts.net/"),
            Ok((
                "https://ireddragonicy.tailb7d731.ts.net".to_string(),
                "ireddragonicy.tailb7d731.ts.net".to_string(),
            ))
        );
        assert!(validate_public_origin("http://insecure.example.com").is_err());
        assert!(validate_public_origin("https://user:pass@example.com").is_err());
    }

    #[test]
    fn extracts_tailscale_origin_from_output() {
        let line = "Available on the internet: https://ireddragonicy.tailb7d731.ts.net/";
        assert_eq!(
            extract_tailscale_origin(line).as_deref(),
            Some("https://ireddragonicy.tailb7d731.ts.net")
        );
        assert_eq!(extract_tailscale_origin("no url here"), None);
    }

    #[test]
    fn guide_instructions_reference_tailscale_and_isolate_admin() {
        let guide = guide_instructions(TunnelProvider::Tailscale, 43871, 43872);
        assert!(guide.contains("tailscale"));
        assert!(guide.contains("43871"));
        assert!(guide.contains("43872"));
        #[cfg(not(windows))]
        {
            assert!(guide.contains("sudo tailscale"));
            assert!(guide.contains("~/.config/pc/config.toml"));
        }
    }

    #[cfg(windows)]
    #[test]
    fn guide_instructions_use_windows_tailscale_without_sudo() {
        let guide = guide_instructions(TunnelProvider::Tailscale, 43871, 43872);
        assert!(guide.contains("tailscale.exe"));
        assert!(guide.contains(r"%APPDATA%\pc\config.toml"));
        assert!(guide.contains("43871"));
        assert!(guide.contains("43872"));
        assert!(!guide.contains("sudo"));
    }

    #[cfg(windows)]
    #[test]
    fn curl_discards_body_to_nul() {
        assert_eq!(CURL_DISCARD, "NUL");
    }

    #[cfg(not(windows))]
    #[test]
    fn curl_discards_body_to_dev_null() {
        assert_eq!(CURL_DISCARD, "/dev/null");
    }

    #[cfg(windows)]
    #[test]
    fn windows_candidates_cover_exe_tailscale_install_and_localappdata() {
        use std::ffi::OsStr;
        let cands = super::windows_lookup_candidates(
            "tailscale",
            Some(OsStr::new(r"D:\tools")),
            Some(OsStr::new(r"D:\Users\ada\AppData\Local")),
        );
        assert_eq!(
            cands.first().map(std::path::PathBuf::as_path),
            Some(std::path::Path::new(r"D:\tools\tailscale.exe"))
        );
        assert!(cands.iter().any(|path| path.as_os_str() == OsStr::new(r"D:\tools\tailscale")));
        assert!(cands.iter().any(|path| {
            path.as_os_str() == OsStr::new(r"C:\Program Files\Tailscale\tailscale.exe")
        }));
        assert!(cands.iter().any(|path| {
            path.as_os_str() == OsStr::new(r"D:\Users\ada\AppData\Local\pc\bin\tailscale.exe")
        }));

        let curl = super::windows_lookup_candidates("curl.exe", Some(OsStr::new(r"D:\bin")), None);
        assert!(curl.iter().any(|path| path.as_os_str() == OsStr::new(r"D:\bin\curl.exe")));
        assert!(!curl.iter().any(|path| path.ends_with("curl.exe.exe")));
        assert!(!curl.iter().any(|path| path.ends_with("tailscale.exe")));
    }

    #[cfg(windows)]
    #[test]
    fn windows_lookup_resolves_an_existing_exe() {
        let dir = std::env::temp_dir().join(format!("pc-find-{}", std::process::id()));
        let exe = dir.join("curl.exe");
        let created = std::fs::create_dir_all(&dir).is_ok() && std::fs::write(&exe, b"").is_ok();
        assert!(created, "temp exe");
        let found = super::first_existing_file(&super::windows_lookup_candidates(
            "curl",
            Some(dir.as_os_str()),
            None,
        ));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(found.as_deref(), Some(exe.as_path()));
    }
}
