# `pc-mcp` (`pc`)

**Jembatan MCP (*Model Context Protocol*) bare-metal berbahasa Rust tanpa runtime berat** untuk menghubungkan **Google Gemini Apps (Web), Antigravity IDE, Gemini CLI, ChatGPT, Codex, dan Claude** ke komputer lokal Anda secara aman — kini mendukung **Windows 11 native (`x86_64-pc-windows-msvc`)** dan **Linux**.

- **Ringan & Tanpa Bloat (~1,74–1,84 MB):** nol `tokio`, nol `hyper`, nol `axum`, nol `tower`, nol `tracing`. Paket portabel Windows dibangun dengan static CRT (`+crt-static`) sehingga berjalan di Windows 10/11 bersih tanpa perlu memasang Visual C++ Redistributable.
- **Isolasi `unsafe` Ketat:** seluruh panggilan OS tingkat rendah (`Win32 FFI` di Windows / `libc` + `epoll` + `openat2` di Linux) terisolasi 100% di crate `pc-mcp-metal`; **7 crate lainnya menggunakan `#![forbid(unsafe_code)]`**.
- **Pencarian Kode Sub-10 µs:** indeks *trigram* terbalik + pemindaian SIMD dan *zero-copy* memory map.
- **TUI Multi-Konektor Real-Time:** pantau trafik `Gemini`, `ChatGPT`, `Codex`, `Claude`, dan `OAuth` langsung di Windows Terminal / terminal Linux dengan redaksi rahasia otomatis, klik mouse, dan *kill-switch* instan (`[p]` jeda tulis, `[r]` cabut token).
- **Keamanan Zero-Trust:** OAuth 2.1 + PKCE S256 + DCR, kode pairing 2 menit (`XXXX-XXXX`), `WorkspaceJail` + `SecretGuard`, Fail2Ban, DNS-rebinding guard, dan Tailscale Funnel HTTPS otomatis.

---

## Untuk Apa Proyek Ini?

Secara default, asisten AI di cloud (seperti **Google Gemini Apps**) maupun IDE lokal tidak boleh mengakses file atau terminal Anda secara sembarangan. **`pc-mcp`** bertindak sebagai **gerbang MCP lokal** yang memberi AI akses terukur ke PC Anda melalui **16 core tools**, sekaligus membatasi apa yang boleh disentuh:

1. **Membaca & mencari proyek secara cepat:** AI dapat mendaftar folder, membaca file, mencari teks/regex, hingga memetakan simbol kode di dalam *workspace* yang Anda izinkan.
2. **Mengedit kode & menjalankan perintah:** AI dapat mengedit file (lengkap dengan *checkpoint* sebelum perubahan), menjalankan **PowerShell** (Windows) / `sh` (Linux), **Python**, dan **Git**.
3. **Aman dari kebocoran & keluar jalur (*confinement*):** akses ke `.env`, kredensial browser/SSH, path traversal (`..`), symlink/NTFS Junction escape, hardlink (`nlink > 1`), Alternate Data Streams (`::$DATA`), dan nama perangkat DOS terlarang (`CON`, `NUL`, dll.) ditolak oleh kernel/filesystem guard.
4. **Bisa lokal maupun jarak jauh:** gunakan transport **`stdio`** (nol overhead untuk Antigravity IDE / Gemini CLI) atau **Streamable HTTP + Tailscale Funnel HTTPS + OAuth 2.1** untuk **Google Gemini Apps**.

---

## Bagaimana Cara Kerjanya (Diagram Arsitektur)

### 1. Arsitektur Keseluruhan & Jalur Transport

```mermaid
flowchart LR
    subgraph Clients["Klien AI"]
        GWeb["Google Gemini Apps (Web)"]
        AGY["Antigravity IDE / Gemini CLI"]
        Other["ChatGPT / Codex / Claude"]
    end

    subgraph Transport["Transport & Keamanan"]
        TS["Tailscale Funnel (HTTPS :443 -> :43871)"]
        Stdio["Local stdio Pipe"]
        Auth["pc-auth (OAuth 2.1 + PKCE + Pairing + Fail2Ban)"]
    end

    subgraph Server["pc-mcp Server (pc.exe)"]
        MCP["pc-mcp Router (/mcp, /mcp/ro, /oauth/*, /healthz)"]
        TUI["pc-cli & Live TUI (Admin Loopback :43872)"]
        WS["pc-workspace (Jail + SecretGuard + Trigram SIMD)"]
        EX["pc-exec (PowerShell / Python / Git)"]
        COMP["pc-computer (Linux GUI / Fail-Closed di Windows v1)"]
    end

    subgraph Metal["pc-metal (Satu-satunya Crate unsafe)"]
        WIN["Windows Win32 FFI (BCrypt, WaitForMultipleObjects, SafeDir, Console)"]
        LNX["Linux Bare-Metal (epoll, eventfd, openat2, stty)"]
    end

    GWeb -->|HTTPS + Bearer| TS --> MCP
    Other -->|HTTPS + Bearer| TS
    AGY -->|JSON-RPC| Stdio --> MCP
    MCP --> Auth
    MCP --> WS
    MCP --> EX
    MCP --> COMP
    MCP --> TUI
    WS --> Metal
    EX --> Metal
    TUI --> Metal
```

