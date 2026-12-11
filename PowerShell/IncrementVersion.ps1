<#
.SYNOPSIS
Increments Proxy Terminal's version: the patch number, or the minor or major one.

.DESCRIPTION
The version is the [package] version in Cargo.toml, the first version line in it. Versions of what it depends on are
never changed. Publish.ps1 runs this once every test has passed; never change the version by hand.
#>
param(
    [switch]$major,
    [switch]$minor
)
$ErrorActionPreference = 'Stop'

# (Paths as they are: a folder named with [ ] is never read as a wildcard)
$manifest = Join-Path (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')) 'Cargo.toml'
if (-not (Test-Path -LiteralPath $manifest)) {
    Write-Host "No Cargo.toml at $manifest" -ForegroundColor Red
    exit 1
}
$text = [System.IO.File]::ReadAllText($manifest)
$pattern = [regex]'(?m)^version = "([0-9]+)\.([0-9]+)\.([0-9]+)"'
$found = $pattern.Match($text)
if (-not $found.Success) {
    Write-Host "Cargo.toml has no version line" -ForegroundColor Red
    exit 1
}
$vmajor = [int]$found.Groups[1].Value
$vminor = [int]$found.Groups[2].Value
$vpatch = [int]$found.Groups[3].Value
if ($major) { $vmajor++; $vminor = 0; $vpatch = 0 }
elseif ($minor) { $vminor++; $vpatch = 0 }
else { $vpatch++ }
$version = "$vmajor.$vminor.$vpatch"
# (Only the first: the package's own)
$updated = $pattern.Replace($text, "version = ""$version""", 1)
[System.IO.File]::WriteAllText($manifest, $updated)
Write-Host "Version $version" -ForegroundColor Green
