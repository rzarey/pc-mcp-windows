# pc-mcp (`pc`)

**English** | [Bahasa Indonesia](README.id.md) | [简体中文](README.zh-CN.md)

`pc-mcp` is a zero-runtime Rust MCP (Model Context Protocol) bridge for Windows 11 (`x86_64-pc-windows-msvc`) and Linux. It connects AI clients such as Google Gemini Apps, Antigravity IDE, Gemini CLI, ChatGPT Custom MCP, Codex, and Claude to your local machine over `stdio` or HTTPS (via Tailscale Funnel and OAuth 2.1).

The standalone Windows binary (`pc.exe`) builds to 1.99 MB with static CRT (`+crt-static`), uses no async runtime (`tokio`, `hyper`, `axum`, `tower`, or `tracing`), and depends only on built-in Windows system DLLs. All `unsafe` OS calls stay inside `pc-mcp-metal`; the other 7 workspace crates enforce `#![forbid(unsafe_code)]`.

## What this project does

Cloud AI assistants and local IDE agents need controlled access to read code, edit files, and run commands without exposing the rest of the operating system. `pc-mcp` exposes 16 core tools inside explicitly mounted workspaces and enforces filesystem, process, and network boundaries:

- Confines file operations to mounted directories (`WorkspaceJail`) and blocks path traversal (`..`), symlinks, NTFS directory junctions, hardlinks with `nlink > 1`, Alternate Data Streams (`::$DATA`), trailing dots or spaces, and reserved DOS device names.
- Blocks access to sensitive paths and credentials (`SecretGuard`), including `.env`, SSH keys, and Windows or Linux browser profile stores, while redacting secrets in logs and command output.
- Supports local `stdio` transport (no daemon or tunnel required), private tailnet HTTPS (`--tunnel tailscale-serve`), and public Streamable HTTP with OAuth 2.1, PKCE S256, Dynamic Client Registration (DCR), 2-minute Crockford pairing codes, Fail2Ban lockout, and Tailscale Funnel (`--tunnel tailscale`).
- Provides a live ANSI terminal dashboard (`pc tui`) showing per-connector traffic (`Gemini`, `ChatGPT`, `Codex`, `Claude`, `OAuth`), expandable tool arguments and output, instant write pause (`[p]`), one-key file checkpoint undo (`[u]` / `/undo`), and session revocation (`[r]`).
- Ships an official Antigravity Desktop plugin ([`plugins/pc-mcp`](plugins/pc-mcp)) backed by `pc panel`, a pure-Rust MCP App UI (`ui://pc-mcp/control-panel.html`) for managing daemon status, Tailscale Serve/Funnel, pairing codes, write pause, and file checkpoints inside Antigravity Desktop.

## How it works

### Architecture and transport paths

