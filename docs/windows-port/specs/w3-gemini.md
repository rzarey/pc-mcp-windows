# Worker Brief W3-G: TUI Windows & Dependency `pc-metal` pada `pc-cli`

Kamu adalah worker **Lane G** (`gemini-4-hydrogen`, `medium`) dalam Wave 3 Windows port `pc-mcp`.

## Baca Rencana Terlebih Dahulu
- `docs/windows-port/03-wave3-tui-tests-installer.md` (Lane G: Task 3.1 – 3.2)
- `WINDOWS_PORT_PLAN.md` (Global Constraints & Pitfall Windows)
- Skill aktif: `test-driven-development`, `verification-before-completion`, `ponytail`, `antislop-code`.

## Batas Kepemilikan File (STRICT ALLOWLIST)
- **BOLEH mengedit HANYA di dalam:**
  - `crates/pc-cli/Cargo.toml`
  - `crates/pc-cli/src/tui.rs`
- **DILARANG keras menyentuh:** `crates/pc-cli/src/main.rs`, `crates/pc-cli/src/tunnel.rs`, `crates/pc-cli/src/systemd.rs`, `tests/**`, `scripts/**`, atau crate lain.
- **DILARANG memanggil/spawn subagent baru** — laporkan lewat `worker_done`.

## Ringkasan Deliverable Wajib
1. **`crates/pc-cli/Cargo.toml`**:
   - Tambahkan `pc-metal = { workspace = true }` pada `[dependencies]`.
2. **`crates/pc-cli/src/tui.rs`**:
   - Pertahankan `#![forbid(unsafe_code)]` (semua `unsafe` Console API berada di `pc_metal::console`).
   - Pertahankan 100% implementasi `#[cfg(unix)]` (`stty`, `stdin().read()`).
   - Implementasikan jalur `#[cfg(windows)]`:
     - `TerminalGuard`: inisialisasi `pc_metal::console::ConsoleRawGuard::enter()` (selain mengirim `ALT_SCREEN_ENTER`, `CURSOR_HIDE`, `MOUSE_ENABLE`), dan memulihkan console mode + codepage 65001 pada `Drop`.
     - `query_terminal_size()`: memanggil `pc_metal::console::query_terminal_size()` (fallback `(32, 110)`).
     - `pc-tui-input` reader thread: memanggil `pc_metal::console::read_console_input_timeout(&mut buf, 100)` sehingga kembali `Ok(0)` tiap `<= 100 ms` dan thread keluar bersih segera setelah `reader_stop` diset (`q`, `Ctrl+C`, `pc stop`) tanpa deadlock!
   - Perbaiki `shorten_home_path`: dukung `USERPROFILE` selain `HOME`, strip prefix verbatim `\\?\` bila ada, dan cocokkan case-insensitive dengan separator `\` di Windows. Tambahkan unit test untuk `shorten_home_path` Windows.

## Global Constraints
- `#![forbid(unsafe_code)]` di `crates/pc-cli`; zero `unwrap`/`expect`/`panic` di kode non-test; Clippy `-D warnings`.

## Verifikasi Wajib & Pelaporan
```powershell
cargo test -p pc-mcp tui
cargo clippy -p pc-mcp --all-targets -- -D warnings
```
Commit bersih pada worktree ini lalu laporkan file berubah, hash commit, dan hasil test/clippy lewat `worker_done`.

Placement: this machine (local), the user named it.
