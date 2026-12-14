# Wave 2 — `pc-workspace` Security & NTFS (Lane G) || `pc-exec` PowerShell/Python/Jobs (Lane X)

> **Prasyarat:** Wave 1 sudah di-merge ke `feat/windows-native-port` dan lulus gate.  
> **Spec Induk:** [WINDOWS_PORT_PLAN.md](../../WINDOWS_PORT_PLAN.md)  
> **Skills Wajib Worker:** `test-driven-development`, `verification-before-completion`, `ponytail`, `antislop-code`, `rust-anything` (khususnya `languages/powershell.md` untuk Lane X!).  
> **Model & Parallel Execution:**
> - **Lane G:** `--agent antigravity --model gemini-4-hydrogen --effort medium` | Worktree: `w2-workspace-security`
> - **Lane X:** `--agent grok --model grok-4.7 --effort xhigh` | Worktree: `w2-exec-windows`

**Goal:** Mengamankan seluruh boundary filesystem workspace (`SecretGuard` & `WorkspaceJail` untuk NTFS/Windows) sekaligus memporting seluruh eksekusi proses, shell PowerShell, Python venv/warm worker, dan job tracking di `pc-exec` secara paralel.

**Architecture:** Kedua worktree bercabang dari `feat/windows-native-port` pasca-Wave 1 sehingga masing-masing langsung bisa mengompilasi dan menjalankan `cargo test` penuh terhadap crate miliknya (`pc-mcp-workspace` vs `pc-mcp-exec`) secara paralel dengan nol konflik file.

**Tech Stack:** Rust `>= 1.85`, `pc_metal::{file_nlink, SafeDir, InotifyWatcher, read_child_pipes_bounded}`, PowerShell (`powershell.exe`), Python venv (`Scripts\python.exe`).

## Global Constraints
- `#![forbid(unsafe_code)]` WAJIB dipertahankan di `crates/pc-workspace` dan `crates/pc-exec`.
- Clippy strict: `unwrap_used = "deny"`, `expect_used = "deny"`, `panic = "deny"`, `-D warnings`.
- Jalur `#[cfg(unix)]` tidak boleh rusak.
- **Boundary Kepemilikan File:**
  - **Lane G HANYA mengedit:** `crates/pc-workspace/**`
  - **Lane X HANYA mengedit:** `crates/pc-exec/**`

