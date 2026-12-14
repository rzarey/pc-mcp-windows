# Wave 1 — Pondasi OS `pc-metal`/`pc-core` (Lane G) || Schemas/`pc-computer`/Tunnel/Systemd (Lane X)

> **Spec Induk:** [WINDOWS_PORT_PLAN.md](../../WINDOWS_PORT_PLAN.md)  
> **Skills Wajib Worker:** `test-driven-development`, `verification-before-completion`, `ponytail`, `antislop-code`, `rust-anything` (disiplin claim & zero-skip gate).  
> **Model & Parallel Execution:**
> - **Lane G:** `--agent antigravity --model gemini-4-hydrogen --effort medium` | Worktree: `w1-metal-core`
> - **Lane X:** `--agent grok --model grok-4.7 --effort xhigh` | Worktree: `w1-schemas-computer-cli`

**Goal:** Membangun seluruh primitif OS/filesystem/console/HTTP/CSPRNG Windows di `pc-metal` dan `pc-core` secara paralel dengan penyesuaian deskripsi MCP (`pc-mcp`), `pc-computer`, `tunnel.rs`, dan `systemd.rs`.

**Architecture:** Lane G merangkum 100% `unsafe` Win32 FFI (`kernel32`, `ws2_32`, `bcrypt`) ke dalam `pc-metal` dan menghubungkannya ke `pc-core` (mempertahankan `#![forbid(unsafe_code)]`). Secara bersamaan, Lane X menyelaraskan 4 modul independen yang tidak bergantung pada API baru `pc-metal`.

**Tech Stack:** Rust `>= 1.85` Edition 2024, `x86_64-pc-windows-msvc`, raw `extern "system"` FFI (`kernel32`, `ws2_32`, `bcrypt`), `std::arch::x86_64` AVX2.

## Global Constraints
- `unsafe_code = "deny"` di workspace; `#![forbid(unsafe_code)]` WAJIB dipertahankan di `pc-core`, `pc-mcp`, `pc-computer`, `pc-cli`.
- Clippy denies: `unwrap_used`, `expect_used`, `panic`, `all = "warn"`, `pedantic = "warn"`.
- Tanpa crate eksternal baru (`Cargo.lock` tidak menambah dependency runtime berat atau `windows-sys`).
- Jalur `#[cfg(unix)]` tetap identik dan utuh.
- **Boundary Kepemilikan File:**
  - **Lane G HANYA mengedit:** `crates/pc-metal/**`, `crates/pc-core/**`
  - **Lane X HANYA mengedit:** `crates/pc-mcp/**`, `crates/pc-computer/**`, `crates/pc-cli/src/tunnel.rs`, `crates/pc-cli/src/systemd.rs`

## Review Focus
- `/dev/urandom` -> `BCryptGenRandom`: tidak boleh panik pada buffer kosong (`len == 0`) atau besar (`> u32::MAX`), dan tidak boleh diam-diam turun ke PRNG deterministik pada Windows normal.
- **NTFS Directory Junction** (`IO_REPARSE_TAG_MOUNT_POINT`) sering dilupakan dan bisa dibuat tanpa hak Admin; `SafeDir` dan `read_dir_fast` wajib menolaknya seperti symlink.
- **Win32 Path Normalization Traps:** NTFS Alternate Data Streams (`:` pada komponen), trailing dot/spasi (`.env.`), dan DOS reserved names (`CON`, `PRN`, `AUX`, `NUL`, `COM1`–`9`, `LPT1`–`9`) harus ditolak sebelum menyentuh disk.
- **Mmap File Locking:** `CreateFileMappingW` mengunci file Windows sehingga `rename`/`delete` gagal; `MmapSlice` Windows wajib menggunakan bounded `File::read`.
- **Console Deadlock & QuickEdit:** `read_console_input_timeout` harus kembali `Ok(0)` dalam `<= timeout_ms`, CP 65001 dipulihkan saat `Drop`, dan `ENABLE_QUICK_EDIT_MODE` dimatikan agar mouse click terbaca.

---