### 2. Alur Pairing & Eksekusi Tool (Google Gemini Apps / Remote MCP)

```mermaid
sequenceDiagram
    actor User as Pengguna (Windows Terminal)
    participant PC as pc.exe (TUI + HTTP + Admin)
    participant TS as Tailscale Funnel
    participant Gemini as Google Gemini Apps

    User->>PC: Jalankan `pc up --tunnel tailscale`
    PC->>TS: Aktifkan Funnel (https://<node>.ts.net -> 127.0.0.1:43871)
    User->>PC: Tekan [c] atau `pc pair`
    PC-->>User: Terbitkan kode pairing 2 menit (BCryptGenRandom)

    Gemini->>TS: GET /.well-known/oauth-authorization-server
    TS-->>Gemini: Metadata OAuth 2.1
    Gemini->>TS: POST /oauth/register (DCR)
    TS-->>Gemini: client_id dinamis
    User->>PC: Setujui OAuth di browser + masukkan kode pairing
    Gemini->>TS: POST /oauth/token (PKCE S256)
    TS-->>Gemini: Bearer Access Token

    Gemini->>TS: POST /mcp (tools/call: fs_search / shell_run)
    TS->>PC: Verifikasi Bearer + SecurityProfile + WorkspaceJail
    PC->>PC: Eksekusi & redaksi rahasia + catat ke TUI & audit log
    PC-->>Gemini: Hasil tool (text-coalesced untuk klien web)
```

---

## Penjelasan Detail Struktur Repositori

Workspace Cargo (`edition = "2024"`, `rust-version = "1.85"`) dibagi menjadi **8 crate** + **integration tests** + **skrip otomasi**:

| Direktori / Crate | Nama Paket | `unsafe` | Peran Utama |
| :--- | :--- | :--- | :--- |
| [`crates/pc-metal`](crates/pc-metal) | `pc-mcp-metal` | Diizinkan (terisolasi) | Lapisan bare-metal OS: `BCryptGenRandom` / `getrandom`, `WaitForMultipleObjects` + `WSAEventSelect` / `epoll`, `SafeDir` (Win32 NTFS checks / `openat2`), `ConsoleRawGuard` Win32 Console, *mmap*, dan pemindaian SIMD. |
| [`crates/pc-core`](crates/pc-core) | `pc-mcp-core` | `#![forbid(unsafe_code)]` | Tipe inti (`PcConfig`, `SecurityProfile`, `PcState`), parser `mini_toml`, server HTTP/1.1 `mini_http`, `ShutdownSignal`, `StateStore` atomik, dan `AuditLogger` dengan redaksi rahasia. |
| [`crates/pc-auth`](crates/pc-auth) | `pc-mcp-auth` | `#![forbid(unsafe_code)]` | OAuth 2.1 + PKCE S256 + DCR, kode pairing Crockford 2 menit, rotasi *refresh token*, LRU bearer cache, Fail2Ban (ban setelah 5 gagal), serta guard `Origin`/`Host` & anti-proxy header. |
| [`crates/pc-workspace`](crates/pc-workspace) | `pc-mcp-workspace` | `#![forbid(unsafe_code)]` | `WorkspaceJail` (validasi mount RO/RW, anti-traversal/junction/hardlink/ADS), `SecretGuard` (blokir `.env`, kunci SSH, profil browser Windows/Linux), indeks trigram, `glob`, checkpoint, dan atomic patch. |
| [`crates/pc-exec`](crates/pc-exec) | `pc-mcp-exec` | `#![forbid(unsafe_code)]` | Runner perintah terkendali (`powershell` di Windows, `sh` di Linux), `WarmPythonWorker` (`.venv\Scripts\python.exe`), `git` dengan flag pengaman (`no-ext-diff`), dan pembunuh pohon proses (`taskkill /T /F` / `killpg`). |
| [`crates/pc-computer`](crates/pc-computer) | `pc-mcp-computer` | `#![forbid(unsafe_code)]` | Abstraksi Computer Use (window, klik, ketik, observasi). Aktif di Linux saat `--enable-desktop`; pada Windows v1 sengaja **fail-closed** (`WindowsComputerUseUnavailable`). |
| [`crates/pc-mcp`](crates/pc-mcp) | `pc-mcp-server` | `#![forbid(unsafe_code)]` | Router JSON-RPC MCP (`2026-07-28` & `2025-11-25`), transport `stdio` & Streamable HTTP (`/mcp`, `/mcp/ro`, `/healthz`, `/oauth/*`), serta skema 16 core tools adaptif OS. |
| [`crates/pc-cli`](crates/pc-cli) | `pc-mcp` (`pc.exe`) | `#![forbid(unsafe_code)]` | Biner utama `pc` / `pc.exe`: parser CLI, daemon `up`, admin IPC (`127.0.0.1:43872`), TUI ANSI interaktif, kontroler Tailscale Funnel, `doctor`, dan generator unit `systemd` (Linux). |
| [`tests/`](tests) | `pc-integration-tests` | `#![forbid(unsafe_code)]` | Uji integrasi keamanan: `security_jail` (NTFS junction, hardlink, ADS, trailing dot), `oauth_security`, `computer_guard`, `mcp_gemini_compat`, dan `bench_tools`. |
| [`scripts/`](scripts) | — | — | Otomasi Windows & Linux: [`setup-windows-env.ps1`](scripts/setup-windows-env.ps1), [`install.ps1`](scripts/install.ps1), [`package-windows.ps1`](scripts/package-windows.ps1), [`orchestrate-wave.ps1`](scripts/orchestrate-wave.ps1), dan [`install.sh`](scripts/install.sh). |

