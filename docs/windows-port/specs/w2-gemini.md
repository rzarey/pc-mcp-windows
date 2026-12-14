# Worker Brief W2-G: `pc-workspace` Security & NTFS Confinement

Kamu adalah worker **Lane G** (`gemini-4-hydrogen`, `medium`) dalam Wave 2 Windows port `pc-mcp`.

## Baca Rencana Terlebih Dahulu
- `docs/windows-port/02-wave2-workspace-and-exec.md` (Lane G: Task 2.1 – 2.2)
- `WINDOWS_PORT_PLAN.md` (Global Constraints & Pitfall Windows)
- Skill aktif: `test-driven-development`, `verification-before-completion`, `ponytail`, `antislop-code`, `rust-anything`.

## Batas Kepemilikan File (STRICT ALLOWLIST)
- **BOLEH mengedit HANYA di dalam:** `crates/pc-workspace/**`
- **DILARANG keras menyentuh:** `crates/pc-exec/**`, `crates/pc-metal/**`, `crates/pc-core/**`, `crates/pc-cli/**`, `tests/**`, atau crate lain.
- **DILARANG memanggil/spawn subagent baru** — laporkan lewat `worker_done`.

## Ringkasan Deliverable Wajib
1. **`crates/pc-workspace/src/secrets.rs`**:
   - Tambahkan `%APPDATA%\pc`, `%LOCALAPPDATA%\pc`, dan `%USERPROFILE%\.config\pc` ke `blocked_roots` di `SecretGuard::new`.
   - Tambahkan pola segmen sensitif browser Windows (`("google", "chrome")`, `("microsoft", "edge")`).
   - Normalisasi prefix verbatim `\\?\` serta huruf kecil ASCII pada Windows saat membandingkan `abs.starts_with(root)` agar perubahan huruf kapital atau canonicalize tidak membypass blokir.
   - Perbaiki `is_denied`: periksa `path.is_absolute() || path.has_root()` (menutup path root-only seperti `/etc/passwd` di Windows).
   - Perbarui `blocks_sensitive_paths_and_allows_env_templates` (hilangkan hardcode `/tmp/pc_test_data_dir`) + tambah unit test Windows untuk case-insensitivity & `\\?\`.
2. **`crates/pc-workspace/src/jail.rs`**:
   - Di Windows, `std::fs::Metadata` tidak membawa `nlink`; hubungkan `reject_hardlink` dan tambahkan pengecekan `pc_metal::file_nlink(&file)` pada semua jalur buka/tulis file di `WorkspaceJail` sehingga hardlink `nlink > 1` selalu ditolak `Forbidden`.
   - Terapkan validasi path khas Windows pada `validate_rel_path` (tolak NTFS ADS `:`, akhiran `.`/spasi seperti `.env.`, serta nama device DOS tercadang `CON`/`PRN`/`AUX`/`NUL`/`COM1`–`9`/`LPT1`–`9`) konsisten dengan `SafeDir`.
   - Pertahankan test symlink `#[cfg(unix)]`, dan tambahkan unit test Windows untuk **NTFS Directory Junction** (`cmd /C mklink /J`), hardlink (`nlink > 1`), ADS, dan trailing dot.

## Global Constraints
- `#![forbid(unsafe_code)]` tetap utuh; zero `unwrap`/`expect`/`panic` di kode non-test; `-D warnings`.
- Zero regresi pada `#[cfg(unix)]`.

## Verifikasi Wajib & Pelaporan
```powershell
cargo test -p pc-mcp-workspace
cargo clippy -p pc-mcp-workspace --all-targets -- -D warnings
```
Commit bersih pada worktree ini lalu laporkan file berubah, hash commit, ringkasan test & clippy lewat `worker_done`.

Placement: this machine (local), the user named it.
