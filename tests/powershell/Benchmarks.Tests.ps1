# Proxy Terminal's Benchmarks.ps1, on small benchmarks in a temporary folder, with a stand-in for proxsh that runs
# scripts with pwsh and "translates" by copying (or one that prints something else).

BeforeAll {
    . (Join-Path $PSScriptRoot 'Support.ps1')
    $PwshPath = (Get-Command pwsh).Source

    <# A new project with Benchmarks.ps1 and these benchmarks ({name = script}). #>
    function New-Project([hashtable]$Benchmarks) {
        $dir = New-TempFolder 'benchmarks-'
        [void][System.IO.Directory]::CreateDirectory((Join-Path $dir 'PowerShell'))
        [System.IO.File]::Copy((Join-Path $Scripts 'Benchmarks.ps1'), (Join-Path $dir 'PowerShell' 'Benchmarks.ps1'))
        foreach ($name in $Benchmarks.Keys) { Write-File $dir "benchmarks/$name.ps1" $Benchmarks[$name] }
        $dir
    }

    <# A proxsh stand-in that gives its version, and prints "other" for any script. #>
    function New-OtherProx([string]$Dir) {
        $bin = Join-Path $Dir 'bin'
        Write-File $bin 'proxsh' "#!/bin/sh`nif [ `"`$1`" = `"--version`" ]; then echo 'proxsh 9.9.9'; else echo other; fi`n"
        Write-File $bin 'proxsh.cmd' "@if `"%1`"==`"--version`" (echo proxsh 9.9.9) else (echo other)`r`n"
        if ($IsWindows) { return Join-Path $bin 'proxsh.cmd' }
        [System.IO.File]::SetUnixFileMode((Join-Path $bin 'proxsh'), [System.IO.UnixFileMode]'UserRead, UserWrite, UserExecute')
        Join-Path $bin 'proxsh'
    }

    <# A proxsh stand-in that runs a .ps1 or .proxsh with pwsh, and translates a script by copying it, except that it
    refuses one with Get-Counter, and a "# translated: x" line becomes x. #>
    function New-StandInProx([string]$Dir) {
        $bin = Join-Path $Dir 'standin'
        Write-File $bin 'proxsh.ps1' @'
$all = @($args)
if ($all[0] -eq '--version') { 'proxsh 9.9.9'; exit 0 }
if ($all[0] -eq 'translate') {
    $text = [System.IO.File]::ReadAllText($all[1])
    if ($text -match 'Get-Counter') { [Console]::Error.WriteLine("line 1: the cmdlet Get-Counter isn't translated"); exit 1 }
    [Console]::Out.Write(($text -replace '(?m)^.*# translated: (.*)$', '$1'))
    exit 0
}
$file = [System.IO.Path]::GetFullPath($all[-1])
if ($file -like '*.proxsh') { & ([scriptblock]::Create([System.IO.File]::ReadAllText($file))) } else { & $file }
exit ($LASTEXITCODE ?? 0)
'@
        Write-File $bin 'proxsh' "#!/bin/sh`nexec pwsh -NoProfile -NonInteractive -File `"`$(dirname `"`$0`")/proxsh.ps1`" `"`$@`"`n"
        Write-File $bin 'proxsh.cmd' "@pwsh -NoProfile -NonInteractive -File `"%~dp0proxsh.ps1`" %*`r`n@exit /b %ERRORLEVEL%`r`n"
        if ($IsWindows) { return Join-Path $bin 'proxsh.cmd' }
        [System.IO.File]::SetUnixFileMode((Join-Path $bin 'proxsh'), [System.IO.UnixFileMode]'UserRead, UserWrite, UserExecute')
        Join-Path $bin 'proxsh'
    }

    function Invoke-Benchmarks([string]$Dir, [string[]]$Arguments = @(), [string]$Prox = (New-StandInProx $Dir), [int]$Runs = 1) {
        Invoke-Script $Dir (Join-Path $Dir 'PowerShell' 'Benchmarks.ps1') (@('-Runs', $Runs, '-Prox', $Prox) + $Arguments)
    }

    function Read-Results([string]$Dir) {
        @(Get-Content -LiteralPath (Join-Path $Dir 'benchmarks' 'results.json') -Raw | ConvertFrom-Json)
    }
}

AfterAll { Remove-TestTemps }

