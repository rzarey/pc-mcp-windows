# Rencana Orkestrasi Porting Native Windows untuk `pc-mcp` (`pc.exe`)

Dokumen induk (**Master Blueprint & Index**) untuk memporting `pc-mcp` ke **native Windows (`x86_64-pc-windows-msvc`)** tanpa WSL dengan arsitektur **Orkestrator + 2 Subagent Paralel** di **Antigravity IDE** (`orca.exe`).

> **Status saat ini:** Tahap perencanaan & persiapan skrip (belum ada kode Rust yang diubah dan belum ada worker live yang dijalankan).

---

## 1. Keputusan Terkunci (Opsi A + Antigravity IDE + 2 Worker Paralel)

| Aspek | Keputusan | Detail Teknis |
| :--- | :--- | :--- |
| **Toolchain (Opsi A)** | **`x86_64-pc-windows-msvc`** | Rust `>= 1.85` (Edition 2024) + Visual Studio 2022 Build Tools (`Desktop development with C++`). |
| **Win32 FFI (`pc-metal`)** | **Raw `extern "system"` minimal** | Link langsung ke `kernel32`, `ws2_32`, `bcrypt` tanpa crate Win32 pihak ketiga; menjaga filosofi bare-metal & target biner `~2 MB`. |
| **IDE & Ekosistem Target** | **Antigravity IDE (Windows 11)** | Skill terpasang di `~/.gemini/config/skills/` & `~/.agents/skills/`; konfigurasi MCP di `~/.gemini/config/mcp_config.json` (Stdio & Streamable HTTP); tanpa KDE desktop launcher & tanpa `cloudflared`. |
| **Worker Lane G (Kompleks)** | **`gemini-4-hydrogen` (`medium`)** | `--agent antigravity --model gemini-4-hydrogen --effort medium` — fokus tugas kompleks (`unsafe` Win32 FFI, event loop/WSA, confinement filesystem/NTFS, console TUI raw/event, whole-branch security review). **Hemat token (~25–30% porsi kerja).** |
| **Worker Lane X (High-Volume)** | **`grok-4.7` (`xhigh`)** | `--agent grok --model grok-4.7 --effort xhigh` — fokus volume besar/reguler (env allowlist & `pc-exec` PowerShell/Python, MCP schemas, `pc-computer`, `tunnel.rs`, `systemd.rs`, `main.rs`, test portabilitas, skrip installer, smoke test). **Token melimpah (~70–75% porsi kerja).** |
| **Default Shell (`shell_run`)** | **`powershell.exe -NoProfile -NonInteractive -Command`** | Dengan UTF-8 output encoding yang tidak menimpa `$LASTEXITCODE`. |
| **Desktop Tool (`pc-computer`) v1** | **Opt-in unsupported message di Windows** | Fokus v1 adalah **16 tool inti** (+ `fs_patch` & `exec_run` via `--enable-all-tools`); Win32 UIA/BitBlt/SendInput disiapkan untuk v2. |

### Global Constraints (Berlaku untuk Setiap Worker & Setiap Task)
1. **Memori & Safety:** Workspace `unsafe_code = "deny"`; seluruh **7 crate di luar `pc-metal`** (`pc-core`, `pc-auth`, `pc-workspace`, `pc-exec`, `pc-computer`, `pc-mcp`, `pc-cli`) WAJIB mempertahankan `#![forbid(unsafe_code)]`.
2. **Clippy Strict:** `unwrap_used = "deny"`, `expect_used = "deny"`, `panic = "deny"`, `all = "warn"`, `pedantic = "warn"` (`-D warnings` harus lulus 0 error).
3. **Zero Runtime Bloat:** Dilarang menambah `tokio`, `axum`, `hyper`, `tower`, atau runtime berat sejenis.
4. **Zero Regresi Linux:** Jalur `#[cfg(unix)]` tetap utuh dan terisolasi bersih.
5. **Disjoint File Ownership:** Dua worker dalam satu Wave **tidak pernah** menyentuh file yang sama dan bekerja pada worktree Git terpisah (`--worktree new-child`) kecuali Wave 4 (audit & smoke test pada `--worktree current`).

---

## 2. Peta Workspace (9 Member) & Pembagian Lane

