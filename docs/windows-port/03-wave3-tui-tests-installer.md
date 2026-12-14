# Wave 3 — TUI Console Windows (Lane G) || CLI Main, Integration Tests & Antigravity Installer (Lane X)

> **Prasyarat:** Wave 2 sudah di-merge ke `feat/windows-native-port` dan lulus gate.  
> **Spec Induk:** [WINDOWS_PORT_PLAN.md](../../WINDOWS_PORT_PLAN.md)  
> **Skills Wajib Worker:** `test-driven-development`, `verification-before-completion`, `ponytail`, `antislop-code`, `agy-customizations`, `antigravity-guide`.  
> **Model & Parallel Execution:**
> - **Lane G:** `--agent antigravity --model gemini-4-hydrogen --effort medium` | Worktree: `w3-cli-tui`
> - **Lane X:** `--agent grok --model grok-4.7 --effort xhigh` | Worktree: `w3-main-tests-installer`

**Goal:** Menghubungkan TUI `pc.exe` ke Win32 Console API bebas-deadlock (Lane G) secara paralel dengan perbaikan TOML escaping & path Windows di `main.rs`, perluasan `tests/security_jail.rs` (NTFS Junction + hardlink), dan pembuatan installer Windows khusus Antigravity IDE (`scripts/install.ps1`) oleh Lane X.

**Architecture:** Kepemilikan file di dalam `crates/pc-cli` terpisah ketat per file (`Cargo.toml` + `tui.rs` vs `main.rs`) sehingga Lane G dan Lane X berjalan paralel tanpa konflik merge.

**Tech Stack:** Rust `>= 1.85`, `pc_metal::console`, `x86_64-pc-windows-msvc`, PowerShell 5.1, Antigravity IDE `mcp_config.json`.

## Global Constraints
- `#![forbid(unsafe_code)]` WAJIB dipertahankan di `crates/pc-cli`!
- Clippy strict: `-D warnings`, tanpa `unwrap` / `expect` / `panic`.
- Jalur `#[cfg(unix)]` tetap identik dan berfungsi di Linux.
- `scripts/install.ps1` wajib kompatibel **Windows PowerShell 5.1** (tidak ada `&&`, `||`, `??`, ternary) dan **tidak** mengunduh/menggunakan `cloudflared`.
- **Boundary Kepemilikan File:**
  - **Lane G HANYA mengedit:** `crates/pc-cli/Cargo.toml`, `crates/pc-cli/src/tui.rs`
  - **Lane X HANYA mengedit:** `crates/pc-cli/src/main.rs`, `tests/**`, `scripts/install.ps1`

## Review Focus
- `tui.rs`: `input_thread` di Windows WAJIB berhenti dalam `<= 100 ms` saat `reader_stop` diset (`q`, `Ctrl+C`, `pc stop`) tanpa menunggu tombol lain ditekan; `TerminalGuard` wajib memulihkan mode & codepage console pada `Drop` bahkan saat early-return error.
- `main.rs`: `ensure_default_config_file` harus menghasilkan TOML valid yang lolos `PcConfig::from_toml_str` dengan path Windows ber-backslash (`C:\Users\...\AppData\Local\pc`).
- `tests/security_jail.rs`: Test **NTFS Directory Junction** menggunakan `cmd /C mklink /J` (berjalan **tanpa Admin**), sedangkan symlink Windows bersifat conditional skip hanya bila OS mengembalikan `ERROR_PRIVILEGE_NOT_HELD` (1314). Test hardlink `nlink > 1` TIDAK boleh di-skip dan harus PASS nyata.
- `scripts/install.ps1 -ConfigureAntigravity`: Wajib membuat backup `.bak` sebelum menulis `~/.gemini/config/mcp_config.json` dan mendukung `-DryRun` tanpa menyentuh sistem.

---

## Lane G — Worktree `w3-cli-tui` (`gemini-4-hydrogen` `medium`)

### Interfaces
- **Consumes (dari Wave 1 `pc-metal/src/console.rs`):**
  - `pc_metal::console::{ConsoleRawGuard, query_terminal_size, read_console_input_timeout}`

### Task 3.1: Tambahkan `pc-metal` ke `crates/pc-cli/Cargo.toml`
**Files:**
- Modify: `crates/pc-cli/Cargo.toml`

- [ ] **Step 1:** Tambahkan `pc-metal = { workspace = true }` di bagian `[dependencies]` `crates/pc-cli/Cargo.toml` (pastikan `#![forbid(unsafe_code)]` di `main.rs` tetap aman karena semua `unsafe` ada di `pc-metal`).

