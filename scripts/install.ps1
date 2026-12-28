#Requires -Version 5.1
<#
.SYNOPSIS
    Install pc.exe for Antigravity IDE on Windows.
.DESCRIPTION
    PowerShell 5.1 installer. Builds the release binary, copies it under -Prefix,
    updates the user PATH, writes a starter config, and installs the PC-MCP Control
    plugin for Antigravity Desktop. Pass -RegisterAntigravityMcp only if you also
    want pc-mcp workspace tools registered in Antigravity's mcp_config.json.
#>
[CmdletBinding()]
param(
    [string]$Prefix = (Join-Path $env:LOCALAPPDATA 'pc'),
    [switch]$Native,
    [switch]$SkipBuild,
    [switch]$Uninstall,
    [switch]$ConfigureAntigravity,
    [switch]$RegisterAntigravityMcp,
    [ValidateSet('stdio', 'http')]
    [string]$AntigravityTransport = 'stdio',
    [string]$ListenMcp = '127.0.0.1:43871',
    [switch]$DryRun
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2.0

function Write-Action([string]$Message) {
    Write-Host $Message
}

function Fail([string]$Message) {
    [Console]::Error.WriteLine("Error: $Message")
    exit 1
}

function ConvertTo-TomlBasicString([string]$Value) {
    return $Value.Replace('\', '\\').Replace('"', '\"')
}

function Write-Utf8NoBom([string]$Path, [string]$Text) {
    $utf8 = New-Object System.Text.UTF8Encoding $false
    [System.IO.File]::WriteAllText($Path, $Text, $utf8)
}

function Test-RustcAtLeast185 {
    $rustcCmd = Get-Command -Name 'rustc' -ErrorAction SilentlyContinue
    if ($null -eq $rustcCmd) {
        Fail 'rustc >= 1.85 is required. Install it from https://rustup.rs'
    }
    $versionText = & rustc --version
    $rustcExit = $LASTEXITCODE
    if ($rustcExit -ne 0) {
        Fail "rustc --version failed with exit $rustcExit"
    }
    if ($versionText -notmatch 'rustc (\d+)\.(\d+)\.(\d+)') {
        Fail "could not parse rustc version: $versionText"
    }
    $major = [int]$Matches[1]
    $minor = [int]$Matches[2]
    $patch = [int]$Matches[3]
    $tooOld = $false
    if ($major -lt 1) {
        $tooOld = $true
    } elseif ($major -eq 1 -and $minor -lt 85) {
        $tooOld = $true
    }
    if ($tooOld) {
        Fail "Rust 1.85 or newer is required; found rustc $major.$minor.$patch"
    }
    return "$major.$minor.$patch"
}

function Add-NativeRustFlag {
    $current = $env:RUSTFLAGS
    if ($null -eq $current) {
        $current = ''
    }
    if ($current.Contains('-C target-cpu=native')) {
        return
    }
    if ([string]::IsNullOrWhiteSpace($current)) {
        $env:RUSTFLAGS = '-C target-cpu=native'
    } else {
        $env:RUSTFLAGS = $current.Trim() + ' -C target-cpu=native'
    }
}

function Get-TailscaleExecutable {
    $cmd = Get-Command -Name 'tailscale.exe' -ErrorAction SilentlyContinue
    if ($null -ne $cmd -and -not [string]::IsNullOrWhiteSpace($cmd.Source)) {
        return $cmd.Source
    }
    $fallback = 'C:\Program Files\Tailscale\tailscale.exe'
    if (Test-Path -LiteralPath $fallback) {
        return $fallback
    }
    return $null
}

function Add-UserPathEntry([string]$Directory) {
    $current = [Environment]::GetEnvironmentVariable('Path', 'User')
    if ($null -eq $current) {
        $current = ''
    }
    $needle = $Directory.TrimEnd('\')
    $found = $false
    foreach ($part in ($current -split ';')) {
        if ([string]::IsNullOrWhiteSpace($part)) {
            continue
        }
        $trimmed = $part.Trim().TrimEnd('\')
        if ($trimmed.Equals($needle, [System.StringComparison]::OrdinalIgnoreCase)) {
            $found = $true
            break
        }
    }
    if ($found) {
        Write-Action "User PATH already contains $Directory"
        return
    }
    if ($DryRun) {
        Write-Action "Would add to user PATH: $Directory"
        return
    }
    $updated = $Directory
    if (-not [string]::IsNullOrWhiteSpace($current)) {
        $updated = $current.TrimEnd(';') + ';' + $Directory
    }
    [Environment]::SetEnvironmentVariable('Path', $updated, 'User')
    Write-Action "Added to user PATH: $Directory"
}

function New-StarterConfigText([string]$DataDir) {
    $escaped = ConvertTo-TomlBasicString $DataDir
    $dataLine = 'data_dir = "' + $escaped + '"'
    $lines = @(
        '# PC - Local Windows MCP Configuration',
        'listen_mcp = "127.0.0.1:43871"',
        'listen_admin = "127.0.0.1:43872"',
        '',
        '# Tailscale Funnel HTTPS origin (auto-detected from tailscale status if omitted):',
        '# public_origin = "https://your-host.your-tailnet.ts.net"',
        '',
        'profile = "elevated"',
        'computer_scope = "act"',
        'computer_app_allowlist = []',
        $dataLine,
        '',
        'enable_desktop = false',
        'enable_all_tools = false',
        'coalesce_text_blocks = true',
        'omit_structured_content_for_web = true',
        'idle_timeout_secs = 0',
        '',
        'exec_allowlist = ["*"]',
        ''
    )
    return ($lines -join "`n")
}

function New-PcMcpServerEntry([string]$BinPath, [string]$Transport, [string]$Listen) {
    $entry = New-Object psobject
    if ($Transport -eq 'http') {
        $url = 'http://' + $Listen + '/mcp'
        $entry | Add-Member -NotePropertyName 'url' -NotePropertyValue $url
        return $entry
    }
    $stdioArgs = @('stdio')
    $entry | Add-Member -NotePropertyName 'command' -NotePropertyValue $BinPath
    $entry | Add-Member -NotePropertyName 'args' -NotePropertyValue $stdioArgs
    return $entry
}

function Merge-AntigravityMcpConfig([string]$ExistingJson, [string]$BinPath, [string]$Transport, [string]$Listen) {
    if ([string]::IsNullOrWhiteSpace($ExistingJson)) {
        $root = New-Object psobject
    } else {
        $root = $ExistingJson | ConvertFrom-Json
        if ($null -eq $root) {
            $root = New-Object psobject
        }
    }
    $serversProp = $root.PSObject.Properties['mcpServers']
    if ($null -eq $serversProp -or $null -eq $serversProp.Value) {
        $servers = New-Object psobject
        if ($null -eq $serversProp) {
            $root | Add-Member -NotePropertyName 'mcpServers' -NotePropertyValue $servers
        } else {
            $serversProp.Value = $servers
        }
    } else {
        $servers = $serversProp.Value
    }
    $entry = New-PcMcpServerEntry -BinPath $BinPath -Transport $Transport -Listen $Listen
    $existingEntry = $servers.PSObject.Properties['pc-mcp']
    if ($null -eq $existingEntry) {
        $servers | Add-Member -NotePropertyName 'pc-mcp' -NotePropertyValue $entry
    } else {
        $existingEntry.Value = $entry
    }
    return ($root | ConvertTo-Json -Depth 8)
}

function Update-AntigravityConfig([string]$BinPath) {
    if ($ListenMcp -notmatch '^[A-Za-z0-9\.\-]+:\d+$') {
        Fail "ListenMcp must look like host:port (got '$ListenMcp')"
    }
    if ([string]::IsNullOrWhiteSpace($env:USERPROFILE)) {
        Fail 'USERPROFILE must be set to configure Antigravity'
    }
    $geminiDir = Join-Path $env:USERPROFILE '.gemini\config'
    $configPath = Join-Path $geminiDir 'mcp_config.json'
    $existing = ''
    $hadFile = Test-Path -LiteralPath $configPath
    if ($hadFile) {
        $existing = Get-Content -LiteralPath $configPath -Raw -Encoding UTF8
    }
    $merged = Merge-AntigravityMcpConfig -ExistingJson $existing -BinPath $BinPath -Transport $AntigravityTransport -Listen $ListenMcp
    if ($merged -notlike '*"pc-mcp"*') {
        Fail 'merged Antigravity config is missing the pc-mcp server'
    }
    if ($DryRun) {
        if ($hadFile) {
            Write-Action "Would backup $configPath to $configPath.bak.<timestamp>"
            Write-Action "Would update pc-mcp in $configPath ($AntigravityTransport)"
        } else {
            Write-Action "Would create $configPath with pc-mcp ($AntigravityTransport)"
        }
        if ($AntigravityTransport -eq 'http') {
            Write-Action "Would set pc-mcp url to http://$ListenMcp/mcp"
        } else {
            Write-Action "Would set pc-mcp command to $BinPath args stdio"
        }
        return
    }
    if (-not (Test-Path -LiteralPath $geminiDir)) {
        New-Item -ItemType Directory -Path $geminiDir -Force | Out-Null
    }
    if ($hadFile) {
        $stamp = Get-Date -Format 'yyyyMMddHHmmss'
        $backup = "$configPath.bak.$stamp"
        Copy-Item -LiteralPath $configPath -Destination $backup -Force
        Write-Action "Backed up MCP config to $backup"
    }
    Write-Utf8NoBom -Path $configPath -Text ($merged + "`n")
    Write-Action "Wrote Antigravity MCP config: $configPath ($AntigravityTransport)"
}

function New-AntigravityPluginMcpJson([string]$BinPath) {
    $server = New-Object psobject
    $panelArgs = @('panel')
    $server | Add-Member -NotePropertyName 'command' -NotePropertyValue $BinPath
    $server | Add-Member -NotePropertyName 'args' -NotePropertyValue $panelArgs

    $servers = New-Object psobject
    $servers | Add-Member -NotePropertyName 'pc-mcp-control' -NotePropertyValue $server

    $root = New-Object psobject
    $root | Add-Member -NotePropertyName 'mcpServers' -NotePropertyValue $servers
    return ($root | ConvertTo-Json -Depth 6)
}

function Install-AntigravityPlugin([string]$RepoRoot, [string]$BinPath) {
    if ([string]::IsNullOrWhiteSpace($env:USERPROFILE)) {
        Fail 'USERPROFILE must be set to install the Antigravity plugin'
    }
    $pluginSrc = Join-Path $RepoRoot 'plugins\pc-mcp'
    if (-not (Test-Path -LiteralPath $pluginSrc)) {
        Write-Action "Plugin source not found at $pluginSrc; skipping Antigravity plugin install."
        return
    }
    $pluginDest = Join-Path $env:USERPROFILE '.gemini\config\plugins\pc-mcp'
    if ($DryRun) {
        Write-Action "Would install Antigravity plugin PC-MCP Control to $pluginDest (command: $BinPath args panel)"
        return
    }
    $assetsDest = Join-Path $pluginDest 'assets'
    if (-not (Test-Path -LiteralPath $assetsDest)) {
        New-Item -ItemType Directory -Path $assetsDest -Force | Out-Null
    }
    Copy-Item -LiteralPath (Join-Path $pluginSrc 'plugin.json') -Destination (Join-Path $pluginDest 'plugin.json') -Force
    $logoSrc = Join-Path $pluginSrc 'assets\logo.svg'
    if (Test-Path -LiteralPath $logoSrc) {
        Copy-Item -LiteralPath $logoSrc -Destination (Join-Path $assetsDest 'logo.svg') -Force
    }
    $pluginMcpJson = New-AntigravityPluginMcpJson -BinPath $BinPath
    Write-Utf8NoBom -Path (Join-Path $pluginDest 'mcp_config.json') -Text ($pluginMcpJson + "`n")
    Write-Action "Installed Antigravity plugin: $pluginDest (PC-MCP Control)"
}

function Invoke-PcWindowsInstall {
    $repoRoot = Split-Path -Parent $PSScriptRoot
    $binDir = Join-Path $Prefix 'bin'
    $binDest = Join-Path $binDir 'pc.exe'
    $binSrc = Join-Path $repoRoot 'target\release\pc.exe'

    if ([string]::IsNullOrWhiteSpace($env:APPDATA) -or [string]::IsNullOrWhiteSpace($env:LOCALAPPDATA)) {
        Fail 'APPDATA and LOCALAPPDATA must be set'
    }
    $configFile = Join-Path $env:APPDATA 'pc\config.toml'
    $dataDir = Join-Path $env:LOCALAPPDATA 'pc'

    if ($Uninstall) {
        if ($DryRun) {
            Write-Action "Would remove $binDest"
        } elseif (Test-Path -LiteralPath $binDest) {
            Remove-Item -LiteralPath $binDest -Force
            Write-Action "Removed $binDest"
        } else {
            Write-Action "Binary not present: $binDest"
        }
        if (-not [string]::IsNullOrWhiteSpace($env:USERPROFILE)) {
            $pluginDest = Join-Path $env:USERPROFILE '.gemini\config\plugins\pc-mcp'
            if ($DryRun) {
                Write-Action "Would remove Antigravity plugin (if present): $pluginDest"
            } elseif (Test-Path -LiteralPath $pluginDest) {
                Remove-Item -LiteralPath $pluginDest -Recurse -Force
                Write-Action "Removed Antigravity plugin: $pluginDest"
            }
        }
        Write-Action "Preserved config ($configFile) and data ($dataDir). User PATH was left unchanged."
        return
    }

    $tailscale = Get-TailscaleExecutable
    if ($null -ne $tailscale) {
        Write-Action "Tailscale detected: $tailscale"
    } else {
        Write-Action 'Tailscale not found (optional). Looked on PATH and in C:\Program Files\Tailscale\tailscale.exe.'
    }

    if (-not $SkipBuild) {
        if ($DryRun) {
            $nativeNote = ''
            if ($Native) {
                $nativeNote = ' with RUSTFLAGS=-C target-cpu=native'
            }
            Write-Action "Would check rustc >= 1.85 and run: cargo build --release -p pc-mcp --bin pc$nativeNote"
        } else {
            $rustcVersion = Test-RustcAtLeast185
            Write-Action "rustc $rustcVersion"
            if ($Native) {
                Add-NativeRustFlag
            }
            Write-Action 'Building pc (cargo build --release -p pc-mcp --bin pc)'
            Push-Location $repoRoot
            try {
                & cargo build --release -p pc-mcp --bin pc
                $cargoExit = $LASTEXITCODE
            } finally {
                Pop-Location
            }
            if ($cargoExit -ne 0) {
                Fail "cargo build failed with exit $cargoExit"
            }
        }
    }

    if ($DryRun) {
        Write-Action "Would copy $binSrc to $binDest"
    } else {
        if (-not (Test-Path -LiteralPath $binSrc)) {
            Fail "release binary not found at $binSrc. Build first, or omit -SkipBuild."
        }
        if (-not (Test-Path -LiteralPath $binDir)) {
            New-Item -ItemType Directory -Path $binDir -Force | Out-Null
        }
        $staleOld = "$binDest.old"
        if (Test-Path -LiteralPath $staleOld) {
            try { Remove-Item -LiteralPath $staleOld -Force -ErrorAction Stop } catch {}
        }
        try {
            Copy-Item -LiteralPath $binSrc -Destination $binDest -Force -ErrorAction Stop
        } catch {
            if (Test-Path -LiteralPath $binDest) {
                Move-Item -LiteralPath $binDest -Destination $staleOld -Force
                Copy-Item -LiteralPath $binSrc -Destination $binDest -Force
                Write-Action "Replaced running binary (old image moved to $staleOld; restart Antigravity/daemon to load the new binary)"
            } else {
                throw
            }
        }
        Write-Action "Installed $binDest"
    }

    Add-UserPathEntry $binDir

    if (Test-Path -LiteralPath $configFile) {
        Write-Action "Kept existing config at $configFile"
    } elseif ($DryRun) {
        $preview = ConvertTo-TomlBasicString $dataDir
        Write-Action "Would create $configFile with data_dir = `"$preview`""
    } else {
        $configDir = Split-Path -Parent $configFile
        if (-not (Test-Path -LiteralPath $configDir)) {
            New-Item -ItemType Directory -Path $configDir -Force | Out-Null
        }
        Write-Utf8NoBom -Path $configFile -Text (New-StarterConfigText $dataDir)
        Write-Action "Created config at $configFile"
    }

    if ($ConfigureAntigravity) {
        Install-AntigravityPlugin -RepoRoot $repoRoot -BinPath $binDest
        if ($RegisterAntigravityMcp) {
            Update-AntigravityConfig $binDest
        } else {
            Write-Action 'Skipped mcp_config.json workspace tool registration (Antigravity already has native local tools; pass -RegisterAntigravityMcp to opt in).'
        }
    } elseif ($RegisterAntigravityMcp) {
        Update-AntigravityConfig $binDest
    }
}

if ($MyInvocation.InvocationName -ne '.') {
    Invoke-PcWindowsInstall
}
