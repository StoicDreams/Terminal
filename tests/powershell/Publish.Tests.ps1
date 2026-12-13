# Proxy Terminal's Publish.ps1, with stand-ins for cargo and its other scripts, in a temporary folder.

BeforeAll {
    . (Join-Path $PSScriptRoot 'Support.ps1')
    # A stand-in for a script Publish runs, which writes what it was asked to its log
    function Get-Stub([string]$Name) {
        @'
param([switch]$major, [switch]$minor)
"{name} major=$major minor=$minor" | Add-Content -LiteralPath $env:PUBLISH_LOG
if ($env:PUBLISH_FAIL -eq '{name}') { exit 3 }
# (Waits for the Rust tests to start, so it passes only beside them)
if ($env:PUBLISH_MEET -eq '{name}') {
    $until = (Get-Date).AddSeconds(60)
    while (-not ((Get-Content -LiteralPath $env:PUBLISH_LOG) -contains 'cargo test') -and (Get-Date) -lt $until) { Start-Sleep -Milliseconds 50 }
    if (-not ((Get-Content -LiteralPath $env:PUBLISH_LOG) -contains 'cargo test')) { exit 4 }
}
'@.Replace('{name}', $Name)
    }
    # The log's lines with those from `$From` to `$To` (the tests, run at once) in name order
    function Get-Order([string[]]$Lines, [int]$From, [int]$To) {
        @($Lines | Select-Object -First $From) + @($Lines[$From..$To] | Sort-Object) + @($Lines | Select-Object -Skip ($To + 1))
    }
    <# Runs Publish.ps1 in a new project whose cargo writes its arguments to the log, and fails when told to. #>
    function Invoke-Publish([string[]]$Arguments = @(), [hashtable]$Environment = @{}, [switch]$ScriptTests) {
        $dir = New-TempFolder 'publish-'
        [void][System.IO.Directory]::CreateDirectory((Join-Path $dir 'PowerShell'))
        [System.IO.File]::Copy((Join-Path $Scripts 'Publish.ps1'), (Join-Path $dir 'PowerShell' 'Publish.ps1'))
        foreach ($step in 'IncrementVersion', 'TestScripts') { Write-File $dir "PowerShell/$step.ps1" (Get-Stub $step) }
        if ($ScriptTests) { Write-File $dir 'tests/powershell/Example.Tests.ps1' '' }
        $bin = Join-Path $dir 'bin'
        Write-File $bin 'cargo' "#!/bin/sh`necho `"cargo `$*`" >> `"`$PUBLISH_LOG`"`ncase `"`$*`" in 'update --workspace'*) pwd >> `"`$PUBLISH_RELOCKED`";; esac`n[ `"`$PUBLISH_FAIL`" = `"cargo `$1`" ] && exit 4`nexit 0`n"
        Write-File $bin 'cargo.cmd' "@echo cargo %* >> `"%PUBLISH_LOG%`"`r`n@if `"%1 %2`"==`"update --workspace`" cd >> `"%PUBLISH_RELOCKED%`"`r`n@if `"%PUBLISH_FAIL%`"==`"cargo %1`" exit /b 4`r`n"
        if (-not $IsWindows) { [System.IO.File]::SetUnixFileMode((Join-Path $bin 'cargo'), [System.IO.UnixFileMode]'UserRead, UserWrite, UserExecute') }
        $log = Join-Path $dir 'publish.log'
        $path = "$bin$([System.IO.Path]::PathSeparator)$env:PATH"
        $result = Invoke-Script $dir (Join-Path $dir 'PowerShell' 'Publish.ps1') $Arguments (Join-Env @{ PUBLISH_LOG = $log; PUBLISH_RELOCKED = (Join-Path $dir 'relocked.log'); PATH = $path }, $Environment)
        # (The project's folder differs each run)
        $lines = @(Read-Lines $log | ForEach-Object { $_.Replace((Join-Path $dir 'Cargo.toml'), 'PROJECT/Cargo.toml') })
        [pscustomobject]@{ Code = $result.Code; Output = $result.Output; Dir = $dir; Lines = $lines; RelockedIn = (Read-Lines (Join-Path $dir 'relocked.log')) }
    }
}

AfterAll { Remove-TestTemps }

Describe 'Publish.ps1' {
    It 'updates the dependencies, runs the scripts'' tests, the Rust tests and the end-to-end tests at once, then increments the version' {
        $result = Invoke-Publish -ScriptTests -Environment @{ PUBLISH_MEET = 'TestScripts' }
        $result.Code | Should -Be 0 -Because $result.Output
        Get-Order $result.Lines 1 3 | Should -Be @('cargo update', 'cargo test', 'cargo test --manifest-path e2e/Cargo.toml', 'TestScripts major=False minor=False', 'IncrementVersion major=False minor=False', 'cargo update --workspace --manifest-path PROJECT/Cargo.toml')
        $result.Output | Should -MatchExactly (Text 'Ready to commit.')
        @(Get-ChildItem -LiteralPath (Join-Path $result.Dir '.logs')).Count | Should -Be 0
    }

    It '-Version minor and major reach IncrementVersion, and the skips leave their steps out' {
        (Invoke-Publish '-Version', 'minor', '-SkipCargoUpdate', '-SkipTests').Lines | Should -Be @('IncrementVersion major=False minor=True', 'cargo update --workspace --manifest-path PROJECT/Cargo.toml')
        Get-Order (Invoke-Publish '-Version', 'major', '-SkipIncrementVersion').Lines 1 2 | Should -Be @('cargo update', 'cargo test', 'cargo test --manifest-path e2e/Cargo.toml', 'cargo update --workspace --manifest-path PROJECT/Cargo.toml')
    }

    # (Cargo reads .cargo/config.toml from the folder it runs in and those above it: 2026-12-13, the lock committed named
    # a local checkout without its source, and CI's --locked build refused it)
    It 'writes Cargo.lock last, from outside the project, so local checkouts in .cargo/config.toml never reach it' {
        $result = Invoke-Publish '-SkipCargoUpdate', '-SkipTests', '-SkipIncrementVersion'
        $result.Code | Should -Be 0 -Because $result.Output
        $result.Lines | Should -Be @('cargo update --workspace --manifest-path PROJECT/Cargo.toml')
        @($result.RelockedIn).Count | Should -Be 1
        "$($result.RelockedIn)/".StartsWith($result.Dir) | Should -BeFalse -Because "it ran in $($result.RelockedIn)"
    }

    It 'failing tests stop it before the version, each named, leaving what it printed in .logs' {
        $result = Invoke-Publish -Environment @{ PUBLISH_FAIL = 'cargo test' }
        $result.Code | Should -Not -Be 0
        Get-Order $result.Lines 1 2 | Should -Be @('cargo update', 'cargo test', 'cargo test --manifest-path e2e/Cargo.toml')
        $logs = @(Get-ChildItem -LiteralPath (Join-Path $result.Dir '.logs'))
        $logs.Count | Should -Be 1
        $log = [System.IO.File]::ReadAllText($logs[0].FullName)
        $log | Should -MatchExactly (Text 'Run the Rust tests failed with exit code 4.')
        $log | Should -MatchExactly (Text 'Run the end-to-end tests failed with exit code 4.')
    }
}
