# Worker Brief W4-X: Live Release Smoke Test & Antigravity Installer Verification

Kamu adalah tester/verifier **Lane X** (`grok-4.7`, `xhigh`) dalam Wave 4 Windows port `pc-mcp`.

## Konteks Tugas
Seluruh Wave 1–3 sudah ter-merge ke `--worktree current`. Tugasmu adalah memverifikasi `target/release/pc.exe` secara langsung di Windows 11 tanpa mencemari repo atau konfigurasi user utama.

## Baca Terlebih Dahulu
- `docs/windows-port/04-wave4-review-smoke-finish.md`
- `WINDOWS_PORT_PLAN.md`

## Batas Aksi (VERIFICATION ONLY — JANGAN UBAH KODE)
- **JANGAN mengedit file `.rs` atau skrip repo**.
- Uji daemon di direktori temp terisolasi (`$env:TEMP\pc-smoke-<guid>`) dengan port khusus (mis. `--port 43971 --listen-admin 127.0.0.1:43972`) dan `--config <temp>\config.toml` agar tidak mengganggu data user!
- Pastikan tidak ada proses `pc.exe` yang tertinggal hidup setelah test selesai (`Stop-Process` pembersihan jika perlu).
- **DILARANG memanggil/spawn subagent baru**.

## Checklist Uji Wajib
1. **Ukuran & Metadata Biner:** Laporkan ukuran exact `target\release\pc.exe`.
2. **Full Cargo Gates:** Jalankan dan catat output:
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo test --workspace`
3. **Cold Config Round-Trip:**
   - Buat starter config di folder temp ber-backslash + spasi (mis. uji helper `pc.exe` atau `ensure_default_config_file`), pastikan run kedua memuatnya sukses.
4. **Live Daemon + `/healthz` + Admin Plane:**
   - Jalankan `pc.exe up --no-tui --port 43971 --listen-admin 127.0.0.1:43972 --workspace smoke=<temp_ws>:rw --config <temp_cfg>`.
   - `GET http://127.0.0.1:43971/healthz` -> harus `200 OK`.
   - `pc.exe --admin-addr 127.0.0.1:43972 status` & `pc.exe doctor`.
   - `pc.exe --admin-addr 127.0.0.1:43972 pair` -> pastikan kode pairing acak tercetak (bukti `BCryptGenRandom` live).
5. **Live MCP Tooling & Confinement (via Streamable HTTP `POST /mcp` dengan Bearer token / OAuth atau stdio `pc.exe stdio`):**
   - `initialize` & `tools/list` (verifikasi deskripsi Windows PC & PowerShell).
   - Uji `workspace_info`, `fs_list`, `fs_write`, `fs_read`, `fs_search` (2x beruntun untuk cek cache hit), `shell_run` PowerShell (termasuk penolakan `cwd: "/etc"`), `git` (status pada repo temp).
   - Uji `SecretGuard` menolak `.env` dan `WorkspaceJail` menolak NTFS Junction + ADS `::$DATA` + trailing dot `.env.`.
   - Matikan daemon lewat `pc.exe --admin-addr 127.0.0.1:43972 stop` dan verifikasi exit bersih.
6. **Installer Dry-Run & `rust-anything` Check:**
   - Jalankan `scripts/install.ps1 -SkipBuild -DryRun -ConfigureAntigravity -AntigravityTransport stdio -Prefix "$env:TEMP\pc-install-dry"` dan `-AntigravityTransport http`, pastikan exit code `0`.

## Output `worker_done`
Laporkan ringkasan `[PASS]` / `[FAIL]` per item lengkap dengan ukuran biner, hasil angka `cargo test`, respons aktual `/healthz` & MCP tools, dan semua temuan.

Placement: this machine (local), the user named it.
