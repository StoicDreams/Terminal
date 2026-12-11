# Building, changing, splitting and joining text.
$parts = @()
foreach ($i in 1..5000) {
    $word = "item-$i"
    $parts += $word.ToUpper().Replace('ITEM', 'Entry')
}
$joined = $parts -join ','
$split = $joined -split ','
$replaced = $joined -replace 'Entry-(\d+)', 'e$1'
$matched = @($split | Where-Object { $_ -match '7$' }).Count
Write-Output "length $($joined.Length), parts $($split.Count), short $($replaced.Length), ending in 7: $matched"
