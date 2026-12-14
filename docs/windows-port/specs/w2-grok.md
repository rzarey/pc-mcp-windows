# Worker Brief W2-X: `pc-exec` PowerShell, Python Venv/Worker & Pipe Reader Windows

Kamu adalah worker **Lane X** (`grok-4.7`, `xhigh`) dalam Wave 2 Windows port `pc-mcp`.

## Baca Rencana Terlebih Dahulu
- `docs/windows-port/02-wave2-workspace-and-exec.md` (Lane X: Task 2.3 – 2.7)
- `WINDOWS_PORT_PLAN.md` (Global Constraints)
- Skill aktif (wajib dibaca di `~/.gemini/config/skills/rust-anything/languages/powershell.md`): `test-driven-development`, `verification-before-completion`, `ponytail`, `antislop-code`, `rust-anything`.

## Batas Kepemilikan File (STRICT ALLOWLIST)
- **BOLEH mengedit HANYA di dalam:** `crates/pc-exec/**`
- **DILARANG keras menyentuh:** `crates/pc-workspace/**`, `crates/pc-metal/**`, `crates/pc-core/**`, `crates/pc-cli/**`, `tests/**`, atau crate lain.
- **DILARANG memanggil/spawn subagent baru** — laporkan lewat `worker_done`.

## Ringkasan Deliverable Wajib
1. **Env Allowlist & Larangan Shell (`runner.rs`, `shell.rs`, `python_and_git.rs`)**:
   - Tambahkan variabel lingkungan inti Windows ke `SAFE_ENV_ALLOWLIST`, `SHELL_ENV_ALLOWLIST`, dan `PYTHON_ENV_ALLOWLIST` (`SystemRoot`, `WINDIR`, `SystemDrive`, `COMSPEC`, `PATHEXT`, `TEMP`, `TMP`, `USERPROFILE`, `HOMEDRIVE`, `HOMEPATH`, `APPDATA`, `LOCALAPPDATA`, `PROGRAMDATA`, `USERNAME`, `COMPUTERNAME`, `OS`, `PROCESSOR_ARCHITECTURE`, `NUMBER_OF_PROCESSORS`, `PSModulePath`, `CARGO_HOME`, `RUSTUP_HOME`, `PYTHONUTF8`, `PYTHONIOENCODING`, `GIT_*`, `SSL_CERT_FILE`).
   - Perluas `SHELL_INTERPRETERS` di `runner.rs` untuk turut memblokir `"powershell"`, `"powershell.exe"`, `"pwsh.exe"`, `"bash.exe"`, `"sh.exe"`, `"wsl"`, `"wsl.exe"` (pencocokan case-insensitive / dengan & tanpa `.exe`).
2. **Pembaca Pipe Lintas Platform & Process-Tree Kill (`runner.rs`, `jobs.rs`, `python_and_git.rs`, `shell.rs`)**:
   - Guard `std::os::fd` & jalur `poll_two_fds` dengan `#[cfg(unix)]`.
   - Di Windows, implementasikan pembaca pipe stdout/stderr paralel (2 thread pembaca `std::io::Read` + `mpsc` ber-timeout / `pc_metal::epoll_rt::read_child_pipes_bounded`) yang mematuhi `deadline` dan `MAX_CAPTURE_BYTES`.
   - Pada timeout atau `exec_manage cancel` di Windows, hentikan seluruh process tree (`taskkill /PID <pid> /T /F` + `child.kill()`).
3. **`shell.rs` & `lib.rs` PowerShell Windows**:
   - `#[cfg(windows)]`: jalankan command lewat `powershell.exe -NoProfile -NonInteractive -Command <cmd>` dengan output UTF-8 sambil **tetap menjaga `$LASTEXITCODE` / `$?` asli**! (Jangan biarkan preamble UTF-8 menimpa kode keluar command/exe!).
   - Guard `WarmShellWorker` dengan `#[cfg(unix)]`; `is_warm_shell_eligible` kembalikan `false` di Windows.
   - Perbaiki `resolve_shell_cwd`: tolak `rel_path.is_absolute() || rel_path.has_root()` (`"/etc"` wajib jadi `PcError::Forbidden`).
   - Di `lib.rs` (jalur `background`), ganti `"bash"` dengan `shell::default_shell_name()` (`"powershell"` di Windows).
4. **`python_and_git.rs` Venv Windows & `WarmPythonWorker`**:
   - `resolve_python_bin`: cek `.venv\Scripts\python.exe` dan `venv\Scripts\python.exe`, lalu cari `python.exe`/`python` asli di `PATH` sambil **mengabaikan stub `WindowsApps\python.exe`** bila terdeteksi.
   - Pertahankan **WarmPythonWorker** aktif di Windows (reader thread bounded line + `mpsc::recv_timeout`).
5. **Unit Test Portabel**:
   - Adaptasi test yang men-spawn `"echo"` di `runner.rs` & `jobs.rs` untuk Windows.
   - Guard test POSIX bash spesifik di `shell.rs` (`#[cfg(unix)]`) dan tambahkan suite test PowerShell `#[cfg(windows)]` (echo, pipeline, exit code non-zero, timeout, `cwd = "/etc"` forbidden).

## Global Constraints
- `#![forbid(unsafe_code)]`; Clippy denies (`unwrap_used`, `expect_used`, `panic`, `-D warnings`).
- Zero regresi pada `#[cfg(unix)]`.

## Verifikasi Wajib & Pelaporan
```powershell
cargo test -p pc-mcp-exec
cargo clippy -p pc-mcp-exec --all-targets -- -D warnings
```
Commit bersih pada worktree ini lalu laporkan file berubah, hash commit, dan output test/clippy lengkap lewat `worker_done`.

Placement: this machine (local), the user named it.
