<#
.SYNOPSIS
    Dispatches the 2 locked parallel Orca workers (gemini-4-hydrogen medium + grok-4.7 xhigh)
    for Waves 1..4 of the pc-mcp Windows native port.
.DESCRIPTION
    Compatible with Windows PowerShell 5.1.
    Follows Orca orchestration references/parallel-start.md: launches both workers
    concurrently using Start-Process with --spec-file, captures launch receipts, and exits
    so the orchestrator can wait reactively for Orca wake notifications.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [ValidateSet(1, 2, 3, 4)]
    [int]$Wave,

    [string]$RunId = '',
    [string]$BaseBranch = 'feat/windows-native-port',
    [switch]$DryRun,
    [switch]$KeepOpen
)

$ErrorActionPreference = 'Stop'

function Quote-WinArg {
    param([string]$Value)
    if ($Value -match '[\s"]') {
        return '"' + $Value.Replace('"', '\"') + '"'
    }
    return $Value
}

$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$repoRoot = Split-Path -Parent $scriptDir

$orcaCli = if (-not [string]::IsNullOrWhiteSpace($env:ORCA_CLI_COMMAND)) {
    $env:ORCA_CLI_COMMAND
} else {
    'C:\Users\CT ARSA\AppData\Local\Programs\orca\resources\bin\orca.exe'
}

if (-not $DryRun -and -not (Test-Path -LiteralPath $orcaCli)) {
    Write-Error "Orca CLI not found at '$orcaCli'."
    exit 1
}

$waveDefs = @{
    1 = @(
        [pscustomobject]@{
            Lane = 'w1-gemini'
            Agent = 'antigravity'
            Model = 'gemini-4-hydrogen'
            Effort = 'medium'
            SpecRel = 'docs/windows-port/specs/w1-gemini.md'
            WorktreeMode = 'new-child'
            WorktreeName = 'w1-metal-core'
            Title = 'W1-G: pc-metal + pc-core Windows port'
        },
        [pscustomobject]@{
            Lane = 'w1-grok'
            Agent = 'grok'
            Model = 'grok-4.7'
            Effort = 'xhigh'
            SpecRel = 'docs/windows-port/specs/w1-grok.md'
            WorktreeMode = 'new-child'
            WorktreeName = 'w1-schemas-computer-cli'
            Title = 'W1-X: pc-mcp + pc-computer + tunnel + systemd'
        }
    )
    2 = @(
        [pscustomobject]@{
            Lane = 'w2-gemini'
            Agent = 'antigravity'
            Model = 'gemini-4-hydrogen'
            Effort = 'medium'
            SpecRel = 'docs/windows-port/specs/w2-gemini.md'
            WorktreeMode = 'new-child'
            WorktreeName = 'w2-workspace-security'
            Title = 'W2-G: pc-workspace Windows security & NTFS'
        },
        [pscustomobject]@{
            Lane = 'w2-grok'
            Agent = 'grok'
            Model = 'grok-4.7'
            Effort = 'xhigh'
            SpecRel = 'docs/windows-port/specs/w2-grok.md'
            WorktreeMode = 'new-child'
            WorktreeName = 'w2-exec-windows'
            Title = 'W2-X: pc-exec PowerShell + Python + pipe reader'
        }
    )
    3 = @(
        [pscustomobject]@{
            Lane = 'w3-gemini'
            Agent = 'antigravity'
            Model = 'gemini-4-hydrogen'
            Effort = 'medium'
            SpecRel = 'docs/windows-port/specs/w3-gemini.md'
            WorktreeMode = 'new-child'
            WorktreeName = 'w3-cli-tui'
            Title = 'W3-G: pc-cli Cargo.toml + TUI Win32 Console'
        },
        [pscustomobject]@{
            Lane = 'w3-grok'
            Agent = 'grok'
            Model = 'grok-4.7'
            Effort = 'xhigh'
            SpecRel = 'docs/windows-port/specs/w3-grok.md'
            WorktreeMode = 'new-child'
            WorktreeName = 'w3-main-tests-installer'
            Title = 'W3-X: main.rs + security tests + Antigravity install.ps1'
        }
    )
    4 = @(
        [pscustomobject]@{
            Lane = 'w4-gemini'
            Agent = 'antigravity'
            Model = 'gemini-4-hydrogen'
            Effort = 'medium'
            SpecRel = 'docs/windows-port/specs/w4-gemini.md'
            WorktreeMode = 'current'
            WorktreeName = ''
            Title = 'W4-G: Whole-branch security & Linux-parity audit'
        },
        [pscustomobject]@{
            Lane = 'w4-grok'
            Agent = 'grok'
            Model = 'grok-4.7'
            Effort = 'xhigh'
            SpecRel = 'docs/windows-port/specs/w4-grok.md'
            WorktreeMode = 'current'
            WorktreeName = ''
            Title = 'W4-X: Live pc.exe smoke test & installer dry-run'
        }
    )
}