| Direktori | Cargo Package (`-p`) | Status Windows | Lane Pemilik | Wave |
| :--- | :--- | :--- | :--- | :---: |
| `crates/pc-metal` | `pc-mcp-metal` | Inti porting (`unsafe` FFI terisolasi) | **Lane G** (`gemini-4-hydrogen` `medium`) | 1 |
| `crates/pc-core` | `pc-mcp-core` | Adaptasi (CSPRNG, `ShutdownSignal`, `serve_http1`, `config`) | **Lane G** (`gemini-4-hydrogen` `medium`) | 1 |
| `crates/pc-auth` | `pc-mcp-auth` | Siap pakai (tervalidasi oleh fix CSPRNG di `pc-core`) | — (verifikasi Wave 1) | 1 |
| `crates/pc-mcp` | `pc-mcp-server` | Adaptasi deskripsi LLM `#[cfg(windows)]` (`protocol.rs`, `schemas/`) | **Lane X** (`grok-4.7` `xhigh`) | 1 |
| `crates/pc-computer` | `pc-mcp-computer` | Kompilasi bersih + error ramah `--enable-desktop` | **Lane X** (`grok-4.7` `xhigh`) | 1 |
| `crates/pc-workspace` | `pc-mcp-workspace` | Penguatan keamanan (`SecretGuard`, `file_nlink`, NTFS Junction/ADS/DOS) | **Lane G** (`gemini-4-hydrogen` `medium`) | 2 |
| `crates/pc-exec` | `pc-mcp-exec` | Adaptasi besar (env allowlist, pipe reader, PowerShell, Python, process-tree kill) | **Lane X** (`grok-4.7` `xhigh`) | 2 |
| `crates/pc-cli` (`Cargo.toml`, `tui.rs`) | `pc-mcp` (`pc.exe`) | Dependency `pc-metal` + Console TUI bebas deadlock & QuickEdit | **Lane G** (`gemini-4-hydrogen` `medium`) | 3 |
| `crates/pc-cli` (`main.rs`, `tunnel.rs`, `systemd.rs`) | `pc-mcp` (`pc.exe`) | Tunnel/systemd (W1); `main.rs` TOML backslash fix, `USERPROFILE`, `doctor` (W3) | **Lane X** (`grok-4.7` `xhigh`) | 1 & 3 |
| `tests/` + `scripts/install.ps1` | `pc-integration-tests` | Test NTFS Junction + hardlink + installer Antigravity IDE | **Lane X** (`grok-4.7` `xhigh`) | 3 |

---

## 3. Matriks Pemanfaatan Semua Skill Relevan (Termasuk `rust-anything`)

| Skill | Peran dalam Orkestrasi Windows Port ini |
| :--- | :--- |
| **`orchestration`** & **`orca-cli`** | Menjalankan `orca orchestration run-create`, `worker-start --spec-file` paralel via PowerShell (`scripts/orchestrate-wave.ps1`), worktree isolasi (`new-child`), merge gate, serta pelaporan via `worker_done`. |
| **`dispatching-parallel-agents`**, **`subagent-driven-development`**, **`using-git-worktrees`** | Membagi kerja menjadi 4 Wave berbatas file disjoint, melacak status di [PROGRESS_LEDGER.md](docs/windows-port/PROGRESS_LEDGER.md), dan menggabungkan worktree hanya setelah test crate lulus. |
| **`writing-plans`** | Menyusun split plan modular `00`–`04` dengan header `Global Constraints`, `Review Focus`, `Interfaces (Consumes/Produces)`, dan step TDD bite-sized. |
| **`rust-anything`** (Terpasang dari `erkamyaman/rust-anything`) | Catatan jujur: `rust-anything` dirancang untuk porting bahasa lain (JS/TS/Python/PowerShell) ke Rust; karena `pc-mcp` sudah 100% Rust, kita memanfaatkan disiplin **`MAP` non-overlapping claims**, jebakan perilaku PowerShell di `languages/powershell.md` (encoding, `$LASTEXITCODE`, case-insensitivity) saat mengadaptasi `shell.rs`, protokol **independent diff review**, serta opsional **`app capture`/`app inspect`** untuk verifikasi replay HTTP di Wave 4. |
| **`test-driven-development`** & **`systematic-debugging`** | Menulis test gagal lebih dulu untuk tiap fitur/bug Windows (CSPRNG, TOML backslash, `nlink`, NTFS Junction, `InotifyWatcher`, PowerShell exit code). |
| **`requesting-code-review`**, **`receiving-code-review`**, **`verification-before-completion`**, **`finishing-a-development-branch`** | Audit keamanan & regresi Linux di Wave 4 oleh Lane G, smoke test release di Windows oleh Lane X, pembuktian perintah nyata sebelum klaim selesai, dan penggabungan akhir branch. |
| **`ponytail`**, **`antislop-code`**, **`agy-customizations`**, **`antigravity-guide`** | Menjaga diff minimalis tanpa over-engineering atau komentar slop, serta menyelaraskan path skill & `mcp_config.json` dengan Antigravity IDE. |

