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
| **W1-G** | Wave 1: OS/Crypto/FS/Core | Lane G (`gemini-4-hydrogen` `medium`) | `w1-metal-core` | `crates/pc-metal/**`, `crates/pc-core/**` | — | — | — | `PENDING` |
| **W1-X** | Wave 1: Schemas/Computer/Tunnel/Systemd | Lane X (`grok-4.7` `xhigh`) | `w1-schemas-computer-cli` | `crates/pc-mcp/**`, `crates/pc-computer/**`, `crates/pc-cli/src/tunnel.rs`, `crates/pc-cli/src/systemd.rs` | — | — | — | `PENDING` |
| **W2-G** | Wave 2: Workspace Security & Jail | Lane G (`gemini-4-hydrogen` `medium`) | `w2-workspace-security` | `crates/pc-workspace/**` | — | — | — | `PENDING` |
| **W2-X** | Wave 2: Exec, PowerShell & Python | Lane X (`grok-4.7` `xhigh`) | `w2-exec-windows` | `crates/pc-exec/**` | — | — | — | `PENDING` |
| **W3-G** | Wave 3: TUI Windows & CLI Deps | Lane G (`gemini-4-hydrogen` `medium`) | `w3-cli-tui` | `crates/pc-cli/Cargo.toml`, `crates/pc-cli/src/tui.rs` | — | — | — | `PENDING` |
| **W3-X** | Wave 3: CLI Main, Tests & Installer | Lane X (`grok-4.7` `xhigh`) | `w3-main-tests-installer` | `crates/pc-cli/src/main.rs`, `tests/**`, `scripts/install.ps1` | — | — | — | `PENDING` |
| **W4-G** | Wave 4: Whole-Branch Security & Parity Audit | Lane G (`gemini-4-hydrogen` `medium`) | `current` | Read-only audit seluruh diff `7b91d17..HEAD` | — | — | — | `PENDING` |
| **W4-X** | Wave 4: Live Release Smoke Test | Lane X (`grok-4.7` `xhigh`) | `current` | Read-only + sandboxed smoke run `target/release/pc.exe` | — | — | — | `PENDING` |

---

## Log Keputusan & Rulings

- **2026-12-14 — Toolchain Opsi A:** Memilih `x86_64-pc-windows-msvc` + Visual Studio 2022 Build Tools C++ (`Desktop development with C++`). Alasan: linking Win32 API native mulus dan ukuran rilis optimal.
- **2026-12-14 — Win32 FFI Opsi A:** Menggunakan raw `extern "system"` declarations di `pc-metal` (`kernel32`, `ws2_32`, `bcrypt`) tanpa menambah crate eksternal. Alasan: menjaga biner `~2 MB` & desain zero-bloat.
- **2026-12-14 — Orkestrasi 2 Model:** Membatasi subagent hanya pada `antigravity/gemini-4-hydrogen (medium)` dan `grok/grok-4.7 (xhigh)` secara paralel dengan batas file disjoint penuh per Wave.
- **2026-12-14 — Target IDE Antigravity:** Menyelaraskan installer skill, konfigurasi MCP (`mcp_config.json`), dan dokumentasi CLI khusus untuk Antigravity IDE di Windows 11.