Describe 'Benchmarks.ps1' {
    It 'times every benchmark with pwsh, proxsh and proxsh on its .proxsh translation, compares their output, and saves the results' {
        $dir = New-Project @{ Hello = "# Says hello.`nWrite-Output 'hello'"; Count = "# Counts.`n(1..10 | Measure-Object -Sum).Sum" }
        $result = Invoke-Benchmarks $dir
        $result.Code | Should -Be 0 -Because $result.Output
        $rows = Read-Results $dir
        $rows.Name | Should -Be @('Count', 'Hello')
        $rows[1].Description | Should -Be 'Says hello.'
        $rows | ForEach-Object {
            $_.SameOutput | Should -BeTrue
            $_.PwshMs | Should -BeGreaterThan 0
            $_.ProxMs | Should -BeGreaterThan 0
            $_.TranslatedMs | Should -BeGreaterThan 0
            $_.Runs | Should -Be 1
        }
        $markdown = Read-File $dir 'benchmarks/Results.md'
        $markdown | Should -MatchExactly (Text 'Median of 1 runs each')
        $markdown | Should -MatchExactly (Text '| pwsh | proxsh .ps1 | proxsh .proxsh | Faster (.ps1) | Faster (.proxsh) |')
        $markdown | Should -MatchExactly '\| Hello \| Says hello\. \| [\d.]+ m?s \| [\d.]+ m?s \| [\d.]+ m?s \| (proxsh|pwsh) [\d.]+× \| (proxsh|pwsh) [\d.]+× \| yes \|'
        @(Get-ChildItem -LiteralPath (Join-Path $dir 'benchmarks') -Recurse -Filter '*.proxsh').Count | Should -Be 0 -Because 'translations are written outside the project'
    }

    It 'fails when the .proxsh translation prints something else, or proxsh can''t translate a benchmark' {
        $dir = New-Project @{ Hello = "'hello' # translated: 'changed'" }
        $result = Invoke-Benchmarks $dir
        $result.Code | Should -Be 1
        $result.Output | Should -MatchExactly (Text "proxsh .ps1 gave:`nhello`nproxsh .proxsh gave:`nchanged")
        (Read-Results $dir)[0].SameOutput | Should -BeFalse

        $refused = New-Project @{ Counter = "Get-Counter"; Fine = "'fine'" }
        $result = Invoke-Benchmarks $refused
        $result.Code | Should -Be 1
        $result.Output | Should -MatchExactly (Text "proxsh couldn't translate it (exit code 1)")
        $result.Output | Should -MatchExactly (Text "Get-Counter isn't translated")
        $rows = Read-Results $refused
        $rows[0].Problem | Should -Be "proxsh couldn't translate it (exit code 1)"
        $rows[1].SameOutput | Should -BeTrue
    }

    It '-Name runs only the benchmarks it matches, keeping the other rows and dropping those of removed benchmarks' {
        $dir = New-Project @{ Alpha = "'a'"; Beta = "'b'"; Gone = "'g'" }
        (Invoke-Benchmarks $dir).Code | Should -Be 0
        $before = Read-Results $dir
        Remove-Item -LiteralPath (Join-Path $dir 'benchmarks' 'Gone.ps1')
        $result = Invoke-Benchmarks $dir '-Name', 'B*' -Runs 2
        $result.Code | Should -Be 0 -Because $result.Output
        $result.Output | Should -Not -MatchExactly 'Alpha'
        $after = Read-Results $dir
        $after.Name | Should -Be @('Alpha', 'Beta')
        $after[0].PwshMs | Should -Be $before[0].PwshMs
        $after[1].Runs | Should -Be 2
        (Invoke-Benchmarks $dir '-Name', 'Nothing').Code | Should -Be 1
    }

    It 'fails when proxsh prints something else, or a benchmark fails, and saves nothing with -NoSave' {
        $dir = New-Project @{ Hello = "'hello'" }
        $result = Invoke-Benchmarks $dir -Prox (New-OtherProx $dir)
        $result.Code | Should -Be 1
        $result.Output | Should -MatchExactly (Text "pwsh gave:`nhello`nproxsh .ps1 gave:`nother`nproxsh .proxsh gave:`nother")
        (Read-Results $dir)[0].SameOutput | Should -BeFalse
        Read-File $dir 'benchmarks/Results.md' | Should -MatchExactly '\| \*\*no\*\* \|'

        $broken = New-Project @{ Broken = 'exit 3' }
        $result = Invoke-Benchmarks $broken '-NoSave'
        $result.Code | Should -Be 1
        $result.Output | Should -MatchExactly (Text 'pwsh failed (exit code 3)')
        Test-Path (Join-Path $broken 'benchmarks' 'results.json') | Should -BeFalse
    }
}
