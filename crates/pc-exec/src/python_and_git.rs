use std::io::{BufRead, BufReader, Write};
#[cfg(unix)]
use std::os::fd::{AsRawFd, RawFd};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pc_core::{MountMode, PcError, SecurityProfile};
use serde::{Deserialize, Serialize};

use crate::ExecRunResponse;
#[cfg(unix)]
use crate::runner::remaining_timeout_ms;
use crate::runner::{
    DEFAULT_MAX_OUTPUT_BYTES, DEFAULT_TIMEOUT_SECS, MAX_CALLER_OUTPUT_BYTES, MAX_CAPTURE_BYTES,
    MAX_TIMEOUT_SECS, apply_env_keys, capture_child_output, compact_output, redact_secrets,
};
use crate::shell::{resolve_shell_cwd, validate_shell_policy};

const READONLY_GIT_SUBCOMMANDS: &[&str] = &[
    "status",
    "diff",
    "log",
    "show",
    "rev-parse",
    "ls-files",
    "ls-tree",
    "describe",
    "blame",
    "shortlog",
    "grep",
    "cat-file",
    "rev-list",
    "merge-base",
    "for-each-ref",
];

const PYTHON_ENV_ALLOWLIST: &[&str] = &[
    "PATH",
    "HOME",
    "LANG",
    "TERM",
    "USER",
    "SHELL",
    "VIRTUAL_ENV",
    "XDG_RUNTIME_DIR",
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "SystemRoot",
    "WINDIR",
    "SystemDrive",
    "COMSPEC",
    "PATHEXT",
    "TEMP",
    "TMP",
    "USERPROFILE",
    "HOMEDRIVE",
    "HOMEPATH",
    "APPDATA",
    "LOCALAPPDATA",
    "PROGRAMDATA",
    "USERNAME",
    "COMPUTERNAME",
    "OS",
    "PROCESSOR_ARCHITECTURE",
    "NUMBER_OF_PROCESSORS",
    "PSModulePath",
    "CARGO_HOME",
    "RUSTUP_HOME",
    "PYTHONUTF8",
    "PYTHONIOENCODING",
    "GIT_EXEC_PATH",
    "GIT_TEMPLATE_DIR",
    "SSL_CERT_FILE",
];

fn apply_python_child_env(cmd: &mut Command) {
    apply_env_keys(cmd, PYTHON_ENV_ALLOWLIST);
    cmd.env("PYTHONUNBUFFERED", "1");
    cmd.env("PYTHONDONTWRITEBYTECODE", "1");
    #[cfg(windows)]
    {
        if std::env::var_os("PYTHONUTF8").is_none() {
            cmd.env("PYTHONUTF8", "1");
        }
        if std::env::var_os("PYTHONIOENCODING").is_none() {
            cmd.env("PYTHONIOENCODING", "utf-8");
        }
        if let Some(path) = std::env::var_os("PATH") {
            let filtered = std::env::split_paths(&path).filter(|dir| {
                !dir.components()
                    .any(|component| component.as_os_str().eq_ignore_ascii_case("WindowsApps"))
            });
            if let Ok(joined) = std::env::join_paths(filtered) {
                cmd.env("PATH", joined);
            }
        }
    }
}

/// Hard upper bound on a single JSON response line read from the warm Python worker.
const MAX_WORKER_LINE_BYTES: usize = MAX_CAPTURE_BYTES * 6 + 64 * 1024;

