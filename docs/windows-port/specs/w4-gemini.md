# Worker Brief W4-G: Whole-Branch Security & Linux-Parity Audit

Kamu adalah auditor **Lane G** (`gemini-4-hydrogen`, `medium`) dalam Wave 4 Windows port `pc-mcp`.

## Konteks Tugas
Seluruh Wave 1–3 sudah ter-merge ke branch kerja saat ini (`--worktree current`). Tugasmu adalah **review & audit menyeluruh** terhadap seluruh diff porting Windows sebelum branch diselesaikan.

## Baca Terlebih Dahulu
- `docs/windows-port/04-wave4-review-smoke-finish.md`
- `WINDOWS_PORT_PLAN.md`
- Jalankan `git diff main...HEAD --stat` dan tinjau file-file kritis yang berubah.

## Batas Aksi (READ-ONLY REVIEW)
- **JANGAN memodifikasi file source kode**. Tugasmu murni audit kode + menjalankan pengecekan `cargo` / AST read-only jika perlu.
- **DILARANG memanggil/spawn subagent baru**.

## 5 Poin Audit Wajib
1. **`unsafe` Soundness (`pc-metal`)**:
   - Pastikan 100% `unsafe` berada di `crates/pc-metal`.
   - Audit `BCryptGenRandom`, `CreateEventW`/`CloseHandle`, `SetConsoleCtrlHandler`, `WSACreateEvent`/`WSAEventSelect`/`WaitForMultipleObjects`/`WSACloseEvent`, `FindFirstChangeNotificationW`/`FindNextChangeNotification`/`FindCloseChangeNotification`, `GetFileInformationByHandle`, `ConsoleRawGuard` (`Drop` restore + CP 65001), dan lifetime pointer/HANDLE.
2. **`#![forbid(unsafe_code)]` & Clippy**:
   - Pastikan 7 crate lain tetap `#![forbid(unsafe_code)]`, bebas `unwrap`/`expect`/`panic` di non-test, dan lulus `cargo clippy --workspace --all-targets -- -D warnings`.
3. **Confinement Security**:
   - Verifikasi `SafeDir`, `SecretGuard`, `WorkspaceJail`, `SHELL_INTERPRETERS`, `resolve_shell_cwd`:
     - `\\?\` prefix & case-insensitivity di `SecretGuard` dan `shorten_home_path`.
     - NTFS Junction, hardlink `nlink`, ADS `:`, trailing `.`/spasi, DOS reserved names (`CON`/`NUL`/`COM*`/`LPT*`).
     - Process-tree cleanup (`taskkill /PID ... /T /F`) dan `cmd.env_clear()` tidak membocorkan rahasia atau gagal pada Win11.
4. **Paritas Linux (`#[cfg(unix)]`)**:
   - Periksa seluruh guard `#[cfg(unix)]` (`epoll_rt`, `simd_fs`, `sync`, `mini_http`, `runner`, `jobs`, `shell`, `python_and_git`, `tui`, `tunnel`, `systemd`, `jail`) untuk memastikan nol regresi perilaku Linux.
5. **Kualitas Kode & Kebersihan Skrip**:
   - Cek duplikasi tidak perlu, bloat (`ponytail`), dan pastikan `scripts/install.ps1` / `setup-windows-env.ps1` / `orchestrate-wave.ps1` bebas `&&`/`||` di PowerShell 5.1 serta bebas `cloudflared`.

## Output `worker_done`
Kembalikan laporan terstruktur dengan klasifikasi:
- **Critical** (blocker keamanan/korupsi/deadlock — harus diperbaiki)
- **Important** (bug/celah non-fatal)
- **Minor / Passed Checks**
Sebutkan exact file path, baris/simbol, dan verifikasi yang kamu jalankan.

Placement: this machine (local), the user named it.
