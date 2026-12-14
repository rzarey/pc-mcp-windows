# Worker Brief W1-X: `pc-mcp` Schemas, `pc-computer`, `tunnel.rs`, & `systemd.rs`

Kamu adalah worker **Lane X** (`grok-4.7`, `xhigh`) dalam orkestrasi Windows port `pc-mcp`.

## Baca Rencana Terlebih Dahulu
- `docs/windows-port/01-wave1-metal-and-static.md` (Lane X: Task 1.6 – 1.9 & Global Constraints)
- `WINDOWS_PORT_PLAN.md` (Global Constraints & Peta Workspace)
- Skill aktif di mesin: ikuti `test-driven-development`, `verification-before-completion`, `ponytail`, `antislop-code`.

## Batas Kepemilikan File (STRICT ALLOWLIST)
- **BOLEH mengedit HANYA di dalam:**
  - `crates/pc-mcp/**`
  - `crates/pc-computer/**`
  - `crates/pc-cli/src/tunnel.rs`
  - `crates/pc-cli/src/systemd.rs`
- **DILARANG keras menyentuh:** `crates/pc-metal/**`, `crates/pc-core/**`, `crates/pc-workspace/**`, `crates/pc-exec/**`, `crates/pc-cli/Cargo.toml`, `crates/pc-cli/src/main.rs`, `crates/pc-cli/src/tui.rs`, `tests/**`.
- **DILARANG memanggil/spawn subagent baru** — laporkan hasil lewat `worker_done`.

## Ringkasan Deliverable Wajib
1. **`crates/pc-mcp/src/{protocol.rs, schemas/exec.rs, schemas/fs_read.rs, schemas/fs_write.rs}`**:
   - Gunakan `#[cfg(windows)]` / `#[cfg(not(windows))]` (memakai helper/konstanta agar bersih) sehingga di Windows teks mendeskripsikan `"local Windows PC"` dan `shell_run` mendeskripsikan `"PowerShell shell command"`.
   - String `#[cfg(not(windows))]` (`"local Linux PC"`, `"bash shell command"`) HARUS tetap identik byte-for-byte!
   - Tambahkan unit test di `pc-mcp` untuk memastikan deskripsi Windows muncul pada `#[cfg(windows)]`.
2. **`crates/pc-computer`**:
   - Pastikan seluruh modul terkompilasi bersih di Windows tanpa pelanggaran Clippy atau `unsafe`.
   - Jika `--enable-desktop` / backend live dipanggil di Windows, kembalikan error ramah yang jelas bahwa Computer Use Windows belum aktif pada v1 (disiapkan untuk v2 Win32 UIA/BitBlt/SendInput). Pertahankan **seluruh mock unit test (`with_backends`) tetap lulus 100% di Windows**.
3. **`crates/pc-cli/src/tunnel.rs`**:
   - **PENTING:** `cloudflared` sudah dihapus di v1.2.0 (`cloudflared_is_explicitly_rejected`). **JANGAN** tambahkan dukungan/download `cloudflared`! Fokus hanya ke Tailscale Funnel.
   - `find_in_path`: pada `#[cfg(windows)]`, cek ekstensi `.exe`, `C:\Program Files\Tailscale\tailscale.exe`, dan `%LOCALAPPDATA%\pc\bin`.
   - `verify_public_origin`: argumen `-o` untuk `curl` memakai `"NUL"` di `#[cfg(windows)]`, `"/dev/null"` di `#[cfg(not(windows))]`.
   - `guide_instructions`: sesuaikan panduan Windows (`tailscale.exe`, path `%APPDATA%\pc\config.toml`, tanpa `sudo`). Tambahkan unit test Windows.
4. **`crates/pc-cli/src/systemd.rs`**:
   - Pertahankan unit test yang ada, dan pada `#[cfg(windows)]` pastikan `install_user_service` / `default_unit_path` mengembalikan pesan ramah bahwa `systemd` hanya tersedia di Linux serta menyarankan Task Scheduler / Startup folder (`pc.exe up --no-tui`).

## Global Constraints
- Seluruh crate di allowlist ini memakai `#![forbid(unsafe_code)]` dan Clippy strict (`unwrap_used = "deny"`, `expect_used = "deny"`, `panic = "deny"`, `-D warnings`).
- Jangan menambah crate eksternal.

## Verifikasi Wajib & Pelaporan
Karena `crates/pc-core` dan `crates/pc-metal` sedang dikerjakan Lane G secara paralel di Wave 1, verifikasi langsung yang WAJIB dijalankan dan dilaporkan:
```powershell
cargo test -p pc-mcp-computer
cargo clippy -p pc-mcp-computer --all-targets -- -D warnings
```
Untuk `crates/pc-mcp` serta `tunnel.rs` & `systemd.rs` (yang mengimpor `pc-core`), jelaskan apakah `cargo check -p pc-mcp-server` bisa berjalan atau tertahan oleh `pc-core` sebelum merge Wave 1, plus periksa ulang sintaks, Clippy rule, dan test dengan teliti secara manual (`#[cfg(windows)]` / `#[cfg(unix)]`).
Commit semua perubahan dengan rapi pada worktree ini lalu laporkan lewat `worker_done`.

Placement: this machine (local), the user named it.
