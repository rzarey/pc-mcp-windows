<#
.SYNOPSIS
    Audits and prepares the Windows 11 host (Opsi A: x86_64-pc-windows-msvc) and Antigravity IDE
    skills required to build, test, and port pc-mcp natively on Windows.
.DESCRIPTION
    Compatible with Windows PowerShell 5.1.
    Checks Rust >= 1.85 (MSVC), Visual Studio 2022 C++ Build Tools (vswhere / link.exe),
    Git, winget, Orca CLI, real Python vs WindowsApps stub, Tailscale, and rust-anything
    skill + CLI integration for Antigravity IDE.
#>
[CmdletBinding()]
param(
    [switch]$CheckOnly,
    [switch]$WithPython,
    [switch]$WithTailscale,
    [switch]$SkipRust,
    [switch]$SkipMsvc
)

$ErrorActionPreference = 'Stop'

function Write-CheckLine {
    param(
        [string]$Tag,
        [string]$Label,
        [string]$Detail
    )
    Write-Output ("[{0,-4}] {1,-32} : {2}" -f $Tag, $Label, $Detail)
}

function Refresh-ProcessPath {
    $machinePath = [System.Environment]::GetEnvironmentVariable('Path', 'Machine')
    $userPath = [System.Environment]::GetEnvironmentVariable('Path', 'User')
    $parts = @()
    if (-not [string]::IsNullOrWhiteSpace($machinePath)) { $parts += $machinePath }
    if (-not [string]::IsNullOrWhiteSpace($userPath)) { $parts += $userPath }
    $cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
    if (Test-Path -LiteralPath $cargoBin) {
        $parts += $cargoBin
    }
    if ($parts.Count -gt 0) {
        $env:Path = ($parts -join ';')
    }
}

function Test-RealPython {
    $candidates = @(Get-Command python, python3 -All -ErrorAction SilentlyContinue)
    $sawStub = $false
    foreach ($cmd in $candidates) {
        $src = $cmd.Source
        if ([string]::IsNullOrWhiteSpace($src)) { continue }
        if ($src -like '*\Microsoft\WindowsApps\*') {
            $sawStub = $true
            continue
        }
        try {
            $ver = & $src --version 2>&1
            if ($LASTEXITCODE -eq 0 -and ("$ver" -match 'Python\s+3\.')) {
                return [pscustomobject]@{ Found = $true; StubOnly = $false; Path = $src; Version = "$ver".Trim() }
            }
        } catch {
            # Ignore broken candidate
        }
    }
    return [pscustomobject]@{ Found = $false; StubOnly = $sawStub; Path = $null; Version = $null }
}

function Get-MsvcInfo {
    $linkCmd = Get-Command link.exe -ErrorAction SilentlyContinue
    $vsWhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    $vsPath = $null
    if (Test-Path -LiteralPath $vsWhere) {
        try {
            $found = & $vsWhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath 2>$null
            if ($LASTEXITCODE -eq 0 -and -not [string]::IsNullOrWhiteSpace($found)) {
                $vsPath = "$found".Trim()
            }
        } catch {
            $vsPath = $null
        }
    }
    $linkPath = $null
    if ($null -ne $linkCmd) {
        $linkPath = $linkCmd.Source
    } elseif (-not [string]::IsNullOrWhiteSpace($vsPath)) {
        $vcToolsDir = Join-Path $vsPath 'VC\Tools\MSVC'
        if (Test-Path -LiteralPath $vcToolsDir) {
            $foundLink = Get-ChildItem -Path $vcToolsDir -Filter 'link.exe' -Recurse -ErrorAction SilentlyContinue |
                Where-Object { $_.FullName -match 'Hostx64\\x64\\link\.exe$' } |
                Select-Object -First 1
            if ($null -ne $foundLink) {
                $linkPath = $foundLink.FullName
            }
        }
    }
    return [pscustomobject]@{
        Installed = (-not [string]::IsNullOrWhiteSpace($vsPath) -or -not [string]::IsNullOrWhiteSpace($linkPath))
        VsPath = $vsPath
        LinkPath = $linkPath
    }
}