/// Inline persistent Python worker loop communicating via compact JSON lines over stdin/stdout.
const WARM_PYTHON_WORKER_SCRIPT: &str = r#"import io, json, os, sys, traceback
_MAX = 2097152
_in, _out, _err = sys.stdin, sys.stdout, sys.stderr
while True:
    _line = _in.readline()
    if not _line:
        break
    _req = json.loads(_line)
    _bo = io.StringIO()
    _be = io.StringIO()
    _code = 0
    _ns = {"__name__": "__main__"}
    sys.argv = ["-"]
    sys.stdin = io.StringIO("")
    sys.stdout = _bo
    sys.stderr = _be
    try:
        os.chdir(_req["cwd"])
        exec(compile(_req["code"], "<pc>", "exec"), _ns)
    except SystemExit as _e:
        if _e.code is None:
            _code = 0
        elif isinstance(_e.code, int):
            _code = int(_e.code)
        else:
            _be.write(str(_e.code) + "\n")
            _code = 1
    except BaseException:
        traceback.print_exc(file=_be)
        _code = 1
    finally:
        sys.stdin, sys.stdout, sys.stderr = _in, _out, _err
    _so = _bo.getvalue()
    _se = _be.getvalue()
    _tr = False
    if len(_so) > _MAX:
        _so = _so[:_MAX]
        _tr = True
    if len(_se) > _MAX:
        _se = _se[:_MAX]
        _tr = True
    _out.write(json.dumps({"exit_code": _code, "stdout": _so, "stderr": _se, "truncated": _tr}, separators=(",", ":")) + "\n")
    _out.flush()
"#;

fn default_elevated_profile() -> SecurityProfile {
    SecurityProfile::Elevated
}

#[cfg(windows)]
enum PyLine {
    Line(Vec<u8>),
    End,
}

struct WarmPythonProcess {
    python_bin: PathBuf,
    child: Child,
    stdin: ChildStdin,
    #[cfg(unix)]
    stdout: BufReader<ChildStdout>,
    #[cfg(windows)]
    lines: std::sync::mpsc::Receiver<PyLine>,
}

impl std::fmt::Debug for WarmPythonProcess {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WarmPythonProcess")
            .field("python_bin", &self.python_bin)
            .finish_non_exhaustive()
    }
}

impl Drop for WarmPythonProcess {
    fn drop(&mut self) {
        crate::runner::kill_process_tree(&mut self.child);
        let _ = self.child.wait();
    }
}

/// Thread-safe, lazily spawned persistent Python worker that amortizes interpreter startup
/// across `python_run` invocations.
#[derive(Debug, Clone, Default)]
pub struct WarmPythonWorker {
    inner: Arc<Mutex<Option<WarmPythonProcess>>>,
}

#[derive(Serialize)]
struct WorkerRequest<'a> {
    code: &'a str,
    cwd: &'a str,
}

#[derive(Deserialize)]
struct WorkerResponse {
    exit_code: i32,
    stdout: String,
    stderr: String,
    #[serde(default)]
    truncated: bool,
}

enum RoundTripError {
    Io,
    Protocol,
    TimedOut,
}

enum WarmExecOutcome {
    Completed {
        exit_code: i32,
        stdout: String,
        stderr: String,
        truncated: bool,
    },
    TimedOut,
    FallbackToOneShot,
}

impl WarmPythonWorker {
    /// Creates a new `WarmPythonWorker` (spawns lazily on the first `python_run` call).
    #[must_use]
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(None)),
        }
    }

    fn execute(
        &self,
        python_bin: &Path,
        workdir: &Path,
        code: &str,
        timeout_secs: u64,
    ) -> Result<WarmExecOutcome, PcError> {
        let Some(cwd_str) = workdir.to_str() else {
            return Ok(WarmExecOutcome::FallbackToOneShot);
        };

        let mut req_line = serde_json::to_string(&WorkerRequest { code, cwd: cwd_str })
            .map_err(|err| PcError::Internal(format!("failed to encode python request: {err}")))?;
        req_line.push('\n');
        let req_bytes = req_line.as_bytes();

        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());

        let needs_evict = match guard.as_mut() {
            Some(proc) => {
                proc.python_bin != python_bin || !matches!(proc.child.try_wait(), Ok(None))
            }
            None => false,
        };
        if needs_evict {
            drop(guard.take());
        }

        let mut reused = guard.is_some();

        for attempt in 0..2 {
            if guard.is_none() {
                let spawned = spawn_warm_python_process(python_bin, workdir)?;
                *guard = Some(spawned);
                reused = false;
            }

            let deadline = Instant::now() + Duration::from_secs(timeout_secs);
            let round_trip_res = if let Some(proc) = guard.as_mut() {
                worker_round_trip(proc, req_bytes, deadline)
            } else {
                return Ok(WarmExecOutcome::FallbackToOneShot);
            };

            match round_trip_res {
                Ok(resp) => {
                    return Ok(WarmExecOutcome::Completed {
                        exit_code: resp.exit_code,
                        stdout: resp.stdout,
                        stderr: resp.stderr,
                        truncated: resp.truncated,
                    });
                }
                Err(RoundTripError::TimedOut) => {
                    drop(guard.take());
                    return Ok(WarmExecOutcome::TimedOut);
                }
                Err(err) => {
                    drop(guard.take());
                    if attempt == 0 && reused && matches!(err, RoundTripError::Io) {
                        continue;
                    }
                    return Ok(WarmExecOutcome::FallbackToOneShot);
                }
            }
        }

        Ok(WarmExecOutcome::FallbackToOneShot)
    }
}