---

## 16 Core Tools & Profil Keamanan

| Kategori | Tools |
| :--- | :--- |
| **Filesystem (Read)** | `workspace_info`, `fs_list`, `fs_read`, `fs_read_batch`, `fs_outline`, `fs_search`, `fs_glob` |
| **Filesystem (Write)** | `fs_edit`, `fs_write`, `fs_replace_batch`, `fs_move`, `fs_delete` |
| **Execution & Git** | `shell_run`, `python_run`, `git`, `exec_manage` |

- **Profil Keamanan (`--profile`):**
  - `ro`: hanya tool baca + `git` read-only (atau gunakan endpoint `/mcp/ro`).
  - `standard`: mengizinkan baca/tulis pada mount `:rw` dan `exec_run` allowlist; memblokir shell interaktif (`powershell`/`cmd`/`sh`).
  - `elevated`: mengizinkan seluruh 16 core tools termasuk `shell_run` dan `python_run` di dalam workspace.

---

## Cara Instalasi & Build

### 1. Instalasi di Windows 11 (Dari Source / Repo)

1. **Clone repositori:**
   ```powershell
   git clone https://github.com/rzarey/pc-mcp-windows.git
   cd pc-mcp-windows
   ```
2. **Pasang prasyarat (Rust `>= 1.85` `x86_64-pc-windows-msvc` + Visual Studio 2022 Build Tools C++):**
   - Jalankan pengecekan / instalasi otomatis:
     ```powershell
     powershell -NoProfile -ExecutionPolicy Bypass -File scripts\setup-windows-env.ps1 -CheckOnly
     ```
     *(Hilangkan `-CheckOnly` jika ingin skrip memasang Rust/Build Tools secara otomatis via `winget`.)*
3. **Instal `pc.exe` ke sistem & daftarkan ke Antigravity IDE:**
   ```powershell
   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\install.ps1 -ConfigureAntigravity
   ```
   Yang dilakukan installer:
   - Membangun rilis `pc.exe` (`cargo build --release -p pc-mcp --bin pc`).
   - Menyalin ke `%LOCALAPPDATA%\pc\bin\pc.exe` dan menambahkannya ke User `PATH`.
   - Membuat konfigurasi awal `%APPDATA%\pc\config.toml`.
   - Membuat backup lalu mendaftarkan server `"pc-mcp"` ke `%USERPROFILE%\.gemini\config\mcp_config.json`.
   - *Opsi berguna:* tambahkan `-SkipBuild` jika biner sudah di-build, `-AntigravityTransport http` untuk mode HTTP, atau `-Uninstall` untuk menghapus instalasi.
4. **(Opsional, untuk Google Gemini Apps / akses web jarak jauh) Pasang Tailscale Windows:**
   ```powershell
   winget install -e --id Tailscale.Tailscale --accept-package-agreements --accept-source-agreements
   ```

### 2. Instalasi Mode Portabel (Tanpa Install Rust / VC++ Redistributable)

1. **Di mesin build:** jalankan packager untuk membuat paket standalone (`+crt-static`):
   ```powershell
   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\package-windows.ps1
   ```