## Lane G — Worktree `w1-metal-core` (`gemini-4-hydrogen` `medium`)

### Interfaces (`Produces` — Dikonsumsi oleh Wave 2 & Wave 3)
Kontrak API publik yang WAJIB diekspor bersih setelah Wave 1 selesai:
- `pc_metal::csprng_fill(buf: &mut [u8]) -> std::io::Result<()>`
- `pc_metal::file_nlink(file: &std::fs::File) -> std::io::Result<u64>`
- `pc_metal::epoll_rt::{EventFd, install_shutdown_signal_handler, wait_tcp_accept_or_shutdown, read_child_pipes_bounded}`
  - Pada Windows, `ShutdownSignal` mengekspor `pub(crate) fn event_fd(&self) -> Option<&EventFd>` atau `pc_core::sync::ShutdownSignal` bekerja dengan `mini_http::serve_http1` tanpa `RawFd` di Windows.
- `pc_metal::console` (Windows & Unix stub/cfg):
  - `pub struct ConsoleRawGuard` (`pub fn enter() -> std::io::Result<Self>`, pulihkan mode + CP pada `Drop`)
  - `pub fn query_terminal_size() -> Option<(usize, usize)>`
  - `pub fn read_console_input_timeout(buf: &mut [u8], timeout_ms: u32) -> std::io::Result<usize>`

### Task 1.1: `pc-metal/Cargo.toml` + `csprng_fill` (`BCryptGenRandom`)
**Files:**
- Modify: `crates/pc-metal/Cargo.toml`, `crates/pc-metal/src/lib.rs`

- [ ] **Step 1: Tulis unit test gagal `csprng_fill_fills_nonzero_entropy_and_handles_empty`** di `crates/pc-metal/src/lib.rs`: uji buffer kosong `Ok(())` dan 2 kali pengisian `[u8; 32]` menghasilkan byte tidak identik & tidak semuanya nol.
- [ ] **Step 2: Jalankan test untuk memverifikasi gagal kompilasi (`csprng_fill` belum ada)**
  ```powershell
  cargo test -p pc-mcp-metal csprng_fill
  ```
- [ ] **Step 3: Pindahkan `libc` di `crates/pc-metal/Cargo.toml` ke `[target.'cfg(unix)'.dependencies]` dan implementasikan `pub fn csprng_fill(buf: &mut [u8]) -> io::Result<()>`** (Windows: `BCryptGenRandom` via `#[link(name = "bcrypt")]` dengan `BCRYPT_USE_SYSTEM_PREFERRED_RNG = 0x0000_0002`, loop chunk `<= u32::MAX`; Unix: `/dev/urandom` dengan retry `EINTR`).
- [ ] **Step 4: Jalankan test untuk memverifikasi PASS.**

### Task 1.2: `pc-metal/src/epoll_rt.rs` Backend Windows (`EventFd`, Ctrl+C, WSA, Pipe Reader)
**Files:**
- Modify: `crates/pc-metal/src/epoll_rt.rs`

- [ ] **Step 1: Tulis/pastikan unit test untuk `EventFd::signal()`/`reset()`, `wait_tcp_accept_or_shutdown` (menerima koneksi TCP lokal & bangun cepat saat `EventFd::signal()`), serta `read_child_pipes_bounded`** (menangkap stdout+stderr secara bersamaan & menghormati deadline).
- [ ] **Step 2: Implementasikan modul `#[cfg(windows)]` di `epoll_rt.rs`**:
  - `EventFd`: manual-reset Win32 Event (`CreateEventW`, `SetEvent`, `ResetEvent`, `CloseHandle`) + `AtomicU64` + `raw_handle() -> isize`.
  - `install_shutdown_signal_handler`: simpan handle global atomic + daftarkan callback `SetConsoleCtrlHandler` (`CTRL_C_EVENT`, `CTRL_BREAK_EVENT`, `CTRL_CLOSE_EVENT`).
  - `wait_tcp_accept_or_shutdown(listener: &TcpListener, shutdown: &EventFd, timeout_ms: u32) -> io::Result<bool>` menggunakan `WSACreateEvent`, `WSAEventSelect(..., FD_ACCEPT)`, `WaitForMultipleObjects`, `WSACloseEvent` (`#[link(name = "ws2_32")]`).
  - `read_child_pipes_bounded` lintas platform (Unix tetap `poll_two_fds`, Windows via 2 reader thread + `mpsc` bounded timeout).