---

## 4. Peta Rencana Terpisah (Split Plans), Spec Briefs & Skrip

| Tahap | Dokumen Split Plan | Lane G (`gemini-4-hydrogen` `medium`) | Lane X (`grok-4.7` `xhigh`) | Gate Verifikasi |
| :---: | :--- | :--- | :--- | :--- |
| **Fase 0** | [00-fase0-env-antigravity.md](docs/windows-port/00-fase0-env-antigravity.md) | — (Orkestrator + User sign-off) | — (`scripts/setup-windows-env.ps1`) | `rustc >= 1.85`, MSVC linker aktif, branch `feat/windows-native-port` |
| **Wave 1** | [01-wave1-metal-and-static.md](docs/windows-port/01-wave1-metal-and-static.md) | [specs/w1-gemini.md](docs/windows-port/specs/w1-gemini.md) (`pc-metal`, `pc-core`) | [specs/w1-grok.md](docs/windows-port/specs/w1-grok.md) (`pc-mcp`, `pc-computer`, `tunnel.rs`, `systemd.rs`) | `cargo test` + `clippy` untuk 5 crate Wave 1 |
| **Wave 2** | [02-wave2-workspace-and-exec.md](docs/windows-port/02-wave2-workspace-and-exec.md) | [specs/w2-gemini.md](docs/windows-port/specs/w2-gemini.md) (`pc-workspace`) | [specs/w2-grok.md](docs/windows-port/specs/w2-grok.md) (`pc-exec`) | `cargo test` + `clippy` untuk `pc-mcp-workspace` & `pc-mcp-exec` |
| **Wave 3** | [03-wave3-tui-tests-installer.md](docs/windows-port/03-wave3-tui-tests-installer.md) | [specs/w3-gemini.md](docs/windows-port/specs/w3-gemini.md) (`pc-cli/Cargo.toml`, `tui.rs`) | [specs/w3-grok.md](docs/windows-port/specs/w3-grok.md) (`main.rs`, `tests/`, `scripts/install.ps1`) | `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `cargo build --release -p pc-mcp --bin pc` |
| **Wave 4** | [04-wave4-review-smoke-finish.md](docs/windows-port/04-wave4-review-smoke-finish.md) | [specs/w4-gemini.md](docs/windows-port/specs/w4-gemini.md) (Security & Linux-parity audit) | [specs/w4-grok.md](docs/windows-port/specs/w4-grok.md) (Live smoke test & Antigravity MCP test) | Smoke test checklist + manual interactive TUI sign-off |

**Skrip & Ledger Pendukung:**
- Pelacakan progres & klaim: [PROGRESS_LEDGER.md](docs/windows-port/PROGRESS_LEDGER.md)
- Persiapan & cek host Windows 11: [scripts/setup-windows-env.ps1](scripts/setup-windows-env.ps1)
- Peluncur 2 worker paralel per Wave (Orca PowerShell 5.1): [scripts/orchestrate-wave.ps1](scripts/orchestrate-wave.ps1)
- Installer target (dibuat oleh Lane X pada Wave 3): `scripts/install.ps1`

---

## 5. Ringkasan Temuan Audit & Pitfall Windows Wajib

### A. 9 Blocker & Celah Keamanan/Performa dari Audit Kodebase
1. **CSPRNG `/dev/urandom` (`pc-core/src/util.rs`)** -> gagal total di Windows; diganti `pc_metal::csprng_fill` (`BCryptGenRandom`).
2. **`cmd.env_clear()` Allowlist Linux (`pc-exec`)** -> wajib tambahkan `SystemRoot`, `WINDIR`, `COMSPEC`, `TEMP`, `TMP`, `USERPROFILE`, `APPDATA`, `LOCALAPPDATA`, dll. + perluas ban `SHELL_INTERPRETERS` (`powershell`, `pwsh`, `wsl`, `.exe`).
3. **Bug Backslash TOML (`pc-cli/src/main.rs`)** -> `ensure_default_config_file` harus escape `\` -> `\\` di `data_dir` Windows agar run ke-2 tidak gagal parse.
4. **Deadlock Exit TUI (`pc-cli/src/tui.rs`)** -> `stdin.read()` memblokir selamanya di Windows (`input_thread.join()` hang); diselesaikan via `read_console_input_timeout` + CP 65001 UTF-8 + QuickEdit off + tambah `pc-metal` ke `crates/pc-cli/Cargo.toml`.
5. **Confinement Windows (`pc-metal`, `pc-workspace`, `pc-exec`)**:
   - `SafeMetadata::nlink` & `pc_metal::file_nlink` memakai `GetFileInformationByHandle` (`nNumberOfLinks`) agar blokir hardlink (`nlink > 1`) berfungsi di NTFS.
   - Deteksi **NTFS Directory Junction** (`IO_REPARSE_TAG_MOUNT_POINT`, tidak butuh Admin!) selain symlink di `SafeDir` & `read_dir_fast`.
   - Tolak ADS (`:`), akhiran `.`/spasi, dan nama device DOS tercadang (`CON`, `NUL`, `COM1`–`9`, `LPT1`–`9`).
   - `SecretGuard` memblokir `%APPDATA%\pc`, `%LOCALAPPDATA%\pc`, browser Windows, menormalisasi `\\?\` & huruf kecil; `resolve_shell_cwd` memeriksa `is_absolute() || has_root()` agar `"/etc"` ditolak `Forbidden`.
6. **`InotifyWatcher` Cache Invalidation (`pc-metal/src/simd_fs.rs`)** -> stub non-Linux selalu `true`; diganti `FindFirstChangeNotificationW(..., TRUE, ...)` + `WaitForSingleObject(h, 0)` menjaga performa search sub-10 µs.
7. **UX Schema MCP (`pc-mcp`)** -> gunakan `#[cfg(windows)]` pada deskripsi tool agar LLM memakai `"PowerShell"` & konteks `"local Windows PC"`.
8. **Eksekusi Python, Process Tree & Tunnel (`pc-exec`, `pc-cli`)** -> `.venv\Scripts\python.exe`, lewati stub `WindowsApps`, pertahankan `WarmPythonWorker`, kill process tree (`taskkill /PID <pid> /T /F`), `curl -o NUL`, `tailscale.exe`, `USERPROFILE` untuk auto-mount `"home"`.
9. **Portabilitas Test** -> adaptasi test `"echo"` (`runner.rs`, `jobs.rs`), bash POSIX (`shell.rs`), `/tmp/...` (`secrets.rs`), tambah test NTFS Junction & hardlink (`tests/security_jail.rs`).

