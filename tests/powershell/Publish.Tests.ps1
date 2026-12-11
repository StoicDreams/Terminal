# Proxy Terminal's Publish.ps1, with stand-ins for cargo and its other scripts, in a temporary folder.

BeforeAll {
    . (Join-Path $PSScriptRoot 'Support.ps1')
    # A stand-in for a script Publish runs, which writes what it was asked to its log
    function Get-Stub([string]$Name) {
        @'
param([switch]$major, [switch]$minor)
"{name} major=$major minor=$minor" | Add-Content -LiteralPath $env:PUBLISH_LOG
if ($env:PUBLISH_FAIL -eq '{name}') { exit 3 }
'@.Replace('{name}', $Name)
    }
    <# Runs Publish.ps1 in a new project whose cargo writes its arguments to the log, and fails when told to. #>
    function Invoke-Publish([string[]]$Arguments = @(), [hashtable]$Environment = @{}, [switch]$ScriptTests) {
        $dir = New-TempFolder 'publish-'
        [void][System.IO.Directory]::CreateDirectory((Join-Path $dir 'PowerShell'))
        [System.IO.File]::Copy((Join-Path $Scripts 'Publish.ps1'), (Join-Path $dir 'PowerShell' 'Publish.ps1'))
        foreach ($step in 'IncrementVersion', 'TestScripts') { Write-File $dir "PowerShell/$step.ps1" (Get-Stub $step) }
        if ($ScriptTests) { Write-File $dir 'tests/powershell/Example.Tests.ps1' '' }
        $bin = Join-Path $dir 'bin'
        Write-File $bin 'cargo' "#!/bin/sh`necho `"cargo `$*`" >> `"`$PUBLISH_LOG`"`n[ `"`$PUBLISH_FAIL`" = `"cargo `$1`" ] && exit 4`nexit 0`n"
        Write-File $bin 'cargo.cmd' "@echo cargo %* >> `"%PUBLISH_LOG%`"`r`n@if `"%PUBLISH_FAIL%`"==`"cargo %1`" exit /b 4`r`n"
        if (-not $IsWindows) { [System.IO.File]::SetUnixFileMode((Join-Path $bin 'cargo'), [System.IO.UnixFileMode]'UserRead, UserWrite, UserExecute') }
        $log = Join-Path $dir 'publish.log'
        $path = "$bin$([System.IO.Path]::PathSeparator)$env:PATH"
        $result = Invoke-Script $dir (Join-Path $dir 'PowerShell' 'Publish.ps1') $Arguments (Join-Env @{ PUBLISH_LOG = $log; PATH = $path }, $Environment)
        [pscustomobject]@{ Code = $result.Code; Output = $result.Output; Dir = $dir; Lines = (Read-Lines $log) }
    }
}

AfterAll { Remove-TestTemps }

Describe 'Publish.ps1' {
    It 'updates the dependencies, runs the scripts'' tests, the Rust tests and the end-to-end tests, then increments the version' {
        $result = Invoke-Publish -ScriptTests
        $result.Code | Should -Be 0 -Because $result.Output
        $result.Lines | Should -Be @('cargo update', 'TestScripts major=False minor=False', 'cargo test', 'cargo test --manifest-path e2e/Cargo.toml', 'IncrementVersion major=False minor=False', 'cargo update --workspace --offline')
        $result.Output | Should -MatchExactly (Text 'Ready to commit.')
        @(Get-ChildItem -LiteralPath (Join-Path $result.Dir '.logs')).Count | Should -Be 0
    }

    It '-Version minor and major reach IncrementVersion, and the skips leave their steps out' {
        (Invoke-Publish '-Version', 'minor', '-SkipCargoUpdate', '-SkipTests').Lines | Should -Be @('IncrementVersion major=False minor=True', 'cargo update --workspace --offline')
        (Invoke-Publish '-Version', 'major', '-SkipIncrementVersion').Lines | Should -Be @('cargo update', 'cargo test', 'cargo test --manifest-path e2e/Cargo.toml')
    }

    It 'failing tests stop it before the version, leaving what it printed in .logs' {
        $result = Invoke-Publish -Environment @{ PUBLISH_FAIL = 'cargo test' }
        $result.Code | Should -Not -Be 0
        $result.Lines | Should -Be @('cargo update', 'cargo test')
        $logs = @(Get-ChildItem -LiteralPath (Join-Path $result.Dir '.logs'))
        $logs.Count | Should -Be 1
        [System.IO.File]::ReadAllText($logs[0].FullName) | Should -MatchExactly (Text 'Run the Rust tests failed with exit code 4.')
    }
}