2. **Di PC Windows 10/11 mana pun:** salin folder `dist\pc-windows-x64\` (atau ekstrak `dist\pc-windows-x64.zip`), opsional salin `config.example.toml` menjadi `config.toml` di sebelah `pc.exe`, lalu jalankan **`Run-PC.bat`**.

### 3. Build Manual Cargo

```powershell
cargo build --release -p pc-mcp --bin pc
```

### 4. Instalasi di Linux

```bash
bash scripts/install.sh
pc install-service   # Opsional: pasang systemd user service
```

---

## Cara Pakai

### 1. Lokal via Antigravity IDE atau Gemini CLI (`stdio`, tanpa Tailscale)
- **Antigravity IDE:** setelah menjalankan `scripts\install.ps1 -ConfigureAntigravity`, cukup **restart Antigravity IDE** — tool `pc-mcp` otomatis aktif lewat `pc.exe stdio`.
- **Gemini CLI (`gemini`):** daftarkan di terminal:
  ```powershell
  gemini mcp add pc-mcp "$env:LOCALAPPDATA\pc\bin\pc.exe" stdio
  ```

### 2. Jarak Jauh via Google Gemini Apps (`gemini.google.com`) / ChatGPT
1. Pasang & login **Tailscale for Windows**, lalu aktifkan **MagicDNS** dan **Funnel** di Tailscale Admin Console.
2. Jalankan di Windows Terminal:
   ```powershell
   pc up --tunnel tailscale
   ```
3. Tekan **`[c]`** di TUI (atau `pc pair` di terminal lain) untuk mendapatkan kode pairing 2 menit (`XXXX-XXXX`).
4. Di **Google Gemini Apps → Konektor → + Kustom**, masukkan URL:
   `https://<nama-node>.ts.net/mcp` *(atau `/mcp/ro` untuk mode baca saja)*, pilih OAuth, lalu masukkan kode pairing saat diminta.

### 3. Menjalankan Daemon Lokal & Perintah CLI
```powershell
pc up --tunnel none                               # Jalankan daemon lokal + TUI interaktif
pc up --tunnel none --workspace "repo=D:\WORK:rw" # Mount folder proyek tertentu
pc up --no-tui --tunnel none                      # Jalankan headless tanpa TUI
pc tui                                            # Tempelkan TUI ke daemon yang sedang berjalan
pc status                                         # Cek status, port, dan workspace aktif
pc pair                                           # Terbitkan kode pairing 2 menit
pc doctor                                         # Diagnostik config, port, dan Tailscale
pc stop                                           # Hentikan daemon secara bersih
```

### 4. Kontrol TUI
- **`[Tab]` / `[←→]` / `[1-9]` / Klik tab:** Pindah tab log konektor (`All`, `Gemini`, `ChatGPT`, `Codex`, `Claude`, `OAuth`)
- **`Klik` / `[Enter]` / `[Space]`:** Buka/tutup detail argumen & output pada baris log
- **`[v]`:** Mode verbose semua log · **`[x]`:** Bersihkan tampilan log
- **`[c]`:** Buat kode pairing OAuth 2 menit
- **`[p]` / `[k]`:** Jeda darurat operasi tulis / matikan computer-use
- **`[i]` / `[?]`:** Buka panel info endpoint & workspace / bantuan shortcut
- **`[/]`:** Kotak perintah (`/info`, `/pair`, `/filter <nama|all>`, `/verbose`, `/clear`, `/quit`)
- **`[t]` / `[r]` / `[q]`:** Toggle Tailscale Funnel / cabut seluruh sesi OAuth / keluar bersih

### 5. Contoh Konfigurasi (`%APPDATA%\pc\config.toml` atau `config.toml` Portabel)
> Gunakan backslash ganda (`\\`) pada path Windows di dalam file TOML.

```toml
listen_mcp = "127.0.0.1:43871"
listen_admin = "127.0.0.1:43872"
# public_origin = "https://your-host.your-tailnet.ts.net"

profile = "elevated"
computer_scope = "act"
data_dir = "C:\\Users\\NamaAnda\\AppData\\Local\\pc"

enable_desktop = false
coalesce_text_blocks = true
omit_structured_content_for_web = true
exec_allowlist = ["*"]

[[workspaces]]
alias = "work"
path = "D:\\WORK"
mode = "rw"
```

---

## Verifikasi Pengembang

```powershell
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

---

## Lisensi

MIT © [IRedDragonICY](https://github.com/IRedDragonICY) (proyek hulu [`IRedDragonICY/pc-mcp`](https://github.com/IRedDragonICY/pc-mcp)).