- [ ] **Step 3: Jalankan `cargo test -p pc-mcp-metal epoll_rt`.**

### Task 1.3: `pc-metal/src/simd_fs.rs` Backend Windows (`SafeDir`, Junction/ADS/DOS, `nlink`, `InotifyWatcher`)
**Files:**
- Modify: `crates/pc-metal/src/simd_fs.rs`

- [ ] **Step 1: Tulis unit test Windows & portabel** untuk:
  - Penolakan `..`, ADS (`foo::$DATA`), trailing dot/space (`.env.`), DOS device (`CON`, `NUL.txt`, `COM1`).
  - Penolakan **NTFS Directory Junction** (`cmd /C mklink /J`) saat traversal `SafeDir` dan penandaan `is_symlink == true` di `read_dir_fast`.
  - `SafeMetadata::nlink` & `file_nlink` membaca `nNumberOfLinks > 1` setelah `std::fs::hard_link`.
  - `InotifyWatcher` di Windows mengembalikan `false` saat belum ada perubahan, dan `true` setelah file dibuat/diubah di dalam root.
- [ ] **Step 2: Implementasikan `#[cfg(windows)]` di `simd_fs.rs`** (tetap pertahankan 100% AVX2 SIMD kernels & `simd_json.rs`):
  - `SafeDir` berbasis canonicalized root + validasi komponen Windows + pengecekan komponen demi komponen `FILE_ATTRIBUTE_REPARSE_POINT` (menolak symlink & junction) + `GetFileInformationByHandle` untuk `nNumberOfLinks` + `pub fn file_nlink(&std::fs::File) -> io::Result<u64>`.
  - `write_atomic` (temp file same-dir + `sync_all()` + `std::fs::rename`).
  - `MmapSlice` bounded read (`max_bytes`) tanpa `CreateFileMappingW`.
  - `InotifyWatcher` memakai `FindFirstChangeNotificationW(root, TRUE, ...)` (watching subtree dengan 1 handle), `WaitForSingleObject(h, 0)`, `FindNextChangeNotification`, `FindCloseChangeNotification`.
  - Guard `open_with_flags` (`#[cfg(unix)]`) dan unit test khusus Unix di `simd_fs.rs`.
- [ ] **Step 3: Jalankan `cargo test -p pc-mcp-metal simd_fs`.**

### Task 1.4: Modul Baru `pc-metal/src/console.rs` (Win32 Console API untuk TUI)
**Files:**
- Create: `crates/pc-metal/src/console.rs`
- Modify: `crates/pc-metal/src/lib.rs` (ekspor `pub mod console;`)

- [ ] **Step 1: Tulis unit test** untuk helper translasi `INPUT_RECORD` (`KEY_EVENT` ASCII/UTF-8, panah VK, `Ctrl+C`, dan `MOUSE_EVENT` scroll/click -> SGR `\x1b[<...M`) serta timeout `query_terminal_size()` tidak panik di lingkungan non-TTY test.
- [ ] **Step 2: Implementasikan `console.rs`**:
  - `ConsoleRawGuard` (`#[cfg(windows)]`): simpan & ubah stdin/stdout console mode (`ENABLE_VIRTUAL_TERMINAL_PROCESSING`, `ENABLE_VIRTUAL_TERMINAL_INPUT`, `ENABLE_EXTENDED_FLAGS`, `ENABLE_MOUSE_INPUT`; matikan `ENABLE_LINE_INPUT`, `ENABLE_ECHO_INPUT`, `ENABLE_PROCESSED_INPUT`, `ENABLE_QUICK_EDIT_MODE`), set CP 65001 input/output, pulihkan di `Drop`.
  - `query_terminal_size() -> Option<(usize, usize)>` via `GetConsoleScreenBufferInfo`.
  - `read_console_input_timeout(buf: &mut [u8], timeout_ms: u32) -> io::Result<usize>` via `WaitForSingleObject` + `ReadConsoleInputW` (dengan fallback `0` jika handle bukan console real saat piped test).
