#Requires -Version 5.1
<#
.SYNOPSIS
    Package pc.exe as a standalone portable Windows x64 application in dist/.
.DESCRIPTION
    PowerShell 5.1 compatible. Builds pc.exe with static CRT (+crt-static) so it
    runs on fresh Windows 10/11 machines without VC++ Redistributable, then creates
    a portable folder and zip archive containing pc.exe, config.example.toml,
    Run-PC.bat, and README.txt.
#>
[CmdletBinding()]
param(
    [string]$OutDir = '',
    [string]$PackageName = 'pc-windows-x64',
    [switch]$SkipBuild,
    [switch]$Native,
    [switch]$NoZip
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2.0

function Write-Utf8NoBom([string]$Path, [string]$Text) {
    $utf8 = New-Object System.Text.UTF8Encoding $false
    [System.IO.File]::WriteAllText($Path, $Text, $utf8)
}

function Test-RustcAtLeast185 {
    $rustcCmd = Get-Command -Name 'rustc' -ErrorAction SilentlyContinue
    if ($null -eq $rustcCmd) {
        throw 'rustc >= 1.85 is required. Install it from https://rustup.rs'
    }
    $versionText = & rustc --version
    if ($LASTEXITCODE -ne 0) {
        throw "rustc --version failed with exit $LASTEXITCODE"
    }
    if ($versionText -notmatch 'rustc (\d+)\.(\d+)\.(\d+)') {
        throw "Could not parse rustc version: $versionText"
    }
    $major = [int]$Matches[1]
    $minor = [int]$Matches[2]
    if ($major -lt 1 -or ($major -eq 1 -and $minor -lt 85)) {
        throw "Rust 1.85+ required; found $versionText"
    }
}

$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$repoRoot = Split-Path -Parent $scriptDir
if ([string]::IsNullOrWhiteSpace($OutDir)) {
    $OutDir = Join-Path $repoRoot 'dist'
}

if (-not $SkipBuild) {
    Test-RustcAtLeast185
    $origRustFlags = $env:RUSTFLAGS
    try {
        $flags = if ([string]::IsNullOrWhiteSpace($origRustFlags)) { '' } else { $origRustFlags.Trim() }
        if (-not $flags.Contains('+crt-static')) {
            $flags = ($flags + ' -C target-feature=+crt-static').Trim()
        }
        if ($Native -and -not $flags.Contains('target-cpu=native')) {
            $flags = ($flags + ' -C target-cpu=native').Trim()
        }
        $env:RUSTFLAGS = $flags
        Write-Host "Building standalone pc.exe (RUSTFLAGS='$env:RUSTFLAGS')..."
        Push-Location $repoRoot
        try {
            & cargo build --release -p pc-mcp --bin pc
            if ($LASTEXITCODE -ne 0) {
                throw "cargo build failed with exit $LASTEXITCODE"
            }
        } finally {
            Pop-Location
        }
    } finally {
        $env:RUSTFLAGS = $origRustFlags
    }
}

$srcExe = Join-Path $repoRoot 'target\release\pc.exe'
if (-not (Test-Path -LiteralPath $srcExe)) {
    throw "Release binary not found at '$srcExe'. Run without -SkipBuild first."
}

$pkgDir = Join-Path $OutDir $PackageName
if (Test-Path -LiteralPath $pkgDir) {
    Remove-Item -LiteralPath $pkgDir -Recurse -Force
}
$null = New-Item -ItemType Directory -Path $pkgDir -Force

$dstExe = Join-Path $pkgDir 'pc.exe'
Copy-Item -LiteralPath $srcExe -Destination $dstExe -Force

$pluginSrc = Join-Path $repoRoot 'plugins\pc-mcp'
if (Test-Path -LiteralPath $pluginSrc) {
    $pluginDst = Join-Path $pkgDir 'plugins\pc-mcp'
    $null = New-Item -ItemType Directory -Path (Join-Path $pluginDst 'assets') -Force
    Copy-Item -LiteralPath (Join-Path $pluginSrc 'plugin.json') -Destination (Join-Path $pluginDst 'plugin.json') -Force
    Copy-Item -LiteralPath (Join-Path $pluginSrc 'mcp_config.json') -Destination (Join-Path $pluginDst 'mcp_config.json') -Force
    $logoSrc = Join-Path $pluginSrc 'assets\logo.svg'
    if (Test-Path -LiteralPath $logoSrc) {
        Copy-Item -LiteralPath $logoSrc -Destination (Join-Path $pluginDst 'assets\logo.svg') -Force
    }
}

$configTemplate = @'
# PC - Portable Windows MCP Configuration
# Copy this file to "config.toml" next to pc.exe for portable mode,
# or omit it to use %APPDATA%\pc\config.toml.
# Note: Use double backslashes (\\) in TOML paths on Windows.

listen_mcp = "127.0.0.1:43871"
listen_admin = "127.0.0.1:43872"

# Optional Tailscale Funnel HTTPS origin for remote clients (Gemini Web, ChatGPT):
# public_origin = "https://your-host.your-tailnet.ts.net"

# Security profile: "ro" | "standard" | "elevated"
profile = "elevated"
computer_scope = "act"
computer_app_allowlist = []

# Runtime data directory (defaults to %LOCALAPPDATA%\pc if omitted;
# set to a local folder e.g. ".\\pc-data" for full single-folder portability):
# data_dir = ".\\pc-data"

enable_desktop = false
enable_all_tools = false
coalesce_text_blocks = true
omit_structured_content_for_web = true
idle_timeout_secs = 0

exec_allowlist = ["*"]

# Optional explicit workspaces (if omitted, %USERPROFILE% is auto-mounted as "home"):
# [[workspaces]]
# alias = "work"
# path = "D:\\WORK"
# mode = "rw"
'@ + "`r`n"
Write-Utf8NoBom (Join-Path $pkgDir 'config.example.toml') $configTemplate

$runBat = @'
@echo off
setlocal
set "APP_DIR=%~dp0"
if exist "%APP_DIR%config.toml" (
    "%APP_DIR%pc.exe" --config "%APP_DIR%config.toml" %*
) else (
    "%APP_DIR%pc.exe" %*
)
set "RC=%errorlevel%"
if not "%RC%"=="0" (
    echo.
    echo pc.exe exited with code %RC%.
    pause
)
exit /b %RC%
'@ + "`r`n"
Write-Utf8NoBom (Join-Path $pkgDir 'Run-PC.bat') $runBat

$readmeTxt = @'
PC-MCP Portable Windows Edition (x64)
=====================================

Quick Start:
1. (Optional) Copy config.example.toml to config.toml in this folder to customize
   ports, workspaces, or data_dir. Without config.toml, pc.exe uses
   %APPDATA%\pc\config.toml automatically.
2. Double-click Run-PC.bat (or run `pc.exe up --tunnel none` in Windows Terminal)
   to start the local MCP server and live TUI dashboard.
3. For Google Gemini Apps / ChatGPT Custom MCP over HTTPS:
   - Install & sign in to Tailscale, enable Funnel on your tailnet.
   - Public HTTPS (Funnel): Run-PC.bat up --tunnel tailscale
   - Private tailnet HTTPS (Serve): Run-PC.bat up --tunnel tailscale-serve
   - Press [c] in the TUI to generate a 2-minute pairing code.
   - Press [u] in the TUI to undo the latest file checkpoint.
4. For local Antigravity IDE / Gemini CLI (stdio) and Antigravity Control Panel:
   - MCP server: point your MCP client config to `pc.exe` with args `["stdio"]`.
   - Antigravity Desktop plugin: copy `plugins\pc-mcp` to `%USERPROFILE%\.gemini\config\plugins\pc-mcp`
     and point its `mcp_config.json` to `pc.exe` with args `["panel"]`.
'@ + "`r`n"
Write-Utf8NoBom (Join-Path $pkgDir 'README.txt') $readmeTxt

$exeInfo = Get-Item -LiteralPath $dstExe
Write-Host ("Packaged portable folder: {0}" -f $pkgDir)
Write-Host ("  pc.exe : {0:N0} bytes ({1:N2} MB)" -f $exeInfo.Length, ($exeInfo.Length / 1MB))

if (-not $NoZip) {
    $zipPath = Join-Path $OutDir ($PackageName + '.zip')
    if (Test-Path -LiteralPath $zipPath) {
        Remove-Item -LiteralPath $zipPath -Force
    }
    Compress-Archive -Path (Join-Path $pkgDir '*') -DestinationPath $zipPath -Force
    $zipInfo = Get-Item -LiteralPath $zipPath
    Write-Host ("Packaged zip archive   : {0} ({1:N0} bytes / {2:N2} MB)" -f $zipPath, $zipInfo.Length, ($zipInfo.Length / 1MB))
}