fn spawn_warm_python_process(
    python_bin: &Path,
    workdir: &Path,
) -> Result<WarmPythonProcess, PcError> {
    let mut cmd = Command::new(python_bin);
    cmd.args(["-u", "-c", WARM_PYTHON_WORKER_SCRIPT]);
    apply_python_child_env(&mut cmd);
    cmd.current_dir(workdir);
    cmd.stdin(Stdio::piped());
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::null());

    let mut child = cmd
        .spawn()
        .map_err(|err| PcError::Internal(format!("failed to spawn python interpreter: {err}")))?;
    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| PcError::Internal("failed to capture python stdin".to_owned()))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| PcError::Internal("failed to capture python stdout".to_owned()))?;

    #[cfg(unix)]
    {
        pc_metal::epoll_rt::set_nonblocking(stdout.as_raw_fd(), true).map_err(|err| {
            crate::runner::kill_process_tree(&mut child);
            let _ = child.wait();
            PcError::Internal(format!("failed to set python stdout nonblocking: {err}"))
        })?;
        return Ok(WarmPythonProcess {
            python_bin: python_bin.to_path_buf(),
            child,
            stdin,
            stdout: BufReader::new(stdout),
        });
    }
    #[cfg(windows)]
    {
        Ok(WarmPythonProcess {
            python_bin: python_bin.to_path_buf(),
            child,
            stdin,
            lines: spawn_python_line_reader(stdout),
        })
    }
}

#[cfg(windows)]
fn spawn_python_line_reader(stdout: ChildStdout) -> std::sync::mpsc::Receiver<PyLine> {
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = std::thread::Builder::new()
        .name("pc-py-line".to_owned())
        .spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                match read_capped_line(&mut reader, MAX_WORKER_LINE_BYTES) {
                    Ok(Some(line)) => {
                        if tx.send(PyLine::Line(line)).is_err() {
                            break;
                        }
                    }
                    Ok(None) | Err(_) => {
                        let _ = tx.send(PyLine::End);
                        break;
                    }
                }
            }
        });
    rx
}

#[cfg(windows)]
fn read_capped_line<R: BufRead>(
    reader: &mut R,
    max_bytes: usize,
) -> std::io::Result<Option<Vec<u8>>> {
    let mut out = Vec::new();
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            if out.is_empty() {
                return Ok(None);
            }
            return Ok(Some(out));
        }
        if let Some(pos) = available.iter().position(|&byte| byte == b'\n') {
            let take = pos + 1;
            if out.len().saturating_add(take) > max_bytes {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "python worker line exceeds cap",
                ));
            }
            out.extend_from_slice(&available[..take]);
            reader.consume(take);
            return Ok(Some(out));
        }
        let len = available.len();
        if out.len().saturating_add(len) > max_bytes {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "python worker line exceeds cap",
            ));
        }
        out.extend_from_slice(available);
        reader.consume(len);
    }
}

fn worker_round_trip(
    proc: &mut WarmPythonProcess,
    req_bytes: &[u8],
    deadline: Instant,
) -> Result<WorkerResponse, RoundTripError> {
    proc.stdin
        .write_all(req_bytes)
        .map_err(|_| RoundTripError::Io)?;
    proc.stdin.flush().map_err(|_| RoundTripError::Io)?;

    #[cfg(unix)]
    let line = read_bounded_line(&mut proc.stdout, MAX_WORKER_LINE_BYTES, deadline)?;
    #[cfg(windows)]
    let line = match proc
        .lines
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
    {
        Ok(PyLine::Line(line)) => Some(line),
        Ok(PyLine::End) => None,
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => return Err(RoundTripError::TimedOut),
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Err(RoundTripError::Io),
    };
    let Some(line) = line else {
        return Err(RoundTripError::Io);
    };

    serde_json::from_slice::<WorkerResponse>(&line).map_err(|_| RoundTripError::Protocol)
}