## Review Focus
- `SecretGuard` di Windows wajib menormalkan `\\?\` prefix dan case-insensitive (`C:\Users\...\AppData\Roaming\pc` vs `\\?\c:\users\...\appdata\roaming\pc`), serta menutup bypass trailing dot/space (mis. `.env.`) dan ADS (`secret.txt::$DATA`).
- `WorkspaceJail::reject_hardlink` wajib memakai `pc_metal::file_nlink` di Windows; jika dibiarkan no-op, test `hardlink_escape_with_nlink_gt_1_is_rejected` gagal.
- `resolve_shell_cwd` di `pc-exec/src/shell.rs`: di Windows, `Path::new("/etc").is_absolute()` adalah `false` — wajib memeriksa `is_absolute() || has_root()` agar ditolak `Forbidden`.
- `powershell.exe` + UTF-8 output preamble tidak boleh menimpa `$LASTEXITCODE` dari executable native atau status `$?` dari cmdlet (`rust-anything` `languages/powershell.md`).
- `cmd.env_clear()` tanpa variabel inti Windows membuat Winsock/SSL/PowerShell/Python/Git gagal; dan `SHELL_INTERPRETERS` di mode `Standard` wajib menutup `powershell.exe`, `pwsh.exe`, `wsl.exe`, `bash.exe`, `sh.exe`.

---

## Lane G — Worktree `w2-workspace-security` (`gemini-4-hydrogen` `medium`)

### Interfaces
- **Consumes (dari Wave 1 `pc-metal`):**
  - `pc_metal::simd_fs::{SafeDir, SafeMetadata, InotifyWatcher, read_dir_fast}`
  - `pc_metal::file_nlink(&std::fs::File) -> io::Result<u64>`
- **Produces:** Hardened `SecretGuard` dan `WorkspaceJail` lintas platform untuk Wave 3 (`tests/` & `pc-cli`).

### Task 2.1: `SecretGuard` Windows Hardening (`crates/pc-workspace/src/secrets.rs`)
**Files:**
- Modify: `crates/pc-workspace/src/secrets.rs`

- [ ] **Step 1: Tulis unit test gagal** di `secrets.rs` untuk:
  - Pemblokiran `%APPDATA%\pc`, `%LOCALAPPDATA%\pc`, `%USERPROFILE%\.config\pc` dan browser Windows (`AppData\Local\Google\Chrome\User Data\...`, `AppData\Local\Microsoft\Edge\...`).
  - Perbandingan `blocked_roots` yang kebal perbedaan prefix `\\?\` dan perbedaan huruf besar/kecil (`C:\APPDATA\PC\state.json` vs `\\?\c:\appdata\pc`).
  - `is_denied` menolak path root-only seperti `Path::new("/etc/passwd")` atau `Path::new("\\Windows\\System32")` di Windows (`has_root()`).
- [ ] **Step 2: Implementasikan pembaruan `secrets.rs`**:
  - Tambahkan `%APPDATA%\pc`, `%LOCALAPPDATA%\pc`, `%USERPROFILE%\.config\pc` di `SecretGuard::new` via helper `push_root`.
  - Tambahkan pasangan segmen sensitif Windows (`("google", "chrome")`, `("microsoft", "edge")`) pada cek multi-segmen.
  - Tambah helper normalisasi `canonical_for_compare(path: &Path)` (`#[cfg(windows)]` strip `\\?\` & ASCII-lowercase; `#[cfg(unix)]` langsung) untuk membandingkan `abs.starts_with(root)`.
  - Perbaiki `is_denied`: cek `path.is_absolute() || path.has_root()`.
  - Ganti hardcoded `/tmp/pc_test_data_dir` di test `blocks_sensitive_paths_and_allows_env_templates` memakai `std::env::temp_dir().join("pc_test_data_dir")`.
- [ ] **Step 3: Jalankan `cargo test -p pc-mcp-workspace secrets`.**

### Task 2.2: `WorkspaceJail` Hardlinks, Path Attacks & Junction Tests (`crates/pc-workspace/src/jail.rs`)
**Files:**
- Modify: `crates/pc-workspace/src/jail.rs`

- [ ] **Step 1: Tulis unit test gagal** di `jail.rs` (`#[cfg(windows)]`) untuk:
  - `validate_rel_path` menolak ADS (`foo::$DATA`), trailing dot/space (`.env.`, `foo `), dan DOS reserved names (`CON`, `NUL.txt`, `COM1`, `LPT1`).
  - Penolakan NTFS Directory Junction (`cmd /C mklink /J`) saat traversal.
  - Penolakan hardlink (`std::fs::hard_link` -> `nlink > 1`) via `reject_hardlink` & `reject_safe_hardlink`.
- [ ] **Step 2: Implementasikan perubahan `jail.rs`**:
  - Pada `reject_hardlink` di `#[cfg(windows)]` (atau melalui handle file bila tersedia, plus helper `reject_file_hardlink(file: &File, display_path: &Path)` memakai `pc_metal::file_nlink(file)`), pastikan hardlink ditolak pada semua jalur `open_read` / `write_atomic` / metadata! Catat: di Windows `std::fs::Metadata` tidak menyimpan `nlink`, jadi pastikan semua jalur yang sebelumnya mengandalkan `reject_hardlink(&meta, ...)` juga memeriksa `reject_file_hardlink(&file, ...)` setelah `open` atau memakai `SafeDir::symlink_metadata` (`SafeMetadata::nlink`)!
  - Perkuat `validate_rel_path` di Windows (sinkron dengan aturan `SafeDir` Windows).
- [ ] **Step 3: Verifikasi penuh Lane G & Commit:**
  ```powershell
  cargo test -p pc-mcp-workspace
  cargo clippy -p pc-mcp-workspace --all-targets -- -D warnings
  ```
  Commit bersih pada worktree `w2-workspace-security`.

---

## Lane X — Worktree `w2-exec-windows` (`grok-4.7` `xhigh`)