### Task 3.2: Wire `tui.rs` ke Win32 Console API & Perbaiki `shorten_home_path`
**Files:**
- Modify: `crates/pc-cli/src/tui.rs`

- [ ] **Step 1: Tulis unit test** di `tui.rs` untuk `shorten_home_path` menangani Windows `USERPROFILE` (`C:\Users\Alice\work` -> `~\work`), strip prefix `\\?\` (`\\?\C:\Users\Alice\work` -> `~\work`), dan pencocokan case-insensitive di Windows.
- [ ] **Step 2: Implementasikan `#[cfg(windows)]` pada `TerminalGuard`, `query_terminal_size`, dan `pc-tui-input`**:
  - `TerminalGuard` menyimpan `pc_metal::console::ConsoleRawGuard` pada Windows dan `saved_stty` pada Unix; masuk alt-screen, hide cursor, enable mouse.
  - `query_terminal_size()` memanggil `pc_metal::console::query_terminal_size()` di Windows (fallback `(32, 110)` jika `None`).
  - Loop `pc-tui-input` di Windows memanggil `pc_metal::console::read_console_input_timeout(&mut buf, 100)` — mengembalikan `0` saat timeout 100 ms sehingga memeriksa `!reader_stop.load(Ordering::Relaxed)` dan keluar instan tanpa deadlock!
- [ ] **Step 3: Verifikasi Lane G & Commit:**
  ```powershell
  cargo test -p pc-mcp tui
  cargo clippy -p pc-mcp --all-targets -- -D warnings
  ```
  Commit bersih pada worktree `w3-cli-tui`.

---

## Lane X — Worktree `w3-main-tests-installer` (`grok-4.7` `xhigh`)

### Task 3.3: Fix TOML Backslash Bug & Adaptasi Path/Doctor Windows (`crates/pc-cli/src/main.rs`)
**Files:**
- Modify: `crates/pc-cli/src/main.rs`

- [ ] **Step 1: Tulis unit test gagal** di `main.rs`:
  - `ensure_default_config_file_escapes_windows_backslashes`: serialize starter config dengan `data_dir = C:\Users\test user\AppData\Local\pc` lalu parse balik via `PcConfig::from_toml_str` dan pastikan `cfg.data_dir == PathBuf::from(r"C:\Users\test user\AppData\Local\pc")`.
  - `parse_workspace_spec_handles_windows_drive_letters`: `parse_workspace_spec("repo=C:\\Users\\dev\\repo:rw")` dan `"repo=C:\\Users\\dev\\repo"`.