#[cfg(unix)]
fn read_bounded_line(
    reader: &mut BufReader<ChildStdout>,
    max_bytes: usize,
    deadline: Instant,
) -> Result<Option<Vec<u8>>, RoundTripError> {
    let mut out = Vec::new();
    let fd: RawFd = reader.get_ref().as_raw_fd();

    loop {
        match reader.fill_buf() {
            Ok(available) => {
                if available.is_empty() {
                    if out.is_empty() {
                        return Ok(None);
                    }
                    return Ok(Some(out));
                }
                if let Some(pos) = available.iter().position(|&b| b == b'\n') {
                    let take = pos + 1;
                    if out.len().saturating_add(take) > max_bytes {
                        return Err(RoundTripError::Protocol);
                    }
                    out.extend_from_slice(&available[..take]);
                    reader.consume(take);
                    return Ok(Some(out));
                }
                let len = available.len();
                if out.len().saturating_add(len) > max_bytes {
                    return Err(RoundTripError::Protocol);
                }
                out.extend_from_slice(available);
                reader.consume(len);
            }
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                let Some(rem_ms) = remaining_timeout_ms(deadline) else {
                    return Err(RoundTripError::TimedOut);
                };
                match pc_metal::epoll_rt::poll_two_fds(Some(fd), None, rem_ms) {
                    Ok((true, _)) => continue,
                    Ok((false, _)) => {
                        if Instant::now() >= deadline {
                            return Err(RoundTripError::TimedOut);
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => return Err(RoundTripError::Io),
                }
            }
            Err(_) => return Err(RoundTripError::Io),
        }
    }
}

/// Request payload for the unified `git` tool.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitRequest {
    /// Optional workspace mount alias. Uses the default workspace if omitted.
    #[serde(default)]
    pub workspace: Option<String>,
    /// Git arguments passed directly without a shell (e.g. `["status", "--short"]` or `["commit", "-m", "fix"]`).
    pub args: Vec<String>,
    /// Optional relative subdirectory inside the workspace.
    #[serde(default)]
    pub cwd: Option<String>,
    /// Optional timeout in seconds (clamped to `1..=MAX_TIMEOUT_SECS`).
    #[serde(default)]
    pub timeout_secs: Option<u64>,
    /// Optional output byte budget per stream.
    #[serde(default)]
    pub max_bytes: Option<usize>,
    /// Effective security profile injected by the MCP dispatcher.
    #[serde(default = "default_elevated_profile")]
    pub profile: SecurityProfile,
}

/// Request payload for the ergonomic `python_run` tool (pipes script directly to `python3 -` stdin).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PythonRunRequest {
    /// Optional workspace mount alias. Uses the default workspace if omitted.
    #[serde(default)]
    pub workspace: Option<String>,
    /// Full Python source code to execute (supports multi-line scripts, quotes, regex without bash escaping).
    pub code: String,
    /// Optional relative subdirectory inside the workspace.
    #[serde(default)]
    pub cwd: Option<String>,
    /// Optional wall-clock timeout in seconds (clamped to `1..=MAX_TIMEOUT_SECS`).
    #[serde(default)]
    pub timeout_secs: Option<u64>,
    /// Optional output byte budget per stream.
    #[serde(default)]
    pub max_output_bytes: Option<usize>,
    /// Effective security profile injected by the MCP dispatcher.
    #[serde(default = "default_elevated_profile")]
    pub profile: SecurityProfile,
}

/// Returns `true` when `args` starts with a strictly read-only git subcommand.
#[must_use]
pub fn is_readonly_git_call(args: &[String]) -> bool {
    let Some(first) = args.first() else {
        return false;
    };
    if first.starts_with('-') {
        return false;
    }
    READONLY_GIT_SUBCOMMANDS.contains(&first.as_str())
}

