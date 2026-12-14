# Worker Brief W3-X: `pc-cli/src/main.rs`, Integration Tests & Installer Antigravity IDE

Kamu adalah worker **Lane X** (`grok-4.7`, `xhigh`) dalam Wave 3 Windows port `pc-mcp`.

## Baca Rencana Terlebih Dahulu
- `docs/windows-port/03-wave3-tui-tests-installer.md` (Lane X: Task 3.3 – 3.5)
- `WINDOWS_PORT_PLAN.md` (Global Constraints)
- Skill aktif: `test-driven-development`, `verification-before-completion`, `ponytail`, `antislop-code`, `agy-customizations`, `antigravity-guide`.

## Batas Kepemilikan File (STRICT ALLOWLIST)
- **BOLEH mengedit/membuat HANYA di dalam:**
  - `crates/pc-cli/src/main.rs`
  - `tests/**`
  - `scripts/install.ps1`
- **DILARANG keras menyentuh:** `crates/pc-cli/Cargo.toml`, `crates/pc-cli/src/tui.rs`, `crates/pc-cli/src/tunnel.rs`, `crates/pc-cli/src/systemd.rs`, atau crate lain.
- **DILARANG memanggil/spawn subagent baru** — laporkan lewat `worker_done`.

## Ringkasan Deliverable Wajib
1. **`crates/pc-cli/src/main.rs`**:
   - `default_config_path()`: di Windows kembalikan `%APPDATA%\pc\config.toml` (fallback `%USERPROFILE%\.config\pc\config.toml`).
   - `ensure_default_config_file`: perbaiki **bug backslash TOML** (`data_dir = "C:\Users\..."` rusak saat di-parse ulang!) dengan helper `escape_toml_basic_string` (`\` -> `\\`, `"` -> `\"`), sesuaikan header komentar ke Windows, dan tambahkan unit test round-trip `PcConfig::from_toml_str` dengan path Windows berspasi & backslash.
   - Auto-mount `"home"`: fallback `HOME` -> `USERPROFILE`.
   - Tambahkan unit test `parse_workspace_spec` untuk `repo=C:\Users\dev\repo:rw` & `repo=C:\Users\dev\repo`.
   - Perbarui `HELP_TEXT` & `run_doctor` agar ramah Windows (jangan lapor systemd missing sebagai kekurangan di Windows), serta panggil `pc_computer::check_desktop_supported(config.enable_desktop)` saat `--enable-desktop` diaktifkan.
2. **`tests/security_jail.rs` & `tests/src/lib.rs`**:
   - Tambahkan `#[cfg(windows)]` test **NTFS Directory Junction** escape (`cmd /C mklink /J` — berjalan tanpa hak Admin) dan pastikan ditolak `Forbidden`.
   - Tambahkan `#[cfg(windows)]` conditional symlink test (skip rapi HANYA jika OS mengembalikan `ERROR_PRIVILEGE_NOT_HELD` / 1314).
   - Verifikasi `hardlink_escape_with_nlink_gt_1_is_rejected` LULUS nyata di NTFS + uji ADS (`::$DATA`) & trailing dot (`.env.`).
3. **`scripts/install.ps1` (Baru, PowerShell 5.1, Khusus Antigravity IDE Windows)**:
   - Harus kompatibel Windows PowerShell 5.1 (TIDAK ada `&&`, `||`, `??`, ternary) dan **TANPA `cloudflared`**.
   - Parameter: `-Prefix` (`%LOCALAPPDATA%\pc`), `-Native`, `-SkipBuild`, `-Uninstall`, `-ConfigureAntigravity`, `-AntigravityTransport <stdio|http>` (default `stdio`), `-ListenMcp` (`127.0.0.1:43871`), `-DryRun`.
   - Validasi `rustc >= 1.85`, build `cargo build --release -p pc-mcp --bin pc`, install ke `<Prefix>\bin\pc.exe`, perbarui User `PATH` secara idempoten, buat starter `%APPDATA%\pc\config.toml` ter-escape TOML jika belum ada, laporkan deteksi `tailscale.exe`.
   - Jika `-ConfigureAntigravity`: buat backup `.bak.<timestamp>` lalu merge `"pc-mcp"` ke `%USERPROFILE%\.gemini\config\mcp_config.json` (`command`/`args` untuk `stdio` atau `url: "http://$ListenMcp/mcp"` untuk Streamable HTTP), UTF-8 tanpa BOM.
   - Mode `-DryRun` tidak mengubah disk/registry apa pun.

## Global Constraints
- `#![forbid(unsafe_code)]` di `pc-cli`; Clippy strict (`-D warnings`, tanpa `unwrap`/`expect`/`panic` di kode non-test).

## Verifikasi Wajib & Pelaporan
```powershell
cargo test -p pc-mcp
cargo test --test security_jail
cargo clippy --workspace --all-targets -- -D warnings
```
Plus verifikasi PowerShell 5.1 AST parse (`0` error) dan run `powershell -NoProfile -ExecutionPolicy Bypass -File scripts\install.ps1 -SkipBuild -DryRun -ConfigureAntigravity`.
Commit bersih pada worktree ini lalu laporkan file berubah, hash commit, dan output verifikasi lewat `worker_done`.

Placement: this machine (local), the user named it.
