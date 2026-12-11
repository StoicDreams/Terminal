# Counting with a map: adding keys, reading them, and listing them.
$words = 'alpha', 'beta', 'gamma', 'delta', 'epsilon', 'zeta', 'eta', 'theta'
$counts = @{}
for ($i = 0; $i -lt 40000; $i++) {
    $word = $words[$i % $words.Count]
    if ($counts.ContainsKey($word)) { $counts[$word] += 1 } else { $counts[$word] = 1 }
}
$keys = $counts.Keys | Sort-Object
foreach ($key in $keys) { Write-Output "$key $($counts[$key])" }
