# pc-mcp (`pc`)

[English](README.md) | [Bahasa Indonesia](README.id.md) | **简体中文**

`pc-mcp` 是一个基于 Rust 的零运行时 MCP（Model Context Protocol）本地桥接服务，原生支持 Windows 11（`x86_64-pc-windows-msvc`）与 Linux。它通过 `stdio` 或 HTTPS（Tailscale Funnel + OAuth 2.1）将 Google Gemini Apps、Antigravity IDE、Gemini CLI、ChatGPT Custom MCP、Codex 与 Claude 连接到你的本地电脑。

Windows 独立便携版（`pc.exe`）使用静态 CRT（`+crt-static`）构建，体积为 1.99 MB，不依赖 `tokio`、`hyper`、`axum`、`tower` 或 `tracing`，仅链接 Windows 系统自带 DLL。所有 `unsafe` 系统调用均隔离在 `pc-mcp-metal` 中，其余 7 个 crate 均强制开启 `#![forbid(unsafe_code)]`。

## 项目用途

云端 AI 助手和本地 IDE 代理需要在不暴露整个操作系统的前提下读取代码、修改文件并执行命令。`pc-mcp` 仅在明确挂载的工作区目录内提供 16 个核心工具，并实施文件系统、进程与网络隔离：

- 通过 `WorkspaceJail` 将文件操作限制在挂载目录内，拦截路径穿越（`..`）、符号链接、NTFS 目录联接（Junction）、`nlink > 1` 的硬链接、备用数据流（`::$DATA`）、末尾点号或空格以及 DOS 保留设备名。
- 通过 `SecretGuard` 禁止访问 `.env`、SSH 密钥以及 Windows/Linux 浏览器凭据目录，并在日志与命令输出中自动脱敏。
- 支持本地 `stdio` 传输（无需守护进程或隧道）、私有 Tailnet HTTPS（`--tunnel tailscale-serve`）以及公网 Streamable HTTP（OAuth 2.1、PKCE S256、动态客户端注册 DCR、2 分钟 Crockford 配对码、Fail2Ban 与 Tailscale Funnel `--tunnel tailscale`）。
- 内置实时 ANSI 终端面板（`pc tui`），按客户端标签页（`Gemini`、`ChatGPT`、`Codex`、`Claude`、`OAuth`）查看调用记录，支持展开参数和输出、一键暂停写入（`[p]`）、一键撤销最近文件快照（`[u]` / `/undo`）与吊销会话（`[r]`）。
- 附带官方 Antigravity Desktop 插件（[`plugins/pc-mcp`](plugins/pc-mcp)），由纯 Rust 的 `pc panel` MCP App UI（`ui://pc-mcp/control-panel.html`）驱动，可在桌面端直接管理守护进程状态、Tailscale Serve/Funnel 切换、配对码、写入暂停与文件快照回滚。

## 工作原理

### 架构与传输路径

