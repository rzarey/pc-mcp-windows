use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use pc_core::PcError;
use serde::{Deserialize, Serialize};

use crate::runner::{build_safe_command, compact_output, kill_process_tree, redact_secrets};

const DEFAULT_DIAGNOSTICS_TIMEOUT_SECS: u64 = 60;
const MAX_DIAGNOSTICS_TIMEOUT_SECS: u64 = 120;
const MAX_DIAGNOSTICS_ITEMS: usize = 80;
const MAX_DIAGNOSTICS_RAW_BYTES: usize = 8 * 1024;
const PIPE_CAPTURE_BYTES: usize = 256 * 1024;

/// Request payload for `workspace_diagnostics`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DiagnosticsRequest {
    #[serde(default)]
    pub workspace: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    /// Optional explicit checker (`auto`, `cargo`, `tsc`, `python`).
    #[serde(default)]
    pub tool: Option<String>,
    #[serde(default)]
    pub timeout_secs: Option<u64>,
}

/// A single parsed compiler or linter diagnostic line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticItem {
    pub severity: String,
    pub message: String,
}

/// Structured diagnostics result for a workspace.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticsResponse {
    pub workspace: String,
    pub cwd: String,
    pub tool: String,
    pub ok: bool,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub duration_ms: u64,
    pub error_count: usize,
    pub warning_count: usize,
    pub items: Vec<DiagnosticItem>,
    pub raw_excerpt: String,
}

/// Detected toolchain command `(label, program, args)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedChecker {
    pub label: &'static str,
    pub program: String,
    pub args: Vec<String>,
}

/// Detects an appropriate project diagnostic checker inside `workdir`.
pub fn detect_checker(workdir: &Path, requested: Option<&str>) -> Result<DetectedChecker, PcError> {
    let mode = requested
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("auto")
        .to_ascii_lowercase();

    match mode.as_str() {
        "cargo" | "rust" => Ok(cargo_checker()),
        "tsc" | "typescript" | "node" => Ok(tsc_checker(workdir)),
        "python" | "py" => Ok(python_checker(workdir)),
        "auto" => {
            if workdir.join("Cargo.toml").is_file() {
                Ok(cargo_checker())
            } else if workdir.join("tsconfig.json").is_file() {
                Ok(tsc_checker(workdir))
            } else if workdir.join("pyproject.toml").is_file()
                || workdir.join("requirements.txt").is_file()
            {
                Ok(python_checker(workdir))
            } else {
                Err(PcError::InvalidInput(
                    "could not auto-detect project toolchain (expected Cargo.toml, tsconfig.json, pyproject.toml, or requirements.txt); pass explicit `tool`".to_owned(),
                ))
            }
        }
        other => Err(PcError::InvalidInput(format!(
            "unsupported diagnostics tool '{other}'; expected one of: auto, cargo, tsc, python"
        ))),
    }
}

fn cargo_checker() -> DetectedChecker {
    DetectedChecker {
        label: "cargo",
        program: "cargo".to_owned(),
        args: vec!["check".to_owned(), "--message-format=short".to_owned()],
    }
}

fn tsc_checker(workdir: &Path) -> DetectedChecker {
    #[cfg(windows)]
    {
        let local_tsc = workdir.join("node_modules").join(".bin").join("tsc.cmd");
        if local_tsc.is_file() {
            return DetectedChecker {
                label: "tsc",
                program: local_tsc.to_string_lossy().into_owned(),
                args: vec!["--noEmit".to_owned()],
            };
        }
        DetectedChecker {
            label: "tsc",
            program: "npx.cmd".to_owned(),
            args: vec!["--no-install".to_owned(), "tsc".to_owned(), "--noEmit".to_owned()],
        }
    }
    #[cfg(not(windows))]
    {
        let local_tsc = workdir.join("node_modules").join(".bin").join("tsc");
        if local_tsc.is_file() {
            return DetectedChecker {
                label: "tsc",
                program: local_tsc.to_string_lossy().into_owned(),
                args: vec!["--noEmit".to_owned()],
            };
        }
        DetectedChecker {
            label: "tsc",
            program: "npx".to_owned(),
            args: vec!["--no-install".to_owned(), "tsc".to_owned(), "--noEmit".to_owned()],
        }
    }
}

fn python_checker(workdir: &Path) -> DetectedChecker {
    let py = crate::python_and_git::resolve_python_bin(workdir, workdir);
    DetectedChecker {
        label: "python",
        program: py.to_string_lossy().into_owned(),
        args: vec!["-m".to_owned(), "compileall".to_owned(), "-q".to_owned(), ".".to_owned()],
    }
}

