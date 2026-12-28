# pc-mcp (`pc`)

[English](README.md) | **Bahasa Indonesia** | [简体中文](README.zh-CN.md)

`pc-mcp` adalah jembatan MCP (Model Context Protocol) berbahasa Rust tanpa runtime asinkron tambahan untuk Windows 11 (`x86_64-pc-windows-msvc`) dan Linux. Aplikasi ini menghubungkan klien AI seperti Google Gemini Apps, Antigravity IDE, Gemini CLI, ChatGPT Custom MCP, Codex, dan Claude ke komputer lokal Anda melalui `stdio` atau HTTPS (lewat Tailscale Funnel dan OAuth 2.1).

Biner Windows mandiri (`pc.exe`) berukuran 1,99 MB dengan static CRT (`+crt-static`), tidak memakai `tokio`, `hyper`, `axum`, `tower`, maupun `tracing`, dan hanya bergantung pada DLL sistem bawaan Windows. Seluruh kode `unsafe` untuk panggilan OS diisolasi di `pc-mcp-metal`; 7 crate lainnya menerapkan `#![forbid(unsafe_code)]`.

## Fungsi proyek ini

Asisten AI di cloud maupun agen IDE lokal membutuhkan akses terkendali untuk membaca kode, mengedit file, dan menjalankan perintah tanpa membuka seluruh sistem operasi. `pc-mcp` menyediakan 16 core tools di dalam direktori workspace yang Anda izinkan, disertai pembatasan filesystem, proses, dan jaringan:

- Membatasi operasi file hanya di dalam direktori yang di-mount (`WorkspaceJail`) serta menolak path traversal (`..`), symlink, NTFS directory junction, hardlink dengan `nlink > 1`, Alternate Data Streams (`::$DATA`), titik atau spasi di akhir nama file, dan nama perangkat DOS terlarang.
- Memblokir akses ke jalur dan kredensial sensitif (`SecretGuard`), termasuk `.env`, kunci SSH, serta profil browser Windows dan Linux, sekaligus menyamarkan token atau rahasia pada log dan output perintah.
- Mendukung transport lokal `stdio` (tanpa daemon atau tunnel), HTTPS privat dalam tailnet (`--tunnel tailscale-serve`), serta Streamable HTTP publik dengan OAuth 2.1, PKCE S256, Dynamic Client Registration (DCR), kode pairing Crockford 2 menit, Fail2Ban, dan Tailscale Funnel (`--tunnel tailscale`).
- Menyediakan dashboard terminal ANSI langsung (`pc tui`) yang menampilkan trafik per konektor (`Gemini`, `ChatGPT`, `Codex`, `Claude`, `OAuth`), detail argumen dan output yang bisa dibuka-tutup, jeda tulis instan (`[p]`), undo checkpoint file satu tombol (`[u]` / `/undo`), serta pencabutan sesi (`[r]`).
- Menyertakan plugin resmi Antigravity Desktop ([`plugins/pc-mcp`](plugins/pc-mcp)) berbasis `pc panel`, yaitu MCP App UI murni Rust (`ui://pc-mcp/control-panel.html`) untuk memantau status daemon, mengganti mode Tailscale Serve/Funnel, menerbitkan kode pairing, menjeda penulisan, dan memulihkan checkpoint file langsung di dalam Antigravity Desktop.

## Cara kerja

### Arsitektur dan jalur transport

