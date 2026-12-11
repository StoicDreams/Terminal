# Filtering, mapping, sorting and measuring lists through the pipeline.
$numbers = 1..50000
$odd = $numbers | Where-Object { $_ % 2 -eq 1 }
$squares = $odd | ForEach-Object { $_ * $_ % 1000 }
$top = $squares | Sort-Object -Descending | Select-Object -First 5
$sum = ($squares | Measure-Object -Sum).Sum
$unique = @($squares | Sort-Object -Unique).Count
Write-Output "odd $($odd.Count), sum $sum, unique $unique, top $($top -join ' ')"
