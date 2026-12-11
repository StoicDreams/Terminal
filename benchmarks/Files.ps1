# Writing, listing, reading and deleting files in a temporary folder.
$dir = Join-Path ([System.IO.Path]::GetTempPath()) 'proxsh-benchmark-files'
if (Test-Path $dir) { Remove-Item -Path $dir -Recurse -Force }
New-Item -ItemType Directory -Path $dir -Force | Out-Null
try {
    for ($i = 0; $i -lt 300; $i++) {
        Set-Content -Path (Join-Path $dir "file-$i.txt") -Value "line one of $i`nline two of $i"
    }
    $files = Get-ChildItem -Path $dir -Filter '*.txt'
    $lines = 0
    foreach ($file in $files) { $lines += @(Get-Content -Path $file.FullName).Count }
    $big = @($files | Where-Object { $_.Name -like 'file-1*' }).Count
    Write-Output "files $($files.Count), lines $lines, starting with 1: $big"
}
finally {
    Remove-Item -Path $dir -Recurse -Force
}