/// Validates git arguments and enforces read-only vs mutating policy.
pub fn validate_git_request(
    req: &GitRequest,
    writes_paused: bool,
    mount_mode: MountMode,
    workspace_alias: &str,
) -> Result<bool, PcError> {
    if req.args.is_empty() {
        return Err(PcError::InvalidInput(
            "git args must not be empty (e.g. [\"status\"])".to_owned(),
        ));
    }
    for (idx, arg) in req.args.iter().enumerate() {
        if arg.contains('\0') {
            return Err(PcError::InvalidInput(format!(
                "git arg at index {idx} contains a NUL byte"
            )));
        }
    }

    let readonly = is_readonly_git_call(&req.args);
    if !readonly {
        if req.profile < SecurityProfile::Standard {
            return Err(PcError::Forbidden(
                "mutating git commands require at least Standard security profile".to_owned(),
            ));
        }
        if writes_paused {
            return Err(PcError::Locked(
                "writes are currently paused; mutating git command is blocked".to_owned(),
            ));
        }
        if mount_mode == MountMode::ReadOnly {
            return Err(PcError::Forbidden(format!(
                "workspace '{workspace_alias}' is mounted read-only; mutating git command is blocked"
            )));
        }
    }

    Ok(readonly)
}

/// Builds a `git` command in `workdir`, adding read-only safety hardening when `readonly` is true.
pub fn build_git_command(args: &[String], workdir: &Path, readonly: bool) -> Command {
    let mut cmd = Command::new("git");
    if readonly {
        cmd.args([
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "protocol.ext.allow=never",
            "--no-pager",
        ]);
    } else {
        cmd.arg("--no-pager");
    }
    cmd.args(args);
    apply_env_keys(&mut cmd, PYTHON_ENV_ALLOWLIST);
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    cmd.current_dir(workdir);
    cmd.stdin(Stdio::null());
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::piped());
    cmd
}

/// Resolves the best Python interpreter for `workdir` / `workspace_root`, preferring a local `.venv`.
#[must_use]
pub fn resolve_python_bin(workdir: &Path, workspace_root: &Path) -> PathBuf {
    for candidate in venv_python_candidates(workdir, workspace_root) {
        if candidate.is_file() && !is_python_stub(&candidate) {
            return candidate;
        }
    }
    #[cfg(windows)]
    {
        python_from_path(std::env::var_os("PATH").as_deref())
            .unwrap_or_else(|| PathBuf::from("python.exe"))
    }
    #[cfg(unix)]
    {
        PathBuf::from("python3")
    }
}

#[cfg(unix)]
fn venv_python_candidates(workdir: &Path, workspace_root: &Path) -> [PathBuf; 6] {
    [
        workdir.join(".venv").join("bin").join("python"),
        workdir.join(".venv").join("bin").join("python3"),
        workdir.join("venv").join("bin").join("python"),
        workspace_root.join(".venv").join("bin").join("python"),
        workspace_root.join(".venv").join("bin").join("python3"),
        workspace_root.join("venv").join("bin").join("python"),
    ]
}

#[cfg(windows)]
fn venv_python_candidates(workdir: &Path, workspace_root: &Path) -> [PathBuf; 4] {
    [
        workdir.join(".venv").join("Scripts").join("python.exe"),
        workdir.join("venv").join("Scripts").join("python.exe"),
        workspace_root
            .join(".venv")
            .join("Scripts")
            .join("python.exe"),
        workspace_root
            .join("venv")
            .join("Scripts")
            .join("python.exe"),
    ]
}

fn is_python_stub(path: &Path) -> bool {
    #[cfg(unix)]
    {
        let _ = path;
        false
    }
    #[cfg(windows)]
    {
        path.components()
            .any(|component| component.as_os_str().eq_ignore_ascii_case("WindowsApps"))
            || std::fs::metadata(path).is_ok_and(|meta| meta.len() == 0)
    }
}

