# Wave 4 — Audit Keamanan & Paritas Linux (Lane G) || Live Smoke Test & Antigravity Integration (Lane X)

> **Prasyarat:** Wave 3 sudah di-merge ke `feat/windows-native-port`, dan `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, serta `cargo build --release -p pc-mcp --bin pc` sudah LULUS.  
> **Spec Induk:** [WINDOWS_PORT_PLAN.md](../../WINDOWS_PORT_PLAN.md)  
> **Skills Wajib:** `requesting-code-review`, `verification-before-completion`, `finishing-a-development-branch`, `rust-anything`.  
> **Model & Parallel Execution (di `--worktree current`):**
> - **Lane G:** `--agent antigravity --model gemini-4-hydrogen --effort medium`
> - **Lane X:** `--agent grok --model grok-4.7 --effort xhigh`

**Goal:** Memverifikasi kebenaran arsitektur, keamanan memori/confinement, paritas Linux (`#[cfg(unix)]`), dan perilaku runtime nyata `pc.exe` di Windows 11 + Antigravity IDE sebelum di-merge ke `main`.

**Architecture:** Kedua worker berjalan paralel pada `--worktree current` dengan peran read-only / non-destruktif terhadap kode repo (hanya membaca diff atau menguji biner rilis pada direktori temp terisolasi).

## Global Constraints
- Wave 4 bersifat **verifikasi & pelaporan**. Jika ditemukan bug Critical/Important, worker melaporkannya ke orkestrator agar orkestrator menugaskan perbaikan terfokus.
- Jangan meninggalkan proses `pc.exe` zombie, file temp di repo, atau perubahan tak terduga di `~/.gemini/config/` saat smoke test (pakai `-DryRun` atau direktori/config terisolasi `-Config` untuk uji daemon!).

---

## Lane G — Whole-Branch Security & Parity Audit (`gemini-4-hydrogen` `medium`)

Audit menyeluruh atas `git diff main...HEAD` mencakup 5 fokus wajib:
1. **`unsafe` Soundness (`pc-metal`):** Pastikan 100% `unsafe` ada di `pc-metal`, pointer/HANDLE selalu di-drop (RAII), `BCryptGenRandom` cek return code, `WaitForMultipleObjects` & `WSAEventSelect` bebas leak HANDLE/WSAEVENT, `FindCloseChangeNotification` selalu dipanggil.
2. **`#![forbid(unsafe_code)]` & Clippy:** Verifikasi seluruh 7 crate lain tetap `#![forbid(unsafe_code)]` dan bebas `unwrap`/`expect`/`panic` di kode non-test.
3. **Confinement Security:** Cek ulang `SafeDir`, `SecretGuard`, `WorkspaceJail`, `SHELL_INTERPRETERS`, `resolve_shell_cwd`:
   - `\\?\` prefix & case-insensitivity di `SecretGuard` & `shorten_home_path`.
   - NTFS Junction, hardlink `nlink`, ADS `:`, trailing `.`/spasi, DOS reserved device names.
   - `pc-exec` tidak membocorkan secret env dan `shell_run` / `exec_manage cancel` benar-benar mematikan process tree.
4. **Paritas Linux (`#[cfg(unix)]`):** Pastikan jalur Unix `epoll`, `eventfd`, `openat2`, `stty`, `poll_two_fds`, `bash -c` tidak ada yang rusak atau berubah semantik secara tidak sengaja.
5. **Kualitas Diff:** Terapkan standar `ponytail` & `antislop-code` (tidak ada duplikasi kode, komentar slop, atau perubahan di luar cakupan).

---

## Lane X — Live Release Smoke Test & Installer Verification (`grok-4.7` `xhigh`)

Eksekusi uji nyata terisolasi terhadap `target\release\pc.exe` pada direktori temp (`%TEMP%\pc-smoke-<id>`):
1. **Binary Footprint:** Catat ukuran persis `target\release\pc.exe`.
2. **Cold Config Generation + Reload:**
   - Uji helper config starter (`ensure_default_config_file` / template) dengan path ber-spasi & backslash; pastikan run ke-2 memuatnya kembali tanpa error parse TOML.
3. **Daemon + `/healthz` + `status` / `doctor` / `stop`:**
   - Jalankan `pc.exe up --no-tui --port 43971 --listen-admin 127.0.0.1:43972 --workspace smoke=<temp_ws>:rw` dengan config terisolasi (atau `PC_DATA_DIR`/`--config`).
   - Cek `http://127.0.0.1:43971/healthz` -> `200 OK` (opsional: bila `rust-anything` CLI aktif, cek `rust-anything app capture` / replay status).
   - Cek `pc.exe --admin-addr 127.0.0.1:43972 status` & `pc.exe doctor`.
   - Cek `pc.exe --admin-addr 127.0.0.1:43972 pair` mencetak pairing code acak (verifikasi `BCryptGenRandom` live!).
   - Uji aliran JSON-RPC HTTP `/mcp` (`initialize` + `tools/list` memverifikasi schema PowerShell/Windows PC + panggilan alat inti: `workspace_info`, `fs_list`, `fs_write`, `fs_read`, `fs_search` berulang, `shell_run` PowerShell, `git`, dan verifikasi `SecretGuard` menolak `.env` & junction).
   - Matikan bersih dengan `pc.exe --admin-addr 127.0.0.1:43972 stop` dan verifikasi exit code 0 + tidak ada proses `pc.exe` tersisa.
4. **Installer Validation:**
   - Uji `scripts/install.ps1 -SkipBuild -DryRun -ConfigureAntigravity -Prefix $env:TEMP\pc-install-dry` untuk 2 mode `-AntigravityTransport stdio` dan `-AntigravityTransport http` (keluar 0, output lengkap).

---

## Final Gate & Hand-off (Orkestrator)

1. Jika ada temuan Critical/Important dari Lane G atau kegagalan smoke test dari Lane X:
   - Perbaiki lewat task follow-up ke worker terkait + re-verify seluruh `cargo clippy --workspace --all-targets -- -D warnings` & `cargo test --workspace`.
2. Perbarui `docs/windows-port/PROGRESS_LEDGER.md`.
3. Minta User menjalankan verifikasi interaktif 30 detik yang membutuhkan terminal nyata manusia:
   - Jalankan `target\release\pc.exe` (dengan TUI), cek tampilan box Unicode, klik mouse, tombol `[c]` pairing code, dan tekan `[q]` / `Ctrl+C` (memastikan keluar `< 1 detik` tanpa deadlock dan prompt kembali normal).
   - Konfirmasi apakah ingin langsung menjalankan `scripts\install.ps1 -ConfigureAntigravity` dan merge branch `feat/windows-native-port` ke `main` (`finishing-a-development-branch`).