- [ ] **Step 3: Jalankan `cargo test -p pc-mcp-metal console`.**

### Task 1.5: Adaptasi `pc-core` (`util.rs`, `sync.rs`, `mini_http.rs`, `config.rs`)
**Files:**
- Modify: `crates/pc-core/src/util.rs`, `crates/pc-core/src/sync.rs`, `crates/pc-core/src/mini_http.rs`, `crates/pc-core/src/config.rs`

- [ ] **Step 1:** Ganti `util.rs::csprng_fill` agar memanggil `pc_metal::csprng_fill(buf)`.
- [ ] **Step 2:** Di `sync.rs`, guard `AsRawFd`/`RawFd` dengan `#[cfg(unix)]`; di `#[cfg(windows)]`, `ShutdownSignal` menggunakan `pc_metal::epoll_rt::EventFd` + `install_shutdown_signal_handler` dan sediakan akses `event_fd()` untuk `mini_http.rs`.
- [ ] **Step 3:** Di `mini_http.rs`, pertahankan `epoll` di `#[cfg(unix)]`, dan tambahkan jalur `#[cfg(windows)]` di `serve_http1` menggunakan `pc_metal::epoll_rt::wait_tcp_accept_or_shutdown`.
- [ ] **Step 4:** Di `config.rs`, tambahkan fallback Windows di `default_data_dir()` (`LOCALAPPDATA` -> `APPDATA` -> `USERPROFILE` sebelum `./pc-data`) dan sertakan `"python"` di `DEFAULT_EXEC_ALLOWLIST` (minimal `#[cfg(windows)]` atau lintas platform).
- [ ] **Step 5: Verifikasi Lane G penuh & Commit:**
  ```powershell
  cargo test -p pc-mcp-metal -p pc-mcp-core -p pc-mcp-auth
  cargo clippy -p pc-mcp-metal -p pc-mcp-core -p pc-mcp-auth --all-targets -- -D warnings
  ```
  Commit bersih pada worktree `w1-metal-core`.

---

## Lane X — Worktree `w1-schemas-computer-cli` (`grok-4.7` `xhigh`)

### Task 1.6: MCP Descriptions & Protocol OS-Aware (`pc-mcp`)
**Files:**
- Modify: `crates/pc-mcp/src/protocol.rs`, `crates/pc-mcp/src/schemas/exec.rs`, `crates/pc-mcp/src/schemas/fs_read.rs`, `crates/pc-mcp/src/schemas/fs_write.rs`

- [ ] **Step 1:** Cek seluruh test `pc-mcp-server` terlebih dahulu agar string Unix (`#[cfg(not(windows))]`) tidak ada yang berubah dan melanggar ekspektasi test.
- [ ] **Step 2:** Gunakan `#[cfg(windows)]` / `#[cfg(not(windows))]` (helper konstanta deskripsi atau `cfg` pada string):
  - `protocol.rs`: `"MCP bridge to the user's local Windows PC..."` di Windows.
  - `schemas/exec.rs`: `shell_run` menyebut `"Run a PowerShell shell command inside a workspace on the user's local Windows PC..."`, tool lain menyebut `"local Windows PC"`.
  - `schemas/fs_read.rs` & `schemas/fs_write.rs`: gunakan helper konstanta `HOST_OS_LABEL` (`"local Windows PC"` di Windows, `"local Linux PC"` di non-Windows) agar tidak ada duplikasi deskripsi!
- [ ] **Step 3:** Tambahkan unit test memverifikasi `SchemaCache::new()` memancarkan teks Windows saat di Windows.