function Get-RustInfo {
    $rustcCmd = Get-Command rustc -ErrorAction SilentlyContinue
    $cargoCmd = Get-Command cargo -ErrorAction SilentlyContinue
    $rustupCmd = Get-Command rustup -ErrorAction SilentlyContinue
    $verStr = $null
    $verOk = $false
    $targetOk = $false

    if ($null -ne $rustcCmd) {
        $raw = (& $rustcCmd.Source --version 2>$null)
        if ($LASTEXITCODE -eq 0 -and ("$raw" -match 'rustc\s+(\d+)\.(\d+)\.(\d+)')) {
            $major = [int]$Matches[1]
            $minor = [int]$Matches[2]
            $verStr = "$($Matches[1]).$($Matches[2]).$($Matches[3])"
            if ($major -gt 1 -or ($major -eq 1 -and $minor -ge 85)) {
                $verOk = $true
            }
        }
    }

    if ($null -ne $rustupCmd) {
        $active = (& $rustupCmd.Source show active-toolchain 2>$null) -join ' '
        if ($LASTEXITCODE -eq 0 -and $active -match 'x86_64-pc-windows-msvc') {
            $targetOk = $true
        }
    }

    return [pscustomobject]@{
        RustcFound = ($null -ne $rustcCmd)
        CargoFound = ($null -ne $cargoCmd)
        RustupFound = ($null -ne $rustupCmd)
        Version = $verStr
        VersionOk = $verOk
        MsvcTargetOk = $targetOk
    }
}

Refresh-ProcessPath

Write-Output "=== Host & Orchestration Audit (pc-mcp Windows Native Port - Opsi A MSVC) ==="
$osVer = [System.Environment]::OSVersion.VersionString
$arch = $env:PROCESSOR_ARCHITECTURE
Write-CheckLine 'INFO' 'OS / Arch' "$osVer ($arch, CPUs=$env:NUMBER_OF_PROCESSORS)"

$gitCmd = Get-Command git.exe -ErrorAction SilentlyContinue
if ($null -ne $gitCmd) {
    $gitVer = (& $gitCmd.Source --version 2>$null)
    Write-CheckLine 'PASS' 'Git' "$gitVer ($($gitCmd.Source))"
} else {
    Write-CheckLine 'MISS' 'Git' 'git.exe not found in PATH'
}

$wingetCmd = Get-Command winget.exe -ErrorAction SilentlyContinue
if ($null -ne $wingetCmd) {
    Write-CheckLine 'PASS' 'winget' $wingetCmd.Source
} else {
    Write-CheckLine 'MISS' 'winget' 'winget.exe not found'
}

$orcaExe = if (-not [string]::IsNullOrWhiteSpace($env:ORCA_CLI_COMMAND)) {
    $env:ORCA_CLI_COMMAND
} else {
    'C:\Users\CT ARSA\AppData\Local\Programs\orca\resources\bin\orca.exe'
}
if (Test-Path -LiteralPath $orcaExe) {
    Write-CheckLine 'PASS' 'Orca CLI' $orcaExe
} else {
    Write-CheckLine 'MISS' 'Orca CLI' "Not found at $orcaExe"
}

$rustInfo = Get-RustInfo
if ($rustInfo.RustcFound -and $rustInfo.VersionOk -and $rustInfo.CargoFound) {
    $tgtNote = if ($rustInfo.MsvcTargetOk) { 'x86_64-pc-windows-msvc' } else { 'non-MSVC default target' }
    Write-CheckLine 'PASS' 'Rust (>= 1.85)' "rustc $($rustInfo.Version) ($tgtNote)"
} elseif ($rustInfo.RustcFound) {
    Write-CheckLine 'MISS' 'Rust (>= 1.85)' "Found rustc $($rustInfo.Version), require >= 1.85 with cargo"
} else {
    Write-CheckLine 'MISS' 'Rust (>= 1.85)' 'rustc/cargo not installed'
}

$msvcInfo = Get-MsvcInfo
if ($msvcInfo.Installed) {
    $detail = if (-not [string]::IsNullOrWhiteSpace($msvcInfo.LinkPath)) { $msvcInfo.LinkPath } else { $msvcInfo.VsPath }
    Write-CheckLine 'PASS' 'MSVC C++ Build Tools' $detail
} else {
    Write-CheckLine 'MISS' 'MSVC C++ Build Tools' 'Visual Studio C++ VCTools / link.exe not found'
}

$pyInfo = Test-RealPython
if ($pyInfo.Found) {
    Write-CheckLine 'PASS' 'Python (for python_run)' "$($pyInfo.Version) ($($pyInfo.Path))"
} elseif ($pyInfo.StubOnly) {
    Write-CheckLine 'OPT' 'Python (for python_run)' 'Microsoft Store stub only in WindowsApps (install with -WithPython)'
} else {
    Write-CheckLine 'OPT' 'Python (for python_run)' 'Not installed (install with -WithPython)'
}

$tailscaleCmd = Get-Command tailscale.exe -ErrorAction SilentlyContinue
$tailscaleStd = 'C:\Program Files\Tailscale\tailscale.exe'
if ($null -ne $tailscaleCmd) {
    Write-CheckLine 'PASS' 'Tailscale (optional)' $tailscaleCmd.Source
} elseif (Test-Path -LiteralPath $tailscaleStd) {
    Write-CheckLine 'PASS' 'Tailscale (optional)' $tailscaleStd
} else {
    Write-CheckLine 'OPT' 'Tailscale (optional)' 'Not installed (optional for HTTPS Funnel; install with -WithTailscale)'
}

