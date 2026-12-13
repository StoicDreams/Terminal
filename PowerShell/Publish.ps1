<#
.SYNOPSIS
Prepares Proxy Terminal for a commit: updates its Rust dependencies, runs every test (the scripts' with Pester, then
the Rust tests, then the end-to-end tests on this computer), increments the version, and then writes Cargo.lock for
crates.io's crates, whatever local checkouts this computer builds with.

.DESCRIPTION
Select this script in Task Proxy's Git Controller (Run Before Commit) to run it before every commit. If any step fails,
the commit is cancelled, and what it printed is kept in .logs (which git ignores).

.PARAMETER Version
Which part of the version to increment.

.PARAMETER SkipCargoUpdate
Do not run cargo update, so Cargo.lock keeps the dependency versions it has.

.PARAMETER SkipIncrementVersion
Leave the version as it is.

.PARAMETER SkipTests
Do not run the tests.
#>
[CmdletBinding()]
param(
    [ValidateSet('patch', 'minor', 'major')]
    [string]$Version = 'patch',
    [switch]$SkipCargoUpdate,
    [switch]$SkipIncrementVersion,
    [switch]$SkipTests
)
$ErrorActionPreference = 'Stop'

# A Publish that fails leaves everything it printed in .logs, so the failure can be read after the terminal is gone.
# Each Publish starts by clearing the logs before it, and one that passes leaves none.
$publishLogs = Join-Path (Split-Path $PSScriptRoot -Parent) '.logs'
if (Test-Path -LiteralPath $publishLogs) { Get-ChildItem -LiteralPath $publishLogs -Force | Remove-Item -Recurse -Force }
$null = New-Item -ItemType Directory -Force -Path $publishLogs
$publishLog = Join-Path $publishLogs ('publish-{0:yyyy-MM-dd-HHmmss}.log' -f (Get-Date))
$null = Start-Transcript -LiteralPath $publishLog -UseMinimalHeader
# (What programs print to their errors, such as cargo's progress, is shown plain: a real failure stops at the trap)
$publishErrorStyle = $PSStyle.Formatting.Error
$PSStyle.Formatting.Error = ''
trap {
    $PSStyle.Formatting.Error = $publishErrorStyle
    $null = Stop-Transcript
    Add-Content -LiteralPath $publishLog -Value ($_ | Out-String)
    Write-Host "Publish failed. What it printed is in $publishLog" -ForegroundColor Red
    break
}

function Invoke-Step([string]$Name, [string]$Script, [hashtable]$Arguments = @{}) {
    Write-Host "== $Name" -ForegroundColor Cyan
    $global:LASTEXITCODE = 0
    & (Join-Path $PSScriptRoot $Script) @Arguments
    if ($LASTEXITCODE) { throw "$Name failed with exit code $LASTEXITCODE." }
}

function Invoke-Check([string]$Name, [scriptblock]$Command) {
    Write-Host "== $Name" -ForegroundColor Cyan
    $global:LASTEXITCODE = 0
    & ([scriptblock]::Create("$Command 2>&1")) | ForEach-Object { "$_" } | Out-Host
    if ($LASTEXITCODE) { throw "$Name failed with exit code $LASTEXITCODE." }
}