### Interfaces
- **Consumes (dari Wave 1 `pc-metal` & `pc-core`):**
  - `pc_metal::epoll_rt::read_child_pipes_bounded` (atau std pipe reader threads yang aman `#![forbid(unsafe_code)]`)
  - `pc_core::config::DEFAULT_EXEC_ALLOWLIST` (mencakup `"python"`)
- **Produces:** `pc_exec::shell::default_shell_name() -> &'static str` (atau label `"powershell"` pada `shell_run`) dan seluruh `ExecEngine` siap pakai untuk `pc-mcp` / `tests/`.

### Task 2.3: Windows Env Allowlists & `SHELL_INTERPRETERS` (`runner.rs`, `shell.rs`, `python_and_git.rs`)
**Files:**
- Modify: `crates/pc-exec/src/runner.rs`, `crates/pc-exec/src/shell.rs`, `crates/pc-exec/src/python_and_git.rs`

- [ ] **Step 1:** Tulis unit test memverifikasi:
  - Allowlist env meneruskan variabel inti Windows (minimal `SystemRoot`, `COMSPEC`, `TEMP`, `USERPROFILE`) saat dijalankan di Windows.
  - `runner.rs` menolak `"powershell"`, `"powershell.exe"`, `"pwsh.exe"`, `"bash.exe"`, `"sh.exe"`, `"wsl"`, `"wsl.exe"` pada profil `Standard`.
- [ ] **Step 2:** Ekstrak atau perbarui `SAFE_ENV_ALLOWLIST`, `SHELL_ENV_ALLOWLIST`, dan `PYTHON_ENV_ALLOWLIST` dengan konstanta Windows-essential (`SystemRoot`, `WINDIR`, `SystemDrive`, `COMSPEC`, `PATHEXT`, `TEMP`, `TMP`, `USERPROFILE`, `HOMEDRIVE`, `HOMEPATH`, `APPDATA`, `LOCALAPPDATA`, `PROGRAMDATA`, `USERNAME`, `COMPUTERNAME`, `OS`, `PROCESSOR_ARCHITECTURE`, `NUMBER_OF_PROCESSORS`, `PSModulePath`, `CARGO_HOME`, `RUSTUP_HOME`, `PYTHONUTF8`, `PYTHONIOENCODING`, `GIT_EXEC_PATH`, `GIT_TEMPLATE_DIR`, `SSL_CERT_FILE`) selain env POSIX yang sudah ada.
- [ ] **Step 3:** Perbarui pencocokan `SHELL_INTERPRETERS` (normalisasi huruf kecil & cek dengan/tanpa `.exe`).

### Task 2.4: Portable Pipe Reader + Process-Tree Kill (`runner.rs`, `jobs.rs`)
**Files:**
- Modify: `crates/pc-exec/src/runner.rs`, `crates/pc-exec/src/jobs.rs`

- [ ] **Step 1:** Hapus import top-level `std::os::fd::{AsRawFd, RawFd}` yang hanya berlaku di Unix; bungkus jalur `poll_two_fds` dalam `#[cfg(unix)]`.
- [ ] **Step 2:** Implementasikan jalur `#[cfg(windows)]` yang membaca `stdout` dan `stderr` child secara paralel menggunakan dua `std::thread::spawn` + `mpsc::channel` hingga `deadline` atau `MAX_CAPTURE_BYTES`, lalu tunggu `child.wait()`.
- [ ] **Step 3:** Tambahkan helper `kill_process_tree(child: &mut Child)` (`#[cfg(windows)]` panggil `Command::new("taskkill").args(["/PID", &pid.to_string(), "/T", "/F"])` lalu `let _ = child.kill()`, `#[cfg(unix)]` `let _ = child.kill()` / `SIGTERM`->`SIGKILL` yg sudah ada) untuk timeout di `runner.rs` & cancel/timeout di `jobs.rs`.
- [ ] **Step 4:** Perbarui unit test di `runner.rs` & `jobs.rs` yang men-spawn `"echo"` langsung (ganti command test pada `#[cfg(windows)]` agar tidak gagal `program not found`).

### Task 2.5: PowerShell Default Shell & `resolve_shell_cwd` (`crates/pc-exec/src/shell.rs`, `lib.rs`)
**Files:**
- Modify: `crates/pc-exec/src/shell.rs`, `crates/pc-exec/src/lib.rs`

