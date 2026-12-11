# Calling functions, recursion included.
function Get-Fibonacci([int]$n) {
    if ($n -lt 2) { return $n }
    return (Get-Fibonacci ($n - 1)) + (Get-Fibonacci ($n - 2))
}
function Add-Numbers([int]$a, [int]$b = 1) { $a + $b }
$sum = 0
for ($i = 0; $i -lt 5000; $i++) { $sum = Add-Numbers $sum $i }
Write-Output "fibonacci $(Get-Fibonacci 18), sum $sum"