#[cfg(windows)]
fn python_from_path(path_os: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    let path_os = path_os?;
    for dir in std::env::split_paths(path_os) {
        for name in ["python.exe", "python"] {
            let candidate = dir.join(name);
            if candidate.is_file() && !is_python_stub(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

/// Executes a multi-line Python script via one-shot `stdin` (`<python> -`) with zero bash escaping.
pub fn execute_python_script(
    workspace_alias: String,
    workspace_root: &Path,
    mount_mode: MountMode,
    writes_paused: bool,
    req: PythonRunRequest,
) -> Result<ExecRunResponse, PcError> {
    execute_python_script_with_worker(
        workspace_alias,
        workspace_root,
        mount_mode,
        writes_paused,
        req,
        None,
    )
}

/// Executes a multi-line Python script, using `worker` when supplied (and falling back to one-shot
/// `<python> -` if the warm worker encounters a protocol error or non-UTF-8 cwd).
pub fn execute_python_script_with_worker(
    workspace_alias: String,
    workspace_root: &Path,
    mount_mode: MountMode,
    writes_paused: bool,
    req: PythonRunRequest,
    worker: Option<&WarmPythonWorker>,
) -> Result<ExecRunResponse, PcError> {
    validate_shell_policy(req.profile, writes_paused, mount_mode, &workspace_alias)?;
    if req.code.trim().is_empty() {
        return Err(PcError::InvalidInput(
            "python_run code must not be empty".to_owned(),
        ));
    }
    if req.code.contains('\0') {
        return Err(PcError::InvalidInput(
            "python_run code must not contain NUL bytes".to_owned(),
        ));
    }

    let workdir = resolve_shell_cwd(workspace_root, req.cwd.as_deref())?;
    let py_bin = resolve_python_bin(&workdir, workspace_root);
    let program_label = py_bin.display().to_string();

    let timeout_secs = req
        .timeout_secs
        .unwrap_or(DEFAULT_TIMEOUT_SECS)
        .clamp(1, MAX_TIMEOUT_SECS);
    let max_output_bytes = req
        .max_output_bytes
        .unwrap_or(DEFAULT_MAX_OUTPUT_BYTES)
        .clamp(256, MAX_CALLER_OUTPUT_BYTES);

    let started = Instant::now();

    if let Some(warm_worker) = worker {
        match warm_worker.execute(&py_bin, &workdir, &req.code, timeout_secs)? {
            WarmExecOutcome::Completed {
                exit_code,
                stdout,
                stderr,
                truncated,
            } => {
                let compact_out = compact_output(&redact_secrets(&stdout), max_output_bytes, 0);
                let compact_err = compact_output(&redact_secrets(&stderr), max_output_bytes, 0);
                return Ok(ExecRunResponse {
                    workspace: workspace_alias,
                    program: program_label,
                    job_id: None,
                    exit_code: Some(exit_code),
                    timed_out: false,
                    duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                    stdout: compact_out.text,
                    stderr: compact_err.text,
                    truncated: truncated || compact_out.truncated || compact_err.truncated,
                });
            }
            WarmExecOutcome::TimedOut => {
                return Ok(ExecRunResponse {
                    workspace: workspace_alias,
                    program: program_label,
                    job_id: None,
                    exit_code: None,
                    timed_out: true,
                    duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                    stdout: String::new(),
                    stderr: String::new(),
                    truncated: false,
                });
            }
            WarmExecOutcome::FallbackToOneShot => {}
        }
    }

    execute_python_oneshot(
        workspace_alias,
        &workdir,
        &py_bin,
        program_label,
        req.code,
        timeout_secs,
        max_output_bytes,
        started,
    )
}

#[allow(clippy::too_many_arguments)]
fn execute_python_oneshot(
    workspace_alias: String,
    workdir: &Path,
    py_bin: &Path,
    program_label: String,
    code: String,
    timeout_secs: u64,
    max_output_bytes: usize,
    started: Instant,
) -> Result<ExecRunResponse, PcError> {
    let mut cmd = Command::new(py_bin);
    cmd.arg("-");
    apply_python_child_env(&mut cmd);
    cmd.current_dir(workdir);
    cmd.stdin(Stdio::piped());
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|err| PcError::Internal(format!("failed to spawn python interpreter: {err}")))?;

    let stdin_writer_thread = if let Some(mut stdin) = child.stdin.take() {
        let code_bytes = code.into_bytes();
        if code_bytes.len() <= 32 * 1024 {
            let _ = stdin.write_all(&code_bytes);
            drop(stdin);
            None
        } else {
            std::thread::Builder::new()
                .name("pc-py-stdin".to_owned())
                .spawn(move || {
                    let _ = stdin.write_all(&code_bytes);
                })
                .ok()
        }
    } else {
        None
    };

    let deadline = started + Duration::from_secs(timeout_secs);
    let captured = capture_child_output(&mut child, deadline)?;

    if let Some(handle) = stdin_writer_thread {
        let _ = handle.join();
    }

    let compact_out = compact_output(
        &redact_secrets(&String::from_utf8_lossy(&captured.raw_stdout)),
        max_output_bytes,
        captured.dropped_stdout,
    );
    let compact_err = compact_output(
        &redact_secrets(&String::from_utf8_lossy(&captured.raw_stderr)),
        max_output_bytes,
        captured.dropped_stderr,
    );

    Ok(ExecRunResponse {
        workspace: workspace_alias,
        program: program_label,
        job_id: None,
        exit_code: captured.exit_code,
        timed_out: captured.timed_out,
        duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        stdout: compact_out.text,
        stderr: compact_err.text,
        truncated: captured.dropped_stdout > 0
            || captured.dropped_stderr > 0
            || compact_out.truncated
            || compact_err.truncated,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn classifies_readonly_vs_mutating_git_subcommands() {
        assert!(is_readonly_git_call(&["status".to_owned()]));
        assert!(is_readonly_git_call(&[
            "diff".to_owned(),
            "--staged".to_owned()
        ]));
        assert!(is_readonly_git_call(&[
            "log".to_owned(),
            "-n".to_owned(),
            "5".to_owned()
        ]));
        assert!(!is_readonly_git_call(&[
            "commit".to_owned(),
            "-m".to_owned(),
            "msg".to_owned()
        ]));
        assert!(!is_readonly_git_call(&["push".to_owned()]));
        assert!(!is_readonly_git_call(&[]));
    }

    #[test]
    fn validates_git_policy_for_readonly_and_mutating() {
        let ro_req = GitRequest {
            workspace: None,
            args: vec!["status".to_owned()],
            cwd: None,
            timeout_secs: None,
            max_bytes: None,
            profile: SecurityProfile::ReadOnly,
        };
        assert!(validate_git_request(&ro_req, true, MountMode::ReadOnly, "repo").unwrap());

        let mut_req = GitRequest {
            workspace: None,
            args: vec!["commit".to_owned(), "-m".to_owned(), "hi".to_owned()],
            cwd: None,
            timeout_secs: None,
            max_bytes: None,
            profile: SecurityProfile::ReadOnly,
        };
        assert!(matches!(
            validate_git_request(&mut_req, false, MountMode::ReadWrite, "repo"),
            Err(PcError::Forbidden(_))
        ));
    }

    #[test]
    fn python_run_executes_multiline_script_with_quotes_and_regex() {
        let dir = pc_core::util::TempDir::new().unwrap();
        let req = PythonRunRequest {
            workspace: None,
            code: "import json, re\ns = 'hello \"world\" $100'\nprint(json.dumps({'ok': bool(re.search(r'world', s)), 'len': len(s)}))\n".to_owned(),
            cwd: None,
            timeout_secs: Some(10),
            max_output_bytes: Some(4096),
            profile: SecurityProfile::Elevated,
        };
        let resp = execute_python_script(
            "test".to_owned(),
            dir.path(),
            MountMode::ReadWrite,
            false,
            req,
        )
        .unwrap();

        assert_eq!(resp.exit_code, Some(0));
        assert!(!resp.timed_out);
        assert!(resp.stdout.contains("\"ok\": true"));
    }

    #[test]
    fn warm_python_worker_reuses_process_isolates_namespace_and_handles_errors() {
        let dir = pc_core::util::TempDir::new().unwrap();
        let sub = dir.path().join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        let worker = WarmPythonWorker::new();

        // First call spawns the worker and sets a global variable.
        let r1 = execute_python_script_with_worker(
            "test".to_owned(),
            dir.path(),
            MountMode::ReadWrite,
            false,
            PythonRunRequest {
                workspace: None,
                code: "import os\nx = 42\nprint(os.getpid())\n".to_owned(),
                cwd: None,
                timeout_secs: Some(10),
                max_output_bytes: Some(4096),
                profile: SecurityProfile::Elevated,
            },
            Some(&worker),
        )
        .unwrap();
        assert_eq!(r1.exit_code, Some(0));
        let pid1 = r1.stdout.trim().to_owned();

        // Second call reuses the same PID, switches cwd, and gets a fresh namespace.
        let r2 = execute_python_script_with_worker(
            "test".to_owned(),
            dir.path(),
            MountMode::ReadWrite,
            false,
            PythonRunRequest {
                workspace: None,
                code: "import os\nprint(os.getpid(), os.path.basename(os.getcwd()), 'x' in globals())\n".to_owned(),
                cwd: Some("sub".to_owned()),
                timeout_secs: Some(10),
                max_output_bytes: Some(4096),
                profile: SecurityProfile::Elevated,
            },
            Some(&worker),
        )
        .unwrap();
        assert_eq!(r2.exit_code, Some(0));
        assert_eq!(r2.stdout.trim(), format!("{pid1} sub False"));

        // SystemExit preserves exit code without killing the worker.
        let r3 = execute_python_script_with_worker(
            "test".to_owned(),
            dir.path(),
            MountMode::ReadWrite,
            false,
            PythonRunRequest {
                workspace: None,
                code: "import sys\nsys.exit(7)\n".to_owned(),
                cwd: None,
                timeout_secs: Some(10),
                max_output_bytes: Some(4096),
                profile: SecurityProfile::Elevated,
            },
            Some(&worker),
        )
        .unwrap();
        assert_eq!(r3.exit_code, Some(7));

        // Unhandled exception formats traceback to stderr with exit_code=1.
        let r4 = execute_python_script_with_worker(
            "test".to_owned(),
            dir.path(),
            MountMode::ReadWrite,
            false,
            PythonRunRequest {
                workspace: None,
                code: "raise ValueError('boom')\n".to_owned(),
                cwd: None,
                timeout_secs: Some(10),
                max_output_bytes: Some(4096),
                profile: SecurityProfile::Elevated,
            },
            Some(&worker),
        )
        .unwrap();
        assert_eq!(r4.exit_code, Some(1));
        assert!(r4.stderr.contains("ValueError: boom"));
    }

    #[test]
    fn python_allowlist_includes_windows_core_env() {
        for key in ["SystemRoot", "COMSPEC", "TEMP", "USERPROFILE", "PYTHONUTF8"] {
            assert!(
                PYTHON_ENV_ALLOWLIST
                    .iter()
                    .any(|listed| listed.eq_ignore_ascii_case(key)),
                "{key}"
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn resolve_python_bin_prefers_venv_scripts_and_skips_windowsapps_stub() {
        let dir = pc_core::util::TempDir::new().unwrap();
        let scripts = dir.path().join(".venv").join("Scripts");
        std::fs::create_dir_all(&scripts).unwrap();
        let venv_py = scripts.join("python.exe");
        std::fs::write(&venv_py, b"MZ").unwrap();
        assert_eq!(resolve_python_bin(dir.path(), dir.path()), venv_py);

        let stub_dir = dir.path().join("WindowsApps");
        let real_dir = dir.path().join("PyReal");
        std::fs::create_dir_all(&stub_dir).unwrap();
        std::fs::create_dir_all(&real_dir).unwrap();
        std::fs::write(stub_dir.join("python.exe"), b"").unwrap();
        let real_py = real_dir.join("python.exe");
        std::fs::write(&real_py, b"MZ").unwrap();
        let path = std::env::join_paths([&stub_dir, &real_dir]).unwrap();
        assert_eq!(python_from_path(Some(path.as_os_str())), Some(real_py));

        let stub_only = std::env::join_paths([&stub_dir]).unwrap();
        assert_eq!(python_from_path(Some(stub_only.as_os_str())), None);
    }
}