```mermaid
flowchart LR
    subgraph Clients["Klien AI"]
        GWeb["Google Gemini Apps (Web)"]
        AGY["Antigravity IDE / Gemini CLI"]
        Other["ChatGPT / Codex / Claude"]
    end

    subgraph Transport["Transport dan Autentikasi"]
        TS["Tailscale Funnel (HTTPS :443 -> :43871)"]
        Stdio["Local stdio Pipe"]
        Auth["pc-auth (OAuth 2.1, PKCE, Pairing, Fail2Ban)"]
    end

    subgraph Server["pc-mcp Server (pc.exe)"]
        MCP["pc-mcp Router (/mcp, /mcp/ro, /oauth/*, /healthz)"]
        TUI["pc-cli dan Live TUI (Admin Loopback :43872)"]
        WS["pc-workspace (Jail, SecretGuard, Trigram SIMD)"]
        EX["pc-exec (PowerShell, Python, Git)"]
        COMP["pc-computer (Linux GUI / Fail-Closed di Windows v1)"]
    end

    subgraph Metal["pc-metal (Lapisan unsafe Terisolasi)"]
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

### Alur pairing dan eksekusi tool (Google Gemini Apps / MCP jarak jauh)

```mermaid
sequenceDiagram
    actor User as Pengguna (Windows Terminal)
    participant PC as pc.exe (TUI + HTTP + Admin)
    participant TS as Tailscale Funnel
    participant Gemini as Google Gemini Apps

    User->>PC: Jalankan `pc up --tunnel tailscale`
    PC->>TS: Aktifkan Funnel (https://<node>.ts.net -> 127.0.0.1:43871)
    User->>PC: Tekan [c] atau jalankan `pc pair`
    PC-->>User: Terbitkan kode pairing 2 menit (BCryptGenRandom)

    Gemini->>TS: GET /.well-known/oauth-authorization-server
    TS-->>Gemini: Metadata OAuth 2.1
    Gemini->>TS: POST /oauth/register (DCR)
    TS-->>Gemini: client_id dinamis
    User->>PC: Setujui OAuth di browser dengan kode pairing
    Gemini->>TS: POST /oauth/token (PKCE S256)
    TS-->>Gemini: Bearer access token

    Gemini->>TS: POST /mcp (tools/call: fs_search / shell_run)
    TS->>PC: Verifikasi bearer token, profil, dan WorkspaceJail
    PC->>PC: Eksekusi tool, redaksi rahasia, catat ke TUI dan audit log
    PC-->>Gemini: Hasil tool (text-coalesced untuk klien web)
```

## Struktur repositori

Workspace Cargo (`edition = "2024"`, `rust-version = "1.85"`) terdiri dari 8 crate, paket uji integrasi, benchmark, dan skrip platform:

| Jalur | Paket | `unsafe` | Tanggung jawab |
| :--- | :--- | :--- | :--- |
| [`crates/pc-metal`](crates/pc-metal) | `pc-mcp-metal` | Terisolasi di sini | Primitif OS tingkat rendah: `BCryptGenRandom` / `getrandom`, `WaitForMultipleObjects` + `WSAEventSelect` / `epoll`, `SafeDir` (validasi NTFS / `openat2`), Win32 `ConsoleRawGuard`, mmap, dan pemindaian SIMD. |
| [`crates/pc-core`](crates/pc-core) | `pc-mcp-core` | Dilarang | `PcConfig`, parser `mini_toml`, server HTTP/1.1 `mini_http`, `ShutdownSignal`, `StateStore` atomik, dan `AuditLogger` dengan redaksi rahasia. |
| [`crates/pc-auth`](crates/pc-auth) | `pc-mcp-auth` | Dilarang | OAuth 2.1, PKCE S256, DCR, kode pairing Crockford 2 menit, rotasi refresh token, LRU bearer cache, Fail2Ban, dan validasi `Origin`/`Host`. |
| [`crates/pc-workspace`](crates/pc-workspace) | `pc-mcp-workspace` | Dilarang | `WorkspaceJail`, `SecretGuard`, indeks trigram terbalik, pencarian SIMD, filter glob/gitignore, checkpoint, dan edit file atomik. |
| [`crates/pc-exec`](crates/pc-exec) | `pc-mcp-exec` | Dilarang | Eksekusi perintah (`powershell` di Windows, `sh` di Linux), `WarmPythonWorker`, pembungkus `git` dengan flag pengaman, redaksi rahasia, dan penghentian pohon proses (`taskkill /T /F` / `killpg`). |
| [`crates/pc-computer`](crates/pc-computer) | `pc-mcp-computer` | Dilarang | Kontrol computer-use desktop (aktif di Linux dengan `--enable-desktop`; pada Windows v1 sengaja fail-closed melalui `WindowsComputerUseUnavailable`). |
| [`crates/pc-mcp`](crates/pc-mcp) | `pc-mcp-server` | Dilarang | Router JSON-RPC MCP (`2026-07-28` dan `2025-11-25`), transport `stdio` dan Streamable HTTP (`/mcp`, `/mcp/ro`, `/healthz`, `/oauth/*`), serta skema tool adaptif OS. |
| [`crates/pc-cli`](crates/pc-cli) | `pc-mcp` (`pc.exe`) | Dilarang | Biner CLI, daemon `up`, server MCP App UI `panel`, admin IPC loopback (`127.0.0.1:43872`), TUI ANSI, kontroler Tailscale Serve/Funnel, `doctor`, dan generator unit `systemd` Linux. |
| [`plugins/pc-mcp`](plugins/pc-mcp) | Plugin Antigravity | N/A | Paket plugin resmi Antigravity Desktop (`plugin.json`, `mcp_config.json`, `assets/logo.svg`) yang menjalankan `pc.exe panel` untuk panel `PC-MCP Control`. |
| [`tests/`](tests) | `pc-integration-tests` | Dilarang | Uji integrasi `security_jail` (NTFS junction, hardlink, ADS, trailing dot), `oauth_security`, `computer_guard`, `mcp_gemini_compat`, dan `bench_tools`. |
| [`scripts/`](scripts) | N/A | N/A | Skrip setup, instalasi, dan packaging: [`setup-windows-env.ps1`](scripts/setup-windows-env.ps1), [`install.ps1`](scripts/install.ps1), [`package-windows.ps1`](scripts/package-windows.ps1), dan [`install.sh`](scripts/install.sh). |

## 16 core tools bawaan

| Kategori | Tools |
| :--- | :--- |
| Filesystem (Baca) | `workspace_info`, `fs_list`, `fs_read`, `fs_read_batch`, `fs_outline`, `fs_search`, `fs_glob` |
| Filesystem (Tulis) | `fs_edit`, `fs_write`, `fs_replace_batch`, `fs_move`, `fs_delete` |
| Eksekusi dan Git | `shell_run`, `python_run`, `git`, `exec_manage` (mendukung aksi `tail` dengan jumlah baris dan filter) |

Tool tambahan opsional (`--enable-all-tools`):
- `checkpoint` (`list`, `diff`, `restore`, `undo_latest`): memeriksa dan memulihkan snapshot file otomatis sebelum penulisan di `<data_dir>/checkpoints/`.
- `workspace_diagnostics`: menjalankan pemeriksaan compiler atau sintaks (`auto`, `cargo`, `tsc`, `python`) di dalam workspace dengan ringkasan jumlah error dan warning.

Profil keamanan (`--profile`):
- `ro`: hanya tool baca dan subcommand `git` read-only (atau gunakan endpoint `/mcp/ro`).
- `standard`: mengizinkan baca dan tulis pada mount `:rw` serta biner dalam allowlist; memblokir shell interaktif (`powershell`, `cmd`, `sh`).
- `elevated`: mengizinkan seluruh 16 core tools di dalam workspace yang di-mount, termasuk `shell_run` dan `python_run`.

## Instalasi dan build

### 1. Rilis portabel siap pakai (Windows 10/11, tanpa Rust)

1. Unduh `pc-windows-x64.zip` dari [GitHub Releases](https://github.com/rzarey/pc-mcp-windows/releases).
2. Ekstrak arsip ke folder mana saja.
3. Opsional: salin `config.example.toml` menjadi `config.toml` di folder yang sama untuk mengatur port, `data_dir`, atau workspace. Tanpa `config.toml` lokal, `pc.exe` membuat dan memakai `%APPDATA%\pc\config.toml`.
4. Klik ganda `Run-PC.bat` atau jalankan `pc.exe up --tunnel none` di Windows Terminal.

### 2. Build dan instal dari source (Windows 11)

1. Clone repositori:
   ```powershell
   git clone https://github.com/rzarey/pc-mcp-windows.git
   cd pc-mcp-windows
   ```
2. Periksa atau pasang prasyarat (Rust `>= 1.85` `x86_64-pc-windows-msvc` dan Visual Studio 2022 C++ Build Tools):
   ```powershell
   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\setup-windows-env.ps1 -CheckOnly
   ```
   Hilangkan `-CheckOnly` untuk memasang komponen yang belum ada lewat `winget`.
3. Build, instal ke `%LOCALAPPDATA%\pc\bin\pc.exe`, perbarui User `PATH`, buat `%APPDATA%\pc\config.toml`, dan pasang plugin Antigravity Desktop (`PC-MCP Control`) ke `%USERPROFILE%\.gemini\config\plugins\pc-mcp`:
   ```powershell
   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\install.ps1 -ConfigureAntigravity
   ```
   Flag opsional: `-SkipBuild`, `-RegisterAntigravityMcp` (opsional jika ingin ikut mendaftarkan tool workspace `pc-mcp` ke `mcp_config.json`), `-AntigravityTransport http`, `-Uninstall`.
4. Buat paket portabel static-CRT ke `dist\pc-windows-x64\` dan `dist\pc-windows-x64.zip`:
   ```powershell
   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\package-windows.ps1
   ```
5. Opsional, untuk akses HTTPS jarak jauh dari Google Gemini Apps:
   ```powershell
   winget install -e --id Tailscale.Tailscale --accept-package-agreements --accept-source-agreements
   ```

### 3. Instalasi di Linux

```bash
bash scripts/install.sh
pc install-service
```

## Cara pakai

### Klien lokal (`stdio` dan plugin Antigravity Desktop, tanpa Tailscale)

- Antigravity Desktop: setelah menjalankan `scripts\install.ps1 -ConfigureAntigravity`, restart Antigravity Desktop untuk memuat plugin **PC-MCP Control** (`pc.exe panel`) tanpa menduplikasi tool lokal bawaan Antigravity. Tambahkan `-RegisterAntigravityMcp` hanya jika Anda tetap ingin mendaftarkan `pc.exe stdio` ke `mcp_config.json`.
- Gemini CLI:
  ```powershell
  gemini mcp add pc-mcp "$env:LOCALAPPDATA\pc\bin\pc.exe" stdio
  ```

### Google Gemini Apps (Web) lewat Tailscale Funnel

1. Pasang dan login ke Tailscale for Windows, lalu aktifkan MagicDNS dan Funnel di Tailscale Admin Console.
2. Jalankan `pc` di Windows Terminal:
   ```powershell
   pc up --tunnel tailscale
   ```
3. Tekan `[c]` di TUI (atau jalankan `pc pair` di terminal lain) untuk menerbitkan kode pairing 2 menit.
4. Di Google Gemini Apps, buka Konektor, tambahkan server MCP kustom dengan URL `https://<node-anda>.ts.net/mcp` (atau `/mcp/ro` untuk mode baca saja), pilih OAuth, lalu masukkan kode pairing saat diminta.

### Perintah CLI harian

```powershell
pc up --tunnel none                               # Daemon HTTP lokal + TUI interaktif
pc up --tunnel tailscale-serve                    # HTTPS privat dalam tailnet (Serve)
pc up --tunnel tailscale                          # HTTPS publik (Funnel) untuk Gemini Web
pc up --tunnel none --workspace "repo=D:\WORK:rw" # Mount folder proyek tertentu
pc up --no-tui --tunnel none                      # Daemon lokal tanpa TUI
pc panel                                          # Jalankan server MCP App UI Antigravity lewat stdio
pc tui                                            # Tempelkan TUI ke daemon yang berjalan
pc status                                         # Tampilkan port, profil, dan workspace aktif
pc pair                                           # Terbitkan kode pairing 2 menit
pc doctor                                         # Cek config, port, dan Tailscale
pc stop                                           # Hentikan daemon dengan bersih
```

### Kontrol keyboard dan mouse pada TUI

- `[Tab]`, `[←→]`, `[1-9]`, atau klik tab: berpindah antar konektor (`All`, `Gemini`, `ChatGPT`, `Codex`, `Claude`, `OAuth`).
- Klik baris, `[Enter]`, atau `[Space]`: membuka atau menutup detail argumen dan output tool.
- `[v]`: ubah mode verbose; `[x]`: bersihkan tampilan log.
- `[c]`: terbitkan kode pairing OAuth 2 menit.
- `[p]`: jeda atau lanjutkan operasi tulis workspace; `[u]` atau `/undo`: pulihkan checkpoint file terakhir; `[k]`: matikan atau aktifkan kill switch computer-use.
- `[i]` / `[?]`: buka panel info endpoint atau bantuan pintasan; `[/]`: kotak perintah slash.
- `[t]` / `[r]` / `[q]`: ubah status Tailscale Funnel, cabut semua sesi OAuth, atau keluar.

### Contoh konfigurasi (`%APPDATA%\pc\config.toml`)

Gunakan backslash ganda (`\\`) untuk path Windows di dalam TOML:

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

## Verifikasi

Terverifikasi di Windows 11 (`x86_64-pc-windows-msvc`, `rustc 1.100.1`): `cargo clippy --workspace --all-targets -- -D warnings` keluar dengan kode 0 dan `cargo test --workspace` meluluskan 238 test (0 gagal, 1 benchmark diabaikan).

```powershell
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Lisensi

MIT. Proyek hulu: [IRedDragonICY/pc-mcp](https://github.com/IRedDragonICY/pc-mcp).