$skillAgents = Join-Path $env:USERPROFILE '.agents\skills\rust-anything\SKILL.md'
$skillGemini = Join-Path $env:USERPROFILE '.gemini\config\skills\rust-anything\SKILL.md'
if ((Test-Path -LiteralPath $skillAgents) -and (Test-Path -LiteralPath $skillGemini)) {
    Write-CheckLine 'PASS' 'Skill: rust-anything' 'Installed in .agents\skills & .gemini\config\skills'
} else {
    Write-CheckLine 'MISS' 'Skill: rust-anything' "Missing at $skillAgents or $skillGemini"
}

$rustAnythingCli = Get-Command rust-anything -ErrorAction SilentlyContinue
if ($null -ne $rustAnythingCli) {
    Write-CheckLine 'PASS' 'CLI: rust-anything' $rustAnythingCli.Source
} else {
    Write-CheckLine 'OPT' 'CLI: rust-anything' 'Not on PATH (skill markdown works standalone; CLI optional via npm/scoop)'
}

if ($CheckOnly) {
    Write-Output ""
    Write-Output "CheckOnly mode complete (no changes applied)."
    exit 0
}

if ($null -eq $wingetCmd) {
    Write-Error "winget.exe is required for automated installation."
    exit 1
}

if (-not $SkipRust) {
    if (-not $rustInfo.RustupFound) {
        Write-Output ""
        Write-Output "Installing Rustlang.Rustup (x86_64-pc-windows-msvc)..."
        & winget install -e --id Rustlang.Rustup --accept-package-agreements --accept-source-agreements
        if ($LASTEXITCODE -ne 0) {
            Write-Error "winget install Rustlang.Rustup failed with exit code $LASTEXITCODE"
            exit $LASTEXITCODE
        }
        Refresh-ProcessPath
    }

    $rustupExe = Get-Command rustup -ErrorAction SilentlyContinue
    if ($null -ne $rustupExe) {
        Write-Output "Ensuring stable-x86_64-pc-windows-msvc toolchain is active..."
        & $rustupExe.Source toolchain install stable-x86_64-pc-windows-msvc
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        & $rustupExe.Source default stable-x86_64-pc-windows-msvc
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    }
}

if (-not $SkipMsvc -and -not $msvcInfo.Installed) {
    Write-Output ""
    Write-Output "Installing Visual Studio 2022 Build Tools (Desktop development with C++)..."
    & winget install -e --id Microsoft.VisualStudio.2022.BuildTools --accept-package-agreements --accept-source-agreements --override "--quiet --wait --norestart --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
    if ($LASTEXITCODE -ne 0) {
        Write-Error "winget install Microsoft.VisualStudio.2022.BuildTools failed with exit code $LASTEXITCODE"
        exit $LASTEXITCODE
    }
}

if ($WithPython -and -not $pyInfo.Found) {
    Write-Output ""
    Write-Output "Installing Python 3.12..."
    & winget install -e --id Python.Python.3.12 --accept-package-agreements --accept-source-agreements
    if ($LASTEXITCODE -ne 0) {
        Write-Error "winget install Python.Python.3.12 failed with exit code $LASTEXITCODE"
        exit $LASTEXITCODE
    }
}

if ($WithTailscale -and ($null -eq $tailscaleCmd) -and -not (Test-Path -LiteralPath $tailscaleStd)) {
    Write-Output ""
    Write-Output "Installing Tailscale..."
    & winget install -e --id Tailscale.Tailscale --accept-package-agreements --accept-source-agreements
    if ($LASTEXITCODE -ne 0) {
        Write-Error "winget install Tailscale.Tailscale failed with exit code $LASTEXITCODE"
        exit $LASTEXITCODE
    }
}

Refresh-ProcessPath
$finalRust = Get-RustInfo
$finalMsvc = Get-MsvcInfo

Write-Output ""
Write-Output "=== Post-Setup Verification ==="
Write-Output ("Rustc : {0} (VersionOk={1}, MsvcTarget={2})" -f $finalRust.Version, $finalRust.VersionOk, $finalRust.MsvcTargetOk)
Write-Output ("MSVC  : Installed={0} ({1})" -f $finalMsvc.Installed, $finalMsvc.VsPath)

if (-not ($finalRust.RustcFound -and $finalRust.VersionOk -and $finalMsvc.Installed)) {
    Write-Warning "Open a new terminal to reload PATH and run setup-windows-env.ps1 -CheckOnly again."
    exit 1
}

Write-Output "Setup complete! Ready for Fase 0 branch setup and Wave 1."
exit 0