```mermaid
flowchart LR
    subgraph Clients["AI 客户端"]
        GWeb["Google Gemini Apps (Web)"]
        AGY["Antigravity IDE / Gemini CLI"]
        Other["ChatGPT / Codex / Claude"]
    end

    subgraph Transport["传输与认证"]
        TS["Tailscale Funnel (HTTPS :443 -> :43871)"]
        Stdio["本地 stdio 管道"]
        Auth["pc-auth (OAuth 2.1, PKCE, 配对码, Fail2Ban)"]
    end

    subgraph Server["pc-mcp 服务 (pc.exe)"]
        MCP["pc-mcp 路由 (/mcp, /mcp/ro, /oauth/*, /healthz)"]
        TUI["pc-cli 与实时 TUI (本地管理端口 :43872)"]
        WS["pc-workspace (Jail, SecretGuard, Trigram SIMD)"]
        EX["pc-exec (PowerShell, Python, Git)"]
        COMP["pc-computer (Linux GUI / Windows v1 默认关闭)"]
    end

    subgraph Metal["pc-metal (隔离的 unsafe 层)"]
        WIN["Windows Win32 FFI (BCrypt, WaitForMultipleObjects, SafeDir, Console)"]
        LNX["Linux 底层接口 (epoll, eventfd, openat2, stty)"]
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

### 配对与工具调用流程（Google Gemini Apps / 远程 MCP）

```mermaid
sequenceDiagram
    actor User as 用户 (Windows Terminal)
    participant PC as pc.exe (TUI + HTTP + Admin)
    participant TS as Tailscale Funnel
    participant Gemini as Google Gemini Apps

    User->>PC: 运行 `pc up --tunnel tailscale`
    PC->>TS: 启动 Funnel (https://<node>.ts.net -> 127.0.0.1:43871)
    User->>PC: 按 [c] 或运行 `pc pair`
    PC-->>User: 生成 2 分钟配对码 (BCryptGenRandom)

    Gemini->>TS: GET /.well-known/oauth-authorization-server
    TS-->>Gemini: OAuth 2.1 元数据
    Gemini->>TS: POST /oauth/register (DCR)
    TS-->>Gemini: 动态 client_id
    User->>PC: 在浏览器中输入配对码完成授权
    Gemini->>TS: POST /oauth/token (PKCE S256)
    TS-->>Gemini: Bearer 访问令牌

    Gemini->>TS: POST /mcp (tools/call: fs_search / shell_run)
    TS->>PC: 校验令牌、安全策略与 WorkspaceJail
    PC->>PC: 执行工具、脱敏敏感信息并记录到 TUI 与审计日志
    PC-->>Gemini: 返回结果 (面向 Web 客户端合并文本块)
```

## 仓库结构

Cargo 工作区（`edition = "2024"`，`rust-version = "1.85"`）包含 8 个 crate、集成测试包、基准测试和平台脚本：

| 路径 | 包名 | `unsafe` | 职责 |
| :--- | :--- | :--- | :--- |
| [`crates/pc-metal`](crates/pc-metal) | `pc-mcp-metal` | 隔离于此 | 底层操作系统封装：`BCryptGenRandom` / `getrandom`、`WaitForMultipleObjects` + `WSAEventSelect` / `epoll`、`SafeDir`（NTFS 检查 / `openat2`）、Win32 `ConsoleRawGuard`、内存映射与 SIMD 扫描。 |
| [`crates/pc-core`](crates/pc-core) | `pc-mcp-core` | 禁止 | `PcConfig`、`mini_toml` 解析器、`mini_http` HTTP/1.1 服务、`ShutdownSignal`、原子 `StateStore` 及带脱敏功能的 `AuditLogger`。 |
| [`crates/pc-auth`](crates/pc-auth) | `pc-mcp-auth` | 禁止 | OAuth 2.1、PKCE S256、DCR、2 分钟 Crockford 配对码、刷新令牌轮换、LRU 令牌缓存、Fail2Ban 以及 `Origin`/`Host` 校验。 |
| [`crates/pc-workspace`](crates/pc-workspace) | `pc-mcp-workspace` | 禁止 | `WorkspaceJail`、`SecretGuard`、三元组倒排索引、SIMD 搜索、glob/gitignore 过滤、快照回滚与原子写入。 |
| [`crates/pc-exec`](crates/pc-exec) | `pc-mcp-exec` | 禁止 | 命令执行（Windows 使用 `powershell`，Linux 使用 `sh`）、`WarmPythonWorker`、加固 `git` 封装、输出脱敏与进程树清理（`taskkill /T /F` / `killpg`）。 |
| [`crates/pc-computer`](crates/pc-computer) | `pc-mcp-computer` | 禁止 | 桌面操控模块（Linux 下可通过 `--enable-desktop` 启用；Windows v1 通过 `WindowsComputerUseUnavailable` 保持默认关闭）。 |
| [`crates/pc-mcp`](crates/pc-mcp) | `pc-mcp-server` | 禁止 | MCP JSON-RPC 路由（`2026-07-28` 与 `2025-11-25`）、`stdio` 与 Streamable HTTP 传输（`/mcp`、`/mcp/ro`、`/healthz`、`/oauth/*`）以及分平台工具定义。 |
| [`crates/pc-cli`](crates/pc-cli) | `pc-mcp` (`pc.exe`) | 禁止 | 命令行入口、`up` 守护进程、`panel` MCP App UI 服务、本地回环管理接口（`127.0.0.1:43872`）、ANSI TUI、Tailscale Serve/Funnel 控制器、`doctor` 诊断与 Linux `systemd` 生成器。 |
| [`plugins/pc-mcp`](plugins/pc-mcp) | Antigravity 插件 | N/A | 官方 Antigravity Desktop 插件包（`plugin.json`、`mcp_config.json`、`assets/logo.svg`），通过 `pc.exe panel` 启动 `PC-MCP Control` 控制面板。 |
| [`tests/`](tests) | `pc-integration-tests` | 禁止 | 集成测试：`security_jail`（NTFS Junction、硬链接、ADS、末尾点号）、`oauth_security`、`computer_guard`、`mcp_gemini_compat` 与 `bench_tools`。 |
| [`scripts/`](scripts) | N/A | N/A | 环境检查、安装与打包脚本：[`setup-windows-env.ps1`](scripts/setup-windows-env.ps1)、[`install.ps1`](scripts/install.ps1)、[`package-windows.ps1`](scripts/package-windows.ps1) 与 [`install.sh`](scripts/install.sh)。 |

## 内置 16 个核心工具

| 分类 | 工具列表 |
| :--- | :--- |
| 文件系统（只读） | `workspace_info`, `fs_list`, `fs_read`, `fs_read_batch`, `fs_outline`, `fs_search`, `fs_glob` |
| 文件系统（写入） | `fs_edit`, `fs_write`, `fs_replace_batch`, `fs_move`, `fs_delete` |
| 命令执行与 Git | `shell_run`, `python_run`, `git`, `exec_manage`（支持带行数与过滤条件的 `tail`） |

可选扩展工具（`--enable-all-tools`）：
- `checkpoint`（`list`、`diff`、`restore`、`undo_latest`）：查看并回滚 `<data_dir>/checkpoints/` 中自动保存的写入前文件快照。
- `workspace_diagnostics`：在工作区内运行受限编译或语法检查（`auto`、`cargo`、`tsc`、`python`），返回结构化错误与警告统计。

安全策略（`--profile`）：
- `ro`：仅允许只读文件工具与只读 `git` 子命令（或直接连接 `/mcp/ro`）。
- `standard`：允许在 `:rw` 挂载目录下读写及白名单程序，禁止交互式 shell（`powershell`、`cmd`、`sh`）。
- `elevated`：允许在已挂载工作区内调用全部 16 个核心工具，包括 `shell_run` 与 `python_run`。

## 安装与构建

### 1. 直接使用预编译便携版（Windows 10/11，无需 Rust）

1. 从 [GitHub Releases](https://github.com/rzarey/pc-mcp-windows/releases) 下载 `pc-windows-x64.zip`。
2. 解压到任意目录。
3. 可选：将同目录下的 `config.example.toml` 复制为 `config.toml` 以自定义端口、`data_dir` 或工作区。如果未放置本地 `config.toml`，`pc.exe` 会自动创建并使用 `%APPDATA%\pc\config.toml`。
4. 双击 `Run-PC.bat`，或在 Windows Terminal 中运行 `pc.exe up --tunnel none`。

### 2. 从源码构建并安装（Windows 11）

1. 克隆仓库：
   ```powershell
   git clone https://github.com/rzarey/pc-mcp-windows.git
   cd pc-mcp-windows
   ```
2. 检查或安装依赖（Rust `>= 1.85` `x86_64-pc-windows-msvc` 与 Visual Studio 2022 C++ Build Tools）：
   ```powershell
   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\setup-windows-env.ps1 -CheckOnly
   ```
   去掉 `-CheckOnly` 可通过 `winget` 自动安装缺失组件。
3. 构建并安装到 `%LOCALAPPDATA%\pc\bin\pc.exe`，写入用户 `PATH`、生成 `%APPDATA%\pc\config.toml`，并将 Antigravity Desktop 官方插件（`PC-MCP Control`）安装到 `%USERPROFILE%\.gemini\config\plugins\pc-mcp`：
   ```powershell
   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\install.ps1 -ConfigureAntigravity
   ```
   常用参数：`-SkipBuild`、`-RegisterAntigravityMcp`（可选，仅在需要把 `pc-mcp` 工作区工具写入 `mcp_config.json` 时使用）、`-AntigravityTransport http`、`-Uninstall`。
4. 打包静态 CRT 独立便携版至 `dist\pc-windows-x64\` 与 `dist\pc-windows-x64.zip`：
   ```powershell
   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\package-windows.ps1
   ```
5. 可选：若需通过 Google Gemini Apps 远程连接，安装 Tailscale：
   ```powershell
   winget install -e --id Tailscale.Tailscale --accept-package-agreements --accept-source-agreements
   ```

### 3. Linux 安装

```bash
bash scripts/install.sh
pc install-service
```

## 使用方式

### 本地客户端（`stdio` 与 Antigravity Desktop 插件，无需 Tailscale）

- Antigravity Desktop：执行 `scripts\install.ps1 -ConfigureAntigravity` 后重启应用，仅加载 **PC-MCP Control** 插件（`pc.exe panel`），避免与 Antigravity 自带本地工具重复。仅在确实需要时传入 `-RegisterAntigravityMcp` 将 `pc.exe stdio` 写入 `mcp_config.json`。
- Gemini CLI：
  ```powershell
  gemini mcp add pc-mcp "$env:LOCALAPPDATA\pc\bin\pc.exe" stdio
  ```

### 通过 Tailscale Funnel 连接 Google Gemini Apps（Web）

1. 安装并登录 Tailscale for Windows，在 Tailscale 管理后台开启 MagicDNS 与 Funnel。
2. 在 Windows Terminal 中启动：
   ```powershell
   pc up --tunnel tailscale
   ```
3. 在 TUI 中按 `[c]`（或在另一终端运行 `pc pair`）生成 2 分钟配对码。
4. 在 Google Gemini Apps 中添加自定义 MCP 连接器，地址填写 `https://<你的节点>.ts.net/mcp`（只读模式填 `/mcp/ro`），选择 OAuth 并在授权页面输入配对码。

### 常用 CLI 命令

```powershell
pc up --tunnel none                               # 启动本地 HTTP 守护进程与交互式 TUI
pc up --tunnel tailscale-serve                    # 私有 Tailnet HTTPS（Serve）
pc up --tunnel tailscale                          # 公网 HTTPS（Funnel），供 Gemini Web 使用
pc up --tunnel none --workspace "repo=D:\WORK:rw" # 挂载指定目录
pc up --no-tui --tunnel none                      # 无界面后台模式运行
pc panel                                          # 通过 stdio 运行 Antigravity MCP App UI 控制面板
pc tui                                            # 附加 TUI 到运行中的守护进程
pc status                                         # 查看端口、策略与工作区状态
pc pair                                           # 生成 2 分钟配对码
pc doctor                                         # 检查配置、端口与 Tailscale 状态
pc stop                                           # 优雅停止守护进程
```

### TUI 快捷键与鼠标操作

- `[Tab]`、`[←→]`、`[1-9]` 或点击标签页：切换客户端日志视图（`All`、`Gemini`、`ChatGPT`、`Codex`、`Claude`、`OAuth`）。
- 点击行、`[Enter]` 或 `[Space]`：展开或折叠工具参数与输出。
- `[v]`：切换详细模式；`[x]`：清空日志视图。
- `[c]`：生成 2 分钟 OAuth 配对码。
- `[p]`：暂停或恢复写入操作；`[u]` 或 `/undo`：撤销最近一次文件快照；`[k]`：切换桌面控制开关。
- `[i]` / `[?]`：查看端点信息或快捷键帮助；`[/]`：打开命令输入框。
- `[t]` / `[r]` / `[q]`：切换 Tailscale Funnel、吊销全部 OAuth 会话或退出。

### 配置示例（`%APPDATA%\pc\config.toml`）

Windows 路径在 TOML 字符串中需使用双反斜杠（`\\`）：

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

## 验证

已在 Windows 11（`x86_64-pc-windows-msvc`，`rustc 1.100.1`）完成验证：`cargo clippy --workspace --all-targets -- -D warnings` 退出码为 0，`cargo test --workspace` 通过 238 项测试（0 失败，1 项基准测试忽略）。

```powershell
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## 许可证

MIT。上游项目：[IRedDragonICY/pc-mcp](https://github.com/IRedDragonICY/pc-mcp)。
