# Progress & Claim Ledger — Windows Native Port (`pc-mcp`)

Dokumen pemulihan dan status orkestrasi. Orkestrator memperbarui tabel ini setiap kali dispatch worker dimulai, selesai di-review, atau di-merge.

- **Target Branch:** `feat/windows-native-port`
- **Base Commit:** `7b91d17`
- **Active Orca Run ID:** `run_c5e133bccb6d`
- **Worker Profiles (Terkunci):**
  - **Lane G:** `--agent antigravity --model gemini-4-hydrogen --effort medium`
  - **Lane X:** `--agent grok --model grok-4.7 --effort xhigh`

---

## Status Wave & Kepemilikan File (Claims)

| ID | Wave / Tahap | Lane & Model | Worktree | Claimed Ownership Paths | Dispatch ID | Commits (`base..head`) | Gate Evidence | Status |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **F0** | Fase 0: Toolchain MSVC + Antigravity Setup | Orkestrator | `current` | Lingkungan host + branch `feat/windows-native-port` | — | `6f343e2..HEAD` | `rustc 1.100.1 (x86_64-pc-windows-msvc)`, `MSVC 14.44.35207` `link.exe`, `Python 3.12.10` `[PASS]` | `DONE` |
| **W1-G** | Wave 1: OS/Crypto/FS/Core | Lane G (`gemini-4-hydrogen` `medium`) | `w1-metal-core` | `crates/pc-metal/**`, `crates/pc-core/**` | `ctx_0b35493919a9` (`task_e42add452db5`) | `298ba5a..26f91ae` | `metal: 25`, `core: 28`, `auth: 15`, clippy `-D warnings` clean | `DONE` |
| **W1-X** | Wave 1: Schemas/Computer/Tunnel/Systemd | Lane X (`grok-4.7` `xhigh`) | `w1-schemas-computer-cli` | `crates/pc-mcp/**`, `crates/pc-computer/**`, `crates/pc-cli/src/tunnel.rs`, `crates/pc-cli/src/systemd.rs` | `ctx_0ec8615d28f5` (`task_7344f6cc8872`) | `298ba5a..135cbee` | `computer: 9`, clippy `-D warnings` clean, `workspace check` clean | `DONE` |
| **W2-G** | Wave 2: Workspace Security & Jail | Lane G (`gemini-4-hydrogen` `medium`) | `w2-workspace-security` | `crates/pc-workspace/**` | `ctx_5b93857e2b32` (`task_d7fc533951a2`) | `ecddd21..660e8e8` | `workspace: 37`, clippy `-D warnings` clean | `DONE` |
| **W2-X** | Wave 2: Exec, PowerShell & Python | Lane X (`grok-4.7` `xhigh`) | `w2-exec-windows` | `crates/pc-exec/**` | `ctx_589b2f0c5ed2` (`task_ea33acec4bef`) | `ecddd21..3a934eb` | `exec: 31`, `pc-mcp-server: 19`, clippy `-D warnings` clean, `pc-cli check` clean | `DONE` |
| **W3-G** | Wave 3: TUI Windows & CLI Deps | Lane G (`gemini-4-hydrogen` `medium`) | `w3-cli-tui` | `crates/pc-cli/Cargo.toml`, `crates/pc-cli/src/tui.rs` | `ctx_b20445f647cb` (`task_ed6024f86565`) | `84f7a00..4e03821` | `tui: 6`, `pc-cli: 32`, `clippy --workspace -D warnings` clean | `DONE` |
| **W3-X** | Wave 3: CLI Main, Tests & Installer | Lane X (`grok-4.7` `xhigh`) | `w3-main-tests-installer` | `crates/pc-cli/src/main.rs`, `tests/**`, `scripts/install.ps1` | `ctx_af6edc809927` (`task_1e49b6e3e495`) | `84f7a00..4122f96` | `workspace: 228 passed` (`security_jail: 9`), `pc.exe: 1.74 MB`, `install.ps1` AST `0` + dry-run OK | `DONE` |
| **W4-G** | Wave 4: Whole-Branch Security & Parity Audit | Lane G (`gemini-4-hydrogen` `medium`) | `current` | Read-only audit seluruh diff `7b91d17..HEAD` | `ctx_45ba92e7ab03` (`task_dac67bdd9dd4`) | `2986e0c..2c2f88d` | `59 files audited; 1 Critical (Ctrl+C spin-loop) & 1 Minor (write_atomic reparse) fixed + 3 regression tests` | `DONE` |
| **W4-X** | Wave 4: Live Release Smoke Test | Lane X (`grok-4.7` `xhigh`) | `current` | Read-only + sandboxed smoke run `target/release/pc.exe` | `ctx_375ee8755704` (`task_16a411941767`) | `2986e0c..2c2f88d` | `23/23 live smoke [PASS]; post-fix workspace: 231 passed, clippy clean, pc.exe 1.74 MB, live healthz+stop OK` | `DONE` |

---

## Log Keputusan & Rulings

- **2026-12-14 — Toolchain Opsi A:** Memilih `x86_64-pc-windows-msvc` + Visual Studio 2022 Build Tools C++ (`Desktop development with C++`). Alasan: linking Win32 API native mulus dan ukuran rilis optimal.
- **2026-12-14 — Win32 FFI Opsi A:** Menggunakan raw `extern "system"` declarations di `pc-metal` (`kernel32`, `ws2_32`, `bcrypt`) tanpa menambah crate eksternal. Alasan: menjaga biner `~2 MB` & desain zero-bloat.
- **2026-12-14 — Orkestrasi 2 Model:** Membatasi subagent hanya pada `antigravity/gemini-4-hydrogen (medium)` dan `grok/grok-4.7 (xhigh)` secara paralel dengan batas file disjoint penuh per Wave.
- **2026-12-14 — Target IDE Antigravity:** Menyelaraskan installer skill, konfigurasi MCP (`mcp_config.json`), dan dokumentasi CLI khusus untuk Antigravity IDE di Windows 11.
- **2026-12-14 — `ComputerEngine::new -> Self` Seragam:** `ComputerEngine::new(state)` dipertahankan mengembalikan `Self` di semua OS (di Windows membungkus `WindowsComputerUseUnavailable` pada semua trait backend), dan ditambahkan helper `pc_computer::check_desktop_supported(enable_desktop)` untuk fail-fast `--enable-desktop` di `pc-cli/src/main.rs` pada Wave 3.
- **2026-12-14 — Perbaikan Audit Wave 4 (Ctrl+C & write_atomic):** Menambahkan EventFd::is_signaled() di pc-metal dan mengaitkannya ke ShutdownSignal::is_triggered() di pc-core agar console_ctrl_handler (Ctrl+C/Ctrl+Break/Ctrl+Close) langsung memicu shutdown tanpa spin-loop pada serve_http1/main.rs, serta menambahkan FILE_FLAG_OPEN_REPARSE_POINT + verifikasi file_info pada SafeDir::write_atomic.