# Checks that don't need each other's results, run at the same time: each in a PowerShell of its own, from this folder,
# with this one's environment, given as @{ Name; Command } (PowerShell, as text). Each one's output is shown once it
# ends, in the order given, so outputs never interleave, and every one that failed is named when Publish fails.
function Invoke-Together([object[]]$Checks) {
    $Checks = @($Checks | Where-Object { $_ })
    if ($Checks.Count -eq 0) { return }
    # PowerShell for them: pwsh where it's installed, else Proxy Terminal's proxsh, else this one
    $shell = (Get-Command pwsh -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1).Source
    if (-not $shell) { $shell = (Get-Command proxsh -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1).Source }
    if (-not $shell) { $shell = (Get-Process -Id $PID).Path }
    $work = [System.IO.Directory]::CreateTempSubdirectory('publish-checks-').FullName
    $here = (Get-Location).ProviderPath
    try {
        $started = for ($at = 0; $at -lt $Checks.Count; $at++) {
            $check = $Checks[$at]
            $script = Join-Path $work "check-$at.ps1"
            # (Its errors are read with its output, as text, as Invoke-Check reads them)
            Set-Content -LiteralPath $script -Value @(
                "Set-Location -LiteralPath $(ConvertTo-Quoted $here)"
                '$global:LASTEXITCODE = 0'
                "& { $($check.Command) } 2>&1 | ForEach-Object { `"`$_`" }"
                'exit $LASTEXITCODE'
            )
            Write-Host "== $($check.Name) (started)" -ForegroundColor Cyan
            $output = Join-Path $work "check-$at.out"
            $errors = Join-Path $work "check-$at.err"
            $process = Start-Process -FilePath $shell -ArgumentList "-NoProfile -NonInteractive -File `"$script`"" -RedirectStandardOutput $output -RedirectStandardError $errors -PassThru -NoNewWindow
            [pscustomobject]@{ Name = $check.Name; Output = $output; Errors = $errors; Process = $process }
        }
        $failed = foreach ($run in $started) {
            $run.Process.WaitForExit()
            Write-Host "== $($run.Name)" -ForegroundColor Cyan
            foreach ($file in $run.Output, $run.Errors) {
                if ((Test-Path -LiteralPath $file) -and (Get-Item -LiteralPath $file).Length -gt 0) { Get-Content -LiteralPath $file | Out-Host }
            }
            if ($run.Process.ExitCode) { "$($run.Name) failed with exit code $($run.Process.ExitCode)." }
        }
        if ($failed) {
            # (Each on a line of its own, as the error's own text is wrapped)
            foreach ($line in $failed) { Write-Host $line -ForegroundColor Red }
            throw ($failed -join ' ')
        }
    }
    finally {
        Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
    }
}

# Text as a PowerShell string that reads as it is.
function ConvertTo-Quoted([string]$Text) { "'" + $Text.Replace("'", "''") + "'" }

# (Back with Set-Location -LiteralPath: Pop-Location reads [ ] in a folder's name as a wildcard, 2026-12-10)
$startedIn = (Get-Location).ProviderPath
Set-Location -LiteralPath (Split-Path $PSScriptRoot -Parent)
try {
    # First, so the tests use the updated dependencies (and the security fixes they bring).
    if (-not $SkipCargoUpdate) { Invoke-Check 'Update the Rust dependencies' { cargo update } }
    if (-not $SkipTests) {
        # The scripts' tests run here only, never in the deploy workflow, which tests the builds.
        # All at once (Invoke-Together)
        Invoke-Together @(
            if (Test-Path 'tests/powershell') { @{ Name = "Run the scripts' tests"; Command = "& $(ConvertTo-Quoted (Join-Path $PSScriptRoot 'TestScripts.ps1'))" } }
            @{ Name = 'Run the Rust tests'; Command = 'cargo test' }
            # Here only, never in the deploy workflow: these ask the real computer (its processes, ports and clock).
            @{ Name = 'Run the end-to-end tests'; Command = 'cargo test --manifest-path e2e/Cargo.toml' }
        )
    }
    # Last, once everything has passed, so a Publish that fails leaves the version alone and running it again bumps it
    # only once.
    if (-not $SkipIncrementVersion) {
        $versionArguments = @{}
        if ($Version -eq 'major') { $versionArguments.major = $true }
        if ($Version -eq 'minor') { $versionArguments.minor = $true }
        Invoke-Step "Increment the $Version version" 'IncrementVersion.ps1' $versionArguments
    }
    # Cargo.lock as everyone else builds it, with the crate's own version: cargo run in this folder reads the git-ignored
    # .cargo/config.toml, whose local Fabric checkouts are locked without their crates.io source, so CI's --locked build
    # refused the lock (2026-12-13). Cargo looks for that file from the folder it runs in, so this runs elsewhere. Always,
    # and last, as every cargo command above writes the checkouts back.
    $manifest = Join-Path (Get-Location).ProviderPath 'Cargo.toml'
    Set-Location -LiteralPath ([System.IO.Path]::GetTempPath())
    Invoke-Check 'Write Cargo.lock for crates.io' { cargo update --workspace --manifest-path $manifest }
    $PSStyle.Formatting.Error = $publishErrorStyle
    $null = Stop-Transcript
    Remove-Item -LiteralPath $publishLog -Force -ErrorAction SilentlyContinue
    Write-Host 'Ready to commit.' -ForegroundColor Green
}
finally {
    Set-Location -LiteralPath $startedIn
}