- [ ] **Step 2: Implementasikan perubahan `main.rs`**:
  - `default_config_path()`: pada `#[cfg(windows)]` prioritaskan `APPDATA\pc\config.toml`, fallback `USERPROFILE\.config\pc\config.toml`.
  - `ensure_default_config_file`: buat helper `escape_toml_basic_string(s: &str)` (`\` -> `\\`, `"` -> `\"`) dan pakai untuk `config.data_dir.display()`; komentar header gunakan `"Local Windows MCP Configuration"` di `#[cfg(windows)]`.
  - Auto-mount `"home"`: cek `HOME` lalu fallback `USERPROFILE` (jangan mount duplikat jika sama dengan `cwd`).
  - Perbarui `HELP_TEXT` & `run_doctor` (pada Windows tampilkan `[INFO] systemd service is Linux-only (use Windows Task Scheduler or Startup folder for pc.exe up --no-tui)` dan arahkan config path ke `%APPDATA%\pc\config.toml`).
- [ ] **Step 3:** Jalankan unit test `pc-mcp` (`cargo test -p pc-mcp`).

### Task 3.4: Integration Tests Windows (`tests/security_jail.rs`, `tests/src/lib.rs`)
**Files:**
- Modify: `tests/security_jail.rs`, `tests/src/lib.rs`, dan test integration lain hanya jika perlu kompilasi Windows.

- [ ] **Step 1:** Pada `tests/security_jail.rs`:
  - Pertahankan test symlink `#[cfg(unix)]`.
  - Tambahkan `#[cfg(windows)]` `junction_escape_outside_workspace_is_rejected`: buat directory junction mengarah ke luar workspace lewat `cmd /C mklink /J <link> <outside_dir>` dan pastikan `fs_read` / `fs_list` / `WorkspaceJail::open_read` menolaknya (`Forbidden`).
  - Tambahkan `#[cfg(windows)]` `symlink_escape_outside_workspace_is_rejected_if_permitted`: coba `std::os::windows::fs::symlink_file`, jika `Err` ber-kode OS `1314` (`ERROR_PRIVILEGE_NOT_HELD`) log & return; jika `Ok`, verifikasi ditolak `Forbidden`.
  - Pastikan `hardlink_escape_with_nlink_gt_1_is_rejected` (lintas OS) LULUS 100% di NTFS!
  - Tambahkan test ADS (`secret.txt::$DATA`) & trailing dot (`.env.`) ditolak `WorkspaceJail`.
- [ ] **Step 2:** Pada `tests/src/lib.rs`, pastikan default allowlist / env helper test kompatibel dengan Windows (termasuk `"python"` bila memanggil Python).
- [ ] **Step 3:** Jalankan `cargo test --test security_jail` dan `cargo test --workspace`.

### Task 3.5: Buat Installer Windows Khusus Antigravity IDE (`scripts/install.ps1`)
**Files:**
- Create: `scripts/install.ps1`

- [ ] **Step 1:** Buat `scripts/install.ps1` yang kompatibel PowerShell 5.1 dengan parameter:
  - `[string]$Prefix = (Join-Path $env:LOCALAPPDATA 'pc')`
  - `[switch]$Native` (`RUSTFLAGS="-C target-cpu=native"`)
  - `[switch]$SkipBuild`
  - `[switch]$Uninstall`
  - `[switch]$ConfigureAntigravity` (tulis/merge entry `pc-mcp` di `$env:USERPROFILE\.gemini\config\mcp_config.json`)
  - `[ValidateSet('stdio','http')][string]$AntigravityTransport = 'stdio'`
  - `[string]$ListenMcp = '127.0.0.1:43871'`
  - `[switch]$DryRun`
- [ ] **Step 2:** Logika skrip:
  - **Tanpa `cloudflared`**! Cek status `tailscale.exe` (PATH & `C:\Program Files\Tailscale\tailscale.exe`).
  - Validasi `rustc >= 1.85.0`; jika tidak `-SkipBuild`, jalankan `cargo build --release -p pc-mcp --bin pc`.
  - Salin `target\release\pc.exe` ke `<Prefix>\bin\pc.exe`.
  - Tambahkan `<Prefix>\bin` ke User `PATH` secara idempoten (pakai `[Environment]::GetEnvironmentVariable('Path','User')` / `SetEnvironmentVariable`).
  - Buat starter `%APPDATA%\pc\config.toml` **hanya jika belum ada**, dengan `data_dir` di-escape valid (`\` -> `\\`) ke `$env:LOCALAPPDATA\pc`.
  - Jika `-ConfigureAntigravity`: muat `%USERPROFILE%\.gemini\config\mcp_config.json` jika ada (buat backup `.bak.<timestamp>` terlebih dahulu), sisipkan/perbarui `mcpServers["pc-mcp"]` sesuai format Antigravity (`{ "command": "<Prefix>\\bin\\pc.exe", "args": ["stdio"] }` atau `{ "url": "http://$ListenMcp/mcp" }`), tulis UTF-8 tanpa BOM.
  - Jika `-Uninstall`: hapus `<Prefix>\bin\pc.exe` (pelihara config & data pengguna, tampilkan ringkasan).
  - Mode `-DryRun` mencetak semua aksi tanpa memodifikasi disk/registry.
- [ ] **Step 3:** Validasi sintaks PowerShell 5.1 (`[System.Management.Automation.Language.Parser]::ParseFile`) + uji `-SkipBuild -DryRun -ConfigureAntigravity`. Commit bersih pada worktree `w3-main-tests-installer`.

---

## Wave 3 Orchestrator Merge Gate (Full Workspace Build + Test)
1. Merge `w3-cli-tui` dan `w3-main-tests-installer` ke `feat/windows-native-port`.
2. Jalankan gate lengkap:
   ```powershell
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   cargo build --release -p pc-mcp --bin pc
   ```
3. Cek ukuran file `target\release\pc.exe` dan konfirmasi tidak ada dependency runtime berat.
4. Perbarui `docs/windows-port/PROGRESS_LEDGER.md`, tutup worktree Wave 3, lalu lanjut ke [04-wave4-review-smoke-finish.md](04-wave4-review-smoke-finish.md).