- [ ] **Step 1:** Tulis unit test `#[cfg(windows)]` di `shell.rs` untuk:
  - Perintah PowerShell (`Write-Output "hello"`, pipeline, exit code `exit 42`, native exe exit code non-zero tidak tertimpa!).
  - Penolakan `cwd = Some("/etc")` sebagai `PcError::Forbidden` (bukan `NotFound`!).
  - Timeout command PowerShell (`Start-Sleep -Seconds 5` dengan `timeout_secs: Some(1)`).
- [ ] **Step 2:** Implementasikan `#[cfg(windows)]` di `shell.rs`:
  - `build_shell_command`: jalankan `powershell.exe` dengan `["-NoProfile", "-NonInteractive", "-Command", ...]` sambil menjaga UTF-8 stdout/stderr dan menjaga `$LASTEXITCODE` / exit code asli! (Misalnya lewat `[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; [Console]::InputEncoding = [System.Text.Encoding]::UTF8;` lalu perintah user dalam sub-ekspresi atau mekanisme yang tetap mengembalikan kode keluar asli — uji baik cmdlet error `Write-Error` / `throw` maupun `exit 42`!).
  - Guard `WarmShellWorker` dengan `#[cfg(unix)]`; `is_warm_shell_eligible` kembalikan `false` di Windows.
  - Perbaiki `resolve_shell_cwd`: cek `rel_path.is_absolute() || rel_path.has_root()`.
  - Tambahkan `pub fn default_shell_name() -> &'static str` (`"powershell"` di Windows, `"bash"` di Unix) dan pakai di `crates/pc-exec/src/lib.rs` pada jalur `background: true`.

### Task 2.6: Python Venv Windows & Persistent `WarmPythonWorker` (`crates/pc-exec/src/python_and_git.rs`)
**Files:**
- Modify: `crates/pc-exec/src/python_and_git.rs`

- [ ] **Step 1:** Guard `std::os::fd` dengan `#[cfg(unix)]`.
- [ ] **Step 2:** Perbarui `resolve_python_bin`:
  - Di Windows, prioritaskan `<workspace>\.venv\Scripts\python.exe`, `<workspace>\venv\Scripts\python.exe`, lalu cari `python.exe` / `python` asli di `PATH` **sambil mengabaikan stub `Microsoft\WindowsApps\python.exe`** (mis. cek jika berada di `WindowsApps` atau ukur/uji cepat, jangan jadikan fallback utama bila ada biner asli atau biarkan gagal bersih).
  - Pastikan env child Windows menyertakan `PYTHONUTF8=1` / `PYTHONIOENCODING=utf-8` jika aman.
- [ ] **Step 3:** Adaptasi `WarmPythonWorker::run` agar tetap **aktif di Windows**: ganti pembacaan nonblocking `poll_two_fds` per-call menjadi reader thread bounded line berbasis `BufReader` + `mpsc::recv_timeout` (dan jika worker mati/timeout, `kill_process_tree` dan respawn worker baru).
- [ ] **Step 4: Verifikasi penuh Lane X & Commit:**
  ```powershell
  cargo test -p pc-mcp-exec
  cargo clippy -p pc-mcp-exec --all-targets -- -D warnings
  ```
  (Jika Python belum terpasang di mesin saat pengujian lokal, pastikan unit test yang butuh `python.exe` nyata di-handle konsisten dengan policy `pc-exec` atau catat hasil terpisah jika Python tidak ada — sesuai aturan test). Commit bersih pada worktree `w2-exec-windows`.

---

## Wave 2 Orchestrator Merge Gate
1. Merge `w2-workspace-security` dan `w2-exec-windows` ke `feat/windows-native-port`.
2. Jalankan:
   ```powershell
   cargo test -p pc-mcp-workspace -p pc-mcp-exec -p pc-mcp-server
   cargo clippy -p pc-mcp-workspace -p pc-mcp-exec -p pc-mcp-server --all-targets -- -D warnings
   ```
3. Perbarui `docs/windows-port/PROGRESS_LEDGER.md`, tutup worktree Wave 2, lalu lanjut ke [03-wave3-tui-tests-installer.md](03-wave3-tui-tests-installer.md).