### Task 1.7: Kompilasi Bersih & Error Ramah `--enable-desktop` (`pc-computer`)
**Files:**
- Modify: `crates/pc-computer/src/lib.rs`, `crates/pc-computer/src/detect.rs`, `crates/pc-computer/src/capture.rs`, `crates/pc-computer/src/a11y.rs`, `crates/pc-computer/src/input.rs` (hanya yang perlu guard Windows)

- [ ] **Step 1:** Cek apakah ada modul `pc-computer` yang gagal kompilasi atau mengakses API khusus Unix di Windows.
- [ ] **Step 2:** Pada jalur runtime live `ComputerEngine::new` (saat `--enable-desktop` aktif di Windows), kembalikan error `PcError::Unsupported` / pesan ramah bahwa Computer Use Windows belum aktif di v1 (sedang disiapkan untuk v2 Win32 UIA/BitBlt/SendInput). **Pastikan `ComputerEngine::with_backends` dan seluruh mock unit test di `pc-computer` tetap lulus 100% di Windows.**

### Task 1.8: Tunnel Windows (`crates/pc-cli/src/tunnel.rs`)
**Files:**
- Modify: `crates/pc-cli/src/tunnel.rs`

- [ ] **Step 1:** **JANGAN** tambahkan `cloudflared` (v1.2.0 secara eksplisit menolaknya — pertahankan `cloudflared_is_explicitly_rejected`).
- [ ] **Step 2:** Pada `find_in_path` di `tunnel.rs`, pada `#[cfg(windows)]` periksa varian `.exe` (`{name}.exe` jika belum berakhiran `.exe`), lokasi default `C:\Program Files\Tailscale\tailscale.exe`, dan `%LOCALAPPDATA%\pc\bin`.
- [ ] **Step 3:** Pada `verify_public_origin` (`curl`), ganti argumen `"/dev/null"` -> `#[cfg(windows)] "NUL"`.
- [ ] **Step 4:** Perbarui `guide_instructions` di Windows (tampilkan langkah Tailscale Funnel Windows & path `%APPDATA%\pc\config.toml`, tanpa `sudo`).
- [ ] **Step 5:** Tambahkan unit test di `tunnel.rs` untuk resolusi binary Windows dan `guide_instructions`.

### Task 1.9: Systemd Friendly Windows Message (`crates/pc-cli/src/systemd.rs`)
**Files:**
- Modify: `crates/pc-cli/src/systemd.rs`

- [ ] **Step 1:** Jaga agar unit test `systemd.rs` tetap lulus dan fungsi `install_user_service` / `default_unit_path` pada `#[cfg(windows)]` memberi pesan ramah bahwa systemd hanya tersedia di Linux serta menyarankan Task Scheduler / Startup folder untuk menjalankan `pc.exe up --no-tui`.
- [ ] **Step 2: Verifikasi Lane X & Commit:**
  ```powershell
  cargo test -p pc-mcp-computer
  cargo clippy -p pc-mcp-computer --all-targets -- -D warnings
  ```
  (Catatan: `crates/pc-mcp/tests` atau `pc-cli` unit test mungkin butuh `pc-core`/`pc-metal` dari Lane G jika dikompilasi penuh; verifikasi dengan `cargo check -p pc-mcp-server -p pc-mcp-computer` dan `rustc` syntax check / test crate independen). Commit bersih pada worktree `w1-schemas-computer-cli`.

---

## Wave 1 Orchestrator Merge Gate
1. Merge `w1-metal-core` dan `w1-schemas-computer-cli` ke `feat/windows-native-port`.
2. Jalankan:
   ```powershell
   cargo test -p pc-mcp-metal -p pc-mcp-core -p pc-mcp-auth -p pc-mcp-computer -p pc-mcp-server
   cargo clippy -p pc-mcp-metal -p pc-mcp-core -p pc-mcp-auth -p pc-mcp-computer -p pc-mcp-server --all-targets -- -D warnings
   ```
3. Perbarui `docs/windows-port/PROGRESS_LEDGER.md`, tutup worktree Wave 1, lalu lanjut ke [02-wave2-workspace-and-exec.md](02-wave2-workspace-and-exec.md).