/// Parses concise compiler/linter output lines into structured diagnostic items and counts.
#[must_use]
pub fn parse_diagnostic_lines(combined: &str) -> (usize, usize, Vec<DiagnosticItem>) {
    let mut error_count = 0usize;
    let mut warning_count = 0usize;
    let mut items = Vec::new();

    for raw_line in combined.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        let severity = if lower.contains("error[")
            || lower.contains(": error")
            || lower.starts_with("error:")
            || lower.contains("syntaxerror:")
            || lower.contains("indentationerror:")
            || lower.contains("error ts")
        {
            error_count += 1;
            Some("error")
        } else if lower.contains(": warning") || lower.starts_with("warning:") {
            if lower.contains("package.homepage") {
                None
            } else {
                warning_count += 1;
                Some("warning")
            }
        } else {
            None
        };

        if let Some(sev) = severity
            && items.len() < MAX_DIAGNOSTICS_ITEMS
        {
            items.push(DiagnosticItem {
                severity: sev.to_owned(),
                message: line.to_owned(),
            });
        }
    }

    (error_count, warning_count, items)
}

/// Executes a bounded workspace diagnostics check inside `workdir`.
pub fn run_workspace_diagnostics(
    workspace_alias: String,
    workdir: &Path,
    requested_tool: Option<&str>,
    timeout_secs: Option<u64>,
) -> Result<DiagnosticsResponse, PcError> {
    let checker = detect_checker(workdir, requested_tool)?;
    let timeout = Duration::from_secs(
        timeout_secs
            .unwrap_or(DEFAULT_DIAGNOSTICS_TIMEOUT_SECS)
            .clamp(5, MAX_DIAGNOSTICS_TIMEOUT_SECS),
    );

    let mut cmd = build_safe_command(&checker.program, &checker.args, workdir);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let started = Instant::now();
    let mut child = cmd.spawn().map_err(|err| {
        PcError::Internal(format!(
            "failed to spawn diagnostics tool '{}': {err}",
            checker.program
        ))
    })?;

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let (stdout_bytes, stderr_bytes, timed_out) =
        pc_metal::epoll_rt::read_child_pipes_bounded(
            stdout_pipe,
            stderr_pipe,
            PIPE_CAPTURE_BYTES,
            timeout,
        )
        .map_err(|err| PcError::Internal(format!("diagnostics pipe read failed: {err}")))?;

    let exit_code = if timed_out {
        kill_process_tree(&mut child);
        let _ = child.wait();
        None
    } else {
        match child.wait() {
            Ok(status) => status.code(),
            Err(_) => None,
        }
    };

    let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let mut combined = String::new();
    let out_s = String::from_utf8_lossy(&stdout_bytes);
    let err_s = String::from_utf8_lossy(&stderr_bytes);
    if !out_s.trim().is_empty() {
        combined.push_str(&out_s);
        if !combined.ends_with('\n') {
            combined.push('\n');
        }
    }
    if !err_s.trim().is_empty() {
        combined.push_str(&err_s);
    }

    let redacted = redact_secrets(&combined);
    let (error_count, warning_count, items) = parse_diagnostic_lines(&redacted);
    let compacted = compact_output(&redacted, MAX_DIAGNOSTICS_RAW_BYTES, 0);

    Ok(DiagnosticsResponse {
        workspace: workspace_alias,
        cwd: workdir.to_string_lossy().into_owned(),
        tool: checker.label.to_owned(),
        ok: !timed_out && exit_code == Some(0),
        exit_code,
        timed_out,
        duration_ms,
        error_count,
        warning_count,
        items,
        raw_excerpt: compacted.text,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn detects_cargo_and_python_checkers() {
        let dir = pc_core::util::TempDir::new().unwrap();
        std::fs::write(dir.path().join("Cargo.toml"), "[package]\nname=\"demo\"\n").unwrap();
        let det = detect_checker(dir.path(), None).unwrap();
        assert_eq!(det.label, "cargo");
        assert_eq!(det.program, "cargo");

        let py_dir = pc_core::util::TempDir::new().unwrap();
        std::fs::write(py_dir.path().join("pyproject.toml"), "[project]\nname=\"demo\"\n").unwrap();
        let det_py = detect_checker(py_dir.path(), Some("auto")).unwrap();
        assert_eq!(det_py.label, "python");
    }

    #[test]
    fn parses_short_rust_and_tsc_diagnostics() {
        let sample = "\
src/main.rs:12:5: error[E0425]: cannot find value `x` in this scope
src/lib.rs:4:1: warning: unused import: `std::io`
src/app.ts(9,3): error TS2322: Type 'number' is not assignable to type 'string'.
";
        let (errs, warns, items) = parse_diagnostic_lines(sample);
        assert_eq!(errs, 2);
        assert_eq!(warns, 1);
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].severity, "error");
        assert_eq!(items[1].severity, "warning");
        assert_eq!(items[2].severity, "error");
    }
}
