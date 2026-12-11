# Writing and reading JSON.
$items = @()
for ($i = 0; $i -lt 2000; $i++) {
    $items += [ordered]@{ id = $i; name = "item $i"; even = ($i % 2 -eq 0) }
}
$json = $items | ConvertTo-Json
$back = $json | ConvertFrom-Json
$even = @($back | Where-Object { $_.even }).Count
Write-Output "items $($back.Count), even $even, last $($back[-1].name)"