### B. 5 Koreksi Ketidakakuratan Draf Awal
1. **`cloudflared` sudah dihapus di v1.2.0** (`tunnel.rs` menolaknya secara eksplisit) — hanya Tailscale Funnel.
2. **`mini_http.rs`** memakai `serve_http1` stateless (bukan `MiniHttpServer::serve` maupun SSE); di Windows diimplementasikan zero-latency lewat `WSAEventSelect` + `WaitForMultipleObjects`.
3. **Guard `#[cfg(unix)]`** di `store.rs`, `util.rs`, `git.rs`, `main.rs`, dan `jail.rs` sebagian besar sudah ada.
4. **`read_dir_fast`** sudah punya fallback `std::fs::read_dir` di non-Linux (hanya perlu flag reparse point di Windows).
5. **`pc-cli/Cargo.toml`** belum mencantumkan `pc-metal` sehingga wajib ditambahkan di Wave 3.

### C. Pitfall Kunci Windows
- Strip/normalisasi prefix `\\?\` dari `std::fs::canonicalize()` di semua perbandingan path.
- Gunakan bounded `File::read` (bukan `CreateFileMappingW`) pada `MmapSlice` Windows agar tidak mengunci file saat `fs_move`/`fs_delete`/`write_atomic`.
- Jaga `$LASTEXITCODE` & `$?` saat mengaktifkan output UTF-8 PowerShell.
- Abaikan alias stub Microsoft Store `WindowsApps\python.exe`.
