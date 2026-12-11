# Counting loops, arithmetic and comparisons on numbers.
$total = 0
$evens = 0
for ($i = 0; $i -lt 200000; $i++) {
    $total += $i % 7
    if ($i % 2 -eq 0) { $evens++ }
}
$n = 0
while ($n -lt 50000) { $n += 3 }
Write-Output "total $total, evens $evens, n $n"
