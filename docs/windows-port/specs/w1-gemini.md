# Worker Brief W1-G: `pc-metal` & `pc-core` Windows Native Port

Kamu adalah worker **Lane G** (`gemini-4-hydrogen`, `medium`) dalam orkestrasi Windows port `pc-mcp`.

## Baca Rencana Terlebih Dahulu
- `docs/windows-port/01-wave1-metal-and-static.md` (Lane G: Task 1.1 – 1.5, plus Interfaces & Review Focus)
- `WINDOWS_PORT_PLAN.md` (Global Constraints & Peta Workspace)
- Skill aktif di mesin: ikuti standar `test-driven-development`, `verification-before-completion`, `ponytail`, `antislop-code`, dan `rust-anything` (strict gate tanpa skip).

## Batas Kepemilikan File (STRICT ALLOWLIST)
- **BOLEH mengedit/membuat HANYA di dalam:**
  - `crates/pc-metal/**`
  - `crates/pc-core/**`
- **DILARANG keras menyentuh:** `crates/pc-auth/**`, `crates/pc-workspace/**`, `crates/pc-exec/**`, `crates/pc-computer/**`, `crates/pc-mcp/**`, `crates/pc-cli/**`, `tests/**`, `Cargo.toml` root, atau `Cargo.lock`.
- **DILARANG memanggil/spawn subagent baru** — laporkan hasil langsung ke orkestrator lewat `worker_done` (atau `ask` jika menemukan blocker keras).

## Ringkasan Deliverable Wajib
1. **`crates/pc-metal/Cargo.toml` & `src/lib.rs`**:
   - Pindahkan `libc` ke `[target.'cfg(unix)'.dependencies]`. Gunakan Opsi A: raw `extern "system"` Win32 FFI linking `kernel32`, `ws2_32`, `bcrypt` (0 crate eksternal baru).
   - Ekspor `csprng_fill`, `file_nlink`, modul `console`, dan helper `epoll_rt`.
2. **CSPRNG (`csprng_fill`)**: `BCryptGenRandom(NULL, ..., BCRYPT_USE_SYSTEM_PREFERRED_RNG)` di Windows; `/dev/urandom` di Unix. Tangani buffer kosong & panjang tanpa panic.
3. **`crates/pc-metal/src/epoll_rt.rs`**:
   - Pertahankan 100% `#[cfg(unix)]`.
   - Tambahkan `#[cfg(windows)]`: manual-reset `EventFd` (`CreateEventW`/`SetEvent`/`ResetEvent`/`CloseHandle` + `raw_handle()`), `SetConsoleCtrlHandler`, `wait_tcp_accept_or_shutdown` (`WSACreateEvent` + `WSAEventSelect(FD_ACCEPT)` + `WaitForMultipleObjects`), serta helper `read_child_pipes_bounded`.
4. **`crates/pc-metal/src/simd_fs.rs`**:
   - Pertahankan 100% AVX2 SIMD kernels & `simd_json.rs`.
   - `SafeDir` Windows berbasis canonicalized root + validasi komponen (tolak `..`, drive/UNC prefix, NUL, NTFS ADS `:`, trailing `.`/spasi, DOS reserved device names `CON`/`PRN`/`AUX`/`NUL`/`COM1`–`9`/`LPT1`–`9`) + penolakan symlink & **NTFS Directory Junction** (`FILE_ATTRIBUTE_REPARSE_POINT`).
   - `SafeMetadata::nlink` & `pub fn file_nlink(&std::fs::File) -> io::Result<u64>` memakai `GetFileInformationByHandle` (`nNumberOfLinks`).
   - `MmapSlice` memakai bounded `File::read` (hindari lock file Windows); `read_dir_fast` menandai reparse point sebagai `is_symlink = true`; `InotifyWatcher` memakai `FindFirstChangeNotificationW(..., TRUE, ...)` + `WaitForSingleObject(h, 0)` + `FindNextChangeNotification` + `FindCloseChangeNotification`.
5. **`crates/pc-metal/src/console.rs`** (modul baru):
   - `ConsoleRawGuard` (`ENABLE_VIRTUAL_TERMINAL_PROCESSING`, `ENABLE_VIRTUAL_TERMINAL_INPUT`, `ENABLE_EXTENDED_FLAGS`, `ENABLE_MOUSE_INPUT`, matikan `ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT | ENABLE_PROCESSED_INPUT | ENABLE_QUICK_EDIT_MODE`, set & pulihkan CP 65001 di `Drop`).
   - `query_terminal_size()` & `read_console_input_timeout(buf, timeout_ms)` (`WaitForSingleObject` + `ReadConsoleInputW` -> UTF-8 / VK arrows / `Ctrl+C` / SGR mouse).
6. **`crates/pc-core/src/{util.rs, sync.rs, mini_http.rs, config.rs}`** (tetap `#![forbid(unsafe_code)]`):
   - `util.rs`: `csprng_fill` panggil `pc_metal::csprng_fill`.
   - `sync.rs`: guard `RawFd` `#[cfg(unix)]`; `ShutdownSignal` Windows membungkus `EventFd` + `install_shutdown_signal_handler`.
   - `mini_http.rs`: tambahkan backend `#[cfg(windows)]` pada `serve_http1` via `wait_tcp_accept_or_shutdown`.
   - `config.rs`: `default_data_dir()` Windows (`LOCALAPPDATA` -> `APPDATA` -> `USERPROFILE`), tambahkan `"python"` di `DEFAULT_EXEC_ALLOWLIST`.

## Global Constraints
- `#![forbid(unsafe_code)]` di `pc-core`; Clippy denies (`unwrap_used`, `expect_used`, `panic`, `-D warnings`).
- Semua jalur `#[cfg(unix)]` tidak boleh berubah perilaku.

## Verifikasi Wajib & Pelaporan
Jalankan dan sertakan output persis dari:
```powershell
cargo test -p pc-mcp-metal
cargo test -p pc-mcp-core -p pc-mcp-auth
cargo clippy -p pc-mcp-metal -p pc-mcp-core -p pc-mcp-auth --all-targets -- -D warnings
```
Commit semua perubahan dengan pesan jelas pada worktree ini, lalu kirim laporan lewat `worker_done` berisi daftar file berubah, hash commit, tanda tangan API publik baru di `pc-metal`/`pc-core`, ringkasan hasil test + clippy, dan catatan jika ada temuan.

Placement: this machine (local), the user named it.
