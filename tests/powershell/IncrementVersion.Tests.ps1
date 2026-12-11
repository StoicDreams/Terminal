# Proxy Terminal's IncrementVersion.ps1: the package's own version in Cargo.toml, and nothing else.

BeforeAll {
    . (Join-Path $PSScriptRoot 'Support.ps1')
    $manifest = "[package]`nname = `"proxsh`"`nversion = `"2.3.4`"`n`n[dependencies]`nregex = { version = `"2.3.4`" }`n"
    function New-VersionProject([string]$Folder = '') {
        $dir = New-TempFolder 'increment-version-'
        if ($Folder) { $dir = Join-Path $dir $Folder }
        [void][System.IO.Directory]::CreateDirectory((Join-Path $dir 'PowerShell'))
        [System.IO.File]::Copy((Join-Path $Scripts 'IncrementVersion.ps1'), (Join-Path $dir 'PowerShell' 'IncrementVersion.ps1'))
        [System.IO.File]::WriteAllText((Join-Path $dir 'Cargo.toml'), $manifest)
        $dir
    }
}

AfterAll { Remove-TestTemps }

Describe 'IncrementVersion.ps1' {
    It 'increments the patch, minor or major version, leaving what it depends on alone' -ForEach @(
        @{ Switch = @(); Expected = '2.3.5' }
        @{ Switch = @('-minor'); Expected = '2.4.0' }
        @{ Switch = @('-major'); Expected = '3.0.0' }
    ) {
        $dir = New-VersionProject
        $result = Invoke-Script $dir (Join-Path $dir 'PowerShell' 'IncrementVersion.ps1') $Switch
        $result.Code | Should -Be 0 -Because $result.Output
        $text = [System.IO.File]::ReadAllText((Join-Path $dir 'Cargo.toml'))
        $text | Should -BeExactly $manifest.Replace('version = "2.3.4"', "version = ""$Expected""").Replace("regex = { version = `"$Expected`" }", 'regex = { version = "2.3.4" }')
    }

    It "works in a folder named with [ ], and fails without a version to increment" {
        $dir = New-VersionProject 'app [old]'
        $result = Invoke-Script $dir (Join-Path $dir 'PowerShell' 'IncrementVersion.ps1')
        $result.Code | Should -Be 0 -Because $result.Output
        [System.IO.File]::ReadAllText((Join-Path $dir 'Cargo.toml')) | Should -MatchExactly (Text 'version = "2.3.5"')
        [System.IO.File]::WriteAllText((Join-Path $dir 'Cargo.toml'), "[package]`nname = `"x`"`n")
        $result = Invoke-Script $dir (Join-Path $dir 'PowerShell' 'IncrementVersion.ps1')
        $result.Code | Should -Be 1
        $result.Output | Should -MatchExactly (Text 'Cargo.toml has no version line')
    }
}