```mermaid
flowchart LR
    subgraph Clients["AI Clients"]
        GWeb["Google Gemini Apps (Web)"]
        AGY["Antigravity IDE / Gemini CLI"]
        Other["ChatGPT / Codex / Claude"]
    end

    subgraph Transport["Transport and Auth"]
        TS["Tailscale Funnel (HTTPS :443 -> :43871)"]
        Stdio["Local stdio Pipe"]
        Auth["pc-auth (OAuth 2.1, PKCE, Pairing, Fail2Ban)"]
    end

    subgraph Server["pc-mcp Server (pc.exe)"]
        MCP["pc-mcp Router (/mcp, /mcp/ro, /oauth/*, /healthz)"]
        TUI["pc-cli and Live TUI (Admin Loopback :43872)"]
        WS["pc-workspace (Jail, SecretGuard, Trigram SIMD)"]
        EX["pc-exec (PowerShell, Python, Git)"]
        COMP["pc-computer (Linux GUI / Fail-Closed on Windows v1)"]
    end

    subgraph Metal["pc-metal (Isolated unsafe Layer)"]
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

### Pairing and tool execution flow (Google Gemini Apps / remote MCP)

```mermaid
sequenceDiagram
    actor User as User (Windows Terminal)
    participant PC as pc.exe (TUI + HTTP + Admin)
    participant TS as Tailscale Funnel
    participant Gemini as Google Gemini Apps

    User->>PC: Run `pc up --tunnel tailscale`
    PC->>TS: Start Funnel (https://<node>.ts.net -> 127.0.0.1:43871)
    User->>PC: Press [c] or run `pc pair`
    PC-->>User: Issue 2-minute pairing code (BCryptGenRandom)

    Gemini->>TS: GET /.well-known/oauth-authorization-server
    TS-->>Gemini: OAuth 2.1 metadata
    Gemini->>TS: POST /oauth/register (DCR)
    TS-->>Gemini: Dynamic client_id
    User->>PC: Approve OAuth in browser with pairing code
    Gemini->>TS: POST /oauth/token (PKCE S256)
    TS-->>Gemini: Bearer access token

    Gemini->>TS: POST /mcp (tools/call: fs_search / shell_run)
    TS->>PC: Verify bearer token, profile, and WorkspaceJail
    PC->>PC: Execute tool, redact secrets, log to TUI and audit file
    PC-->>Gemini: Tool response (text-coalesced for web clients)
```

## Repository structure

The Cargo workspace (`edition = "2024"`, `rust-version = "1.85"`) consists of 8 crates, an integration test package, benchmarks, and platform scripts:

| Path | Package | `unsafe` | Responsibility |
| :--- | :--- | :--- | :--- |
| [`crates/pc-metal`](crates/pc-metal) | `pc-mcp-metal` | Isolated here | Bare-metal OS primitives: `BCryptGenRandom` / `getrandom`, `WaitForMultipleObjects` + `WSAEventSelect` / `epoll`, `SafeDir` (NTFS checks / `openat2`), Win32 `ConsoleRawGuard`, mmap, and SIMD scanning. |
| [`crates/pc-core`](crates/pc-core) | `pc-mcp-core` | Forbidden | `PcConfig`, `mini_toml` parser, `mini_http` HTTP/1.1 server, `ShutdownSignal`, atomic `StateStore`, and `AuditLogger` with secret redaction. |
| [`crates/pc-auth`](crates/pc-auth) | `pc-mcp-auth` | Forbidden | OAuth 2.1, PKCE S256, DCR, 2-minute Crockford pairing codes, refresh token rotation, LRU bearer cache, Fail2Ban, and `Origin`/`Host` validation. |
| [`crates/pc-workspace`](crates/pc-workspace) | `pc-mcp-workspace` | Forbidden | `WorkspaceJail`, `SecretGuard`, trigram inverted index, SIMD search, glob/gitignore filtering, checkpoints, and atomic file edits. |
| [`crates/pc-exec`](crates/pc-exec) | `pc-mcp-exec` | Forbidden | Command execution (`powershell` on Windows, `sh` on Linux), `WarmPythonWorker`, hardened `git` wrappers, secret redaction, and process-tree cleanup (`taskkill /T /F` / `killpg`). |
| [`crates/pc-computer`](crates/pc-computer) | `pc-mcp-computer` | Forbidden | Desktop computer-use controls (enabled on Linux with `--enable-desktop`; intentionally fail-closed on Windows v1 via `WindowsComputerUseUnavailable`). |
| [`crates/pc-mcp`](crates/pc-mcp) | `pc-mcp-server` | Forbidden | MCP JSON-RPC router (`2026-07-28` and `2025-11-25`), `stdio` and Streamable HTTP transports (`/mcp`, `/mcp/ro`, `/healthz`, `/oauth/*`), and OS-aware tool schemas. |
| [`crates/pc-cli`](crates/pc-cli) | `pc-mcp` (`pc.exe`) | Forbidden | CLI binary, `up` daemon, `panel` MCP App UI server, loopback admin IPC (`127.0.0.1:43872`), ANSI TUI, Tailscale Serve/Funnel controller, `doctor`, and Linux `systemd` unit generator. |
| [`plugins/pc-mcp`](plugins/pc-mcp) | Antigravity Plugin | N/A | Official Antigravity Desktop plugin bundle (`plugin.json`, `mcp_config.json`, `assets/logo.svg`) that launches `pc.exe panel` for the `PC-MCP Control` panel. |
| [`tests/`](tests) | `pc-integration-tests` | Forbidden | Integration tests covering `security_jail` (NTFS junction, hardlink, ADS, trailing dot), `oauth_security`, `computer_guard`, `mcp_gemini_compat`, and `bench_tools`. |
| [`scripts/`](scripts) | N/A | N/A | Setup, installer, and packaging scripts: [`setup-windows-env.ps1`](scripts/setup-windows-env.ps1), [`install.ps1`](scripts/install.ps1), [`package-windows.ps1`](scripts/package-windows.ps1), and [`install.sh`](scripts/install.sh). |

## Built-in core tools (16)

| Category | Tools |
| :--- | :--- |
| Filesystem (Read) | `workspace_info`, `fs_list`, `fs_read`, `fs_read_batch`, `fs_outline`, `fs_search`, `fs_glob` |
| Filesystem (Write) | `fs_edit`, `fs_write`, `fs_replace_batch`, `fs_move`, `fs_delete` |
| Execution and Git | `shell_run`, `python_run`, `git`, `exec_manage` (supports `tail` with line count and filter) |

Optional extended tools (`--enable-all-tools`):
- `checkpoint` (`list`, `diff`, `restore`, `undo_latest`): inspect and roll back automatic pre-write file snapshots stored under `<data_dir>/checkpoints/`.
- `workspace_diagnostics`: run bounded compiler or syntax checks (`auto`, `cargo`, `tsc`, `python`) inside a mounted workspace and return structured error and warning counts.

Security profiles (`--profile`):
- `ro`: read-only workspace tools and read-only `git` subcommands (or connect to `/mcp/ro`).
- `standard`: read/write tools on `:rw` mounts and allowlisted binaries; blocks interactive shells (`powershell`, `cmd`, `sh`).
- `elevated`: all 16 core tools inside mounted workspaces, including `shell_run` and `python_run`.

## Installation and build

### 1. Prebuilt portable release (Windows 10/11, no Rust required)

1. Download `pc-windows-x64.zip` from [GitHub Releases](https://github.com/rzarey/pc-mcp-windows/releases).
2. Extract the archive to any folder.
3. Optional: copy `config.example.toml` to `config.toml` in the same folder to customize ports, `data_dir`, or workspaces. Without a local `config.toml`, `pc.exe` creates and uses `%APPDATA%\pc\config.toml`.
4. Double-click `Run-PC.bat` or run `pc.exe up --tunnel none` in Windows Terminal.

### 2. Build and install from source (Windows 11)

1. Clone the repository:
   ```powershell
   git clone https://github.com/rzarey/pc-mcp-windows.git
   cd pc-mcp-windows
   ```
2. Check or install prerequisites (Rust `>= 1.85` `x86_64-pc-windows-msvc` and Visual Studio 2022 C++ Build Tools):
   ```powershell
   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\setup-windows-env.ps1 -CheckOnly
   ```
   Omit `-CheckOnly` to install missing components via `winget`.
3. Build, install to `%LOCALAPPDATA%\pc\bin\pc.exe`, update user `PATH`, create `%APPDATA%\pc\config.toml`, and install the Antigravity Desktop plugin (`PC-MCP Control`) to `%USERPROFILE%\.gemini\config\plugins\pc-mcp`:
   ```powershell
   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\install.ps1 -ConfigureAntigravity
   ```
   Optional flags: `-SkipBuild`, `-RegisterAntigravityMcp` (opt-in if you also want `pc-mcp` workspace tools in `mcp_config.json`), `-AntigravityTransport http`, `-Uninstall`.
4. Build a standalone static-CRT portable package into `dist\pc-windows-x64\` and `dist\pc-windows-x64.zip`:
   ```powershell
   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\package-windows.ps1
   ```
5. Optional, for remote HTTPS access from Google Gemini Apps:
   ```powershell
   winget install -e --id Tailscale.Tailscale --accept-package-agreements --accept-source-agreements
   ```

### 3. Linux installation

```bash
bash scripts/install.sh
pc install-service
```

## Usage

### Local clients (`stdio` and Antigravity Desktop plugin, no Tailscale required)

- Antigravity Desktop: after running `scripts\install.ps1 -ConfigureAntigravity`, restart Antigravity Desktop to load the **PC-MCP Control** plugin (`pc.exe panel`) without duplicating Antigravity's built-in local workspace tools. Pass `-RegisterAntigravityMcp` only if you also want `pc.exe stdio` in `mcp_config.json`.
- Gemini CLI:
  ```powershell
  gemini mcp add pc-mcp "$env:LOCALAPPDATA\pc\bin\pc.exe" stdio
  ```

### Google Gemini Apps (Web) via Tailscale Funnel

1. Install and sign in to Tailscale for Windows, then enable MagicDNS and Funnel in your Tailscale Admin Console.
2. Start `pc` in Windows Terminal:
   ```powershell
   pc up --tunnel tailscale
   ```
3. Press `[c]` in the TUI (or run `pc pair` in another terminal) to generate a 2-minute pairing code.
4. In Google Gemini Apps, go to Connectors, add a custom MCP server at `https://<your-node>.ts.net/mcp` (or `/mcp/ro` for read-only), choose OAuth, and enter the pairing code when prompted.

### Common CLI commands

```powershell
pc up --tunnel none                               # Local HTTP daemon + interactive TUI
pc up --tunnel tailscale-serve                    # Private tailnet HTTPS (Serve)
pc up --tunnel tailscale                          # Public HTTPS (Funnel) for Gemini Web
pc up --tunnel none --workspace "repo=D:\WORK:rw" # Mount a specific directory
pc up --no-tui --tunnel none                      # Headless local daemon
pc panel                                          # Run Antigravity MCP App UI server over stdio
pc tui                                            # Attach TUI to a running daemon
pc status                                         # Show active ports, profile, and workspaces
pc pair                                           # Issue a 2-minute pairing code
pc doctor                                         # Check config, ports, and Tailscale
pc stop                                           # Stop the running daemon cleanly
```

### TUI keyboard and mouse controls

- `[Tab]`, `[←→]`, `[1-9]`, or click a tab: switch connector views (`All`, `Gemini`, `ChatGPT`, `Codex`, `Claude`, `OAuth`).
- Click a row, `[Enter]`, or `[Space]`: expand or collapse tool arguments and output.
- `[v]`: toggle verbose mode; `[x]`: clear log view.
- `[c]`: issue a 2-minute OAuth pairing code.
- `[p]`: pause or resume workspace writes; `[u]` or `/undo`: undo the latest file checkpoint; `[k]`: toggle computer-use kill switch.
- `[i]` / `[?]`: toggle endpoint info drawer or help overlay; `[/]`: slash command bar.
- `[t]` / `[r]` / `[q]`: toggle Tailscale Funnel, revoke all OAuth sessions, or quit.

### Configuration example (`%APPDATA%\pc\config.toml`)

Use double backslashes (`\\`) for Windows paths in TOML:

```toml
listen_mcp = "127.0.0.1:43871"
listen_admin = "127.0.0.1:43872"
# public_origin = "https://your-host.your-tailnet.ts.net"

profile = "elevated"
computer_scope = "act"
data_dir = "C:\\Users\\YourName\\AppData\\Local\\pc"

enable_desktop = false
coalesce_text_blocks = true
omit_structured_content_for_web = true
exec_allowlist = ["*"]

[[workspaces]]
alias = "work"
path = "D:\\WORK"
mode = "rw"
```

## Verification

Verified on Windows 11 (`x86_64-pc-windows-msvc`, `rustc 1.100.1`): `cargo clippy --workspace --all-targets -- -D warnings` exits 0 and `cargo test --workspace` passes 238 tests (0 failed, 1 ignored benchmark).

```powershell
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## License

MIT. Upstream project: [IRedDragonICY/pc-mcp](https://github.com/IRedDragonICY/pc-mcp).
