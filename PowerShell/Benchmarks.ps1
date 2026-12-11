<#
.SYNOPSIS
Times the PowerShell scripts in benchmarks/ run by pwsh, by Proxy Terminal's proxsh, and by proxsh pre-translated to
.proxsh, and keeps the results.

.DESCRIPTION
Each benchmark is one PowerShell script, timed three ways: run by pwsh, run by proxsh (which translates it each time
it starts), and translated once beforehand (proxsh translate) to a .proxsh script in a temporary folder that proxsh
runs. Each is run the same way, `-NoProfile -NonInteractive -File script`, in the project's folder. A run is timed from
starting the program to its end, so it counts each shell's start too, as a script run from a terminal or a Task Proxy
page pays. Each benchmark runs once each way first, unmeasured, to warm the disk cache and check all three give the
same output, then -Runs times each, turning which goes first; the median run is kept.

Results go to benchmarks/results.json and benchmarks/Results.md, which the Benchmarks page shows. Running some
benchmarks (-Name) replaces their rows and keeps the others'; rows of benchmarks no longer in benchmarks/ are dropped.
It ends with exit code 1 when a benchmark failed or couldn't be translated, or the three gave different output.

.PARAMETER Name
Run only the benchmarks whose name (the script's name without .ps1) matches one of these wildcards.

.PARAMETER Runs
How many measured runs of each benchmark each way. With fewer than the default 25, differences of a few milliseconds,
such as proxsh's .ps1 against its .proxsh, change places from one run of the benchmarks to the next.

.PARAMETER Prox
The proxsh program to time. By default it's built (cargo build --release) and target/release/proxsh is used.

.PARAMETER Pwsh
The PowerShell program to time.

.PARAMETER NoSave
Show the results without writing them to benchmarks/.
#>
[CmdletBinding()]
param(
    [string[]]$Name,
    [ValidateRange(1, 100)]
    [int]$Runs = 25,
    [string]$Prox,
    [string]$Pwsh = 'pwsh',
    [switch]$NoSave
)
$ErrorActionPreference = 'Stop'

$Root = Split-Path $PSScriptRoot -Parent
$Folder = Join-Path $Root 'benchmarks'
$JsonPath = Join-Path $Folder 'results.json'
$MarkdownPath = Join-Path $Folder 'Results.md'

<# Runs a shell on a script to its end: how long it took, its exit code, its output and its errors. #>
function Measure-Run([string]$Program, [string]$Script) {
    $info = [System.Diagnostics.ProcessStartInfo]::new($Program)
    foreach ($argument in '-NoProfile', '-NonInteractive', '-File', $Script) { $info.ArgumentList.Add($argument) }
    $info.WorkingDirectory = $Root
    $info.UseShellExecute = $false
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    $clock = [System.Diagnostics.Stopwatch]::StartNew()
    try { $process = [System.Diagnostics.Process]::Start($info) }
    catch { throw "Could not run $Program`: $($_.Exception.Message)" }
    $output = $process.StandardOutput.ReadToEndAsync()
    $errors = $process.StandardError.ReadToEndAsync()
    if (-not $process.WaitForExit(600000)) {
        $process.Kill($true)
        throw "$Program -File $Script was still running after 10 minutes."
    }
    $process.WaitForExit()
    $clock.Stop()
    [pscustomobject]@{
        Ms     = $clock.Elapsed.TotalMilliseconds
        Code   = $process.ExitCode
        Output = ($output.Result -replace '\r\n', "`n").Trim()
        Errors = $errors.Result.Trim()
    }
}

function Get-Median([double[]]$Values) {
    $sorted = @($Values | Sort-Object)
    $middle = [math]::Floor($sorted.Count / 2)
    if ($sorted.Count % 2) { $sorted[$middle] } else { ($sorted[$middle - 1] + $sorted[$middle]) / 2 }
}

<# Milliseconds as people read them: 4.2 ms, 312 ms, 1.84 s. #>
function Format-Time([double]$Ms) {
    if ($Ms -ge 1000) { '{0:0.00} s' -f ($Ms / 1000) }
    elseif ($Ms -ge 100) { '{0:0} ms' -f $Ms }
    else { '{0:0.0} ms' -f $Ms }
}

<# Which was faster, pwsh or proxsh, and how many times over. #>
function Format-Faster([double]$PwshMs, [double]$ProxMs) {
    if ($PwshMs -le 0 -or $ProxMs -le 0) { return '' }
    if ($ProxMs -le $PwshMs) { 'proxsh {0:0.#}×' -f ($PwshMs / $ProxMs) } else { 'pwsh {0:0.#}×' -f ($ProxMs / $PwshMs) }
}

<# The benchmark's first comment line, which says what it measures. #>
function Get-Description([string]$Path) {
    $first = Get-Content -LiteralPath $Path -TotalCount 5 | Where-Object { $_ -match '^\s*#' } | Select-Object -First 1
    if ($first) { ($first -replace '^\s*#\s*', '').Trim() } else { '' }
}

function Write-Markdown([object[]]$Rows) {
    $lines = [System.Collections.Generic.List[string]]::new()
    if (-not $Rows.Count) {
        $lines.Add('No benchmarks have been run yet.')
    }
    else {
        $latest = $Rows | Sort-Object Ran -Descending | Select-Object -First 1
        $lines.Add("Median of $($latest.Runs) runs each, from starting the shell to its end, on $($latest.System): pwsh $($latest.PwshVersion), proxsh $($latest.ProxVersion), run $($latest.Ran). proxsh .ps1 translates the script each time it starts; proxsh .proxsh runs it translated beforehand.")
        $lines.Add('')
        $lines.Add('| Benchmark | What it measures | pwsh | proxsh .ps1 | proxsh .proxsh | Faster (.ps1) | Faster (.proxsh) | Same output | Ran |')
        $lines.Add('|---|---|--:|--:|--:|---|---|---|---|')
        foreach ($row in $Rows) {
            $pwshTime = if ($row.PwshMs) { Format-Time $row.PwshMs } else { '' }
            $proxTime = if ($row.ProxMs) { Format-Time $row.ProxMs } else { '' }
            # (Rows saved before .proxsh was timed have no TranslatedMs)
            $translatedMs = if ($row.PSObject.Properties['TranslatedMs']) { [double]$row.TranslatedMs } else { 0 }
            $translatedTime = if ($translatedMs) { Format-Time $translatedMs } else { '' }
            $outcome = if ($row.Problem) { "**$($row.Problem)**" } elseif ($row.SameOutput) { 'yes' } else { '**no**' }
            $lines.Add("| $($row.Name) | $($row.Description) | $pwshTime | $proxTime | $translatedTime | $(Format-Faster $row.PwshMs $row.ProxMs) | $(Format-Faster $row.PwshMs $translatedMs) | $outcome | $($row.Ran) |")
        }
    }
    [System.IO.File]::WriteAllText($MarkdownPath, ($lines -join "`n") + "`n")
}

$scripts = @(Get-ChildItem -LiteralPath $Folder -Filter '*.ps1' -File | Sort-Object Name)
if ($Name) {
    $scripts = @($scripts | Where-Object { $benchmark = $_.BaseName; @($Name | Where-Object { $benchmark -like $_ }).Count })
}
if (-not $scripts.Count) {
    Write-Host "No benchmark in benchmarks/ matches $($Name -join ', ')." -ForegroundColor Red
    exit 1
}

if (-not $Prox) {
    Write-Host 'Building proxsh (cargo build --release).' -ForegroundColor Cyan
    $startedIn = (Get-Location).ProviderPath; Set-Location -LiteralPath $Root
    try { cargo build --release }
    finally { Set-Location -LiteralPath $startedIn }
    if ($LASTEXITCODE) { throw "The build failed with exit code $LASTEXITCODE." }
    $Prox = Join-Path $Root 'target' 'release' ($IsWindows ? 'proxsh.exe' : 'proxsh')
}

$pwshVersion = (& $Pwsh -NoProfile -NonInteractive -Command '$PSVersionTable.PSVersion.ToString()' | Out-String).Trim()
$proxVersion = ((& $Prox --version | Out-String).Trim() -replace '^\D*', '')
$system = [System.Runtime.InteropServices.RuntimeInformation]::OSDescription.Trim()
$today = Get-Date -Format 'yyyy-MM-dd HH:mm'

# The three ways each benchmark is timed: the program, and whether it runs the .ps1 or its .proxsh translation.
$ways = [ordered]@{
    'pwsh'           = @{ Program = $Pwsh; Translated = $false }
    'proxsh .ps1'    = @{ Program = $Prox; Translated = $false }
    'proxsh .proxsh' = @{ Program = $Prox; Translated = $true }
}
$wayNames = @($ways.Keys)
# (The translations are written outside the project, so a run leaves nothing behind in benchmarks/)
$translations = [System.IO.Directory]::CreateTempSubdirectory('proxsh-benchmarks-').FullName

$rows = [System.Collections.Generic.List[object]]::new()
$failed = $false
try {
    foreach ($script in $scripts) {
        $relative = [System.IO.Path]::GetRelativePath($Root, $script.FullName)
        Write-Host "$($script.BaseName): " -NoNewline
        $row = [ordered]@{
            Name         = $script.BaseName
            Description  = Get-Description $script.FullName
            PwshMs       = 0
            ProxMs       = 0
            TranslatedMs = 0
            SameOutput   = $false
            Problem      = ''
            Runs         = $Runs
            PwshVersion  = $pwshVersion
            ProxVersion  = $proxVersion
            System       = $system
            Ran          = $today
        }
        $translated = Join-Path $translations "$($script.BaseName).proxsh"
        $translation = (& $Prox translate $script.FullName 2>&1 | Out-String)
        if ($LASTEXITCODE) {
            $row.Problem = "proxsh couldn't translate it (exit code $LASTEXITCODE)"
            Write-Host $row.Problem -ForegroundColor Red
            Write-Host $translation.Trim()
            $failed = $true
            $rows.Add([pscustomobject]$row)
            continue
        }
        [System.IO.File]::WriteAllText($translated, $translation)
        $files = @{ $false = $relative; $true = $translated }

        $first = [ordered]@{}
        foreach ($way in $wayNames) {
            $first[$way] = Measure-Run $ways[$way].Program $files[$ways[$way].Translated]
            if ($first[$way].Code) {
                $row.Problem = "$way failed (exit code $($first[$way].Code))"
                Write-Host $row.Problem -ForegroundColor Red
                Write-Host ("$($first[$way].Output)`n$($first[$way].Errors)").Trim()
                break
            }
        }
        if ($row.Problem) {
            $failed = $true
            $rows.Add([pscustomobject]$row)
            continue
        }
        $row.SameOutput = @($wayNames | Where-Object { $first[$_].Output -cne $first.pwsh.Output }).Count -eq 0

        $times = @{}
        foreach ($way in $wayNames) { $times[$way] = [System.Collections.Generic.List[double]]::new() }
        for ($run = 0; $run -lt $Runs; $run++) {
            # (Each run starts with the next way, so none is always first or last)
            $order = foreach ($i in 0..($wayNames.Count - 1)) { $wayNames[($run + $i) % $wayNames.Count] }
            foreach ($way in $order) {
                $result = Measure-Run $ways[$way].Program $files[$ways[$way].Translated]
                if ($result.Code) { $row.Problem = "$way failed (exit code $($result.Code))"; break }
                $times[$way].Add($result.Ms)
            }
            if ($row.Problem) { break }
        }
        if ($row.Problem) {
            $failed = $true
            Write-Host $row.Problem -ForegroundColor Red
        }
        else {
            $row.PwshMs = [math]::Round((Get-Median $times['pwsh']), 2)
            $row.ProxMs = [math]::Round((Get-Median $times['proxsh .ps1']), 2)
            $row.TranslatedMs = [math]::Round((Get-Median $times['proxsh .proxsh']), 2)
            $color = if ($row.SameOutput) { 'Green' } else { 'Red' }
            $same = if ($row.SameOutput) { 'same output' } else { 'DIFFERENT OUTPUT' }
            Write-Host ("pwsh $(Format-Time $row.PwshMs), proxsh .ps1 $(Format-Time $row.ProxMs) ($(Format-Faster $row.PwshMs $row.ProxMs))," +
                " proxsh .proxsh $(Format-Time $row.TranslatedMs) ($(Format-Faster $row.PwshMs $row.TranslatedMs)), $same") -ForegroundColor $color
            if (-not $row.SameOutput) {
                $failed = $true
                Write-Host (($wayNames | ForEach-Object { "$_ gave:`n$($first[$_].Output)" }) -join "`n")
            }
        }
        $rows.Add([pscustomobject]$row)
    }
}
finally {
    Remove-Item -LiteralPath $translations -Recurse -Force -ErrorAction SilentlyContinue
}

if (-not $NoSave) {
    # Rows kept from earlier runs: those of benchmarks still here and not run now.
    $kept = @()
    if (Test-Path -LiteralPath $JsonPath) {
        $all = @(Get-ChildItem -LiteralPath $Folder -Filter '*.ps1' -File | ForEach-Object BaseName)
        $ran = @($rows | ForEach-Object Name)
        $kept = @(Get-Content -LiteralPath $JsonPath -Raw | ConvertFrom-Json | Where-Object { $all -contains $_.Name -and $ran -notcontains $_.Name })
    }
    $saved = @(@($kept) + @($rows) | Sort-Object Name)
    [System.IO.File]::WriteAllText($JsonPath, (ConvertTo-Json -InputObject $saved -Depth 3) + "`n")
    Write-Markdown $saved
    Write-Host "Saved to $([System.IO.Path]::GetRelativePath($Root, $MarkdownPath))." -ForegroundColor Cyan
}

if ($failed) { exit 1 }