$workers = $waveDefs[$Wave]
$commands = @()

foreach ($w in $workers) {
    $specAbs = Join-Path $repoRoot ($w.SpecRel -replace '/', '\')
    if (-not (Test-Path -LiteralPath $specAbs)) {
        Write-Error "Spec file missing: $specAbs"
        exit 1
    }

    $argsList = @(
        'orchestration', 'worker-start',
        '--environment', 'local',
        '--spec-file', $w.SpecRel,
        '--task-title', $w.Title,
        '--agent', $w.Agent,
        '--model', $w.Model,
        '--effort', $w.Effort
    )

    if ($w.WorktreeMode -eq 'current') {
        $argsList += @('--worktree', 'current')
    } else {
        $argsList += @('--worktree', 'new-child', '--name', $w.WorktreeName, '--base-branch', $BaseBranch)
    }

    if (-not [string]::IsNullOrWhiteSpace($RunId)) {
        $argsList += @('--run', $RunId)
    }
    if ($KeepOpen) {
        $argsList += '--keep-open'
    }
    $argsList += '--json'

    $argString = ($argsList | ForEach-Object { Quote-WinArg $_ }) -join ' '
    $commands += [pscustomobject]@{
        Worker = $w
        SpecAbs = $specAbs
        ArgString = $argString
    }
}

Write-Output "=== Wave $Wave Parallel Dispatch Plan (2 Locked Workers) ==="
Write-Output "Repo Root : $repoRoot"
Write-Output "Orca CLI  : $orcaCli"
if (-not [string]::IsNullOrWhiteSpace($RunId)) {
    Write-Output "Run ID    : $RunId"
}
Write-Output ""

foreach ($c in $commands) {
    Write-Output "[$($c.Worker.Lane)] $(Quote-WinArg $orcaCli) $($c.ArgString)"
}

if ($DryRun) {
    Write-Output ""
    Write-Output "DryRun complete (no workers spawned)."
    exit 0
}

$receiptDir = New-Item -ItemType Directory -Path (Join-Path $env:TEMP ("pc-mcp-wave$Wave-" + [guid]::NewGuid().ToString('N')))
Write-Output ""
Write-Output "Spawning Wave $Wave workers in parallel (receipts -> $($receiptDir.FullName))..."

$starts = foreach ($c in $commands) {
    $lane = $c.Worker.Lane
    $outPath = Join-Path $receiptDir.FullName "$lane.out"
    $errPath = Join-Path $receiptDir.FullName "$lane.err"
    $proc = Start-Process -FilePath $orcaCli -NoNewWindow -PassThru -WorkingDirectory $repoRoot `
        -ArgumentList $c.ArgString -RedirectStandardOutput $outPath -RedirectStandardError $errPath
    $null = $proc.Handle
    [pscustomobject]@{
        Lane = $lane
        Process = $proc
        OutPath = $outPath
        ErrPath = $errPath
    }
}

$hadFailure = $false
foreach ($s in $starts) {
    $s.Process.WaitForExit()
    $code = $s.Process.ExitCode
    if ($code -ne 0) { $hadFailure = $true }
    Write-Output "=== $($s.Lane) launch exit $code ==="
    if (Test-Path -LiteralPath $s.OutPath) {
        Get-Content -LiteralPath $s.OutPath
    }
    if (Test-Path -LiteralPath $s.ErrPath) {
        $errTxt = Get-Content -LiteralPath $s.ErrPath
        if ($errTxt) {
            Write-Output "--- stderr ($($s.Lane)) ---"
            $errTxt
        }
    }
}

if ($hadFailure) {
    Write-Warning "One or more worker-start calls exited non-zero. Check receipts above and 'orca orchestration worker-list --environment local' before retrying."
    exit 1
}

Write-Output "Wave $Wave workers started cleanly. End turn now and wait for Orca wake notifications."
exit 0
