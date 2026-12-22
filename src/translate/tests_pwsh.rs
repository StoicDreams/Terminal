//! Translations run as pwsh runs them: each script's expected output is what `pwsh -NoProfile -File` printed
//! for it, so the translation must print exactly that. The tests never run pwsh.

use super::tests::ran_as_pwsh;

#[test]
fn locations() {
    ran_as_pwsh(
        "New-Item -ItemType Directory one | Out-Null\nNew-Item -ItemType Directory two | Out-Null\nSet-Location one\nSplit-Path -Leaf (Get-Location)\ncd ..\nsl -Path two\nSplit-Path -Leaf (pwd)\nchdir ..\nPush-Location one\nSplit-Path -Leaf (gl)\nPop-Location\npushd two\nSplit-Path -Leaf $PWD.Path\npopd\nPush-Location -LiteralPath one\n(Get-Location).Path -eq (Resolve-Path .).Path\nPop-Location",
        "one\ntwo\none\ntwo\nTrue\n",
    );
}

#[test]
fn write_host() {
    ran_as_pwsh(
        "Write-Host 'plain'\nWrite-Host 'no line' -NoNewline\nWrite-Host ' end'\nWrite-Host a b c\nWrite-Host -Object 'named'\nWrite-Host @(1, 2, 3)\nWrite-Host 1.5\nWrite-Host $true",
        "plain\nno line end\na b c\nnamed\n1 2 3\n1.5\nTrue\n",
    );
}

#[test]
fn write_output() {
    ran_as_pwsh(
        "Write-Output 'one'\nWrite-Output 'a' 'b'\necho hi there\nWrite-Output -InputObject 3\nWrite-Output @(1, 2) -NoEnumerate\n$x = Write-Output 5\n$x + 1",
        "one\na\nb\nhi\nthere\n3\n1\n2\n6\n",
    );
}

#[test]
fn quiet_streams() {
    ran_as_pwsh(
        "Write-Verbose 'v'\nWrite-Debug 'd'\nWrite-Progress -Activity 'a' -Status 's'\nSet-StrictMode -Version Latest\n'x' | Out-Default\nWrite-Information 'info'\n'end'",
        "x\nend\n",
    );
}

#[test]
fn write_information_shown() {
    ran_as_pwsh(
        "Write-Information 'shown' -InformationAction Continue\n'end'",
        "shown\nend\n",
    );
}

#[test]
fn format_cmdlets_pass_values_through() {
    ran_as_pwsh(
        "1, 2 | Format-Table | Out-Null\n'done'",
        "done\n",
    );
}

#[test]
fn get_content() {
    ran_as_pwsh(
        "Set-Content a.txt \"one`ntwo`nthree`nfour\"\nGet-Content a.txt\n(Get-Content a.txt).Count\nGet-Content a.txt -TotalCount 2\nGet-Content a.txt -Head 1\nGet-Content a.txt -First 1\nGet-Content a.txt -Tail 2\nGet-Content a.txt -Last 1\n(Get-Content a.txt -Raw).Length\ngc a.txt -Raw\ncat a.txt | Select-Object -First 1\ntype a.txt | Select-Object -Last 1\nGet-Content -LiteralPath a.txt -TotalCount 1\n$all = Get-Content -Path a.txt -ReadCount 0\n$all.Count",
        "one\ntwo\nthree\nfour\n4\none\ntwo\none\none\nthree\nfour\nfour\n19\none\ntwo\nthree\nfour\n\none\nfour\none\n4\n",
    );
}

#[test]
fn set_and_add_content() {
    ran_as_pwsh(
        "Set-Content b.txt 'first'\nAdd-Content b.txt 'second'\nGet-Content b.txt\nSet-Content -Path b.txt -Value 'replaced'\nGet-Content b.txt\nSet-Content b.txt 'x' -NoNewline\nAdd-Content b.txt 'y' -NoNewline\nGet-Content b.txt -Raw\nSet-Content -LiteralPath d.txt -Value 1, 2\nGet-Content d.txt\n'piped' | Set-Content e.txt\nGet-Content e.txt\nSet-Content f.txt -Value 'forced' -Force\nGet-Content f.txt",
        "first\nsecond\nreplaced\nxy\n1\n2\npiped\nforced\n",
    );
}

#[test]
fn out_file() {
    ran_as_pwsh(
        "'line' | Out-File g.txt\n'more' | Out-File g.txt -Append\nGet-Content g.txt\nOut-File -FilePath h.txt -InputObject 'input'\nGet-Content h.txt\n'w' | Out-File -Path i.txt -Width 200\nGet-Content i.txt",
        "line\nmore\ninput\nw\n",
    );
}

#[test]
fn join_path() {
    ran_as_pwsh(
        "Join-Path a b\nJoin-Path -Path a -ChildPath b\nJoin-Path a b c d\nJoin-Path a b -AdditionalChildPath c\nJoin-Path 'a/' '/b'",
        "a/b\na/b\na/b/c/d\na/b/c\na/b\n",
    );
}

#[test]
fn split_path() {
    ran_as_pwsh(
        "Split-Path 'a/b/c.txt'\nSplit-Path 'a/b/c.txt' -Parent\nSplit-Path 'a/b/c.txt' -Leaf\nSplit-Path 'a/b/c.txt' -LeafBase\nSplit-Path 'a/b/c.txt' -Extension\nSplit-Path -Path 'x/y' -Leaf",
        "a/b\na/b\nc.txt\nc\n.txt\ny\n",
    );
}

#[test]
fn test_path() {
    ran_as_pwsh(
        "New-Item -ItemType Directory dir | Out-Null\nSet-Content dir/f.txt 'f'\nTest-Path dir\nTest-Path missing\nTest-Path dir -PathType Container\nTest-Path dir -PathType Leaf\nTest-Path dir/f.txt -PathType Leaf\nTest-Path dir/f.txt -PathType Any\nTest-Path -LiteralPath dir/f.txt\nTest-Path dir/*.txt\nTest-Path -Path dir -Type Container",
        "True\nFalse\nTrue\nFalse\nTrue\nTrue\nTrue\nTrue\nTrue\n",
    );
}

#[test]
fn resolve_path() {
    ran_as_pwsh(
        "Set-Content a.txt 'a'\nSplit-Path -Leaf (Resolve-Path a.txt)\nSplit-Path -Leaf (Resolve-Path -Path a.txt).Path\nSplit-Path -Leaf (rvpa -LiteralPath a.txt)\n(Resolve-Path ./missing -ErrorAction SilentlyContinue) -eq $null",
        "a.txt\na.txt\na.txt\nTrue\n",
    );
}

#[test]
fn get_child_item() {
    ran_as_pwsh(
        "New-Item -ItemType Directory src | Out-Null\nNew-Item -ItemType Directory src/inner | Out-Null\nSet-Content src/a.js 'a'\nSet-Content src/b.txt 'b'\nSet-Content src/inner/c.js 'c'\nSet-Content src/.hidden 'h'\n(Get-ChildItem src).Name\n(Get-ChildItem src -File).Name\n(Get-ChildItem src -Directory).Name\n(Get-ChildItem src -Filter *.js).Name\n(Get-ChildItem src -Recurse -Filter *.js).Name\n(Get-ChildItem src -Recurse -Depth 0 -File).Name\n(Get-ChildItem src -Force -File).Name\nGet-ChildItem src -Name -File\n(Get-ChildItem src -Include *.txt -Recurse).Name\n(Get-ChildItem src -Exclude *.txt).Name\n(Get-ChildItem src -Include *.js).Count\n(Get-ChildItem src/* -Include *.js).Name\n(gci src/*.js).Name\n(dir -Path src -File).Name\n(Get-ChildItem src -Attributes Directory).Name\n(Get-ChildItem src -Attributes !Directory).Name\n$deep = $true\n(Get-ChildItem src -Recurse:$deep -File).Count\n(Get-ChildItem src -File:$false -Directory).Name",
        "inner\na.js\nb.txt\na.js\nb.txt\ninner\na.js\na.js\nc.js\na.js\nb.txt\n.hidden\na.js\nb.txt\na.js\nb.txt\nb.txt\ninner\na.js\n0\na.js\na.js\na.js\nb.txt\ninner\na.js\nb.txt\n3\ninner\n",
    );
}

#[test]
fn get_item() {
    ran_as_pwsh(
        "Set-Content a.txt 'abc'\n(Get-Item a.txt).Name\n(Get-Item a.txt).Extension\n(Get-Item a.txt).BaseName\n(Get-Item a.txt).Length\n(Get-Item -LiteralPath a.txt).PSIsContainer\n(gi .).PSIsContainer\n(Get-Item a.txt -Force).Name",
        "a.txt\n.txt\na\n4\nFalse\nTrue\na.txt\n",
    );
}

#[test]
fn remove_item() {
    ran_as_pwsh(
        "Set-Content a.txt 'a'\nNew-Item -ItemType Directory d | Out-Null\nSet-Content d/b.txt 'b'\nRemove-Item a.txt\nTest-Path a.txt\nRemove-Item d -Recurse -Force\nTest-Path d\nSet-Content c.txt 'c'\nrm c.txt\nSet-Content e.txt 'e'\ndel -Path e.txt\nSet-Content f.txt 'f'\nerase -LiteralPath f.txt\nNew-Item -ItemType Directory g | Out-Null\nrd g\nNew-Item -ItemType Directory h | Out-Null\nrmdir h\nSet-Content i.txt 'i'\nri i.txt\nRemove-Item missing.txt -ErrorAction SilentlyContinue\n(Get-ChildItem).Count",
        "False\nFalse\n1\n",
    );
}

#[test]
fn copy_and_move_item() {
    ran_as_pwsh(
        "Set-Content a.txt 'a'\nCopy-Item a.txt b.txt\nGet-Content b.txt\nCopy-Item -Path a.txt -Destination c.txt\nNew-Item -ItemType Directory d | Out-Null\nSet-Content d/x.txt 'x'\nCopy-Item d e -Recurse\nGet-Content e/x.txt\nMove-Item c.txt moved.txt\nTest-Path c.txt\nGet-Content moved.txt\nSet-Content f.txt 'new'\nMove-Item f.txt moved.txt -Force\nGet-Content moved.txt\ncpi a.txt g.txt\ncopy a.txt h.txt\nmi g.txt i.txt\nmove h.txt j.txt\nCopy-Item a.txt b.txt -Force\n(Get-ChildItem -File).Name",
        "a\nx\nFalse\na\nnew\na.txt\nb.txt\ni.txt\nj.txt\nmoved.txt\nscript.ps1\n",
    );
}

#[test]
fn rename_item() {
    ran_as_pwsh(
        "Set-Content a.txt 'a'\nRename-Item a.txt b.txt\nTest-Path a.txt\nGet-Content b.txt\nNew-Item -ItemType Directory d | Out-Null\nSet-Content d/c.txt 'c'\nRename-Item -Path d/c.txt -NewName e.txt\n(Get-ChildItem d).Name\nren b.txt f.txt\nrni f.txt g.txt\n(Get-ChildItem -File).Name",
        "False\na\ne.txt\ng.txt\nscript.ps1\n",
    );
}

#[test]
fn new_item() {
    ran_as_pwsh(
        "(New-Item -ItemType Directory d).Name\n(New-Item -ItemType File d/f.txt).Name\n(New-Item d/g.txt).Name\n(New-Item -Path d -Name h.txt -ItemType File -Value 'hv').Name\nGet-Content d/h.txt\n(New-Item -ItemType Directory a/b/c -Force).Name\n(New-Item -ItemType File x/y/z.txt -Force).Name\n(ni p.txt).Name\nNew-Item -Type File q.txt -Value 'q' | Out-Null\nGet-Content q.txt",
        "d\nf.txt\ng.txt\nh.txt\nhv\nc\nz.txt\np.txt\nq\n",
    );
}

#[test]
fn where_object() {
    ran_as_pwsh(
        "$items = @([pscustomobject]@{ Name = 'a'; N = 1 }, [pscustomobject]@{ Name = 'B'; N = 2 }, [pscustomobject]@{ Name = 'c'; N = 3 })\n($items | Where-Object { $_.N -gt 1 }).Name\n($items | Where-Object N -gt 1).Name\n($items | Where-Object Name -eq 'b').Name\n($items | Where-Object Name -ceq 'b').Count\n($items | Where-Object -Property N -Value 2 -EQ).Name\n($items | ? { $_.N -lt 2 }).Name\n($items | where Name -like 'c*').Name\n($items | Where-Object -FilterScript { $_.N -eq 3 }).Name\n($items | Where-Object Name -match '^[ab]$').Name\n($items | Where-Object Name -in 'a', 'c').Name\n($items | Where-Object Name).Count",
        "B\nc\nB\nc\nB\n0\nB\na\nc\nc\na\nB\na\nc\n3\n",
    );
}

#[test]
fn foreach_object() {
    ran_as_pwsh(
        "1..3 | ForEach-Object { $_ * 2 }\n1..2 | % { \"n$_\" }\n'a', 'b' | foreach { $_.ToUpper() }\n1..3 | ForEach-Object -Begin { 'start' } -Process { $_ } -End { 'end' }\n1..2 | ForEach-Object { 'b' } { $_ } { 'e' }\n'ab', 'cde' | ForEach-Object Length\n'ab', 'cde' | ForEach-Object -MemberName Length\n1..3 | ForEach-Object -Process { $_ + 10 }",
        "2\n4\n6\nn1\nn2\nA\nB\nstart\n1\n2\n3\nend\nb\n1\n2\ne\n2\n3\n2\n3\n11\n12\n13\n",
    );
}

#[test]
fn select_object() {
    ran_as_pwsh(
        "$items = 1..6\n$items | Select-Object -First 2\n$items | Select-Object -Last 2\n$items | Select-Object -Skip 4\n$items | Select-Object -Skip 1 -First 2\n1, 1, 2, 2, 3 | Select-Object -Unique\n$items | Select-Object -Index 1, 3\n$o = [pscustomobject]@{ Name = 'n'; Size = 4; Kind = 'k' }\n$o | Select-Object -ExpandProperty Name\n($o | Select-Object Name, Size).Size\n($o | Select-Object -Property Name).Name\n($o | Select-Object -Property * -ExcludeProperty Kind).Kind -eq $null\n($o | select Name).Name",
        "1\n2\n5\n6\n5\n6\n2\n3\n1\n2\n3\n2\n4\nn\n4\nn\nTrue\nn\n",
    );
}

#[test]
fn sort_object() {
    ran_as_pwsh(
        "3, 1, 2 | Sort-Object\n3, 1, 2 | Sort-Object -Descending\n'b', 'B', 'a' | Sort-Object -Unique\n'b', 'A', 'a', 'B' | Sort-Object -Unique -CaseSensitive | Measure-Object | Select-Object -ExpandProperty Count\n$items = @([pscustomobject]@{ Name = 'x'; N = 2 }, [pscustomobject]@{ Name = 'y'; N = 1 })\n($items | Sort-Object N).Name\n($items | Sort-Object -Property N -Descending).Name\n($items | Sort-Object { $_.Name }).Name\n5, 3, 9, 1 | Sort-Object -Top 2\n5, 3, 9, 1 | Sort-Object -Bottom 2\n3, 1, 2 | sort",
        "1\n2\n3\n3\n2\n1\na\nB\n4\ny\nx\nx\ny\nx\ny\n1\n3\n5\n9\n1\n2\n3\n",
    );
}

#[test]
fn measure_object() {
    ran_as_pwsh(
        "(1..4 | Measure-Object).Count\n(1..4 | Measure-Object -Sum).Sum\n(1..4 | Measure-Object -Average).Average\n(1..4 | Measure-Object -Maximum).Maximum\n(1..4 | Measure-Object -Minimum).Minimum\n$items = @([pscustomobject]@{ N = 2 }, [pscustomobject]@{ N = 5 })\n($items | Measure-Object -Property N -Sum).Sum\n($items | measure N -Maximum).Maximum\n(1..4 | Measure-Object -AllStats).Sum",
        "4\n10\n2.5\n4\n1\n7\n5\n10\n",
    );
}

#[test]
fn get_command() {
    ran_as_pwsh(
        "[bool](Get-Command Get-ChildItem -ErrorAction SilentlyContinue)\n[bool](Get-Command no-such-command-here -ErrorAction SilentlyContinue)",
        "True\nFalse\n",
    );
}

#[test]
fn start_sleep() {
    ran_as_pwsh(
        "Start-Sleep -Milliseconds 10\nStart-Sleep 0\nStart-Sleep -m 5\n$ms = 5\nStart-Sleep -Milliseconds $ms\n'slept'",
        "slept\n",
    );
}

#[test]
fn get_date() {
    ran_as_pwsh(
        "Get-Date '2026-03-05 10:20:30' -Format 'yyyy-MM-dd HH:mm:ss'\n(Get-Date -Date '2026-03-05').Day\nGet-Date '2026-03-05' -Format 'dddd'\n(Get-Date -Year 2020 -Month 2 -Day 29 -Hour 1 -Minute 2 -Second 3).ToString('yyyy-MM-dd HH:mm:ss')\nGet-Date -UnixTimeSeconds 0 -AsUTC -Format 'yyyy-MM-dd'\nGet-Date '2026-03-05' -UFormat '%Y/%m/%d'\n(Get-Date '2026-01-01').DayOfYear",
        "2026-03-05 10:20:30\n5\nThursday\n2020-02-29 01:02:03\n1970-01-01\n2026/03/05\n1\n",
    );
}

#[test]
fn json() {
    ran_as_pwsh(
        "$o = '{\"name\":\"app\",\"port\":8080,\"tags\":[\"a\",\"b\"]}' | ConvertFrom-Json\n$o.name\n$o.port + 1\n$o.tags[1]\n(ConvertFrom-Json -InputObject '[1,2,3]').Count\n$h = '{\"a\":1}' | ConvertFrom-Json -AsHashtable\n$h['a']\n@{ k = 'v' } | ConvertTo-Json -Compress\nConvertTo-Json -InputObject @(1, 2) -Compress\n[ordered]@{ a = 1; b = @(1, 2) } | ConvertTo-Json -Compress -Depth 3\n'text' | ConvertTo-Json",
        "app\n8081\nb\n3\n1\n{\"k\":\"v\"}\n[1,2]\n{\"a\":1,\"b\":[1,2]}\n\"text\"\n",
    );
}

#[test]
fn out_string() {
    ran_as_pwsh(
        "$s = 'a', 'b' | Out-String\n$s.Trim()",
        "a\nb\n",
    );
}

#[test]
fn out_host() {
    ran_as_pwsh(
        "'shown' | Out-Host",
        "shown\n",
    );
}

#[test]
fn select_string() {
    ran_as_pwsh(
        "Set-Content a.txt \"alpha`nbeta`nAlphabet\"\n(Select-String -Path a.txt -Pattern 'alpha').Count\n(Select-String -Path a.txt -Pattern 'alpha' -CaseSensitive).LineNumber\n(Select-String a.txt -Pattern 'BET' -SimpleMatch).Line\n(Select-String -Path a.txt -Pattern 'a' -NotMatch).Count\nSelect-String -Path a.txt -Pattern 'beta' -Quiet\n(Select-String -Path a.txt -Pattern 'a' -List).LineNumber\n('one two', 'three' | Select-String 'o').Count\n(Select-String -InputObject 'aaa' -Pattern 'a' -AllMatches).Matches.Count\nSelect-String -Path a.txt -Pattern 'beta' -Raw",
        "2\n1\nbeta\nAlphabet\n0\nTrue\n1\n1\n3\nbeta\n",
    );
}

#[test]
fn new_object() {
    ran_as_pwsh(
        "$o = New-Object PSObject -Property @{ Name = 'n' }\n$o.Name\n$l = New-Object System.Collections.Generic.List[string]\n$l.Add('x'); $l.Count\n$h = New-Object hashtable\n$h['k'] = 1; $h.k\n$sb = New-Object System.Text.StringBuilder\n[void]$sb.Append('sb'); $sb.ToString()\n$p = New-Object -TypeName PSCustomObject -Property @{ A = 1 }\n$p.A\n$q = New-Object System.Collections.Queue\n$q.Enqueue(1); $q.Count",
        "n\n1\n1\nsb\n1\n1\n",
    );
}

#[test]
fn new_timespan() {
    ran_as_pwsh(
        "(New-TimeSpan -Hours 2 -Minutes 30).TotalMinutes\n(New-TimeSpan -Days 1).TotalHours\n(New-TimeSpan -Seconds 90).Minutes\n(New-TimeSpan -Milliseconds 1500).TotalSeconds\n(New-TimeSpan -Start '2026-01-01' -End '2026-01-03').Days",
        "150\n24\n1\n1.5\n2\n",
    );
}

#[test]
fn get_file_hash() {
    ran_as_pwsh(
        "Set-Content a.txt 'hash me' -NoNewline\n(Get-FileHash a.txt).Hash\n(Get-FileHash a.txt -Algorithm MD5).Hash\n(Get-FileHash -LiteralPath a.txt -Algorithm SHA1).Algorithm\n(Get-FileHash -Path a.txt -Algorithm SHA512).Hash.Length",
        "EB201AF5AAF0D60629D3D2A61E466CFC0FEDB517ADD831ECAC5235E1DAA963D6\n17B31DCE96B9D6C6D0A6BA95F47796FB\nSHA1\n128\n",
    );
}

#[test]
fn group_object() {
    ran_as_pwsh(
        "$rows = 'apple', 'avocado', 'banana', 'Apricot'\n$rows | Group-Object { $_.Substring(0, 1) } | ForEach-Object { \"$($_.Name)=$($_.Count)\" }\n($rows | Group-Object Length | Sort-Object Name | Select-Object -First 1).Name\n($rows | Group-Object { $_.Substring(0, 1) } -CaseSensitive).Count\n$g = $rows | Group-Object { $_.Substring(0, 1) } -AsHashTable\n$g['b']\n($rows | Group-Object Length -NoElement | Measure-Object).Count",
        "a=3\nb=1\n5\n3\nbanana\n3\n",
    );
}

#[test]
fn csv() {
    ran_as_pwsh(
        "$rows = @([pscustomobject]@{ Name = 'a'; N = '1' }, [pscustomobject]@{ Name = 'b'; N = '2' })\n$rows | Export-Csv r.csv\n(Import-Csv r.csv).Count\n(Import-Csv -Path r.csv)[1].N\n$rows | Export-Csv -Path s.csv -Delimiter ';'\n(Import-Csv s.csv -Delimiter ';')[0].Name\n$text = $rows | ConvertTo-Csv\n$text[0]\n$text[1]\n($text | ConvertFrom-Csv)[1].Name\n(ConvertFrom-Csv -InputObject \"x,y`n1,2\").y\n(ConvertFrom-Csv \"1,2\" -Header 'p', 'q').q\n$rows | Export-Csv a.csv\n[pscustomobject]@{ Name = 'c'; N = '3' } | Export-Csv a.csv -Append\n(Import-Csv a.csv).Count",
        "2\n2\na\n\"Name\",\"N\"\n\"a\",\"1\"\nb\n2\n2\n3\n",
    );
}

#[test]
fn remove_variable() {
    ran_as_pwsh(
        "$a = 1\nRemove-Variable a\n$null -eq $a\n$b = 2; $c = 3\nRemove-Variable -Name b, c\n\"[$b$c]\"",
        "True\n[]\n",
    );
}

#[test]
fn invoke_command() {
    ran_as_pwsh(
        "Invoke-Command { 'ran' }\nInvoke-Command -ScriptBlock { param($x) $x * 2 } -ArgumentList 4\nicm { 'alias' }",
        "ran\n8\nalias\n",
    );
}

#[test]
fn set_item_env() {
    ran_as_pwsh(
        "Set-Item env:PROX_TEST 'value'\n$env:PROX_TEST\nSet-Item -Path Env:PROX_OTHER -Value 'other'\n$env:PROX_OTHER",
        "value\nother\n",
    );
}

// (Remove-Item Env:NAME was read as a file's path, 2026-12-13: a script's `finally { Remove-Item Env:NAME }` failed
// with "Cannot find path '<folder>/Env:NAME'")
#[test]
fn remove_item_env() {
    ran_as_pwsh(
        "$env:PROX_GONE = 'set'\ntry { 'ran' } finally { Remove-Item Env:PROX_GONE }\n\"[$env:PROX_GONE] $(Test-Path Env:PROX_GONE)\"\n\
         try { Remove-Item Env:PROX_GONE -ErrorAction Stop } catch { \"$_\" -like \"Cannot find path 'Env:?PROX_GONE' because it does not exist.\" }\n\
         Remove-Item Env:\\PROX_GONE -ErrorAction SilentlyContinue\n$name = 'PROX_NAMED'\nSet-Item \"Env:$name\" 'named'\nRemove-Item \"Env:$name\"\n\"[$env:PROX_NAMED]\"",
        "ran\n[] False\nTrue\n[]\n",
    );
}

// (.Parent and .Directory were read as a file's folder whatever held them, 2026-12-13: an object's own Parent was null,
// or the folder's whose Dir it held)
#[test]
fn an_objects_own_parent_and_directory() {
    ran_as_pwsh(
        "$p = [pscustomobject]@{ Parent = '/top'; Dir = '/top/Desktop/App'; Directory = @{ Parent = 'up'; Name = 'n' } }\n\
         \"$($p.Parent)\"\nJoin-Path $p.Parent 'Websites'\n$p.Directory.Parent\n$p.Directory.Name\n$p.Parent = 'new'\n$p.Parent\n\
         $h = @{ parent = @{ FullName = 'full' } }\n$h.Parent.FullName\n\"[$(@{}.Parent)]\"",
        "/top\n/top/Websites\nup\nn\nnew\nfull\n[]\n",
    );
}

#[test]
fn a_files_folder_and_a_folders() {
    ran_as_pwsh(
        "$d = Get-Item $PSScriptRoot\nNew-Item -ItemType Directory \"$d/a/b\" | Out-Null\nSet-Content \"$d/a/b/f.txt\" 'x'\n\
         $f = Get-Item \"$d/a/b/f.txt\"\n$f.Directory.Name\n$f.Directory.Parent.Name\n$f.Directory.Parent.FullName -eq (Get-Item \"$d/a\").FullName\n\
         \"[$($f.Parent)]\"\n(Get-Item \"$d/a/b\").Parent.Parent.FullName -eq $d.FullName\n\"[$((Get-Item '/').Parent)]\"",
        "b\na\nTrue\n[]\nTrue\n[]\n",
    );
}

#[test]
fn import_module() {
    ran_as_pwsh(
        "Set-Content m.psm1 \"function Get-Twice(`$n) { `$n * 2 }\"\nImport-Module ./m.psm1\nGet-Twice 4",
        "8\n",
    );
}

#[test]
fn get_random() {
    ran_as_pwsh(
        "$r = Get-Random -Minimum 1 -Maximum 2\n$r\n(Get-Random -InputObject 7)\n(1..5 | Get-Random -Count 5 | Measure-Object -Sum).Sum\n(Get-Random -InputObject @(1, 2, 3) -Count 3).Count\n(1..4 | Get-Random -Shuffle | Measure-Object).Count\n$n = Get-Random -Maximum 10; $n -ge 0 -and $n -lt 10",
        "1\n7\n15\n3\n4\nTrue\n",
    );
}

#[test]
fn add_member() {
    ran_as_pwsh(
        "$o = [pscustomobject]@{ A = 1 }\n$o | Add-Member -NotePropertyName B -NotePropertyValue 2\n$o.B\n$o | Add-Member -MemberType NoteProperty -Name C -Value 3\n$o.C\n$o | Add-Member -NotePropertyMembers @{ D = 4 }\n$o.D\n$o | Add-Member NoteProperty E 5\n$o.E",
        "2\n3\n4\n5\n",
    );
}

#[test]
fn get_culture() {
    ran_as_pwsh(
        "(Get-Culture).Name",
        "en-US\n",
    );
}

#[test]
fn stop_transcript_without_start() {
    ran_as_pwsh(
        "'x'",
        "x\n",
    );
}

#[test]
fn arithmetic() {
    ran_as_pwsh(
        "1 + 2\n7 - 10\n3 * 4\n7 / 2\n7 % 3\n-5 + 2\n2 + 3 * 4\n(2 + 3) * 4\n'ab' + 'cd'\n'ab' * 3\n1.5 + 1\n10 / 4",
        "3\n-3\n12\n3.5\n1\n-3\n14\n20\nabcd\nababab\n2.5\n2.5\n",
    );
}

#[test]
fn numbers() {
    ran_as_pwsh(
        "1KB\n2MB\n1GB\n1.5KB\n0x1F\n10L\n1e3\n.5\n-0x10",
        "1024\n2097152\n1073741824\n1536\n31\n10\n1000\n0.5\n-16\n",
    );
}

#[test]
fn comparisons() {
    ran_as_pwsh(
        "1 -eq 1\n1 -ne 2\n2 -gt 1\n2 -ge 2\n1 -lt 2\n2 -le 1\n'a' -eq 'A'\n'a' -ceq 'A'\n'a' -ieq 'A'\n'a' -cne 'A'\n'b' -gt 'A'\n'b' -cgt 'A'\n'a' -lt 'B'\n'a' -ile 'A'\n'B' -clt 'a'\n'x' -cge 'x'",
        "True\nTrue\nTrue\nTrue\nTrue\nFalse\nTrue\nFalse\nTrue\nTrue\nTrue\nTrue\nTrue\nTrue\nFalse\nTrue\n",
    );
}

#[test]
fn like_and_match() {
    ran_as_pwsh(
        "'Hello.js' -like '*.JS'\n'Hello.js' -clike '*.JS'\n'Hello.js' -notlike '*.ts'\n'Hello.js' -cnotlike '*.js'\n'Hello.js' -ilike 'h*'\n'v1.25' -match 'V(\\d+)\\.(\\d+)'\n$Matches[1]\n$Matches[2]\n'v1.25' -cmatch 'V'\n'abc' -notmatch 'z'\n'abc' -cnotmatch 'B'\n'abc' -imatch 'B'",
        "True\nFalse\nTrue\nFalse\nTrue\nTrue\n1\n25\nFalse\nTrue\nTrue\nTrue\n",
    );
}

#[test]
fn replace_split_join() {
    ran_as_pwsh(
        "'a-b-c' -replace '-', '+'\n'aXbx' -replace 'x', '_'\n'aXbx' -creplace 'x', '_'\n'aXbx' -ireplace 'X', '.'\n'hello' -replace 'l'\n'2026-03' -replace '(\\d+)-(\\d+)', '$2/$1'\n'a b  c' -split '\\s+'\n'aXbxc' -split 'x'\n'aXbxc' -csplit 'x'\n'aXbxc' -isplit 'X'\n'a,b,c' -split ',', 2\n-split ' one two '\n@('x', 'y') -join ','\n-join @('a', 'b')\n1..3 -join '+'",
        "a+b+c\na_b_\naXb_\na.b.\nheo\n03/2026\na\nb\nc\na\nb\nc\naXb\nc\na\nb\nc\na\nb,c\none\ntwo\nx,y\nab\n1+2+3\n",
    );
}

#[test]
fn contains_and_in() {
    ran_as_pwsh(
        "$l = 'A', 'b'\n$l -contains 'a'\n$l -ccontains 'a'\n$l -notcontains 'z'\n$l -cnotcontains 'A'\n$l -icontains 'B'\n'a' -in $l\n'a' -cin $l\n'z' -notin $l\n'a' -cnotin $l\n'B' -iin $l\n'b' -inotin $l\n1 -in 1, 2",
        "True\nFalse\nTrue\nFalse\nTrue\nTrue\nFalse\nTrue\nTrue\nTrue\nFalse\nTrue\n",
    );
}

#[test]
fn logical() {
    ran_as_pwsh(
        "$true -and $false\n$true -or $false\n-not $true\n!$false\n$true -xor $true\n$true -xor $false\n1 -and 2\n0 -or 5\n$a = 3\n$a -gt 1 -and $a -lt 5\n-not ($a -eq 3)\n$null -or ''",
        "False\nTrue\nFalse\nTrue\nFalse\nTrue\nTrue\nTrue\nTrue\nFalse\nFalse\n",
    );
}

#[test]
fn format_operator() {
    ran_as_pwsh(
        "'{0} and {1}' -f 'a', 'b'\n'{0:N2}' -f 1234.5\n'{0,5}|' -f 'ab'\n'{0,-5}|' -f 'ab'\n'{0:D3}' -f 7\n'{0:X}' -f 255\n'{0:x4}' -f 255\n'{0:P0}' -f 0.5\n'{0:F1}' -f 2.25\n'{0:yyyy-MM-dd}' -f [datetime]'2026-01-02'\n'{{literal}} {0}' -f 1\n'{0}' -f 'single'",
        "a and b\n1,234.50\n   ab|\nab   |\n007\nFF\n00ff\n50%\n2.2\n2026-01-02\n{literal} 1\nsingle\n",
    );
}

#[test]
fn bits() {
    ran_as_pwsh(
        "5 -band 3\n5 -bor 3\n5 -bxor 3\n-bnot 0\n1 -shl 4\n256 -shr 2",
        "1\n7\n6\n-1\n16\n64\n",
    );
}

#[test]
fn ranges() {
    ran_as_pwsh(
        "1..4\n4..1\n(1..3).Count\n$n = 3\n1..$n",
        "1\n2\n3\n4\n4\n3\n2\n1\n3\n1\n2\n3\n",
    );
}

#[test]
fn null_coalescing_and_ternary() {
    ran_as_pwsh(
        "$a = $null\n$a ?? 'fallback'\n$b = 'set'\n$b ?? 'fallback'\n$c = $true ? 'yes' : 'no'\n$c\n(1 -gt 2) ? 'big' : 'small'",
        "fallback\nset\nyes\nsmall\n",
    );
}

#[test]
fn is_and_as() {
    ran_as_pwsh(
        "'abc' -is [string]\n5 -is [int]\n5 -isnot [string]\n@(1) -is [array]\n'5' -as [int]\n'abc' -is [int]",
        "True\nTrue\nTrue\nTrue\n5\nFalse\n",
    );
}

#[test]
fn assignment_operators() {
    ran_as_pwsh(
        "$a = 10\n$a += 5\n$a\n$a -= 3\n$a\n$a *= 2\n$a\n$a /= 4\n$a\n$s = 'x'\n$s += 'y'\n$s\n$l = @(1)\n$l += 2\n$l.Count\n$i = 0\n$i++\n$i\n$i--\n$i\n++$i\n$i\n--$i\n$i",
        "15\n12\n24\n6\nxy\n2\n1\n0\n1\n0\n",
    );
}

#[test]
fn multiple_assignment() {
    ran_as_pwsh(
        "$a, $b = 1, 2\n$a\n$b\n$first, $rest = 1, 2, 3\n$first\n$rest\n$x, $y, $z = 'a b c' -split ' '\n$z",
        "1\n2\n1\n2\n3\nc\n",
    );
}

#[test]
fn variables_any_case() {
    ran_as_pwsh(
        "$Name = 'n'\n$name\n$NAME\n${name}\n$global:g = 1\n$g\n$script:s = 2\n$s\n$local:l = 3\n$l",
        "n\nn\nn\n1\n2\n3\n",
    );
}

#[test]
fn automatic_variables() {
    ran_as_pwsh(
        "$null -eq $nothing\n$true\n$false\n[bool]$PSScriptRoot\n[bool]$PSCommandPath\n$PSCommandPath.EndsWith('script.ps1')\n$PSScriptRoot -eq (Split-Path $PSCommandPath)\n$HOME -eq $env:HOME\n$IsLinux\n$IsWindows\n$IsMacOS\n$?",
        "True\nTrue\nFalse\nTrue\nTrue\nTrue\nTrue\nTrue\nTrue\nFalse\nFalse\nTrue\n",
    );
}

#[test]
fn env_variables() {
    ran_as_pwsh(
        "$env:PROX_ONE = 'one'\n$env:PROX_ONE\n$env:PROX_ONE += '!'\n$env:PROX_ONE\n\"in text: $env:PROX_ONE\"\n${env:PROX_ONE}\n[bool]$env:NOT_SET_HERE",
        "one\none!\nin text: one!\none!\nFalse\n",
    );
}

#[test]
fn strings() {
    ran_as_pwsh(
        "'single $x'\n\"double\"\n$x = 'v'\n\"value $x\"\n\"braced ${x}s\"\n\"sub $(1 + 2)\"\n\"member $($x.Length)\"\n\"escapes `t|`$x|``|`\"\"\n\"doubled \"\" quote\"\n'doubled '' quote'\n\"unicode `u{263A}\"\n\"$x$x\"\n\"true is $true and null is [$null]\"",
        "single $x\ndouble\nvalue v\nbraced vs\nsub 3\nmember 1\nescapes \t|$x|`|\"\ndoubled \" quote\ndoubled ' quote\nunicode ☺\nvv\ntrue is True and null is []\n",
    );
}

#[test]
fn here_strings() {
    ran_as_pwsh(
        "$a = @'\nraw $x\n  indented\n'@\n$a\n$x = 'v'\n$b = @\"\nfilled $x\n$(1 + 1)\n\"@\n$b\n$e = @\"\n\"@\n\"[$e]\"",
        "raw $x\n  indented\nfilled v\n2\n[]\n",
    );
}

#[test]
fn arrays() {
    ran_as_pwsh(
        "$a = @(1, 2, 3)\n$a.Count\n$a[0]\n$a[-1]\n$a[1..2]\n$e = @()\n$e.Count\n$b = 1, 2\n$b.Length\n$c = ,5\n$c.Count\n@(Get-ChildItem nothing-here -ErrorAction SilentlyContinue).Count\n$a[0] = 9\n$a -join ','",
        "3\n1\n3\n2\n3\n0\n2\n1\n0\n9,2,3\n",
    );
}

#[test]
fn hashtables() {
    ran_as_pwsh(
        "$h = @{ Name = 'app'; Port = 8080 }\n$h.Name\n$h['Port']\n$h.Count\n$h.Keys.Count\n$h.NAME\n$h.New = 1\n$h.Count\n$h['Other'] = 2\n$h.Other\n$o = [ordered]@{ b = 1; a = 2 }\n$o.Keys -join ','\n$k = 'dyn'\n$d = @{ $k = 1 }\n$d.dyn\n$q = @{ 'two words' = 2 }\n$q['two words']\n$h.ContainsKey('name')\n$h.Remove('Port')\n$h.ContainsKey('Port')",
        "app\n8080\n2\n2\napp\n3\n2\nb,a\n1\n2\nTrue\nFalse\n",
    );
}

#[test]
fn if_statements() {
    ran_as_pwsh(
        "$n = 5\nif ($n -gt 3) { 'big' }\nif ($n -lt 3) { 'small' } else { 'not small' }\nif ($n -eq 1) { 'one' } elseif ($n -eq 5) { 'five' } else { 'other' }\n$r = if ($n) { 'truthy' } else { 'falsy' }\n$r\nif ('') { 'empty is true' } else { 'empty is false' }\nif (@()) { 'x' } else { 'empty array is false' }\nif (0) { 'x' } else { 'zero is false' }\nif ('0') { 'text zero is true' }",
        "big\nnot small\nfive\ntruthy\nempty is false\nempty array is false\nzero is false\ntext zero is true\n",
    );
}

#[test]
fn foreach_statement() {
    ran_as_pwsh(
        "foreach ($i in 1..3) { $i * 10 }\nforeach ($c in 'a', 'b') { $c }\n$all = foreach ($i in 1..3) { $i }\n$all.Count\nforeach ($i in 1..5) { if ($i -eq 2) { continue }; if ($i -eq 4) { break }; $i }",
        "10\n20\n30\na\nb\n3\n1\n3\n",
    );
}

#[test]
fn for_statement() {
    ran_as_pwsh(
        "for ($i = 0; $i -lt 3; $i++) { $i }\nfor ($i = 3; $i -gt 0; $i--) { $i }\nfor ($i = 1; $i -le 2; $i += 1) { \"le $i\" }\nfor ($i = 2; $i -ge 1; $i -= 1) { \"ge $i\" }\nfor ($i = 0; $i -lt 10; $i += 3) { $i }\nfor ($i = 0; $i -lt 5; $i++) { if ($i -eq 1) { $i += 2 }; $i }\n$j = 0\nfor (; $j -lt 2;) { $j; $j++ }",
        "0\n1\n2\n3\n2\n1\nle 1\nle 2\nge 2\nge 1\n0\n3\n6\n9\n0\n3\n4\n0\n1\n",
    );
}

#[test]
fn while_and_do() {
    ran_as_pwsh(
        "$n = 0\nwhile ($n -lt 3) { $n++ }\n$n\ndo { $n-- } while ($n -gt 0)\n$n\ndo { $n++ } until ($n -ge 2)\n$n\n$m = 0\nwhile ($true) { $m++; if ($m -gt 2) { break } }\n$m",
        "3\n0\n2\n3\n",
    );
}

#[test]
fn switch_statement() {
    ran_as_pwsh(
        "switch ('b') { 'a' { 'A' } 'b' { 'B' } default { 'other' } }\nswitch ('z') { 'a' { 'A' } default { 'default' } }\nswitch (3) { 1 { 'one' } 3 { 'three' } }\nswitch ('B') { 'b' { 'ignoring case' } }\nswitch -CaseSensitive ('B') { 'b' { 'x' } default { 'case kept' } }\nswitch -Wildcard ('file.js') { '*.js' { 'js' } '*.ts' { 'ts' } }\nswitch -Regex ('abc123') { '^\\d' { 'digit' } '\\d+$' { 'ends digits' } }\nswitch (1, 2, 3) { 2 { 'two' } default { \"not two: $_\" } }\nswitch ('a') { 'a' { 'first' } 'a' { 'second' } }\nswitch ('a') { 'a' { 'only'; break } 'a' { 'never' } }\nswitch (1, 2) { 1 { 'one'; continue } { $_ -lt 3 } { \"small $_\" } }\nswitch -Exact ('a') { 'a' { 'exact' } }\n$v = switch (2) { 1 { 'x' } 2 { 'y' } }\n$v",
        "B\ndefault\nthree\nignoring case\ncase kept\njs\nends digits\nnot two: 1\ntwo\nnot two: 3\nfirst\nsecond\nonly\none\nsmall 2\nexact\ny\n",
    );
}

#[test]
fn functions() {
    ran_as_pwsh(
        "function Hello { 'hello' }\nHello\nfunction Add($a, $b) { $a + $b }\nAdd 1 2\nAdd -a 2 -b 3\nAdd -b 'x' -a 'y'\nfunction Typed([int]$n = 5) { $n * 2 }\nTyped\nTyped 4\nTyped -n '3'\nfunction Sw([switch]$On) { if ($On) { 'on' } else { 'off' } }\nSw\nSw -On\nSw -On:$false\nfunction Rest { $args.Count }\nRest a b c\nfunction Ret { return 'returned'; 'never' }\nRet\nfunction Multi { 'a'; 'b' }\n(Multi).Count\nfunction Get-Thing { param([string]$Name = 'thing') \"got $Name\" }\nGet-Thing\nGet-Thing -Name x",
        "hello\n3\n5\nyx\n10\n8\n6\noff\non\noff\n3\nreturned\n2\ngot thing\ngot x\n",
    );
}

#[test]
fn function_param_block_forms() {
    ran_as_pwsh(
        "function P {\n    [CmdletBinding()]\n    param(\n        [Parameter(Mandatory)][string]$A,\n        [Parameter()][int]$B = 2\n    )\n    \"$A $B\"\n}\nP -A x\nP y 3",
        "x 2\ny 3\n",
    );
}

#[test]
fn filters_and_pipelines_into_functions() {
    ran_as_pwsh(
        "filter Double { $_ * 2 }\n1..3 | Double\nfunction Show { process { \"item $_\" } }\n'a', 'b' | Show\nfunction Sum { begin { $t = 0 } process { $t += $_ } end { $t } }\n1..4 | Sum",
        "2\n4\n6\nitem a\nitem b\n10\n",
    );
}

#[test]
fn try_catch_finally() {
    ran_as_pwsh(
        "try { throw 'bad' } catch { \"caught $_\" }\ntry { 'ok' } finally { 'finally' }\ntry { throw 'x' } catch { 'c' } finally { 'f' }\ntry { 1 / 0 } catch { 'divide caught' }\ntry { throw 'typed' } catch [System.Exception] { \"typed $($_.Exception.Message)\" }\ntry { try { throw 'inner' } finally { 'inner finally' } } catch { \"outer $_\" }",
        "caught bad\nok\nfinally\nc\nf\ndivide caught\ntyped typed\ninner finally\nouter inner\n",
    );
}

#[test]
fn throw_and_exit_codes() {
    ran_as_pwsh(
        "function F { throw 'from f' }\ntry { F } catch { \"caught: $_\" }\n$r = try { 'value' } catch { 'no' }\n$r",
        "caught: from f\nvalue\n",
    );
}

#[test]
fn return_values() {
    ran_as_pwsh(
        "function One { return 1 }\n(One) + 1\nfunction Early($x) { if ($x) { return 'early' }; 'late' }\nEarly $true\nEarly $false",
        "2\nearly\nlate\n",
    );
}

#[test]
fn break_continue_labels_free() {
    ran_as_pwsh(
        "foreach ($i in 1..3) { foreach ($j in 1..3) { if ($j -eq 2) { break }; \"$i$j\" } }",
        "11\n21\n31\n",
    );
}

#[test]
fn script_blocks() {
    ran_as_pwsh(
        "$sb = { 'in block' }\n& $sb\n$sb2 = { param($n) $n * 2 }\n& $sb2 4\n$sb2.Invoke(5)\n& { param($a, $b) \"$a-$b\" } x y\n$counter = 0\n& { $counter = 5 }\n$counter\n. { $counter = 6 }\n$counter\n$add = { $args[0] + $args[1] }\n& $add 2 3",
        "in block\n8\n10\nx-y\n0\n6\n5\n",
    );
}

#[test]
fn comments() {
    ran_as_pwsh(
        "# a comment\n'a' # trailing\n<# block\ncomment #>\n'b'",
        "a\nb\n",
    );
}

#[test]
fn line_continuation() {
    ran_as_pwsh(
        "$x = 1 + `\n  2\n$x\n'a',\n'b' | ForEach-Object { $_ }",
        "3\na\nb\n",
    );
}

#[test]
fn redirection() {
    ran_as_pwsh(
        "'to file' > out.txt\nGet-Content out.txt\n'more' >> out.txt\n(Get-Content out.txt).Count\nWrite-Output 'hidden' > $null\nWrite-Error 'silenced' 2>$null\n'shown'",
        "to file\n2\nshown\n",
    );
}

#[test]
fn null_out() {
    ran_as_pwsh(
        "$null = 'dropped'\n[void]'dropped'\n'dropped' | Out-Null\n$list = [System.Collections.Generic.List[int]]::new()\n$null = $list.Add(1)\n[void]$list.Add(2)\n$list.Add(3) | Out-Null\n$list.Count",
        "3\n",
    );
}

#[test]
fn casts() {
    ran_as_pwsh(
        "[int]'42'\n[int]3.6\n[int]2.5\n[long]'9'\n[double]'1.5'\n[string]42\n[bool]1\n[bool]0\n[bool]'x'\n[bool]''\n[array]'one'\n([array]'one').Count\n[char]65\n[int][char]'A'\n[double]'1e3'\n[decimal]'2.50'\n[float]'0.5'",
        "42\n4\n2\n9\n1.5\n42\nTrue\nFalse\nTrue\nFalse\none\n1\nA\n65\n1000\n2.5\n0.5\n",
    );
}

#[test]
fn casts_of_versions_and_dates() {
    ran_as_pwsh(
        "[version]'1.2.3'\n([version]'1.2.3').Minor\n[version]'1.10' -gt [version]'1.9'\n([datetime]'2026-02-03').Month\n([timespan]'01:30:00').TotalMinutes\n([guid]'5b1f8e34-0000-0000-0000-000000000000').ToString()\n([uri]'https://example.com/a').ToString()\n([regex]'a+b').ToString()",
        "\nMajor  Minor  Build  Revision\n-----  -----  -----  --------\n1      2      3      -1\n2\nTrue\n2\n90\n5b1f8e34-0000-0000-0000-000000000000\nhttps://example.com/a\na+b\n\n",
    );
}

#[test]
fn array_casts() {
    ran_as_pwsh(
        "([int[]]'1', '2')[1] + 1\n([string[]]1, 2)[0] + 'x'\n([double[]]'1.5', '2')[0]\n([char[]]'abc').Count\n([bool[]]1, 0)[1]",
        "21\n1\nx\n1.5\n3\n0\n",
    );
}

#[test]
fn pscustomobject() {
    ran_as_pwsh(
        "$o = [pscustomobject]@{ Name = 'n'; Size = 3 }\n$o.Name\n$o.Size + 1\n$o.Name = 'm'\n$o.Name",
        "n\n4\nm\n",
    );
}

#[test]
fn index_and_members() {
    ran_as_pwsh(
        "$s = 'hello'\n$s[0]\n$s[-1]\n$s.Length\n'abc'.Length\n@(1, 2).Count\n$h = @{ list = @(1, 2, 3) }\n$h.list[1]\n$h.list.Count",
        "h\no\n5\n3\n2\n2\n3\n",
    );
}

#[test]
fn string_methods() {
    ran_as_pwsh(
        "'  pad  '.Trim()\n'xxaxx'.Trim('x')\n'  pad'.TrimStart()\n'pad  '.TrimEnd()\n'xxa'.TrimStart('x')\n'axx'.TrimEnd('x')\n'Mixed'.ToLower()\n'Mixed'.ToUpper()\n'Mixed'.ToLowerInvariant()\n'Mixed'.ToUpperInvariant()\n'hello'.Contains('ell')\n'hello'.Contains('ELL')\n'hello'.StartsWith('he')\n'hello'.EndsWith('lo')\n'Hello'.StartsWith('he', 'OrdinalIgnoreCase')\n'Hello'.EndsWith('LO', [StringComparison]::OrdinalIgnoreCase)\n'a.b.c'.Replace('.', '/')\n'a.b.c'.Split('.')\n'a.b.c'.Split('.').Count\n'a,,b'.Split(',', [StringSplitOptions]::RemoveEmptyEntries).Count\n'a,,b'.Split(',', [System.StringSplitOptions]::None).Count\n'a,b,c'.Split(',', 2)\n'hello'.Substring(1)\n'hello'.Substring(1, 3)\n'hello'.IndexOf('l')\n'hello'.LastIndexOf('l')\n'hello'.IndexOf('l', 3)\n'7'.PadLeft(3)\n'7'.PadRight(3) + '|'\n'abc'.Equals('abc')\n'hello'.Remove(2)\n'hello'.Remove(1, 2)\n'hello'.Insert(1, 'XY')\n'b'.CompareTo('a')\n'abc'.ToCharArray().Count\n'x'.ToString()",
        "pad\na\npad\npad\na\na\nmixed\nMIXED\nmixed\nMIXED\nTrue\nFalse\nTrue\nTrue\nTrue\nTrue\na/b/c\na\nb\nc\n3\n2\n3\na\nb,c\nello\nell\n2\n3\n3\n  7\n7  |\nTrue\nhe\nhlo\nhXYello\n1\n3\nx\n",
    );
}

#[test]
fn number_methods() {
    ran_as_pwsh(
        "(3.14159).ToString('0.00')\n(255).ToString('X2')\n(1234.5).ToString('N1')\n(42).ToString()\n(5).Equals(5)",
        "3.14\nFF\n1,234.5\n42\nTrue\n",
    );
}

#[test]
fn collection_methods() {
    ran_as_pwsh(
        "(1..5).Where({ $_ -gt 3 })\n(1..3).ForEach({ $_ * 2 })\n@(3, 1, 2).Where({ $_ -ne 1 }).Count",
        "4\n5\n2\n4\n6\n2\n",
    );
}

#[test]
fn gettype() {
    ran_as_pwsh(
        "'x'.GetType().Name\n(1).GetType().Name\n(1.5).GetType().FullName\n@(1).GetType().Name\n@{}.GetType().Name\n$true.GetType().Name",
        "String\nInt32\nSystem.Double\nObject[]\nHashtable\nBoolean\n",
    );
}

#[test]
fn io_path() {
    ran_as_pwsh(
        "[System.IO.Path]::Combine('a', 'b')\n[IO.Path]::Combine('a', 'b', 'c')\n[IO.Path]::Join('a', 'b')\n[IO.Path]::GetFileName('a/b/c.txt')\n[IO.Path]::GetFileNameWithoutExtension('a/b/c.txt')\n[IO.Path]::GetExtension('a/b/c.txt')\n[IO.Path]::GetDirectoryName('a/b/c.txt')\n[IO.Path]::DirectorySeparatorChar\n[IO.Path]::PathSeparator\n[System.IO.Path]::ChangeExtension('a/b.txt', '.md')\n[System.IO.Path]::ChangeExtension('a/b.txt', 'md')\n[System.IO.Path]::HasExtension('a/b.txt')\n[System.IO.Path]::HasExtension('a/b')\n[System.IO.Path]::IsPathRooted('/a')\n[System.IO.Path]::IsPathRooted('a')\n[System.IO.Path]::GetRelativePath('/a/b', '/a/b/c/d')\n[System.IO.Path]::GetPathRoot('/a/b')\n[System.IO.Path]::GetInvalidFileNameChars().Count -gt 0",
        "a/b\na/b/c\na/b\nc.txt\nc\n.txt\na/b\n/\n:\na/b.md\na/b.md\nTrue\nFalse\nTrue\nFalse\nc/d\n/\nTrue\n",
    );
}

#[test]
fn io_file() {
    ran_as_pwsh(
        "[System.IO.File]::WriteAllText(\"$PWD/a.txt\", 'text')\n[System.IO.File]::ReadAllText(\"$PWD/a.txt\")\n[IO.File]::Exists(\"$PWD/a.txt\")\n[IO.File]::Exists(\"$PWD/none.txt\")\n[IO.File]::WriteAllLines(\"$PWD/b.txt\", [string[]]@('l1', 'l2'))\n[IO.File]::ReadAllLines(\"$PWD/b.txt\").Count\n[IO.File]::AppendAllText(\"$PWD/a.txt\", '+more')\n[IO.File]::ReadAllText(\"$PWD/a.txt\")\n([IO.File]::ReadLines(\"$PWD/b.txt\") | Select-Object -First 1)\n[IO.File]::AppendAllLines(\"$PWD/b.txt\", [string[]]@('l3'))\n(Get-Content b.txt).Count\n[IO.File]::Copy(\"$PWD/a.txt\", \"$PWD/c.txt\")\n[IO.File]::Copy(\"$PWD/a.txt\", \"$PWD/c.txt\", $true)\n[IO.File]::Move(\"$PWD/c.txt\", \"$PWD/d.txt\")\nTest-Path d.txt\n[IO.File]::Delete(\"$PWD/d.txt\")\nTest-Path d.txt\n[IO.File]::ReadAllBytes(\"$PWD/a.txt\").Count\n[IO.File]::WriteAllBytes(\"$PWD/e.bin\", [byte[]](65, 66))\nGet-Content e.bin",
        "text\nTrue\nFalse\n2\ntext+more\nl1\n3\nTrue\nFalse\n9\nAB\n",
    );
}

#[test]
fn io_directory() {
    ran_as_pwsh(
        "[IO.Directory]::CreateDirectory(\"$PWD/d1/d2\") | Out-Null\n[IO.Directory]::Exists(\"$PWD/d1/d2\")\n[IO.Directory]::Exists(\"$PWD/nope\")\nSet-Content d1/f.txt 'f'\nSet-Content d1/g.md 'g'\n([IO.Directory]::GetFiles(\"$PWD/d1\") | ForEach-Object { Split-Path -Leaf $_ } | Sort-Object) -join ','\n([IO.Directory]::GetFiles(\"$PWD/d1\", '*.md') | ForEach-Object { Split-Path -Leaf $_ }) -join ','\n([IO.Directory]::GetDirectories(\"$PWD/d1\") | ForEach-Object { Split-Path -Leaf $_ }) -join ','\n[IO.Directory]::Delete(\"$PWD/d1\", $true)\nTest-Path d1",
        "True\nFalse\nf.txt,g.md\ng.md\nd2\nFalse\n",
    );
}

#[test]
fn regex_statics() {
    ran_as_pwsh(
        "[regex]::Escape('a.b*c')\n[regex]::IsMatch('abc', 'B')\n[regex]::IsMatch('abc', 'B', 'IgnoreCase')\n[regex]::IsMatch('abc', 'b')\n[regex]::Replace('a1b2', '\\d', '#')\n[regex]::Replace('a1b2', '\\d', { 'N' })\n[regex]::Match('v1.2', '(\\d)\\.(\\d)').Groups[2].Value\n[regex]::Match('ABC', 'b', 'IgnoreCase').Value\n([regex]::Matches('a1b22c333', '\\d+') | ForEach-Object { $_.Value }) -join ','\n[regex]::Matches('aaa', 'a').Count\n[regex]::Split('a1b2c', '\\d') -join '|'\n[regex]::Unescape('a\\.b')\n[System.Text.RegularExpressions.Regex]::Escape('(x)')",
        "a\\.b\\*c\nFalse\nTrue\nTrue\na#b#\naNbN\n2\nB\n1,22,333\n3\na|b|c\na.b\n\\(x\\)\n",
    );
}

#[test]
fn regex_values() {
    ran_as_pwsh(
        "$r = [regex]'(\\w)(\\d)'\n$r.Match('a1').Groups[1].Value\n$r.IsMatch('zz')\n$r.Replace('a1b2', '$2$1')\n($r.Matches('a1b2c3') | ForEach-Object Value) -join ','\n$r.Split('xa1y') -join '|'\n$i = [regex]::new('ab', 'IgnoreCase')\n$i.IsMatch('xABy')\n$i.Replace('AB-ab', '_')\n$i.Split('1AB2ab3') -join ','\n$i.Match('zAbz').Value\n([regex]'x').IsMatch('axb')\n([regex]'\\d').Replace('a1b2c3', '#', 2)\n$n = New-Object regex 'q'",
        "a\nFalse\n1a2b\na1,b2,c3\nx|a|1|y\nTrue\n_-_\n1,2,3\nAb\nTrue\na#b#c3\n",
    );
}

#[test]
fn math() {
    ran_as_pwsh(
        "[math]::Round(2.567, 2)\n[math]::Round(2.5)\n[math]::Round(3.5)\n[math]::Floor(2.7)\n[math]::Ceiling(2.1)\n[math]::Abs(-3)\n[math]::Min(3, 9)\n[math]::Max(3, 9)\n[math]::Pow(2, 10)\n[math]::Sqrt(16)\n[math]::Truncate(-2.7)\n[math]::Sign(-5)\n[math]::Clamp(15, 0, 10)\n[math]::Log10(1000)\n[math]::Exp(0)\n[math]::Log([math]::E)\n[math]::PI",
        "2.57\n2\n4\n2\n3\n3\n3\n9\n1024\n4\n-2\n-1\n10\n3\n1\n1\n3.14159265358979\n",
    );
}

#[test]
fn string_statics() {
    ran_as_pwsh(
        "[string]::IsNullOrEmpty('')\n[string]::IsNullOrEmpty($null)\n[string]::IsNullOrEmpty('x')\n[string]::IsNullOrWhiteSpace('  ')\n[string]::IsNullOrWhiteSpace(' x ')\n[string]::Join(',', @('a', 'b'))\n[string]::Format('{0}+{1}', 1, 2)\n[string]::Concat('a', 'b', 'c')\n[string]::new('=', 5)\n[string]::Compare('a', 'b')\n[string]::Compare('b', 'b')\n[string]::Empty.Length",
        "True\nTrue\nFalse\nTrue\nFalse\na,b\n1+2\nabc\n=====\n-1\n0\n0\n",
    );
}

#[test]
fn environment_statics() {
    ran_as_pwsh(
        "[Environment]::NewLine.Length\n[Environment]::GetEnvironmentVariable('HOME') -eq $env:HOME\n[Environment]::SetEnvironmentVariable('PROX_SET', 'yes')\n$env:PROX_SET\n[Environment]::GetEnvironmentVariable('PROX_SET', 'Process')\n[Environment]::ProcessorCount -gt 0\n[bool][Environment]::MachineName\n[Environment]::CurrentDirectory -eq $PWD.Path\n[Environment]::Is64BitProcess\n[Environment]::OSVersion.Platform",
        "1\nTrue\nyes\nyes\nTrue\nTrue\nTrue\nTrue\nUnix\n",
    );
}

#[test]
fn convert() {
    ran_as_pwsh(
        "[Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes('hello'))\n[Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('aGVsbG8='))\n[Convert]::ToInt32('42')\n[Convert]::ToInt32('ff', 16)\n[Convert]::ToInt64('10')\n[Convert]::ToDouble('2.5')\n[Convert]::ToString(5)\n[Convert]::ToBoolean('true')\n[Convert]::ToHexString([byte[]](1, 171))\n[Text.Encoding]::ASCII.GetBytes('AB') -join ','\n[Text.Encoding]::Unicode.GetBytes('A') -join ','",
        "aGVsbG8=\nhello\n42\n255\n10\n2.5\n5\nTrue\n01AB\n65,66\n65,0\n",
    );
}

#[test]
fn bit_converter() {
    ran_as_pwsh(
        "[BitConverter]::GetBytes([int]1) -join ','\n[BitConverter]::ToInt32([byte[]](1, 0, 0, 0), 0)\n[BitConverter]::ToString([byte[]](1, 2, 255))\n[BitConverter]::IsLittleEndian",
        "1,0,0,0\n1\n01-02-FF\nTrue\n",
    );
}

#[test]
fn timespan_and_datetime_statics() {
    ran_as_pwsh(
        "[timespan]::FromSeconds(90).TotalMinutes\n[timespan]::FromMinutes(2).TotalSeconds\n[timespan]::FromHours(1).TotalMinutes\n[timespan]::FromDays(1).TotalHours\n[timespan]::FromMilliseconds(1500).TotalSeconds\n[timespan]::Parse('00:01:30').TotalSeconds\n[timespan]::Zero.TotalSeconds\n[datetime]::Parse('2026-03-05').Day\n[datetime]::ParseExact('2026-03-05', 'yyyy-MM-dd', $null).Month\n[datetime]::DaysInMonth(2024, 2)\n[datetime]::MinValue.Year\n[datetime]::MaxValue.Year\n[DateTimeOffset]::FromUnixTimeSeconds(86400).ToString('yyyy-MM-dd')",
        "1.5\n120\n60\n24\n1.5\n90\n0\n5\n3\n29\n1\n9999\n1970-01-02\n",
    );
}

#[test]
fn date_methods() {
    ran_as_pwsh(
        "$d = [datetime]'2026-03-05 10:00:00'\n$d.AddDays(1).Day\n$d.AddHours(-11).Day\n$d.AddMinutes(30).Minute\n$d.AddSeconds(15).Second\n$d.AddMonths(10).Year\n$d.AddYears(1).Year\n$d.AddMilliseconds(500).Millisecond\n$d.ToString('yyyy-MM-dd HH:mm')\n($d.AddDays(2) - $d).TotalDays\n$d.Subtract([datetime]'2026-03-04 10:00:00').TotalHours\n$d.Add([timespan]::FromHours(2)).Hour\n$d.Date.Hour\n$d.DayOfWeek\n$d.Year\n$d.CompareTo($d.AddDays(1))",
        "6\n4\n30\n15\n2027\n2027\n500\n2026-03-05 10:00\n2\n24\n12\n0\nThursday\n2026\n-1\n",
    );
}

#[test]
fn version_members() {
    ran_as_pwsh(
        "$v = [version]'2.5.1'\n$v.Major\n$v.Minor\n$v.Build\n$v.ToString()\n[version]'1.2' -lt [version]'1.10'\n($v -eq [version]'2.5.1')",
        "2\n5\n1\n2.5.1\nTrue\nTrue\n",
    );
}

#[test]
fn guid_and_hashing() {
    ran_as_pwsh(
        "([guid]::NewGuid().ToString()).Length\n([guid]::NewGuid().ToString('N')).Length\n[guid]::Parse('6f1f8e34-0000-0000-0000-000000000000').ToString()\n$sha = [System.Security.Cryptography.SHA256]::Create()\n($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes('abc')) | ForEach-Object { $_.ToString('x2') }) -join ''\n[BitConverter]::ToString([System.Security.Cryptography.MD5]::Create().ComputeHash([Text.Encoding]::UTF8.GetBytes('abc'))).Replace('-', '').ToLower()\n[Convert]::ToHexString([System.Security.Cryptography.SHA1]::HashData([Text.Encoding]::UTF8.GetBytes('abc')))\n$hmac = [System.Security.Cryptography.HMACSHA256]::new([Text.Encoding]::UTF8.GetBytes('key'))\n[Convert]::ToBase64String($hmac.ComputeHash([Text.Encoding]::UTF8.GetBytes('msg')))",
        "36\n32\n6f1f8e34-0000-0000-0000-000000000000\nba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\n900150983cd24fb0d6963f7d28e17f72\nA9993E364706816ABA3E25717850C26C9CD0D89D\nLZPLwb4We8sWN6SiPL/wGnh48MUO6DOVTqUiG7G4xig=\n",
    );
}

#[test]
fn web_utilities() {
    ran_as_pwsh(
        "[uri]::EscapeDataString('a b&c')\n[uri]::UnescapeDataString('a%20b')\n[System.Net.WebUtility]::UrlEncode('a b')\n[System.Net.WebUtility]::UrlDecode('a+b%21')\n[System.Net.WebUtility]::HtmlEncode('<a & b>')\n[System.Net.WebUtility]::HtmlDecode('&lt;b&gt;')",
        "a%20b%26c\na b\na+b\na b!\n&lt;a &amp; b&gt;\n<b>\n",
    );
}

#[test]
fn char_statics() {
    ran_as_pwsh(
        "[char]::IsDigit('5')\n[char]::IsDigit('a')\n[char]::IsLetter('a')\n[char]::IsWhiteSpace(' ')\n[char]::IsUpper('A')\n[char]::IsLower('A')\n[char]::IsLetterOrDigit('_')",
        "True\nFalse\nTrue\nTrue\nTrue\nFalse\nFalse\n",
    );
}

#[test]
fn console() {
    ran_as_pwsh(
        "[Console]::WriteLine('to console')\n[Console]::Write('no newline')\n[Console]::WriteLine()\n[Console]::Out.WriteLine('out writer')",
        "to console\nno newline\nout writer\n",
    );
}

#[test]
fn array_statics() {
    ran_as_pwsh(
        "$a = 3, 1, 2\n[Array]::Sort($a)\n$a -join ','\n[Array]::Reverse($a)\n$a -join ','\n[array]::IndexOf($a, 1)\n$s = 'b', 'B', 'a'\n[Array]::Sort($s, [StringComparer]::Ordinal)\n$s -join ','",
        "1,2,3\n3,2,1\n2\nB,a,b\n",
    );
}

#[test]
fn static_members() {
    ran_as_pwsh(
        "[int]::MaxValue\n[int]::MinValue\n[long]::MaxValue\n[string]::Empty -eq ''\n[math]::E\n[double]::MaxValue -gt 1e300\n[System.StringSplitOptions]::RemoveEmptyEntries\n[StringComparison]::OrdinalIgnoreCase",
        "2147483647\n-2147483648\n9223372036854775807\nTrue\n2.71828182845905\nTrue\nRemoveEmptyEntries\nOrdinalIgnoreCase\n",
    );
}

#[test]
fn lists() {
    ran_as_pwsh(
        "$l = [System.Collections.Generic.List[string]]::new()\n$l.Add('b')\n$l.Add('a')\n$l.Count\n$l.Contains('a')\n$l.IndexOf('a')\n$l.Insert(0, 'z')\n$l -join ','\n$l.Remove('z')\n$l -join ','\n$l.Sort()\n$l -join ','\n$l.Reverse()\n$l -join ','\n$l.RemoveAt(0)\n$l -join ','\n$l.AddRange([string[]]@('c', 'd'))\n$l -join ','\n$l.ToArray().Count\n$l.Clear()\n$l.Count\n$al = New-Object System.Collections.ArrayList\n$al.Add('x') | Out-Null\n$al.Count\n$w = [System.Collections.Generic.List[int]]@(3, 4)\n$w.Count",
        "2\nTrue\n1\nz,b,a\nTrue\nb,a\na,b\nb,a\na\na,c,d\n3\n0\n1\n2\n",
    );
}

#[test]
fn queues_and_stacks() {
    ran_as_pwsh(
        "$q = [System.Collections.Generic.Queue[string]]::new()\n$q.Enqueue('a')\n$q.Enqueue('b')\n$q.Peek()\n$q.Dequeue()\n$q.Count\n$q.Contains('b')\n[void]$q.Dequeue()\n$q.Count\n$s = [System.Collections.Generic.Stack[int]]::new()\n$s.Push(1)\n$s.Push(2)\n$s.Peek()\n$s.Pop()\n$s.Count\n$s.Clear()\n$s.Count",
        "a\na\n1\nTrue\n0\n2\n2\n1\n0\n",
    );
}

#[test]
fn sets() {
    ran_as_pwsh(
        "$set = [System.Collections.Generic.HashSet[string]]::new()\n$set.Add('a')\n$set.Add('a')\n$set.Add('A')\n$set.Count\n$set.Contains('A')\n$set.Remove('a')\n$set.Count\n$ci = [System.Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)\n$ci.Add('X')\n$ci.Add('x')\n$ci.Contains('X')\n$ci.Remove('X')\n$ci.Count",
        "True\nFalse\nTrue\n2\nTrue\nTrue\n1\nTrue\nFalse\nTrue\nTrue\n0\n",
    );
}

#[test]
fn dictionaries() {
    ran_as_pwsh(
        "$d = [System.Collections.Generic.Dictionary[string, int]]::new()\n$d.Add('one', 1)\n$d['two'] = 2\n$d.Count\n$d.ContainsKey('one')\n$d.ContainsValue(2)\n$d.Remove('one')\n$d.Count\n$d.Clear()\n$d.Count\n$h = @{}\n$h.Add('k', 'v')\n$h.k\n$h.Remove('k')\n$h.Count",
        "2\nTrue\nTrue\nTrue\n1\n0\nv\n0\n",
    );
}

#[test]
fn string_builders() {
    ran_as_pwsh(
        "$sb = [System.Text.StringBuilder]::new()\n[void]$sb.Append('a')\n[void]$sb.Append(1)\n[void]$sb.AppendLine('b')\n[void]$sb.AppendLine()\n[void]$sb.Insert(0, '>')\n$sb.ToString()\n$sb.Clear() | Out-Null\n$sb.ToString().Length\n$sb2 = [System.Text.StringBuilder]::new('start')\n$sb2.ToString()\n$sb.Append('x').Append('y') | Out-Null\n$sb.ToString()",
        ">a1b\n\n\n0\nstart\nxy\n",
    );
}

#[test]
fn enumerators() {
    ran_as_pwsh(
        "$h = @{ b = 2; a = 1 }\n($h.GetEnumerator() | Sort-Object Key | ForEach-Object { \"$($_.Key)=$($_.Value)\" }) -join ' '\n($h.Keys | Sort-Object) -join ','\n($h.Values | Sort-Object) -join ','",
        "a=1 b=2\na,b\n1,2\n",
    );
}

#[test]
fn ref_values() {
    ran_as_pwsh(
        "function Set-It([ref]$target) { $target.Value = 'changed' }\n$v = 'original'\nSet-It ([ref]$v)\n$v",
        "changed\n",
    );
}

#[test]
fn scriptblock_create() {
    ran_as_pwsh(
        "$sb = [scriptblock]::Create('1 + 2')\n& $sb",
        "3\n",
    );
}

#[test]
fn psversiontable() {
    ran_as_pwsh(
        "$PSVersionTable.PSVersion.Major -ge 7\n$PSVersionTable.PSEdition",
        "True\nCore\n",
    );
}

#[test]
fn myinvocation() {
    ran_as_pwsh(
        "Split-Path -Leaf $MyInvocation.MyCommand.Path\n$MyInvocation.MyCommand.Name",
        "script.ps1\nscript.ps1\n",
    );
}

#[test]
fn psstyle() {
    ran_as_pwsh(
        "$PSStyle.Foreground.Red.Length\n$PSStyle.Reset.Length\n\"$($PSStyle.Bold)b$($PSStyle.BoldOff)\".Length",
        "5\n4\n10\n",
    );
}

#[test]
fn booleans_given_to_commands() {
    ran_as_pwsh(
        "Write-Host $true\nWrite-Host $false $null 'end'\nWrite-Output $true\n$x = Write-Output $false\n-not $x\n[bool]0\n[bool]1\n[bool]'0'\n[bool]$null",
        "True\nFalse  end\nTrue\nTrue\nFalse\nTrue\nTrue\nFalse\n",
    );
}

#[test]
fn numbers_given_to_functions_and_blocks() {
    ran_as_pwsh(
        "function Twice($n) { $n * 2 }\nTwice 4\nTwice -n 5\nTwice 1.5\n$block = { param($n) $n * 3 }\n& $block 2\n$block.Invoke(3)\n& { param($a, $b) $a + $b } 1 2",
        "8\n10\n3\n6\n9\n3\n",
    );
}

#[test]
fn negation_and_increments_as_statements() {
    ran_as_pwsh(
        "$x = 4\n-$x\n-($x + 1)\n++$x\n$x\n--$x\n$x\n$a = @(1, 2)\n$a[0]++\n$a[0]",
        "-4\n-5\n5\n4\n2\n",
    );
}

#[test]
fn chained_and_multiple_assignment() {
    ran_as_pwsh(
        "$a = $b = 3\n$a + $b\n$first, $null, $third = 1, 2, 3\n$first\n$third\n$p, $q = 'only'\n$p\n$null -eq $q",
        "6\n1\n3\nonly\nTrue\n",
    );
}

#[test]
fn scopes_of_blocks_run_with_the_call_operator() {
    ran_as_pwsh(
        "$count = 1\n& { $count = 5 }\n$count\n. { $count = 7 }\n$count\n& { \"sees $count\" }",
        "1\n7\nsees 7\n",
    );
}

/// Text sorts and compares in .NET's culture order (ICU's root collation), as pwsh puts it: space, then punctuation
/// (`_` before `-`), digits, then letters, accents second and small letters before capitals last. It was ordered by
/// its characters' codes, so `android-activity` came before `android_system_properties` and Notices.ps1's list wasn't
/// pwsh's.
#[test]
fn text_sorts_and_compares_in_the_cultures_order() {
    ran_as_pwsh(
        "$c = 32..126 | ForEach-Object { \"x$([char]$_)y\" }\n($c | Sort-Object -CaseSensitive | ForEach-Object { $_[1] }) -join ''\n\
         @('ab','Ab','aB','AB','a b','\u{e4}','ae','af','\u{e9}','e','f','z','Z','10','9','a10','a9') | Sort-Object -CaseSensitive | Join-String -Separator ','\n\
         @('ab','Ab','aB','AB') | Sort-Object | Join-String -Separator ','\n\
         @('core-foundation','core_detect','android-activity','android_system_properties') | Sort-Object { $_ }, { 1 } -Culture '' | Join-String -Separator ','\n\
         'a_b' -lt 'a-b'\n'a-b' -lt 'a1'\n'a1' -lt 'ab'\n'Ab' -clt 'ab'\n'ab' -clt 'Ab'\n'e' -lt '\u{e9}'\n'b'.CompareTo('a_b')\n$x = 'Ab'\n$x -clt $x.ToLower()\n$x.ToLower() -clt $x\n('b', 'B', 'a' | Sort-Object -Unique) -join ','\n('X', 'x', 'X' | Sort-Object -Unique) -join ','",
        " _-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$0123456789aAbBcCdDeEfFgGhHiIjJkKlLmMnNoOpPqQrRsStTuUvVwWxXyYzZ\n\
         10,9,\u{e4},a b,a10,a9,ab,aB,Ab,AB,ae,af,e,\u{e9},f,z,Z\n\
         ab,Ab,aB,AB\n\
         android_system_properties,android-activity,core_detect,core-foundation\n\
         True\nTrue\nTrue\nFalse\nTrue\nTrue\n1\nFalse\nTrue\na,B\nX\n",
    );
}

/// A script block dot-sourced runs in the script's own scope, its variables kept: `source` read the block as a file's
/// path ("No such file or directory"), so `. ([scriptblock]::Create($text))` set nothing.
#[test]
fn a_dot_sourced_script_block_runs_in_the_scripts_scope() {
    ran_as_pwsh(
        "$t = \"`$x = 5\"\n. ([scriptblock]::Create($t))\n\"x=$x\"\n$b = [scriptblock]::Create(\"`$y = 7\")\n. $b\n\"y=$y\"\n. { $z = 1 }\n\"z=$z\"",
        "x=5\ny=7\nz=1\n",
    );
}

/// Test-Path reads PowerShell's env:, variable: and function: drives: they were taken for files, so `Test-Path
/// env:HOME` was False, and GitHub's step wrapper (`Test-Path -LiteralPath variable:\LASTEXITCODE`) never took a
/// failing program's exit code.
#[test]
fn test_path_reads_the_environment_variable_and_function_drives() {
    ran_as_pwsh(
        "$env:TP_SET = '1'\nTest-Path env:TP_SET\nTest-Path Env:\\TP_SET\nTest-Path env:TP_NOT_SET\n$q = $null\nTest-Path variable:q\nTest-Path Variable:\\q\nTest-Path variable:nope_x\nfunction F1 { }\nTest-Path function:F1\nTest-Path function:\\nope_f\nTest-Path env:\n$LASTEXITCODE = 1\nTest-Path -LiteralPath variable:\\LASTEXITCODE",
        "True\nTrue\nFalse\nTrue\nTrue\nFalse\nTrue\nFalse\nTrue\nTrue\n",
    );
}

#[test]
fn text_compared_minding_case_orders_as_dotnet_does() {
    ran_as_pwsh(
        "'a' -clt 'B'\n'B' -clt 'a'\n'a' -cgt 'A'\n'A' -cgt 'a'\n'a' -cle 'a'\n'b' -cge 'B'\n$x = 'Apple'\n$x -clt 'apple'",
        "True\nFalse\nFalse\nTrue\nTrue\nFalse\nFalse\n",
    );
}

#[test]
fn logical_operators_give_true_or_false() {
    ran_as_pwsh(
        "$a = 'text'\n$b = 0\n$a -and $b\n$a -or $b\n$b -or $null\n$a -and $a\n(1 -and 'x') -eq $true",
        "False\nTrue\nFalse\nTrue\nTrue\n",
    );
}

#[test]
fn array_lists_give_the_index_they_added_at() {
    ran_as_pwsh(
        "$list = New-Object System.Collections.ArrayList\n$list.Add('a')\n$list.Add('b')\n[void]$list.Add('c')\n$list.Count\n$i = $list.Add('d')\n$i\n$list.Remove('a')\n$list -join ','\n$g = [System.Collections.Generic.List[string]]::new()\n$g.Add('x')\n$g.Remove('x')\n$g.Remove('y')",
        "0\n1\n3\n3\nb,c,d\nTrue\nFalse\n",
    );
}

#[test]
fn hashtable_keys_taken_out() {
    ran_as_pwsh(
        "$h = @{ a = 1; B = 2; c = 3 }\n$h.Remove('b')\n$h.Count\n($h.Keys | Sort-Object) -join ','\n$h.Remove('missing')\n$h.Count\n$d = [System.Collections.Generic.Dictionary[string, string]]::new()\n$d['k'] = 'v'\n$d.Remove('k')\n$d.Remove('k')\n$d.Count",
        "2\na,c\n2\nTrue\nFalse\n0\n",
    );
}

#[test]
fn folders_of_files() {
    ran_as_pwsh(
        "New-Item -ItemType Directory a/b -Force | Out-Null\nSet-Content a/b/f.txt 'f'\n$f = Get-Item a/b/f.txt\n$f.Directory.Name\n$f.Directory.Parent.Name\n(Get-Item a/b).Parent.Name\n(Get-Item a/b).Parent.Parent.Name -eq (Split-Path -Leaf $PWD)",
        "b\na\na\nTrue\n",
    );
}

#[test]
fn switch_parameters_given_with_values() {
    ran_as_pwsh(
        "function Sw([switch]$On, $Name = 'n') { \"$On $Name\" }\nSw -On:$true\nSw -On:$false\nSw -Name:x\n$flag = $false\nSw -On:$flag",
        "True n\nFalse n\nFalse x\nFalse n\n",
    );
}

#[test]
fn a_script_given_switches_and_named_values_with_colons() {
    ran_as_pwsh(
        "Set-Content child.ps1 'param([switch]$Loud, [string]$Name = \"you\", [int]$Times = 1) \"$Loud $Name $($Times * 2)\"'\n./child.ps1 -Loud:$false -Name:Ann -Times:3\n./child.ps1 -Loud -Times 2\n& ./child.ps1",
        "False Ann 6\nTrue you 4\nFalse you 2\n",
    );
}

#[test]
fn dates_added_to() {
    ran_as_pwsh(
        "$d = [datetime]'2026-03-05 10:00'\n$d.Add([timespan]::FromHours(3)).Hour\n$e = Get-Date -Year 2026 -Month 1 -Day 31 -Hour 0 -Minute 0 -Second 0\n$e.AddMonths(1).ToString('yyyy-MM-dd')\n$e.Add((New-TimeSpan -Days 2)).Day\n[DateTimeOffset]::FromUnixTimeSeconds(86400).ToString('yyyy-MM-dd')\n(Get-Date -UnixTimeSeconds 86400 -AsUTC).ToString('yyyy-MM-dd')",
        "13\n2026-02-28\n2\n1970-01-02\n1970-01-02\n",
    );
}

#[test]
fn unsigned_and_based_conversions() {
    ran_as_pwsh(
        "[BitConverter]::ToUInt32([byte[]](255, 255, 255, 255), 0)\n[BitConverter]::ToInt32([byte[]](255, 255, 255, 255), 0)\n[Convert]::ToInt32('1F', 16)\n[Convert]::ToInt32('42', 10)",
        "4294967295\n-1\n31\n42\n",
    );
}

#[test]
fn object_counts() {
    ran_as_pwsh(
        "$o = [pscustomobject]@{ A = 1; B = 2 }\n$o.Count\n@{ A = 1; B = 2 }.Count\n$j = '{\"a\":1,\"b\":2}' | ConvertFrom-Json\n$j.Count\n@($o).Count\n$o.Missing -eq $null\n'text'.Missing -eq $null",
        "1\n2\n1\n1\nTrue\nTrue\n",
    );
}

#[test]
fn get_command_of_a_cmdlet() {
    ran_as_pwsh(
        "[bool](Get-Command Write-Host)\n(Get-Command Get-ChildItem).Name\n[bool](Get-Command not-a-command-anywhere -ErrorAction SilentlyContinue)",
        "True\nGet-ChildItem\nFalse\n",
    );
}

#[test]
fn add_member_passes_the_object_on() {
    ran_as_pwsh(
        "$o = [pscustomobject]@{ A = 1 }\n$o | Add-Member -NotePropertyName B -NotePropertyValue 2\n$o.B\n$o | Add-Member -NotePropertyName C -NotePropertyValue 3 -PassThru",
        "2\n\nA B C\n- - -\n1 2 3\n\n",
    );
}

#[test]
fn environment_variables_named_with_brackets() {
    ran_as_pwsh(
        "${env:PROX_ODD(x)} = 'odd'\n${env:PROX_ODD(x)}",
        "odd\n",
    );
}

#[test]
fn psstyle_lengths() {
    ran_as_pwsh(
        "$PSStyle.Foreground.Red.Length\n$PSStyle.Reset.Length",
        "5\n4\n",
    );
}

#[test]
fn information_shown_when_asked() {
    ran_as_pwsh(
        "Write-Information 'hidden'\nWrite-Information 'shown' -InformationAction Continue",
        "shown\n",
    );
}

#[test]
fn a_here_string_of_the_last_line() {
    ran_as_pwsh(
        "$t = \"a`nb`n\"\n$t\n'after'",
        "a\nb\n\nafter\n",
    );
}

#[test]
fn trap_continues_after_the_failing_statement() {
    ran_as_pwsh(
        "trap { \"trapped: $_\"; continue }\n'one'\nthrow 'bad'\n'two'",
        "one\ntrapped: bad\ntwo\n",
    );
}

#[test]
fn stopping_errors_and_their_messages() {
    ran_as_pwsh(
        "try { Get-Item ./missing -ErrorAction Stop } catch { 'caught' }\n$ErrorActionPreference = 'Stop'\ntry { [int]'x' } catch { 'cast failed' }\ntry { throw 'own' } catch { $_.Exception.Message }",
        "caught\ncast failed\nown\n",
    );
}

#[test]
fn functions_with_pipelines() {
    ran_as_pwsh(
        "function Count-Up { begin { $n = 0 } process { $n += $_ } end { $n } }\n1..4 | Count-Up\nfunction Each-Item { param([Parameter(ValueFromPipeline)]$Item) process { \"[$Item]\" } }\n'a', 'b' | Each-Item\nEach-Item -Item c\nfilter Shout { $_.ToUpper() }\n'x', 'y' | Shout",
        "10\n[a]\n[b]\n[c]\nX\nY\n",
    );
}

#[test]
fn splatting_to_functions() {
    ran_as_pwsh(
        "function Show($Name, $Size) { \"$Name=$Size\" }\n$args1 = @{ Name = 'n'; Size = 2 }\nShow @args1\n$list = 'a', 'b'\nShow @list",
        "n=2\na=b\n",
    );
}

#[test]
fn ref_parameters() {
    ran_as_pwsh(
        "function Bump([ref]$n) { $n.Value = $n.Value + 1 }\n$v = 1\nBump ([ref]$v)\nBump ([ref]$v)\n$v",
        "3\n",
    );
}

#[test]
fn types_tested() {
    ran_as_pwsh(
        "5 -is [int]\n5.5 -is [double]\n'5' -is [int]\n@() -is [array]\n@{} -is [hashtable]\n$null -is [object]\n(5).GetType().Name\n(5.5).GetType().Name\n'x'.GetType().FullName",
        "True\nTrue\nFalse\nTrue\nTrue\nFalse\nInt32\nDouble\nSystem.String\n",
    );
}

#[test]
fn select_object_of_objects() {
    ran_as_pwsh(
        "$rows = 1..3 | ForEach-Object { [pscustomobject]@{ N = $_; Sq = $_ * $_ } }\n($rows | Select-Object -First 2).Sq -join ','\n($rows | Select-Object -Property N).N -join ','\n$rows | Select-Object -ExpandProperty Sq\n($rows | Sort-Object Sq -Descending | Select-Object -First 1).N\n($rows | Measure-Object -Property Sq -Sum).Sum\n($rows | Where-Object Sq -gt 1).Count",
        "1,4\n1,2,3\n1\n4\n9\n3\n14\n2\n",
    );
}

#[test]
fn string_formatting_of_numbers() {
    ran_as_pwsh(
        "'{0:N0}' -f 1234567\n'{0:N2}' -f 0.5\n'{0:C}' -f 1.5\n'{0:E2}' -f 1234.5\n'{0,8:F2}|' -f 3.14159\n'{0:00.0}' -f 3.14159\n'{0:#,##0}' -f 1234\n(1234.5).ToString('N1')\n[math]::Round(1.005, 2)\n1/3\n2/3*3\n10/4\n1e20\n0.1 + 0.2",
        "1,234,567\n0.50\n$1.50\n1.23E+003\n    3.14|\n03.1\n1,234\n1,234.5\n1\n0.333333333333333\n2\n2.5\n1E+20\n0.3\n",
    );
}

#[test]
fn text_methods_on_values() {
    ran_as_pwsh(
        "'a,b,,c'.Split(',').Count\n'Hello World'.IndexOf('o')\n'Hello World'.LastIndexOf('o')\n'Hello World'.IndexOf('o', 5)\n'Hello'.Insert(5, '!')\n'Hello'.Remove(1, 3)\n'  x  '.Trim().Length\n'abc'.ToCharArray()[1]\n'b'.CompareTo('a')\n'a'.CompareTo('b')\n'Title case me'.ToUpper()",
        "4\n4\n7\n7\nHello!\nHo\n1\nb\n1\n-1\nTITLE CASE ME\n",
    );
}

#[test]
fn loops_with_continue_and_break() {
    ran_as_pwsh(
        "foreach ($i in 1..6) { if ($i % 2) { continue }; if ($i -gt 4) { break }; $i }\n$n = 0\nwhile ($n -lt 10) { $n++; if ($n -eq 3) { continue }; if ($n -eq 5) { break }; \"n$n\" }\nfor ($i = 0; $i -lt 6; $i += 2) { if ($i -eq 2) { continue }; \"i$i\" }",
        "2\n4\nn1\nn2\nn4\ni0\ni4\n",
    );
}

#[test]
fn null_and_empty_handling() {
    ran_as_pwsh(
        "$e = $null\n\"[$e]\"\n$e.Length\n@($e).Count\n$s = ''\nif ($s) { 'yes' } else { 'empty is false' }\nif ($null -eq $e) { 'null' }\n$list = @()\n$list.Count\n\"$($list -join ',')\"",
        "[]\n0\n1\nempty is false\nnull\n0\n\n",
    );
}

#[test]
fn write_output_enumerates() {
    ran_as_pwsh(
        "$a = @(1, 2, 3)\nWrite-Output $a | Measure-Object | Select-Object -ExpandProperty Count\n($a | ForEach-Object { $_ }).Count",
        "3\n3\n",
    );
}

#[test]
fn join_and_split_paths() {
    ran_as_pwsh(
        "Join-Path 'a' 'b' | Split-Path -Leaf\nSplit-Path -Path 'x/y/z.tar.gz' -Extension\nSplit-Path -Path 'x/y/z.tar.gz' -LeafBase\n[IO.Path]::GetExtension('x/y/z.tar.gz')\n[IO.Path]::GetFileNameWithoutExtension('x/y/z.tar.gz')\n[IO.Path]::Combine('a', '/b')",
        "b\n.gz\nz.tar\n.gz\nz.tar\n/b\n",
    );
}

#[test]
fn regex_matches_and_groups() {
    ran_as_pwsh(
        "$m = 'key=value; other=thing' | Select-String '(\\w+)=(\\w+)' -AllMatches\n$m.Matches.Count\n$m.Matches[1].Groups[2].Value\nif ('2026-03-05' -match '(?<y>\\d+)-(?<m>\\d+)') { $Matches.y; $Matches['m'] }\n'aaa' -replace 'a', 'b'\n'a.b' -replace '\\.', '/'\n'CamelCase' -creplace '([A-Z])', '_$1'",
        "2\nthing\n2026\n03\nbbb\na/b\n_Camel_Case\n",
    );
}

#[test]
fn sorting_and_grouping_objects() {
    ran_as_pwsh(
        "$people = @(\n  [pscustomobject]@{ Name = 'Ann'; Age = 30 }\n  [pscustomobject]@{ Name = 'bob'; Age = 25 }\n  [pscustomobject]@{ Name = 'Cy'; Age = 30 }\n)\n($people | Sort-Object Age, Name | ForEach-Object Name) -join ','\n($people | Sort-Object Name | ForEach-Object Name) -join ','\n($people | Group-Object Age | Sort-Object Name | ForEach-Object { \"$($_.Name):$($_.Count)\" }) -join ' '\n($people | Where-Object { $_.Age -eq 30 } | Measure-Object).Count",
        "bob,Ann,Cy\nAnn,bob,Cy\n25:1 30:2\n2\n",
    );
}

#[test]
fn csv_text_round_trip() {
    ran_as_pwsh(
        "$csv = @'\nName,Size\na,1\nb,2\n'@\n$rows = $csv | ConvertFrom-Csv\n$rows.Count\n$rows[1].Size\n($rows | ConvertTo-Csv)[0]",
        "2\n2\n\"Name\",\"Size\"\n",
    );
}

#[test]
fn json_round_trip() {
    ran_as_pwsh(
        "$o = [ordered]@{ name = 'x'; list = @(1, 2); inner = @{ k = 'v' } }\n$json = $o | ConvertTo-Json -Compress -Depth 3\n$back = $json | ConvertFrom-Json\n$back.name\n$back.list[1]\n$back.inner.k\n'[1,2,3]' | ConvertFrom-Json | Measure-Object -Sum | Select-Object -ExpandProperty Sum",
        "x\n2\nv\n6\n",
    );
}

/// Join-String joins what comes in by each of its parameters as pwsh joins it (it wasn't translated, 2026-12-10).
#[test]
fn join_string() {
    ran_as_pwsh(
        "1,2,3 | Join-String\n'a','b' | Join-String -Separator ', '\n'a','b' | Join-String -SingleQuote -Separator ','\n'a','b' | Join-String -DoubleQuote\n'a','b' | Join-String -OutputPrefix '[' -OutputSuffix ']' -Separator '|'\n[pscustomobject]@{N='x'},[pscustomobject]@{N='y'} | Join-String -Property N -Separator ' '\n[pscustomobject]@{'my name'='x'} | Join-String -Property 'my name'\n1.5,2 | Join-String -FormatString '{0:F2}' -Separator ' '\n'a','b' | Join-String { $_.ToUpper() } -Separator '-'\n@() | Join-String -OutputPrefix 'p' -OutputSuffix 's'\n'x','y' | Join-String -UseCulture\n$s = 'a','b' | Join-String -Separator '+'\n\"got $s\"\n'a','b' | Join-String N",
        "123\na, b\n'a','b'\n\"a\"\"b\"\n[a|b]\nx y\nx\n1.50 2.00\nA-B\nps\nxy\ngot a+b\n\n",
    );
}

// The portable cmdlets

#[test]
fn new_guid() {
    ran_as_pwsh(
        "$g = New-Guid\n\"$g\" -match '^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$'\n$g.Guid -eq $g.ToString()\n[string]$g -eq $g.Guid\n(New-Guid -Empty).Guid\nNew-Guid -Empty",
        "True\nTrue\nTrue\n00000000-0000-0000-0000-000000000000\n\nGuid\n----\n00000000-0000-0000-0000-000000000000\n\n",
    );
}

#[test]
fn new_temporary_file_and_directory() {
    ran_as_pwsh(
        "$env:TMPDIR = \"$PWD/\"\n$f = New-TemporaryFile\n$f.Name -match '^tmp\\w+\\.tmp$'\n$f.Length\nTest-Path $f.FullName\n(Split-Path -Parent $f.FullName) -eq $PWD.Path\n$d = New-TemporaryDirectory\nTest-Path $d.FullName -PathType Container\n(Split-Path -Parent $d.FullName) -eq $PWD.Path",
        "True\n0\nTrue\nTrue\nTrue\nTrue\n",
    );
}

#[test]
fn execution_policy() {
    ran_as_pwsh(
        "Get-ExecutionPolicy\nGet-ExecutionPolicy -Scope CurrentUser\nGet-ExecutionPolicy -List",
        "Unrestricted\nUnrestricted\n\n        Scope ExecutionPolicy\n        ----- ---------------\nMachinePolicy    Unrestricted\n   UserPolicy    Unrestricted\n      Process    Unrestricted\n  CurrentUser    Unrestricted\n LocalMachine    Unrestricted\n\n",
    );
}

#[test]
fn measure_command() {
    ran_as_pwsh(
        "$t = Measure-Command { $inside = 5; 'swallowed' }\n$t.GetType().Name\n$t.TotalMilliseconds -ge 0\n\"inside=$inside\"\n$r = 1, 2 | Measure-Command { $seen += $_ }\n\"seen=$seen\"\n$r.Ticks -ge 0\n(Measure-Command -Expression { 1 }).Seconds -lt 5\n(Measure-Command -InputObject 7 -Expression { $got = $_ }) | Out-Null\n\"got=$got\"",
        "TimeSpan\nTrue\ninside=5\nseen=3\nTrue\nTrue\ngot=7\n",
    );
}

#[test]
fn tee_object() {
    ran_as_pwsh(
        "$x = 1, 2, 3 | Tee-Object -Variable kept | ForEach-Object { $_ * 10 }\n$x -join ','\n$kept -join ','\n$kept.GetType().Name\n'one' | Tee-Object -Variable single | Out-Null\n$single.GetType().Name\n'a', 'b' | Tee-Object -FilePath t.txt\nGet-Content t.txt\n'c' | Tee-Object t.txt -Append | Out-Null\nGet-Content t.txt\nTee-Object -InputObject 'in' -Variable iv\n$iv\n'd' | Tee-Object -LiteralPath t2.txt | Out-Null\nGet-Content t2.txt\n'e' | Tee-Object -Path t2.txt -Append | Out-Null\n(Get-Content t2.txt) -join ','",
        "10,20,30\n1,2,3\nObject[]\nString\na\nb\na\nb\na\nb\nc\nin\nin\nd\nd,e\n",
    );
}

#[test]
fn a_block_run_in_foreach_sees_its_item() {
    ran_as_pwsh(
        "1,2 | % { & { \"in $_\" } }\n1,2 | % { . { \"dot $_\" } }",
        "in 1\nin 2\ndot 1\ndot 2\n",
    );
}

#[test]
fn get_unique() {
    ran_as_pwsh(
        "(1, 1, 2, 2, 1, 'a', 'A', 'a' | Get-Unique) -join ','\n('a', 'A', 'b' | Get-Unique -CaseInsensitive) -join ','\n(1, '1', 2 | Get-Unique -AsString) -join ','\n(1, 2, 'x', 'y', 3 | Get-Unique -OnType) -join ','\n(Get-Unique -InputObject @(1, 1, 2)) -join ','\n(1, '1', 1.0, 2 | gu) -join ','",
        "1,2,1,a,A,a\na,b\n1,2\n1,x,3\n1,1,2\n1,2\n",
    );
}

#[test]
fn set_and_new_variable() {
    ran_as_pwsh(
        "Set-Variable -Name a -Value 5\n$a\nSet-Variable b 6 -PassThru\nNew-Variable c 7\n$c\nNew-Variable -Name d -Value @(1,2)\n$d.Count\nGet-Variable a",
        "5\n\nName                           Value\n----                           -----\nb                              6\n7\n2\na                              5\n\n",
    );
}

#[test]
fn variables_by_name() {
    ran_as_pwsh(
        "$a = 5; $n = 'a'\nGet-Variable -Name a -ValueOnly\nGet-Variable $n -ValueOnly\n(Get-Variable a).Value\n(Get-Variable a).Name\nSet-Variable -Name $n -Value 9\n$a\nClear-Variable a\n$a -eq $null\n$x = 3\nClear-Variable -Name x -PassThru\n'cv'\ntry { New-Variable a 1 -ErrorAction Stop } catch { $_.Exception.Message -match \"^(ps-var: )?A variable with name 'a' already exists\\.$\" }\nNew-Variable a 2 -Force; $a\nfunction f { Set-Variable -Name g -Value 'glob' -Scope Global; Set-Variable -Name s -Value 'scr' -Scope Script; Set-Variable -Name l -Value 'loc' }\nf; $g; $s; \"l=$l\"\ntry { Get-Variable nope -ErrorAction Stop } catch { $_.Exception.Message -match \"Cannot find a variable with the name 'nope'\\.$\" }\nGet-Variable nope -ErrorAction SilentlyContinue; 'quiet'\nGet-Variable a, x | ForEach-Object Name\nGet-Variable -Name a -Scope Script -ValueOnly\nsv sv1 1; nv nv1 2; (gv sv1).Value + (gv nv1 -ValueOnly); clv sv1; \"[$sv1]\"",
        "5\n5\n5\na\n9\nTrue\n\nName                           Value\n----                           -----\nx                              \ncv\nTrue\n2\nglob\nscr\nl=\nTrue\nquiet\na\nx\n2\n3\n[]\n\n",
    );
}

#[test]
fn invoke_expression() {
    ran_as_pwsh(
        "Invoke-Expression '$v = 3; \"got $v\"'\n\"v=$v\"\n$cmd = 'Get-Date -Year 2020 -Month 1 -Day 2 -Format yyyy-MM-dd'\niex $cmd\nInvoke-Expression -Command '1 + 2'\n'4 * 2' | Invoke-Expression\nfunction f { Invoke-Expression '$inner = 1' ; \"in f: $inner\" }\nf; \"out: $inner\"\n$parts = 'Write-Output', 'joined'\nInvoke-Expression ($parts -join ' ')",
        "got 3\nv=3\n2020-01-02\n3\n8\nin f: 1\nout: \njoined\n",
    );
}

#[test]
fn convert_path_and_clear_content_and_item() {
    ran_as_pwsh(
        "New-Item -ItemType Directory sub | Out-Null\nSet-Content sub/a.txt 'hello'\nSet-Content sub/b.log 'x'\nSplit-Path -Leaf (Convert-Path sub/a.txt)\n(Convert-Path sub/*.txt, sub/*.log | ForEach-Object { Split-Path -Leaf $_ }) -join ','\n(Convert-Path -LiteralPath sub).GetType().Name\n(Convert-Path .) -eq $PWD.Path\ntry { Convert-Path missing -ErrorAction Stop } catch { 'missing' }\n(Convert-Path ~) -eq $HOME\nClear-Content sub/a.txt\n(Get-Item sub/a.txt).Length\nSet-Content sub/c.txt 'c'\nClear-Content sub/*.txt\n(Get-Item sub/c.txt).Length\ntry { Clear-Content sub/missing.txt -ErrorAction Stop } catch { $_.Exception.Message -match \"Cannot find path '.*missing.txt' because it does not exist\\.$\" }\nSet-Content sub/d.txt 'd'\nClear-Content -LiteralPath sub/b.log, sub/d.txt\n(Get-Item sub/b.log).Length + (Get-Item sub/d.txt).Length\n$env:CLEARME = 'x'; Clear-Item Env:CLEARME; \"env=[$env:CLEARME]\"\n$cv = 5; Clear-Item Variable:cv; \"cv=[$cv]\"\ntry { Clear-Item sub/b.log -ErrorAction Stop } catch { $_.Exception.Message }",
        "a.txt\na.txt,b.log\nString\nTrue\nmissing\nTrue\n0\n0\nTrue\n0\nenv=[]\ncv=[]\nProvider operation stopped because the provider does not support this operation.\n",
    );
}

#[test]
fn convertfrom_stringdata() {
    ran_as_pwsh(
        "$h = ConvertFrom-StringData \"a = 1`n# comment`n`nb=two words `n c = x=y\"\n$h.GetType().Name\n$h.a; $h.b + '|'; $h.c\n$h.Count\nConvertFrom-StringData -StringData 'k = v' | ForEach-Object { $_.k }\n(ConvertFrom-StringData 'p = C:\\\\path\\\\x').p\n(ConvertFrom-StringData 'n = line1\\nline2').n\n(ConvertFrom-StringData 'k: v' -Delimiter ':').k\n\"x = 1\", \"y = 2\" | ConvertFrom-StringData | ForEach-Object { $_.Keys }\ntry { ConvertFrom-StringData \"a = 1`na = 2\" -ErrorAction Stop } catch { $_.Exception.Message -match \"Data item 'a' in line 'a = 2' is already defined\\. $\" }\ntry { ConvertFrom-StringData \"novalue\" -ErrorAction Stop } catch { $_.Exception.Message -match \"Data line 'novalue' is not in 'name=value' format\\. $\" }\nConvertFrom-StringData 'z = 1'",
        "Hashtable\n1\ntwo words|\nx=y\n3\nv\nC:\\path\\x\nline1\nline2\nv\nx\ny\nTrue\nTrue\n\nName                           Value\n----                           -----\nz                              1\n\n",
    );
}

#[test]
fn test_json() {
    ran_as_pwsh(
        "Test-Json '{\"a\": 1}'\nTest-Json -Json '[1, 2]'\nTest-Json '{\"a\": 1' -ErrorAction SilentlyContinue\n'{\"a\":}' | Test-Json -ErrorAction SilentlyContinue\nTest-Json '\"text\"'\nTest-Json '{\"a\": 1} // c' -ErrorAction SilentlyContinue\nTest-Json \"{'a': 1}\" -ErrorAction SilentlyContinue\nTest-Json '{\"a\": 1,}' -ErrorAction SilentlyContinue\nTest-Json 'nan' -ErrorAction SilentlyContinue\nSet-Content j.json '{\"x\": true}'\nTest-Json -Path j.json\nTest-Json -LiteralPath j.json\ntry { Test-Json '{' -ErrorAction Stop } catch { $_.Exception.Message -match 'Cannot parse the JSON\\.$' }\nTest-Json '{\"a\": 1} {\"b\": 2}' -ErrorAction SilentlyContinue\nTest-Json '  {\"a\" : [1, 2.5e3, -0.5, null, false, \"\\u00e9\\n\"]}  '\nTest-Json '{\"a\": 01}' -ErrorAction SilentlyContinue\nTest-Json '{\"a\": \"\\x\"}' -ErrorAction SilentlyContinue",
        "True\nTrue\nFalse\nFalse\nTrue\nFalse\nFalse\nFalse\nFalse\nTrue\nTrue\nTrue\nFalse\nTrue\nFalse\nFalse\n",
    );
}

#[test]
fn get_securerandom() {
    ran_as_pwsh(
        "$r = Get-SecureRandom -Maximum 10\n$r -ge 0 -and $r -lt 10\n$r.GetType().Name\n$m = Get-SecureRandom -Minimum 5 -Maximum 6\n$m\n(Get-SecureRandom -InputObject 'only')\n(1..5 | Get-SecureRandom -Count 5 | Sort-Object) -join ','\n(Get-SecureRandom -InputObject 1, 2, 3 -Shuffle | Measure-Object).Count",
        "True\nInt32\n5\nonly\n1,2,3,4,5\n3\n",
    );
}

#[test]
fn get_random_picks_from_a_list_given_as_input_object() {
    ran_as_pwsh(
        "(Get-Random -InputObject 1, 2, 3 -Shuffle | Measure-Object).Count\n(Get-Random -InputObject 1, 2, 3 -Count 2 | Measure-Object).Count\n$l = 4, 5, 6; (Get-Random -InputObject $l -Count 3 | Measure-Object).Count",
        "3\n2\n3\n",
    );
}

#[test]
fn get_uptime() {
    ran_as_pwsh(
        "$u = Get-Uptime\n$u.GetType().Name\n$u.TotalSeconds -gt 0\n$s = Get-Uptime -Since\n$s.GetType().Name\n$s -lt (Get-Date)",
        "TimeSpan\nTrue\nDateTime\nTrue\n",
    );
}

#[test]
fn compare_object() {
    ran_as_pwsh(
        "Compare-Object @('a', 'b', 'c') @('b', 'c', 'd')\nCompare-Object -ReferenceObject @('a', 'B') -DifferenceObject @('b', 'e') -IncludeEqual | ForEach-Object { $_.InputObject + $_.SideIndicator }\nCompare-Object @('a', 'B') @('b', 'e') -CaseSensitive -PassThru\n'---'\nCompare-Object @('a', 'b') @('b', 'c') -ExcludeDifferent -IncludeEqual | ForEach-Object { $_.InputObject + $_.SideIndicator }\nCompare-Object @('a', 'b') @('b', 'c') -ExcludeDifferent | ForEach-Object { $_.InputObject + $_.SideIndicator }\n'---'\n$x = @([pscustomobject]@{N=1; V='a'}, [pscustomobject]@{N=2; V='b'})\n$y = @([pscustomobject]@{N=1; V='z'}, [pscustomobject]@{N=3; V='b'})\nCompare-Object $x $y -Property N | ForEach-Object { \"$($_.N) $($_.SideIndicator)\" }\nCompare-Object $x $y -Property N, V | ForEach-Object { \"$($_.N) $($_.V) $($_.SideIndicator)\" }\nCompare-Object $x $y -Property N -PassThru | ForEach-Object { \"$($_.N) $($_.V) $($_.SideIndicator)\" }\n'---'\nCompare-Object @(1, 1, 2) @(1, 3) | ForEach-Object { \"$($_.InputObject)$($_.SideIndicator)\" }\n(Compare-Object @(1) @(1)) -eq $null\nCompare-Object 'x' 'y' | % SideIndicator\n$a = 1, 2; $a | Compare-Object -ReferenceObject 2, 3 | % { \"$($_.InputObject)$($_.SideIndicator)\" }\nCompare-Object @(5, 4, 3) @(3, 4, 6) | % { \"$($_.InputObject)$($_.SideIndicator)\" }\nCompare-Object @() @(1) | % { \"$($_.InputObject)$($_.SideIndicator)\" }\nCompare-Object @(1, 2, 3, 4) @(4, 3, 2, 1) -SyncWindow 1 | % { \"$($_.InputObject)$($_.SideIndicator)\" }",
        "\nInputObject SideIndicator\n----------- -------------\nd           =>\na           <=\nB==\ne=>\na<=\nb\ne\na\nB\n---\nb==\nb==\n---\n3 =>\n2 <=\n1 z =>\n3 b =>\n1 a <=\n2 b <=\n3 b =>\n2 b <=\n---\n3=>\n1<=\n2<=\nTrue\n=>\n<=\n1=>\n3<=\n6=>\n5<=\n1=>\n4=>\n1<=\n1=>\n4<=\n\n",
    );
}

#[test]
fn get_verb() {
    ran_as_pwsh(
        "(Get-Verb).Count\nGet-Verb -Verb Get, Set | ForEach-Object { \"$($_.Verb)|$($_.AliasPrefix)|$($_.Group)|$($_.Description)\" }\n(Get-Verb -Group Security).Verb -join ','\n(Get-Verb s*).Verb -join ','\n(Get-Verb -Verb 'Unpublish').Group\n(Get-Verb -Group Data, Lifecycle | Measure-Object).Count\n$sv = 'svx'; $sv2 = 2\n(Get-Variable sv*).Count",
        "100\nGet|g|Common|Specifies an action that retrieves a resource\nSet|s|Common|Replaces data on an existing resource or creates a resource that contains some data\nBlock,Grant,Protect,Revoke,Unblock,Unprotect\nSearch,Select,Set,Show,Skip,Split,Step,Switch,Send,Save,Sync,Start,Stop,Submit,Suspend\nData\n46\n2\n",
    );
}

#[test]
fn import_powershelldatafile() {
    ran_as_pwsh(
        "Set-Content d.psd1 \"@{`n  # comment`n  Name = 'app'`n  Version = '1.2.3'`n  Count = 3`n  Ratio = -1.5`n  On = `$true`n  Off = `$false; None = `$null`n  List = @('a', 'b')`n  Bare = 'x', 'y'`n  Inner = @{ K = `\"v`\" }`n  'Quoted Key' = 1`n  Empty = @()`n}\"\n$d = Import-PowerShellDataFile d.psd1\n$d.GetType().Name\n$d.Name; $d.Count; $d.Ratio; $d.On; $d.Off; $d.None -eq $null\n$d.List -join ','; $d.List.GetType().Name; $d.Bare -join ','; $d.Inner.K; $d.Inner.GetType().Name; $d['Quoted Key']; $d.Empty.Count\n(Import-PowerShellDataFile -LiteralPath d.psd1).Version\nSet-Content bad.psd1 '@{ A = $env:HOME }'\ntry { Import-PowerShellDataFile bad.psd1 -ErrorAction Stop } catch { $_.Exception.Message -match 'Cannot generate a PowerShell object for a ScriptBlock evaluating dynamic expressions\\. Dynamic expression: @\\{ A = \\$env:HOME \\}\\.$' }\nSet-Content notmap.psd1 \"'just text'\"\ntry { Import-PowerShellDataFile notmap.psd1 -ErrorAction Stop } catch { $_.Exception.Message -match \"The file '.*notmap.psd1' could not be parsed as a PowerShell Data File\\.$\" }\nSet-Content one.psd1 '@{ Only = 1 }'\nImport-PowerShellDataFile one.psd1\ntry { Import-PowerShellDataFile missing.psd1 -ErrorAction Stop } catch { $_.Exception.Message -match \"Cannot find path 'missing.psd1' because it does not exist\\.$\" }\nSet-Content s2.psd1 \"@{ S = `\"tab`tq`\"; T = 'it''s'; H = @'`nhere`n'@ }\"\n$s2 = Import-PowerShellDataFile s2.psd1; $s2.S; $s2.T; $s2.H",
        "Hashtable\napp\n3\n-1.5\nTrue\nFalse\nTrue\na,b\nObject[]\nx,y\nv\nHashtable\n1\n0\n1.2.3\nTrue\nTrue\n\nName                           Value\n----                           -----\nOnly                           1\nTrue\ntab\tq\nit's\nhere\n\n",
    );
}

/// (The folder in the message is a real one, written with the separator of the computer running the tests)
#[test]
fn import_localizeddata() {
    ran_as_pwsh(
        "New-Item -ItemType Directory loc/en-US, loc/en, loc/de-DE -Force | Out-Null\nSet-Content loc/en-US/Strings.psd1 \"@{ Hello = 'Hello (en-US)' }\"\nSet-Content loc/en/Other.psd1 \"@{ Hello = 'Hello (en)' }\"\nSet-Content loc/Base.psd1 \"@{ Hello = 'Hello (base)' }\"\nSet-Content loc/de-DE/Strings.psd1 \"@{ Hello = 'Hallo' }\"\nImport-LocalizedData -BindingVariable s -BaseDirectory loc -FileName Strings\n$s.Hello\nImport-LocalizedData -BindingVariable o -BaseDirectory loc -FileName Other.psd1\n$o.Hello\n$b = Import-LocalizedData -BaseDirectory loc -FileName Base\n$b.Hello\nImport-LocalizedData s2 -UICulture de-DE -BaseDirectory loc -FileName Strings\n$s2.Hello\ntry { Import-LocalizedData -BindingVariable m -BaseDirectory loc -FileName Missing -ErrorAction Stop } catch { $_.Exception.Message -match \"Cannot find the PowerShell data file 'Missing.psd1' in directory '.*loc[/\\\\]en-US', or in any parent culture directories\\.$\" }",
        "Hello (en-US)\nHello (en)\nHello (base)\nHallo\nTrue\n",
    );
}

#[test]
fn switch_process() {
    ran_as_pwsh(
        "'before'\nSwitch-Process -WithCommand echo, 'replaced'\n'never'",
        "before\nreplaced\n",
    );
}

#[test]
fn add_member_input_object() {
    ran_as_pwsh(
        "$o = [pscustomobject]@{ A = 1 }\nAdd-Member -InputObject $o -NotePropertyName B -NotePropertyValue 2\nAdd-Member -InputObject $o -MemberType NoteProperty -Name C -Value 3\n$o.B + $o.C\nAdd-Member -InputObject $o -NotePropertyMembers @{ D = 4 }\n$o.D\n(Add-Member -InputObject $o -NotePropertyName E -NotePropertyValue 5 -PassThru).E",
        "5\n4\n5\n",
    );
}

#[test]
fn aliases() {
    ran_as_pwsh(
        "Set-Alias np Write-Output\nnp 'through alias'\n(Get-Alias np).Definition\n(Get-Alias np).Name\n(Get-Alias -Name gal).Definition\n(Get-Alias -Definition Get-ChildItem).Name -join ','\n(Get-Alias -Name g?l, gcm).Name -join ','\n(Get-Alias -Definition Get-Child* -Exclude gci).Name -join ','\n(Get-Alias -Name g* -Exclude gci, gc*).Name -join ','\n\"$(Get-Alias gal)\"\nNew-Alias -Name hi -Value Write-Output\nhi 'there'\ntry { New-Alias hi Write-Host -ErrorAction Stop } catch { $_.Exception.Message -match \"The alias is not allowed, because an alias with the name 'hi' already exists\\.$\" }\nNew-Alias hi Write-Output -Force\nRemove-Alias hi\ntry { Get-Alias hi -ErrorAction Stop } catch { $_.Exception.Message -match \"This command cannot find a matching alias because an alias with the name 'hi' does not exist\\.$\" }\n(Set-Alias -Name hi2 -Value Write-Output -PassThru).Definition\ntry { Remove-Alias gcm -ErrorAction Stop } catch { $_.Exception.Message -match 'Alias was not removed because alias gcm is constant or read-only\\.$' }\nRemove-Alias gcm -Force\n(Get-Alias gcm -ErrorAction SilentlyContinue) -eq $null\ntry { Set-Alias gal Write-Output -ErrorAction Stop } catch { $_.Exception.Message -match 'Alias is not writeable because alias gal is read-only or constant and cannot be written to\\.$' }\nSet-Alias gal Write-Output -Force\n(Get-Alias gal).Options\ntry { Set-Alias cd Write-Output -ErrorAction Stop } catch { $_.Exception.Message -match \"The AllScope option cannot be removed from the alias 'cd'\\.$\" }\nSet-Alias ro Write-Output -Option ReadOnly\n(Get-Alias ro).Options\nExport-Alias -Path al.csv -Name hi2, np\n(Get-Content al.csv)[0]\n(Get-Content al.csv)[1] -match '^# Exported by : '\n(Get-Content al.csv)[4..5]\nExport-Alias al.ps1 -Name np -As Script\n(Get-Content al.ps1)[4]\nExport-Alias -Path al.csv -Name cd -Append\n(Get-Content al.csv)[-1]\nSet-Content in.csv \"# comment`n`\"imp`\",`\"Write-Output`\",`\"`\",`\"None`\"\"\nImport-Alias in.csv\n(Get-Alias imp).Definition\ntry { Import-Alias in.csv -ErrorAction Stop } catch { 'exists' }\nImport-Alias in.csv -Force\n(Get-Alias).Count -gt 100",
        "through alias\nWrite-Output\nnp\nGet-Alias\ndir,gci\ngal,gcm\ndir,gci\ngal,gbp,gdr,gerr,ghy,gi,gjb,gl,gm,gmo,gp,gps,gpv,group,gsn,gu,gv\ngal\nthere\nTrue\nTrue\nWrite-Output\nTrue\nTrue\nTrue\nNone\nTrue\nReadOnly\n# Alias File\nTrue\n\"hi2\",\"Write-Output\",\"\",\"None\"\n\"np\",\"Write-Output\",\"\",\"None\"\nset-alias -Name:\"np\" -Value:\"Write-Output\" -Description:\"\" -Option:\"None\"\n\"cd\",\"Set-Location\",\"\",\"AllScope\"\nWrite-Output\nexists\nTrue\n",
    );
}

#[test]
fn get_host() {
    ran_as_pwsh(
        "$h = Get-Host\n$h.Name\n$h.Version.GetType().Name\n$h.Version.Major -ge 7\n$h.UI.RawUI.WindowSize.Width -gt 0\n$h.InstanceId -match '^[0-9a-f-]{36}$'\n\"$h\"\n$h.DebuggerEnabled\n\"$($h.CurrentCulture) $($h.CurrentUICulture.Name)\"\n$h.CurrentCulture",
        "ConsoleHost\nVersion\nTrue\nTrue\nTrue\nSystem.Management.Automation.Internal.Host.InternalHost\nTrue\nen-US en-US\n\nLCID             Name             DisplayName\n----             ----             -----------\n1033             en-US            English (United States)\n\n",
    );
}

#[test]
fn format_hex() {
    ran_as_pwsh(
        "$b = Format-Hex -InputObject 'hi'\n$b.Bytes -join ','\n$b.HexBytes\n$b.Offset\n$b.HexOffset\n$b.Ascii\n$b.Label -match '^String \\(System\\.String\\) <[0-9A-F]{8}>$'\n$rows = 'x' * 20 | Format-Hex\n$rows.Count\n$rows[1].Offset\n$rows[1].HexOffset\n(Format-Hex -InputObject '\u{e9}' -Encoding UTF8).HexBytes\n('ab' | Format-Hex -Encoding Unicode).HexBytes\n('ab' | Format-Hex -Encoding BigEndianUnicode).HexBytes\n('\u{e9}' | Format-Hex -Encoding ASCII).HexBytes\n(Format-Hex -InputObject 255).HexBytes\n(Format-Hex -InputObject 255).Label -match '^Int32 '\n(Format-Hex -InputObject 3.5).HexBytes\n(Format-Hex -InputObject ([byte[]](0, 1, 32, 126, 127, 160, 255))).Ascii\n('abcdefgh' | Format-Hex -Count 3 -Offset 2).Ascii\n('abcdefgh' | Format-Hex -Offset 2 -Count 3).Offset\nSet-Content f.bin 'abc' -NoNewline\n(Format-Hex -Path f.bin).Ascii\n(Format-Hex -LiteralPath f.bin).Label -eq (Convert-Path f.bin)\n(fhx -Path f.bin).HexBytes",
        "104,105\n68 69\n0\n0000000000000000\nhi\nTrue\n2\n16\n0000000000000010\nC3 A9\n61 00 62 00\n00 61 00 62\n3F\nFF 00 00 00\nTrue\n00 00 00 00 00 00 0C 40\n \u{fffd} ~\u{fffd}\u{a0}\u{ff}\ncde\n0\nabc\nTrue\n61 62 63\n",
    );
}

/// (The files' FullName are real paths, written with the separator of the computer running the tests: read with
/// `/`, as pwsh on Linux wrote them)
#[test]
fn compress_and_expand_archive() {
    ran_as_pwsh(
        "New-Item -ItemType Directory src/inner, src/empty -Force | Out-Null\nSet-Content src/a.txt 'alpha'\nSet-Content src/inner/b.txt ('b' * 1000)\nCompress-Archive -Path src -DestinationPath out.zip\nTest-Path out.zip\nExpand-Archive out.zip -DestinationPath x1\n(Get-ChildItem x1 -Recurse | ForEach-Object { $_.FullName.Substring((Resolve-Path x1).Path.Length + 1).Replace('\\', '/') + ' ' + $_.PSIsContainer }) -join ','\n(Get-Content x1/src/inner/b.txt).Length\nCompress-Archive -Path src/* -DestinationPath out2.zip\nExpand-Archive -Path out2.zip -DestinationPath x2\n(Get-ChildItem x2 -Recurse | ForEach-Object { $_.Name }) -join ','\ntry { Compress-Archive -Path src -DestinationPath out.zip -ErrorAction Stop } catch { $_.Exception.Message -match 'out\\.zip already exists\\. Use the -Update parameter to update the existing archive file or use the -Force parameter to overwrite the existing archive file\\.$' }\nSet-Content src/c.txt 'gamma'\nCompress-Archive -Path src/c.txt -DestinationPath out.zip -Update\nExpand-Archive out.zip -DestinationPath x3\n(Get-ChildItem x3 -Recurse -File | ForEach-Object { $_.Name }) -join ','\nCompress-Archive -Path src/a.txt -DestinationPath out3 -CompressionLevel NoCompression\nTest-Path out3.zip\nCompress-Archive -Path src/a.txt -DestinationPath out.zip -Force\nExpand-Archive out.zip -DestinationPath x4; (Get-ChildItem x4).Name\ntry { Expand-Archive out2.zip -DestinationPath x2 -ErrorAction Stop } catch { $_.Exception.Message -match \"already exists\\. Use the -Force parameter if you want to overwrite the existing directory '.*b.txt' contents when expanding the archive file\\.$\" }\nSet-Content x2/a.txt 'changed'\nExpand-Archive out2.zip -DestinationPath x2 -Force\nGet-Content x2/a.txt\nSet-Location x4; Expand-Archive ../out2.zip; (Get-ChildItem).Name -join ','; Set-Location ..\nCompress-Archive -LiteralPath src/a.txt, src/inner -DestinationPath out4.zip -CompressionLevel Fastest\n(Expand-Archive out4.zip x5 -PassThru | ForEach-Object Name) -join ','\nGet-ChildItem src/a.txt | Compress-Archive -DestinationPath out5.zip; Test-Path out5.zip\n(Compress-Archive -Path src/a.txt -DestinationPath out6.zip -PassThru).Name\ntry { Compress-Archive -Path missing.txt -DestinationPath m.zip -ErrorAction Stop } catch { $_.Exception.Message -match \"The path 'missing.txt' either does not exist or is not a valid file system path\\.$\" }\ntry { Expand-Archive missing.zip -ErrorAction Stop } catch { $_.Exception.Message -match \"The path 'missing.zip' either does not exist or is not a valid file system path\\.$\" }",
        "True\nsrc True,src/empty True,src/inner True,src/a.txt False,src/inner/b.txt False\n1000\ninner,a.txt,b.txt\nTrue\nc.txt,a.txt,b.txt\nTrue\na.txt\nTrue\nalpha\nout2,a.txt\ninner,b.txt,a.txt\nTrue\nout6.zip\nTrue\nTrue\n",
    );
}

/// (A job still running is one looping until it's stopped: a played computer's sleeps take no time, so a job
/// sleeping 30 seconds had ended before Wait-Job, Remove-Job and Stop-Job looked at it)
#[test]
fn jobs() {
    ran_as_pwsh(
        "$a = Start-Job { 1 }\n$b = Start-Job { 2 } -Name second\n$t = Start-ThreadJob { 3 }\n$c = Start-Job -ScriptBlock { param($x) $x * 2 } -ArgumentList 21\n\"$($a.Id) $($b.Id) $($t.Id) $($c.Id) $($t.Name) $($t.Location) $($t.PSJobTypeName) $($b.Name) $($a.PSJobTypeName) $($a.Location)\"\nWait-Job $a, $b, $t, $c | ForEach-Object { \"$($_.Id) $($_.State)\" }\nReceive-Job $c\nReceive-Job -Id $b.Id -Keep\nReceive-Job -Name second\n\"more=$($b.HasMoreData)\"\n$f = Start-Job { throw 'boom' }\n$f | Wait-Job | Out-Null\n$f.State\ntry { Receive-Job $f -ErrorAction Stop } catch { $_.Exception.Message -match 'boom$' }\n$s = Start-Job { while ($true) { } }\ntry { Remove-Job $s -ErrorAction Stop } catch { $_.Exception.Message -match \"because the job is not finished\\. To remove the job, first stop the job, or use the Force parameter\\. \\(Parameter 'Job'\\)$\" }\nStop-Job $s; $s.State\nRemove-Job $s; (Get-Job -Id $s.Id -ErrorAction SilentlyContinue) -eq $null\n$w = Start-Job { while ($true) { }; 'late' }\n(Wait-Job $w -Timeout 1) -eq $null\n$w.State\n(Stop-Job -Id $w.Id -PassThru).State\nRemove-Job $w\n(Get-Job -State Completed).Count\nGet-Job | Remove-Job\n(Get-Job).Count\n$x = 5; $u = Start-ThreadJob { \"using $using:x\" }; Receive-Job $u -Wait -AutoRemoveJob\n(Get-Job -Id $u.Id -ErrorAction SilentlyContinue) -eq $null\n$e = Start-Job { Write-Error 'soft'; 'after' }; $e | Wait-Job | Out-Null; $e.State; Receive-Job $e -ErrorAction SilentlyContinue\n$h = Start-Job { 'out'; Write-Host 'host'; 'last' }; Receive-Job $h -Wait\nNew-Item -ItemType Directory sub | Out-Null; Set-Location sub\n$l = Start-Job { Split-Path -Leaf (Get-Location).Path }; Receive-Job $l -Wait\n$slow = Start-Job { while ($true) { }; 'slow' }\n$any = Wait-Job $slow, (Start-Job { 'fast' }) -Any; Receive-Job $any\nRemove-Job $slow -Force",
        "1 3 5 6 Job5 PowerShell ThreadJob second BackgroundJob localhost\n1 Completed\n3 Completed\n5 Completed\n6 Completed\n42\n2\n2\nmore=False\nFailed\nTrue\nTrue\nStopped\nTrue\nTrue\nRunning\nStopped\n4\n0\nusing 5\nTrue\nCompleted\nafter\nout\nhost\nlast\nsub\nfast\n",
    );
}

#[test]
fn convertto_html() {
    ran_as_pwsh(
        "$o = [pscustomobject]@{ Name = 'a<b'; Size = 3 }, [pscustomobject]@{ Name = 'c'; Size = 4.5 }\n$o | ConvertTo-Html\n'---'\n$o | ConvertTo-Html -Fragment\n'---'\n$o | ConvertTo-Html -As List -Fragment\n'---'\n$o | ConvertTo-Html -Property Name -Title 'T' -PreContent '<p>pre</p>' -PostContent 'post' -Head '<style></style>' -Body 'b' -CssUri 's.css' -Charset 'UTF-8'\n'---'\n'text', 'more' | ConvertTo-Html -Fragment\n'---'\n$p = [pscustomobject]@{ Name = 'x'; On = $true; Nothing = $null; List = 1, 2 }\n$p | ConvertTo-Html -Title 'My \"T\"' -PreContent 'a', 'b' -Meta @{ author = 'me' }\n'---'\n$p | ConvertTo-Html -As List\n'---'\n@() | ConvertTo-Html -Fragment\n'---'\nConvertTo-Html -InputObject $p -Fragment -Property Name, On\n'---'\n$p | ConvertTo-Html -Transitional -Title t",
        "<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Strict//EN\"  \"http://www.w3.org/TR/xhtml1/DTD/xhtml1-strict.dtd\">\n<html xmlns=\"http://www.w3.org/1999/xhtml\">\n<head>\n<title>HTML TABLE</title>\n</head><body>\n<table>\n<colgroup><col/><col/></colgroup>\n<tr><th>Name</th><th>Size</th></tr>\n<tr><td>a&lt;b</td><td>3</td></tr>\n<tr><td>c</td><td>4.5</td></tr>\n</table>\n</body></html>\n---\n<table>\n<colgroup><col/><col/></colgroup>\n<tr><th>Name</th><th>Size</th></tr>\n<tr><td>a&lt;b</td><td>3</td></tr>\n<tr><td>c</td><td>4.5</td></tr>\n</table>\n---\n<table>\n<tr><td>Name:</td><td>a&lt;b</td></tr>\n<tr><td>Size:</td><td>3</td></tr>\n<tr><td><hr></td></tr>\n<tr><td>Name:</td><td>c</td></tr>\n<tr><td>Size:</td><td>4.5</td></tr>\n</table>\n---\n<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Strict//EN\"  \"http://www.w3.org/TR/xhtml1/DTD/xhtml1-strict.dtd\">\n<html xmlns=\"http://www.w3.org/1999/xhtml\">\n<head>\n<meta charset=\"UTF-8\">\n<style></style>\n<link rel=\"stylesheet\" type=\"text/css\" href=\"s.css\" />\n</head><body>\nb\n<p>pre</p>\n<table>\n<colgroup><col/></colgroup>\n<tr><th>Name</th></tr>\n<tr><td>a&lt;b</td></tr>\n<tr><td>c</td></tr>\n</table>\npost\n</body></html>\n---\n<table>\n<colgroup><col/></colgroup>\n<tr><th>Length</th></tr>\n<tr><td>4</td></tr>\n<tr><td>4</td></tr>\n</table>\n---\n<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Strict//EN\"  \"http://www.w3.org/TR/xhtml1/DTD/xhtml1-strict.dtd\">\n<html xmlns=\"http://www.w3.org/1999/xhtml\">\n<head>\n<meta name=\"author\" content=\"me\">\n<title>My \"T\"</title>\n</head><body>\na\nb\n<table>\n<colgroup><col/><col/><col/><col/></colgroup>\n<tr><th>Name</th><th>On</th><th>Nothing</th><th>List</th></tr>\n<tr><td>x</td><td>True</td><td></td><td>System.Object[]</td></tr>\n</table>\n</body></html>\n---\n<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Strict//EN\"  \"http://www.w3.org/TR/xhtml1/DTD/xhtml1-strict.dtd\">\n<html xmlns=\"http://www.w3.org/1999/xhtml\">\n<head>\n<title>HTML TABLE</title>\n</head><body>\n<table>\n<tr><td>Name:</td><td>x</td></tr>\n<tr><td>On:</td><td>True</td></tr>\n<tr><td>Nothing:</td><td></td></tr>\n<tr><td>List:</td><td>System.Object[]</td></tr>\n</table>\n</body></html>\n---\n<table>\n</table>\n---\n<table>\n<colgroup><col/><col/></colgroup>\n<tr><th>Name</th><th>On</th></tr>\n<tr><td>x</td><td>True</td></tr>\n</table>\n---\n<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Transitional//EN\"  \"http://www.w3.org/TR/xhtml1/DTD/xhtml1-transitional.dtd\">\n<html xmlns=\"http://www.w3.org/1999/xhtml\">\n<head>\n<title>t</title>\n</head><body>\n<table>\n<colgroup><col/><col/><col/><col/></colgroup>\n<tr><th>Name</th><th>On</th><th>Nothing</th><th>List</th></tr>\n<tr><td>x</td><td>True</td><td></td><td>System.Object[]</td></tr>\n</table>\n</body></html>\n",
    );
}

#[test]
fn securestring() {
    ran_as_pwsh(
        "$s = ConvertTo-SecureString 'p@ss' -AsPlainText -Force\n\"$s\"\n$s\n$s.Length\nConvertFrom-SecureString $s -AsPlainText\nConvertFrom-SecureString -SecureString $s -AsPlainText\n$enc = ConvertFrom-SecureString $s\n$IsWindows -or $enc -eq '7000400073007300'\n$back = ConvertTo-SecureString $enc\nConvertFrom-SecureString $back -AsPlainText\n$s | ConvertFrom-SecureString -AsPlainText\n'piped' | ConvertTo-SecureString -AsPlainText -Force | ConvertFrom-SecureString -AsPlainText\ntry { ConvertTo-SecureString 'zz' -ErrorAction Stop } catch { 'not saved text' }",
        "System.Security.SecureString\nSystem.Security.SecureString\n4\np@ss\np@ss\nTrue\np@ss\np@ss\npiped\nnot saved text\n",
    );
}

#[test]
fn a_list_view_ends_each_object_with_a_blank_line() {
    ran_as_pwsh(
        "[pscustomobject]@{A=1;B=2;C=3;D=4;E=5}\n2\n'x'\n[pscustomobject]@{A=1;B=2;C=3;D=4;E=6}\n[pscustomobject]@{A=1;B=2;C=3;D=4;E=7}\n'y'",
        "\nA : 1\nB : 2\nC : 3\nD : 4\nE : 5\n\n2\nx\nA : 1\nB : 2\nC : 3\nD : 4\nE : 6\n\nA : 1\nB : 2\nC : 3\nD : 4\nE : 7\n\ny\n",
    );
}

#[test]
fn get_timezone() {
    ran_as_pwsh(
        "Get-TimeZone -Id UTC\n(Get-TimeZone -Id 'Europe/Berlin').BaseUtcOffset.TotalHours\n(Get-TimeZone -Id 'America/New_York').DisplayName\n(Get-TimeZone -Id 'America/New_York').StandardName\n(Get-TimeZone -Id 'America/New_York').DaylightName\n(Get-TimeZone -Id 'Asia/Kolkata').SupportsDaylightSavingTime\n(Get-TimeZone -ListAvailable).Count\n(Get-TimeZone -Name 'Central*').Count\n(Get-TimeZone -Name 'Japan Standard Time').Id\nGet-TimeZone -Id Europe/Berlin, Asia/Tokyo | % Id\ntry { Get-TimeZone -Id Nope -ErrorAction Stop } catch { $_.Exception.Message -match \"The time zone ID 'Nope' was not found on the local computer\\.$\" }\ntry { Get-TimeZone -Id 'america/new_york' -ErrorAction Stop } catch { 'case matters' }\ntry { Get-TimeZone -Name 'No such' -ErrorAction Stop } catch { $_.Exception.Message -match \"The time zone name 'No such' was not found on the local computer\\.$\" }\n\"$(Get-TimeZone -Id UTC)\"\n(Get-TimeZone).Id -ne ''",
        "\nId                         : UTC\nHasIanaId                  : True\nDisplayName                : (UTC) Coordinated Universal Time\nStandardName               : Coordinated Universal Time\nDaylightName               : Coordinated Universal Time\nBaseUtcOffset              : 00:00:00\nSupportsDaylightSavingTime : False\n\n1\n(UTC-05:00) Eastern Time (New York)\nEastern Standard Time\nEastern Daylight Time\nTrue\n419\n72\nAsia/Tokyo\nEurope/Berlin\nAsia/Tokyo\nTrue\ncase matters\nTrue\n(UTC) Coordinated Universal Time\nTrue\n",
    );
}

#[test]
fn new_variable_minds_only_its_own_scope() {
    ran_as_pwsh(
        "$x = 1\nfunction f { New-Variable x 2; $x; try { New-Variable x 3 -ErrorAction Stop } catch { 'exists here' } }\nf; $x",
        "2\nexists here\n1\n",
    );
}

/// (The / drive's CurrentLocation is checked in portable_tests, from a played folder: the tests' real folder is a
/// Windows path on Windows, on no drive of a played Linux)
#[test]
fn get_psdrive() {
    ran_as_pwsh(
        "(Get-PSDrive).Name -join ','\n(Get-PSDrive -PSProvider FileSystem).Name -join ','\n(Get-PSDrive Env).Root\n(Get-PSDrive -Name /).Root\n(Get-PSDrive -Name /).Used -gt 0\n(Get-PSDrive -Name /).Free -gt 0\n(Get-PSDrive Temp).Description\n(Get-PSDrive Alias).Used -eq $null\ntry { Get-PSDrive Q -ErrorAction Stop } catch { $_.Exception.Message -match \"Cannot find drive\\. A drive with the name 'Q' does not exist\\.$\" }\n(Get-PSDrive -Name T*).Name\n(Get-PSDrive -LiteralName Variable).Name\n(gdr -PSProvider Environment).Name",
        "/,Alias,Env,Function,Temp,Variable\n/,Temp\n\n/\nTrue\nTrue\nDrive that maps to the temporary directory path for the current user\nTrue\nTrue\nTemp\nVariable\nEnv\n",
    );
}

#[test]
fn clixml() {
    ran_as_pwsh(
        "'text' | ConvertTo-CliXml\nConvertTo-CliXml -InputObject 42\n@{ a = 1 } | ConvertTo-CliXml\n[pscustomobject]@{ Name = 'n'; Size = 2.5; On = $true; Nothing = $null; List = @(1, 'two') } | ConvertTo-CliXml\nConvertTo-CliXml -InputObject @(1, 2)\n1, 2 | ConvertTo-CliXml\n\"a`nb`tc_x0041_ <&>\" | ConvertTo-CliXml\n$o = [pscustomobject]@{ A = [pscustomobject]@{ B = [pscustomobject]@{ C = 1 } } }\n$o | ConvertTo-CliXml\nConvertTo-CliXml -InputObject 1e20, 0.1, ([long]5000000000), ([timespan]'01:02:03'), ([timespan]::FromMilliseconds(1500)), ([timespan]::FromDays(2.5)), ([version]'1.2.3'), $false\n1, 'x' | Export-Clixml e.xml\n[System.IO.File]::ReadAllText(\"$PWD/e.xml\").EndsWith('</Objs>')\n$back = Import-Clixml e.xml\n$back.Count; $back[1]\n$p = [pscustomobject]@{ N = 1; L = @(1,2); T = [timespan]'00:01:30'; V = [version]'2.0' } | ConvertTo-CliXml | ConvertFrom-CliXml\n$p.N; $p.L.Count; $p.T.TotalSeconds; $p.V.Major\n(@{ k = 'v' } | ConvertTo-CliXml | ConvertFrom-CliXml).k\n(\"a`nb`tc_x0041_\" | ConvertTo-CliXml | ConvertFrom-CliXml) -eq \"a`nb`tc_x0041_\"\n$x = 'a', 'b'; $x | Export-Clixml two.xml; (Import-Clixml two.xml).Count\nExport-Clixml -Path n.xml -InputObject @(1, 2); (Import-Clixml -LiteralPath n.xml).Count\ntry { Export-Clixml -InputObject 'y' -Path n.xml -NoClobber -ErrorAction Stop } catch { 'kept' }",
        "<Objs Version=\"1.1.0.1\" xmlns=\"http://schemas.microsoft.com/powershell/2004/04\">\n  <S>text</S>\n</Objs>\n<Objs Version=\"1.1.0.1\" xmlns=\"http://schemas.microsoft.com/powershell/2004/04\">\n  <I32>42</I32>\n</Objs>\n<Objs Version=\"1.1.0.1\" xmlns=\"http://schemas.microsoft.com/powershell/2004/04\">\n  <Obj RefId=\"0\">\n    <TN RefId=\"0\">\n      <T>System.Collections.Hashtable</T>\n      <T>System.Object</T>\n    </TN>\n    <DCT>\n      <En>\n        <S N=\"Key\">a</S>\n        <I32 N=\"Value\">1</I32>\n      </En>\n    </DCT>\n  </Obj>\n</Objs>\n<Objs Version=\"1.1.0.1\" xmlns=\"http://schemas.microsoft.com/powershell/2004/04\">\n  <Obj RefId=\"0\">\n    <TN RefId=\"0\">\n      <T>System.Management.Automation.PSCustomObject</T>\n      <T>System.Object</T>\n    </TN>\n    <MS>\n      <S N=\"Name\">n</S>\n      <Db N=\"Size\">2.5</Db>\n      <B N=\"On\">true</B>\n      <Nil N=\"Nothing\" />\n      <Obj N=\"List\" RefId=\"1\">\n        <TN RefId=\"1\">\n          <T>System.Object[]</T>\n          <T>System.Array</T>\n          <T>System.Object</T>\n        </TN>\n        <LST>\n          <I32>1</I32>\n          <S>two</S>\n        </LST>\n      </Obj>\n    </MS>\n  </Obj>\n</Objs>\n<Objs Version=\"1.1.0.1\" xmlns=\"http://schemas.microsoft.com/powershell/2004/04\">\n  <Obj RefId=\"0\">\n    <TN RefId=\"0\">\n      <T>System.Object[]</T>\n      <T>System.Array</T>\n      <T>System.Object</T>\n    </TN>\n    <LST>\n      <I32>1</I32>\n      <I32>2</I32>\n    </LST>\n  </Obj>\n</Objs>\n<Objs Version=\"1.1.0.1\" xmlns=\"http://schemas.microsoft.com/powershell/2004/04\">\n  <I32>1</I32>\n  <I32>2</I32>\n</Objs>\n<Objs Version=\"1.1.0.1\" xmlns=\"http://schemas.microsoft.com/powershell/2004/04\">\n  <S>a_x000A_b_x0009_c_x005F_x0041_ &lt;&amp;&gt;</S>\n</Objs>\n<Objs Version=\"1.1.0.1\" xmlns=\"http://schemas.microsoft.com/powershell/2004/04\">\n  <Obj RefId=\"0\">\n    <TN RefId=\"0\">\n      <T>System.Management.Automation.PSCustomObject</T>\n      <T>System.Object</T>\n    </TN>\n    <MS>\n      <Obj N=\"A\" RefId=\"1\">\n        <TNRef RefId=\"0\" />\n        <MS>\n          <Obj N=\"B\" RefId=\"2\">\n            <TNRef RefId=\"0\" />\n            <MS>\n              <I32 N=\"C\">1</I32>\n            </MS>\n          </Obj>\n        </MS>\n      </Obj>\n    </MS>\n  </Obj>\n</Objs>\n<Objs Version=\"1.1.0.1\" xmlns=\"http://schemas.microsoft.com/powershell/2004/04\">\n  <Obj RefId=\"0\">\n    <TN RefId=\"0\">\n      <T>System.Object[]</T>\n      <T>System.Array</T>\n      <T>System.Object</T>\n    </TN>\n    <LST>\n      <Db>1E+20</Db>\n      <Db>0.1</Db>\n      <I64>5000000000</I64>\n      <TS>PT1H2M3S</TS>\n      <TS>PT1.5S</TS>\n      <TS>P2DT12H</TS>\n      <Version>1.2.3</Version>\n      <B>false</B>\n    </LST>\n  </Obj>\n</Objs>\nTrue\n2\nx\n1\n2\n90\n2\nv\nTrue\n2\n2\nkept\n",
    );
}

#[test]
fn update_list() {
    ran_as_pwsh(
        "$o = [pscustomobject]@{ Name = 'a'; Tags = [System.Collections.ArrayList]@('x', 'y', 'x') }\n$r = $o | Update-List -Property Tags -Add 'z' -Remove 'x'\n$r.Tags -join ','\n$o.Tags -join ','\n$o | Update-List -Property Tags -Replace 'only', 'two' | % { $_.Tags -join ',' }\n$o | Update-List -Property Tags -Add 'w'",
        "y,x,z\ny,x,z\nonly,two\n\nName Tags\n---- ----\na    {only, two, w}\n\n",
    );
}

#[test]
fn convertto_xml() {
    ran_as_pwsh(
        "[pscustomobject]@{ Name = 'a<b'; N = 2; L = @(1, 'x'); Nil = $null; H = @{ k = 1 } } | ConvertTo-Xml -As String\n1, 'two' | ConvertTo-Xml -As String -NoTypeInformation\nConvertTo-Xml -InputObject 'x' -As Stream\n[pscustomobject]@{ A = [pscustomobject]@{ B = 1 } } | ConvertTo-Xml -As String -Depth 1\n[pscustomobject]@{ A = [pscustomobject]@{ B = 1; C = 'c' } } | ConvertTo-Xml -As String\n[pscustomobject]@{ A = [pscustomobject]@{ B = 1 } } | ConvertTo-Xml -As String -Depth 2\nConvertTo-Xml -InputObject @(1.5, $true) -As String",
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<Objects>\n  <Object Type=\"System.Management.Automation.PSCustomObject\">\n    <Property Name=\"Name\" Type=\"System.String\">a&lt;b</Property>\n    <Property Name=\"N\" Type=\"System.Int32\">2</Property>\n    <Property Name=\"L\" Type=\"System.Object[]\">\n      <Property Type=\"System.Int32\">1</Property>\n      <Property Type=\"System.String\">x</Property>\n    </Property>\n    <Property Name=\"Nil\" Type=\"System.Object\" />\n    <Property Name=\"H\" Type=\"System.Collections.Hashtable\">\n      <Property Name=\"Key\" Type=\"System.String\">k</Property>\n      <Property Name=\"Value\" Type=\"System.Int32\">1</Property>\n    </Property>\n  </Object>\n</Objects>\n<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<Objects>\n  <Object>1</Object>\n  <Object>two</Object>\n</Objects>\n<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<Objects>\n<Object Type=\"System.String\">x</Object>\n</Objects>\n<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<Objects>\n  <Object Type=\"System.Management.Automation.PSCustomObject\">\n    <Property Name=\"A\" Type=\"System.Management.Automation.PSCustomObject\">\n      <Property Type=\"System.String\">@{B=1}</Property>\n      <Property Name=\"B\" Type=\"System.Management.Automation.PSNoteProperty\">1</Property>\n    </Property>\n  </Object>\n</Objects>\n<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<Objects>\n  <Object Type=\"System.Management.Automation.PSCustomObject\">\n    <Property Name=\"A\" Type=\"System.Management.Automation.PSCustomObject\">\n      <Property Type=\"System.String\">@{B=1; C=c}</Property>\n      <Property Name=\"B\" Type=\"System.Management.Automation.PSNoteProperty\">1</Property>\n      <Property Name=\"C\" Type=\"System.Management.Automation.PSNoteProperty\">c</Property>\n    </Property>\n  </Object>\n</Objects>\n<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<Objects>\n  <Object Type=\"System.Management.Automation.PSCustomObject\">\n    <Property Name=\"A\" Type=\"System.Management.Automation.PSCustomObject\">\n      <Property Name=\"B\" Type=\"System.Int32\">1</Property>\n    </Property>\n  </Object>\n</Objects>\n<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<Objects>\n  <Object Type=\"System.Object[]\">\n    <Property Type=\"System.Double\">1.5</Property>\n    <Property Type=\"System.Boolean\">True</Property>\n  </Object>\n</Objects>\n",
    );
}

#[test]
fn set_date_needs_an_administrator() {
    ran_as_pwsh(
        "try { Set-Date -Date '2020-01-01' -ErrorAction Stop } catch { $_.Exception.Message -match 'Operation not permitted$' }\ntry { Set-Date -Adjust 0 -ErrorAction Stop } catch { $_.Exception.Message -match 'Operation not permitted$' }\ntry { Set-Date -Adjust ([timespan]'00:00:01') -ErrorAction Stop } catch { $_.Exception.Message -match 'Operation not permitted$' }",
        "True\nTrue\nTrue\n",
    );
}

#[test]
fn select_xml() {
    ran_as_pwsh(
        "$c = '<a><b n=\"1\">one</b><b n=\"2\">two<c>x</c></b><d/></a>'\nSelect-Xml -Content $c -XPath '//b'\nSelect-Xml -Content $c -XPath '//b' | % { $_.Node.InnerText }\n(Select-Xml -Content $c -XPath '/a/b[@n=\"2\"]').Node.n\n(Select-Xml -Content $c -XPath '//b[2]/c').Node.'#text'\n(Select-Xml -Content $c -XPath '//@n') | % { $_.Node.Value }\n(Select-Xml -Content $c -XPath '//b/text()') | % { $_.Node.Value }\n(Select-Xml -Content $c -XPath '//b[1]').Node.OuterXml\n(Select-Xml -Content $c -XPath '//d').Node.OuterXml\n(Select-Xml -Content $c -XPath '/a').Node.b.Count\n(Select-Xml -Content $c -XPath '/a/*').Node.Name -join ','\nSet-Content x.xml $c\n(Select-Xml -Path x.xml -XPath '//c').Path -eq (Convert-Path x.xml)\n(Select-Xml -LiteralPath x.xml -XPath '//c').Pattern\nSelect-Xml -Content $c -XPath '//none'\n'n'\n(Select-Xml -Content $c -XPath '//b[last()]').Node.n\n(Select-Xml -Content $c -XPath '//b[c]').Node.n\n(Select-Xml -Content $c -XPath \"//b[c='x']\").Node.n\n(Select-Xml -Content $c -XPath '//b[contains(., \"tw\")]').Node.n\n(Select-Xml -Content $c -XPath '//b[@n]').Count\n(Select-Xml -Content $c -XPath '//b[@n > 1 and not(@n = 3)]').Node.n\n(Select-Xml -Content $c -XPath '//b[position() = 1 or starts-with(@n, \"2\")]').Count\n$c | Select-Xml -XPath '/a/d' | % { $_.Node.Name }\ntry { Select-Xml -Content $c -XPath 'count(//b)' -ErrorAction Stop } catch { $_.Exception.Message -match 'Expression must evaluate to a node-set\\.$' }",
        "\nNode Path        Pattern\n---- ----        -------\nb    InputStream //b\nb    InputStream //b\none\ntwox\n2\nx\n1\n2\none\ntwo\n<b n=\"1\">one</b>\n<d />\n2\nb,b,d\nTrue\n//c\nn\n2\n2\n2\n2\n2\n2\n2\nd\nTrue\n\n",
    );
}

/// A variable, field or item holding $null piped on is one $null, where a command putting out nothing, `@()` and
/// `$()` pipe nothing; the cmdlets that leave nulls out (Measure-Object, Select-Object, Sort-Object, Group-Object)
/// still count none.
#[test]
fn a_null_held_is_piped_on_as_one_null() {
    ran_as_pwsh(
        "$x = $null; $x | ForEach-Object { '1 got' }\n@() | ForEach-Object { '2 got' }\n$a = @(); $a | ForEach-Object { '3 got' }\nfunction F {}; F | ForEach-Object { '4 got' }\n$h = @{}; $h.Missing | ForEach-Object { '5 got' }\n$null | ForEach-Object { '6 got' }\n(Get-ChildItem ./none -EA 0) | ForEach-Object { '7 got' }\n$h['nope'] | ForEach-Object { '8 got' }\n($x) | ForEach-Object { '9 got' }\n$(F) | ForEach-Object { '10 got' }\n(F) | ForEach-Object { '11 got' }\n$x | Where-Object { $true } | ForEach-Object { '12 got' }\n$env:PROXSH_NOT_SET_EVER | ForEach-Object { '13 got' }\nfunction G { $input | ForEach-Object { '14 got' } }; G",
        "1 got\n5 got\n6 got\n8 got\n9 got\n12 got\n13 got\n",
    );
    ran_as_pwsh(
        "$x = $null\n($x | Measure-Object).Count\n($null | Measure-Object).Count\n(@(1, $null, 2) | Measure-Object).Count\n@($x | Select-Object -First 1).Count\n@($x | Select-Object).Count\n@($x | Sort-Object).Count\n@($x | Group-Object).Count\n@($x | Select-Object -Unique).Count\n@($x | Select-Object -Property Name).Count\n@($x | Select-Object -ExpandProperty Name).Count\n@(@([pscustomobject]@{ N = 1 }, $null) | Select-Object N).Count\n@(@(1, $null, 2) | Get-Unique).Count\n@($x | Write-Output).Count",
        "0\n0\n2\n0\n0\n0\n0\n0\n0\n0\n1\n3\n1\n",
    );
}

/// Measure-Object gives only the statistics asked for, a sum of nothing being 0.
#[test]
fn measure_object_gives_only_the_statistics_asked_for() {
    ran_as_pwsh(
        "$null -eq (1..4 | Measure-Object).Sum\n(1..4 | Measure-Object -Sum).Sum\n$null -eq (1..4 | Measure-Object -Sum).Average\n(@() | Measure-Object -Sum).Sum\n$null -eq (@() | Measure-Object -Average).Average\n(1..4 | Measure-Object -AllStats).Average",
        "True\n10\nTrue\n0\nTrue\n2.5\n",
    );
}

/// A hashtable, list, array or object assigned to another variable, or read from a map or list, is the same one: a change through either is seen through both.
#[test]
fn hashtables_lists_and_objects_are_shared_by_every_variable_holding_them() {
    ran_as_pwsh(
        "$crates = [ordered]@{}\n$crates['a'] = @{ L = [System.Collections.Generic.List[string]]::new(); T = [ordered]@{} }\n$c = $crates['a']; $c.L.Add('x'); $c.T['k'] = $true\n\"$($crates['a'].L -join ',') / $($crates['a'].T.Keys -join ',')\"\n$o = [ordered]@{}; $o['c'] = @{ N = 1 }; $e = $o['c']; $e.N = 2; $o['c'].N\n$a = @(1, 2); $b = $a; $b[0] = 5; $a[0]\n$l = [System.Collections.Generic.List[int]]::new(); $l2 = $l; $l2.Add(1); $l.Count\n$p = [pscustomobject]@{ N = 1 }; $p2 = $p; $p2.N = 2; $p.N\n$n = @{ a = @{ b = @{ c = 1 } } }; $inner = $n.a.b; $inner.c = 5; $n.a.b.c\n$j = '{\"a\":{\"b\":1}}' | ConvertFrom-Json; $ja = $j.a; $ja.b = 2; $j.a.b",
        "x / k\n2\n5\n1\n2\n5\n2\n",
    );
}

/// A foreach variable, `$_`, a list's item and a function's parameter are the very object given, while giving a parameter a new value leaves the caller's as it was.
#[test]
fn foreach_pipeline_items_and_parameters_share_what_they_are_given() {
    ran_as_pwsh(
        "$items = @(@{ Done = $false }, @{ Done = $false })\nforeach ($i in $items) { $i.Done = $true }\n$items[0].Done\n$items | ForEach-Object { $_.Done = 'p' }\n$items[1].Done\nfunction Set-It($h) { $h.X = 9 }\n$m = @{}; Set-It $m; $m.X\nfunction Reset-It($h) { $h = @{ New = 1 } }\n$r = @{ Old = 1 }; Reset-It $r; $r.Keys -join ','\n$list = [System.Collections.Generic.List[object]]::new(); $list.Add(@{ V = 1 }); $list[0].V = 5; $held = $list[0]; $held.V = 6; $list[0].V",
        "True\np\n9\nOld\n6\n",
    );
}

/// Where-Object, Sort-Object and Select-Object give the objects they were given, not copies.
#[test]
fn where_sort_and_select_give_the_same_objects() {
    ran_as_pwsh(
        "$s = @{ x = 1 }, @{ x = 2 }\n$w = $s | Where-Object { $_.x -eq 2 }; $w.x = 7; $s[1].x\n$t = $s | Sort-Object { $_.x }; $t[0].x = 'sorted'; $s[0].x\n$u = $s | Select-Object -First 1; $u.x = 'first'; $s[0].x",
        "7\nsorted\nfirst\n",
    );
}

/// `+=` and `+` make a new array (holding the same objects), `@()` a new array, and Clone() and ToArray() a copy, leaving the one they came from as it was.
#[test]
fn plus_clone_and_to_array_make_new_collections() {
    ran_as_pwsh(
        "$a = @(1, 2); $b = $a; $b += 3; \"$($a.Count) $($b.Count)\"\n$l = [System.Collections.Generic.List[int]]::new(); $l.Add(1); $l2 = $l; $l2 += 5; \"$($l.Count) $($l2.Count)\"\n$q = @(@{ x = 1 }); $r = $q + @(); $r[0].x = 4; $q[0].x\n$c = @(1, 2); $d = @($c); $d[0] = 9; $c[0]\n$h = @{ In = @{ V = 1 } }; $k = $h.Clone(); $k.In.V = 2; $k.Z = 1; \"$($h.In.V) $($h.ContainsKey('Z'))\"\n$lt = [System.Collections.Generic.List[int]]::new(); $lt.Add(1); $arr = $lt.ToArray(); $arr[0] = 7; $lt[0]",
        "2 3\n1 2\n4\n1\n2 False\n1\n",
    );
}

/// A collection's own methods (Clear, RemoveAt, Insert, Sort, Remove, Push, Enqueue, Dequeue, a HashSet's Add, [array]::Sort) change it where it is, for every variable holding it.
#[test]
fn collection_methods_change_the_collection_every_variable_holds() {
    ran_as_pwsh(
        "$l = [System.Collections.Generic.List[int]]::new(); $l2 = $l\n$l2.Clear(); $l.Add(1); $l.Add(2); $l2.RemoveAt(0); $l2.Insert(0, 7); $l2.Sort(); $l -join ','\n$d = @{ a = 1; b = 2 }; $d2 = $d; $d2.Remove('a'); $d.Count\n$d2.Clear(); $d.Count\n$st = [System.Collections.Generic.Stack[int]]::new(); $st2 = $st; $st2.Push(1); $st.Count\n$qu = [System.Collections.Generic.Queue[int]]::new(); $qu2 = $qu; $qu2.Enqueue(1); $qu2.Enqueue(2); [void]$qu.Dequeue(); $qu2.Count\n$hs = [System.Collections.Generic.HashSet[string]]::new(); $hs2 = $hs; [void]$hs2.Add('a'); $hs.Count\n$arr = 3, 1, 2; $arr2 = $arr; [array]::Sort($arr2); $arr -join ','\n$o = @{ Items = [System.Collections.Generic.List[string]]::new() }; $alias = $o.Items; $o.Items.Add('y'); $alias.Add('z'); $alias -join ','",
        "2,7\n1\n0\n1\n1\n1\n1,2,3\ny,z\n",
    );
}

/// A hashtable holding itself, as a shared one can, is read through and compared without going round it forever.
#[test]
fn a_hashtable_holding_itself_can_be_read_and_compared() {
    ran_as_pwsh(
        "$self = @{}; $self.Me = $self; $self.V = 1\n$self.Me.Me.V\n$self -eq $self",
        "1\nTrue\n",
    );
}

/// A variable (or its part) holding $null cast to an array is $null, as PowerShell casts it; a value is an array of it.
#[test]
fn an_array_cast_of_null_is_null() {
    ran_as_pwsh(
        "$n = $null; $c = [array]$n; $null -eq $c\n$s = 5; $t = [array]$s; $t.Count\n$h = @{ L = $null }; $null -eq [string[]]$h.L\n$e = @(); ([array]$e).Count",
        "True\n1\nTrue\n0\n",
    );
}

/// A hashtable in text is its type's name (an ordered one its own type), an object `@{name=value}` (a list or hashtable in it by its type, an object as nothing), a list its items; Write-Host writes a hashtable's entries; and each is its own type to GetType and -is.
#[test]
fn hashtables_and_objects_are_written_in_text_as_their_types() {
    ran_as_pwsh(
        "$h = @{ a = 1 }; \"h: $h\"\n$o = [ordered]@{ a = 1 }; \"o: $o\"\n$p = [pscustomobject]@{ a = 1; b = @{ c = 2 }; d = @(1, 2); e = [pscustomobject]@{ f = 1 } }; \"p: $p\"\n$arr = @(1, @{ x = 1 }, [pscustomobject]@{ y = 2 }, @(3, 4)); \"arr: $arr\"\n[string]$h\nWrite-Host ([ordered]@{ a = 1; b = @(1, 2) })\nWrite-Host @(1, [ordered]@{ a = 1 }, @(2, 3), [pscustomobject]@{ x = 1 })\n$h.GetType().Name; $o.GetType().Name; $p.GetType().Name\n$o -is [hashtable]; $o -is [System.Collections.Specialized.OrderedDictionary]; $p -is [hashtable]; $p -is [pscustomobject]; $h -is [System.Collections.IDictionary]",
        "h: System.Collections.Hashtable\no: System.Collections.Specialized.OrderedDictionary\np: @{a=1; b=System.Collections.Hashtable; d=System.Object[]; e=}\narr: 1 System.Collections.Hashtable  System.Object[]\nSystem.Collections.Hashtable\n[a, 1] [b, System.Object[]]\n1 [a, 1] 2 3 @{x=1}\nHashtable\nOrderedDictionary\nPSCustomObject\nFalse\nTrue\nFalse\nTrue\nTrue\n",
    );
}

/// ConvertTo-Json goes 2 levels in unless given -Depth: a list or map deeper is written as its text, with PowerShell's warning.
#[test]
fn convertto_json_writes_what_is_past_its_depth_as_text_with_a_warning() {
    ran_as_pwsh(
        "[ordered]@{a=[ordered]@{b=[ordered]@{c=@(1,2); d=[ordered]@{e=1}; f='x'; g=[pscustomobject]@{h=1}}}} | ConvertTo-Json -Compress\n@(1,@(2,@(3,@(4,5)))) | ConvertTo-Json -Compress\n,@(1,@(2,@(3,@(4,5)))) | ConvertTo-Json -Compress\n[ordered]@{a=1} | ConvertTo-Json -Compress -Depth 0\n[ordered]@{a=@(1,2)} | ConvertTo-Json -Compress -Depth 0\n[ordered]@{a=[ordered]@{b=1}} | ConvertTo-Json -Depth 1\n[pscustomobject]@{a=[pscustomobject]@{b=[pscustomobject]@{c=[pscustomobject]@{d=1}}}} | ConvertTo-Json -Compress\n$x = [ordered]@{a=[ordered]@{b=[ordered]@{c=[ordered]@{d=1}}}}; ConvertTo-Json $x -Compress -Depth 3\n'done'",
        "WARNING: Resulting JSON is truncated as serialization has exceeded the set depth of 2.\n{\"a\":{\"b\":{\"c\":\"1 2\",\"d\":\"System.Collections.Specialized.OrderedDictionary\",\"f\":\"x\",\"g\":\"@{h=1}\"}}}\nWARNING: Resulting JSON is truncated as serialization has exceeded the set depth of 2.\n[1,[2,[3,\"4 5\"]]]\nWARNING: Resulting JSON is truncated as serialization has exceeded the set depth of 2.\n[1,[2,[3,\"4 5\"]]]\n{\"a\":1}\nWARNING: Resulting JSON is truncated as serialization has exceeded the set depth of 0.\n{\"a\":\"1 2\"}\n{\n  \"a\": {\n    \"b\": 1\n  }\n}\nWARNING: Resulting JSON is truncated as serialization has exceeded the set depth of 2.\n{\"a\":{\"b\":{\"c\":\"@{d=1}\"}}}\n{\"a\":{\"b\":{\"c\":{\"d\":1}}}}\ndone\n",
    );
}

/// A hashtable or object is equal only to itself for -eq, -ne, -contains, -in and a list's Contains, IndexOf and Remove, as .NET's reference types are.
#[test]
fn a_hashtable_or_object_equals_only_itself() {
    ran_as_pwsh(
        "$h = @{a=1}; $g = @{a=1}\n$h -eq $g\n$h -eq $h\n$h -ne $g\n@($h) -contains $g\n@($h) -contains $h\n$g -in @($h)\n$p = [pscustomobject]@{a=1}; $q = [pscustomobject]@{a=1}; $p -eq $q\n$a = @(1,2); ($a -eq 1).Count\nswitch ($h) { $g { 'g' } $h { 'h' } }\n@($h, $g, $h) | Select-Object -Unique | Measure-Object | ForEach-Object Count\n$l = [System.Collections.Generic.List[object]]::new(); $l.Add($h); $l.Contains($g); $l.IndexOf($h); $l.Remove($g); $l.Count",
        "False\nTrue\nTrue\nFalse\nTrue\nFalse\nFalse\n1\ng\nh\n1\nFalse\n0\nFalse\n1\n",
    );
}

/// A comparison, -like or -match with a list on its left gives the list's items for which it holds.
#[test]
fn comparisons_with_a_list_on_the_left_give_its_items_that_match() {
    ran_as_pwsh(
        "$a = @(1,2,1,3)\n($a -eq 1) -join \",\"\n($a -ne 1) -join \",\"\n($a -gt 1) -join \",\"\n(@(\"ab\",\"cd\") -like \"a*\") -join \",\"\n(@(\"ab\",\"cd\") -match \"c\") -join \",\"\nif (@(1,2) -eq 3) { \"t\" } else { \"f\" }\n$null -eq @()\n(@() -eq $null).Count\n(@(\"ab\",\"cd\") -like \"a*\") -join \",\"\n(@(\"ab\",\"cd\") -notlike \"a*\") -join \",\"\n(@(\"ab\",\"cd\") -replace \"a\",\"x\") -join \",\"\n(@(\"a-b\",\"c\") -split \"-\") -join \",\"\n(@(\"ab\",\"AB\") -clike \"a*\") -join \",\"",
        "1,1\n2,3\n2,3\nab\ncd\nf\nFalse\n0\nab\ncd\nxb,cd\na,b,c\nab\n",
    );
}

/// A switch compares a value with its cases as text, so `switch (1) { '01' }` doesn't match and any two hashtables do.
#[test]
fn switch_compares_a_value_with_its_cases_as_text() {
    ran_as_pwsh(
        "switch (1) { '01' { 'c' } default { 'none' } }\nswitch (@{a=1}) { @{b=2} { 'x' } default { 'none' } }\n$h=@{a=1}; switch ($h) { 'System.Collections.Hashtable' { 'y' } default { 'none' } }\nswitch (1.0) { '1' { 'z' } default { 'none' } }",
        "none\nx\ny\nz\n",
    );
}

/// [array] of a variable holding an array is that same array; of a .NET list, a new one; of $null, $null.
#[test]
fn an_array_cast_of_an_array_is_the_same_array() {
    ran_as_pwsh(
        "$a = @(1,2); $c = [array]$a; $c[1] = 8; $a[1]\n$l = [System.Collections.Generic.List[int]]::new(); $l.Add(1); $m = [array]$l; $m[0] = 5; $l[0]\n$o = [object[]]$a; $o[0] = 7; $a[0]\n$n = $null; $null -eq [array]$n\n([array]5).Count",
        "8\n1\n7\nTrue\n1\n",
    );
}

/// An object after a hashtable's table shows as a list between its rows, and a hashtable in a cell as its entries, an object as its fields.
#[test]
fn an_object_of_another_type_than_a_hashtables_table_shows_as_a_list() {
    ran_as_pwsh(
        "@{ a = 1 }\n[pscustomobject]@{ N = 1; M = 2 }\n@{ b = 2 }\n'between'\n[pscustomobject]@{ X = 1 }\n[ordered]@{ a = [ordered]@{ b = 1; c = 2 }; d = [pscustomobject]@{ e = 1 }; f = @(1, 2) }",
        "\nName                           Value\n----                           -----\na                              1\n\nN : 1\nM : 2\n\nb                              2\nbetween\n\nX : 1\n\na                              {[b, 1], [c, 2]}\nd                              @{e=1}\nf                              {1, 2}\n\n",
    );
}

/// A hashtable, list or object holding itself is written, compared, measured and shown without going round it forever.
#[test]
fn values_holding_themselves_are_read_once() {
    ran_as_pwsh(
        "$h = [ordered]@{ V = 1 }; $h.Me = $h\n$l = [System.Collections.Generic.List[object]]::new(); $l.Add(1); $l.Add($l)\n$o = [pscustomobject]@{ N = 1; Self = $null }; $o.Self = $o\n\"h: $h\"\n\"o: $o\"\nWrite-Host $h\n$h | ConvertTo-Json -Compress\n$o | ConvertTo-Json -Compress -Depth 3\n$h -eq $h\n$l -contains $l\n$l -eq 1\n($l | Measure-Object).Count\n$o\n'done'",
        "h: System.Collections.Specialized.OrderedDictionary\no: @{N=1; Self=}\n[V, 1] [Me, System.Collections.Specialized.OrderedDictionary]\nWARNING: Resulting JSON is truncated as serialization has exceeded the set depth of 2.\n{\"V\":1,\"Me\":{\"V\":1,\"Me\":{\"V\":1,\"Me\":\"System.Collections.Specialized.OrderedDictionary\"}}}\nWARNING: Resulting JSON is truncated as serialization has exceeded the set depth of 3.\n{\"N\":1,\"Self\":{\"N\":1,\"Self\":{\"N\":1,\"Self\":{\"N\":1,\"Self\":\"@{N=1; Self=}\"}}}}\nTrue\nTrue\n1\n2\n\nN Self\n- ----\n1 @{N=1; Self=}\ndone\n\n",
    );
}

/// CliXml writes a hashtable or list met again (held twice, or holding itself) as a <Ref> to it, as PowerShell's serializer does.
#[test]
fn clixml_writes_an_object_met_again_as_a_reference() {
    ran_as_pwsh(
        "$h = [ordered]@{V=1}; $h.Me = $h\n$a = @($h, $h)\nConvertTo-CliXml -InputObject $a",
        "<Objs Version=\"1.1.0.1\" xmlns=\"http://schemas.microsoft.com/powershell/2004/04\">\n  <Obj RefId=\"0\">\n    <TN RefId=\"0\">\n      <T>System.Object[]</T>\n      <T>System.Array</T>\n      <T>System.Object</T>\n    </TN>\n    <LST>\n      <Obj RefId=\"1\">\n        <TN RefId=\"1\">\n          <T>System.Collections.Specialized.OrderedDictionary</T>\n          <T>System.Object</T>\n        </TN>\n        <DCT>\n          <En>\n            <S N=\"Key\">V</S>\n            <I32 N=\"Value\">1</I32>\n          </En>\n          <En>\n            <S N=\"Key\">Me</S>\n            <Ref N=\"Value\" RefId=\"1\" />\n          </En>\n        </DCT>\n      </Obj>\n      <Ref RefId=\"1\" />\n    </LST>\n  </Obj>\n</Objs>\n",
    );
}

/// A .NET collection made in the script (List[T], ArrayList, Queue, Stack, HashSet, New-Object's, a cast's) is named by its own type in text, GetType and -is, keeps it when cleared, and its ToArray is a typed array.
#[test]
fn collections_are_named_by_their_own_types() {
    ran_as_pwsh(
        "$l = [System.Collections.Generic.List[int]]::new(); $l.Add(1)\n$s = [System.Collections.Generic.List[string]]::new()\n$al = [System.Collections.ArrayList]::new(); [void]$al.Add(1)\n$q = [System.Collections.Generic.Queue[string]]::new()\n$st = [System.Collections.Stack]::new()\n$hs = [System.Collections.Generic.HashSet[string]]::new()\n$n = [System.Collections.Generic.List[System.Collections.Generic.List[int]]]::new()\n$o = New-Object System.Collections.Generic.List[object]\n$c = [System.Collections.Generic.List[int]]@(1, 2)\n\"x: $(@(1, $l, $s, $al, $q, $st, $hs, $n, $o, $c))\"\nforeach ($v in $l, $al, $q, $st, $hs, $n, $o, $c) { $v.GetType().Name; $v.GetType().ToString() }\n$l -is [array]; $l -is [System.Collections.Generic.List[int]]; $al -is [System.Collections.ArrayList]; @(1) -is [array]\n\"$l / $al\"\n$l2 = $l; $l2.Clear(); $l.GetType().Name\n$arr = $l.ToArray(); $arr.GetType().Name\n$cl = $al.Clone(); $cl.GetType().Name\n($l + 1).GetType().Name",
        "x: 1 System.Collections.Generic.List`1[System.Int32] System.Collections.Generic.List`1[System.String] System.Collections.ArrayList System.Collections.Generic.Queue`1[System.String] System.Collections.Stack System.Collections.Generic.HashSet`1[System.String] System.Collections.Generic.List`1[System.Collections.Generic.List`1[System.Int32]] System.Collections.Generic.List`1[System.Object] System.Collections.Generic.List`1[System.Int32]\nList`1\nSystem.Collections.Generic.List`1[System.Int32]\nArrayList\nSystem.Collections.ArrayList\nQueue`1\nSystem.Collections.Generic.Queue`1[System.String]\nStack\nSystem.Collections.Stack\nHashSet`1\nSystem.Collections.Generic.HashSet`1[System.String]\nList`1\nSystem.Collections.Generic.List`1[System.Collections.Generic.List`1[System.Int32]]\nList`1\nSystem.Collections.Generic.List`1[System.Object]\nList`1\nSystem.Collections.Generic.List`1[System.Int32]\nFalse\nTrue\nTrue\nTrue\n1 / 1\nList`1\nInt32[]\nArrayList\nObject[]\n",
    );
}

/// An ordered dictionary has no Clone, so calling it fails (a catch takes it), while a hashtable's and an ArrayList's give a copy of their own type.
#[test]
fn clone_of_an_ordered_dictionary_fails_as_in_powershell() {
    ran_as_pwsh(
        "try { $o = [ordered]@{ a = 1 }; $o.Clone() } catch { \"caught: $_\" }\n$h = @{ a = 1 }; $c = $h.Clone(); $c.a = 2; $h.a\n$al = [System.Collections.ArrayList]::new(); [void]$al.Add(1); $al.Clone().GetType().Name",
        "caught: Method invocation failed because [System.Collections.Specialized.OrderedDictionary] does not contain a method named 'Clone'.\n1\nArrayList\n",
    );
}

/// Output not on a terminal is 80 characters wide, as PowerShell's is: a table's row too long is cut with `…`, and a list's value wrapped under itself by words.
#[test]
fn long_cells_are_cut_and_list_values_wrapped_at_the_screens_width() {
    ran_as_pwsh(
        "$s = \"x\" * 200\n[ordered]@{ k = $s }\n[pscustomobject]@{ A = 1; B = $s }\n[pscustomobject]@{ A = $s; B = 1 }\n$s = \"word \" * 30\n[pscustomobject]@{ Name = 1; LongerName = $s }\n[ordered]@{ k = $s }\n$s = \"word \" * 30\n[pscustomobject]@{ A = 1; B = 2; C = 3; D = 4; Long = $s }\n[pscustomobject]@{ A = 1; B = 2; C = 3; D = 4; Long = (\"ab\" * 50) + \" tail\" }\n[pscustomobject]@{ A = 1; B = 2; C = 3; D = 4; Long = \"line1`nline2 \" + (\"z\" * 90) }",
        "\nName                           Value\n----                           -----\nk                              xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx…\n\nA : 1\nB : xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx\n    xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx\n    xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx\n\n\nA : xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx\n    xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx\n    xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx\nB : 1\n\n\nName       : 1\nLongerName : word word word word word word word word word word word word word \n             word word word word word word word word word word word word word \n             word word word word \n\nk                              word word word word word word word word word wo…\n\nA    : 1\nB    : 2\nC    : 3\nD    : 4\nLong : word word word word word word word word word word word word word word \n       word word word word word word word word word word word word word word \n       word word \n\n\nA    : 1\nB    : 2\nC    : 3\nD    : 4\nLong : abababababababababababababababababababababababababababababababababababab\n       abababababababababababababab tail\n\n\nA    : 1\nB    : 2\nC    : 3\nD    : 4\nLong : line1\n       line2 zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz\n       zzzzzzzzzzzzzzzzzzzzzzzz\n\n\n",
    );
}

/// Text's methods given a place outside it fail as .NET throws, with PowerShell's `Exception calling` message; on $null, on a value without the method, and on an array's fixed size too.
#[test]
fn text_methods_fail_as_dotnet_throws() {
    ran_as_pwsh(
        "function T($b) { try { $r = & $b; \"ok: [$($r -join \"|\")]\" } catch { \"msg: $($_.Exception.Message.Replace(\"$PWD\", \"PWD\"))\" } }\nT { \"abc\".Substring(10) }\nT { \"abc\".Substring(1, 5) }\nT { \"abc\".Substring(-1) }\nT { \"abc\".Substring(5, 1) }\nT { \"abc\".Remove(5) }\nT { \"abc\".Remove(1, 5) }\nT { \"abc\".Insert(9, \"x\") }\nT { \"abc\".IndexOf(\"b\", 9) }\nT { \"abc\".IndexOf(\"c\", 1, -1) }\nT { \"abc\".LastIndexOf(\"b\", -1) }\nT { \"abc\".LastIndexOf(\"b\", 3) }\nT { \"abc\".PadLeft(-1) }\nT { \"abc\".Replace(\"\", \"x\") }\nT { \"abc\".Substring(1, 1) + \"abc\".Remove(1, 1) + \"abc\".Insert(1, \"x\") + \"abc\".PadRight(5, \".\") }\nT { @(\"abc\", \"def\").Substring(1) }\nT { $x = $null; $x.Substring(1) }\nT { $d = Get-Date; $d.Substring(1) }\nT { $a = @(1, 2); $a.Remove(1) }\nT { $o = @{ L = [System.Collections.ArrayList]::new() }; $o.L.Insert(0, 5); $o.L.Count }",
        "msg: Exception calling \"Substring\" with \"1\" argument(s): \"startIndex cannot be larger than length of string. (Parameter 'startIndex')\"\nmsg: Exception calling \"Substring\" with \"2\" argument(s): \"Index and length must refer to a location within the string. (Parameter 'length')\"\nmsg: Exception calling \"Substring\" with \"1\" argument(s): \"startIndex ('-1') must be a non-negative value. (Parameter 'startIndex')\nActual value was -1.\"\nmsg: Exception calling \"Substring\" with \"2\" argument(s): \"startIndex cannot be larger than length of string. (Parameter 'startIndex')\"\nmsg: Exception calling \"Remove\" with \"1\" argument(s): \"startIndex cannot be larger than length of string. (Parameter 'startIndex')\"\nmsg: Exception calling \"Remove\" with \"2\" argument(s): \"count ('5') must be less than or equal to '2'. (Parameter 'count')\nActual value was 5.\"\nmsg: Exception calling \"Insert\" with \"2\" argument(s): \"startIndex ('9') must be less than or equal to '3'. (Parameter 'startIndex')\nActual value was 9.\"\nmsg: Exception calling \"IndexOf\" with \"2\" argument(s): \"Index was out of range. Must be non-negative and less than or equal to the size of the collection. (Parameter 'startIndex')\"\nmsg: Exception calling \"IndexOf\" with \"3\" argument(s): \"Count must be positive and count must refer to a location within the string/array/collection. (Parameter 'count')\"\nmsg: Exception calling \"LastIndexOf\" with \"2\" argument(s): \"Index was out of range. Must be non-negative and less than the size of the collection. (Parameter 'startIndex')\"\nok: [1]\nmsg: Exception calling \"PadLeft\" with \"1\" argument(s): \"totalWidth ('-1') must be a non-negative value. (Parameter 'totalWidth')\nActual value was -1.\"\nmsg: Exception calling \"Replace\" with \"2\" argument(s): \"The value cannot be an empty string. (Parameter 'oldValue')\"\nok: [bacaxbcabc..]\nok: [bc|ef]\nmsg: You cannot call a method on a null-valued expression.\nmsg: Method invocation failed because [System.DateTime] does not contain a method named 'Substring'.\nmsg: Exception calling \"Remove\" with \"1\" argument(s): \"Collection was of a fixed size.\"\nok: [1]\n",
    );
}

/// A file's or folder's .NET methods are checked as .NET checks them: a file missing, its folder missing, a folder where a file is wanted, a file already there.
/// (The real folder in a message is read with `/`, as pwsh on Linux wrote it)
#[test]
fn file_and_folder_methods_fail_as_dotnet_throws() {
    ran_as_pwsh(
        "function T($b) { try { $r = & $b; \"ok: [$($r -join \"|\")]\" } catch { \"msg: $($_.Exception.Message.Replace(\"$PWD\", \"PWD\").Replace('\\', '/'))\" } }\nNew-Item -ItemType Directory d1 | Out-Null\nSet-Content f.txt hi\nT { [IO.File]::ReadAllText(\"nope.txt\") }\nT { [IO.File]::ReadAllText(\"d1\") }\nT { [IO.File]::ReadAllLines(\"nodir/x.txt\") }\nT { [IO.File]::ReadAllText(\"\") }\nT { [IO.File]::WriteAllText(\"nodir/x.txt\", \"x\") }\nT { [IO.File]::AppendAllText(\"d1\", \"x\") }\nT { [IO.File]::Copy(\"nope.txt\", \"x.txt\") }\nT { [IO.File]::Copy(\"f.txt\", \"f.txt\") }\nT { [IO.File]::Move(\"nope.txt\", \"y.txt\") }\nT { [IO.File]::Delete(\"nope.txt\") }\nT { [IO.File]::Delete(\"nodir/nope.txt\") }\nT { [IO.Directory]::GetFiles(\"nodir\") }\nT { [IO.Directory]::GetDirectories(\"f.txt\") }\nT { [IO.Directory]::Delete(\"nodir\") }\nT { New-Item -ItemType Directory d2 | Out-Null; Set-Content d2/a x; [IO.Directory]::Delete(\"d2\") }\nT { [IO.Directory]::SetCurrentDirectory(\"nodir\") }\nT { [IO.Directory]::CreateDirectory(\"f.txt\") }\nT { [IO.File]::ReadAllText(\"f.txt\").Trim() }",
        "msg: Exception calling \"ReadAllText\" with \"1\" argument(s): \"Could not find file 'PWD/nope.txt'.\"\nmsg: Exception calling \"ReadAllText\" with \"1\" argument(s): \"Access to the path 'PWD/d1' is denied.\"\nmsg: Exception calling \"ReadAllLines\" with \"1\" argument(s): \"Could not find a part of the path 'PWD/nodir/x.txt'.\"\nmsg: Exception calling \"ReadAllText\" with \"1\" argument(s): \"The value cannot be an empty string. (Parameter 'path')\"\nmsg: Exception calling \"WriteAllText\" with \"2\" argument(s): \"Could not find a part of the path 'PWD/nodir/x.txt'.\"\nmsg: Exception calling \"AppendAllText\" with \"2\" argument(s): \"Access to the path 'PWD/d1' is denied.\"\nmsg: Exception calling \"Copy\" with \"2\" argument(s): \"Could not find file 'PWD/nope.txt'.\"\nmsg: Exception calling \"Copy\" with \"2\" argument(s): \"The file 'PWD/f.txt' already exists.\"\nmsg: Exception calling \"Move\" with \"2\" argument(s): \"Could not find file 'PWD/nope.txt'.\"\nok: []\nmsg: Exception calling \"Delete\" with \"1\" argument(s): \"Could not find a part of the path 'PWD/nodir/nope.txt'.\"\nmsg: Exception calling \"GetFiles\" with \"1\" argument(s): \"Could not find a part of the path 'PWD/nodir'.\"\nmsg: Exception calling \"GetDirectories\" with \"1\" argument(s): \"Could not find a part of the path 'PWD/f.txt'.\"\nmsg: Exception calling \"Delete\" with \"1\" argument(s): \"Could not find a part of the path 'PWD/nodir'.\"\nmsg: Exception calling \"Delete\" with \"1\" argument(s): \"Directory not empty : 'PWD/d2'\"\nmsg: Exception calling \"SetCurrentDirectory\" with \"1\" argument(s): \"Could not find a part of the path 'PWD/nodir'.\"\nmsg: Exception calling \"CreateDirectory\" with \"1\" argument(s): \"The file 'PWD/f.txt' already exists.\"\nok: [hi]\n",
    );
}

/// An empty queue's or stack's Dequeue, Pop and Peek, a list's RemoveAt and Insert past its end, a key added twice and an index set past the end fail as .NET throws.
#[test]
fn collection_methods_fail_as_dotnet_throws() {
    ran_as_pwsh(
        "function T($b) { try { $r = & $b; \"ok: [$($r -join \"|\")]\" } catch { \"msg: $($_.Exception.Message.Replace(\"$PWD\", \"PWD\"))\" } }\nT { $q = [System.Collections.Generic.Queue[int]]::new(); $q.Dequeue() }\nT { $q = [System.Collections.Generic.Queue[int]]::new(); $q.Peek() }\nT { $s = [System.Collections.Generic.Stack[int]]::new(); $s.Pop() }\nT { $s = [System.Collections.Generic.Stack[int]]::new(); $s.Peek() }\nT { $l = [System.Collections.Generic.List[int]]::new(); $l.RemoveAt(3) }\nT { $l = [System.Collections.Generic.List[int]]::new(); $l.Insert(3, 1) }\nT { $l = [System.Collections.Generic.List[int]]::new(); $l.Add(1); $l.IndexOf(1, 5) }\nT { $d = [System.Collections.Generic.Dictionary[string,int]]::new(); $d.Add(\"a\", 1); $d.Add(\"a\", 2) }\nT { $h = @{}; $h.Add(\"a\", 1); $h.Add(\"a\", 2) }\nT { $l = [System.Collections.Generic.List[int]]::new(); $l[3] = 1 }\nT { $a = @(1); $a[3] = 1 }\nT { $q = [System.Collections.Generic.Queue[int]]::new(); $q.Enqueue(4); $q.Peek(); $q.Dequeue(); $l = [System.Collections.Generic.List[int]]::new(); $l.Add(1); $l.Add(2); $l.Insert(1, 9); $l.RemoveAt(0); $l -join \",\" }",
        "msg: Exception calling \"Dequeue\" with \"0\" argument(s): \"Queue empty.\"\nmsg: Exception calling \"Peek\" with \"0\" argument(s): \"Queue empty.\"\nmsg: Exception calling \"Pop\" with \"0\" argument(s): \"Stack empty.\"\nmsg: Exception calling \"Peek\" with \"0\" argument(s): \"Stack empty.\"\nmsg: Exception calling \"RemoveAt\" with \"1\" argument(s): \"Index was out of range. Must be non-negative and less than the size of the collection. (Parameter 'index')\"\nmsg: Exception calling \"Insert\" with \"2\" argument(s): \"Index must be within the bounds of the List. (Parameter 'index')\"\nmsg: Exception calling \"IndexOf\" with \"2\" argument(s): \"Index was out of range. Must be non-negative and less than or equal to the size of the collection. (Parameter 'index')\"\nmsg: Exception calling \"Add\" with \"2\" argument(s): \"An item with the same key has already been added. Key: a\"\nmsg: Exception calling \"Add\" with \"2\" argument(s): \"Item has already been added. Key in dictionary: 'a'  Key being added: 'a'\"\nmsg: Index was out of range. Must be non-negative and less than the size of the collection. (Parameter 'index')\nmsg: Index was outside the bounds of the array.\nok: [4|4|9,2]\n",
    );
}

/// Convert's, Guid's, TimeSpan's and DateTime's parsing, casts, division by zero, -f, patterns .NET can't read and processes not there fail with .NET's and PowerShell's messages.
#[test]
fn parsing_casts_and_operators_fail_as_dotnet_throws() {
    ran_as_pwsh(
        "function T($b) { try { $r = & $b; \"ok: [$($r -join \"|\")]\" } catch { \"msg: $($_.Exception.Message.Replace(\"$PWD\", \"PWD\"))\" } }\nT { [convert]::ToInt32(\"zz\") }\nT { [convert]::ToInt32(\"99999999999\") }\nT { [convert]::ToDouble(\"zz\") }\nT { [convert]::ToBoolean(\"zz\") }\nT { [convert]::ToBoolean(\"False\") }\nT { [convert]::FromBase64String(\"!!\") }\nT { [guid]::Parse(\"zz\") }\nT { [timespan]::Parse(\"zz\") }\nT { [datetime]::Parse(\"nope\") }\nT { [datetime]::Parse(\"2020-13-45\") }\nT { [datetime]::ParseExact(\"zz\", \"yyyy\", $null) }\nT { [int]\"abc\" }\nT { [long]\"zz\" }\nT { [double]\"zz\" }\nT { [datetime]\"zz\" }\nT { [version]\"zz\" }\nT { [char]\"ab\" }\nT { [byte]300 }\nT { [int]\"99999999999\" }\nT { 1 / 0 }\nT { \"{0} {1}\" -f 1 }\nT { [string]::Format(\"{1}\", 1) }\nT { [regex]::Match(\"a\", \"(\") }\nT { [regex]::new(\"(\") }\nT { \"a\" -match \"(\" }\nT { \"abc\" -replace \"(\", \"x\" }\nT { \"abc\" -split \"(\" }\nT { [System.Diagnostics.Process]::GetProcessById(999999) }\nT { [System.Diagnostics.Process]::Start(\"nope-prog-x\") }",
        "msg: Exception calling \"ToInt32\" with \"1\" argument(s): \"The input string 'zz' was not in a correct format.\"\nmsg: Exception calling \"ToInt32\" with \"1\" argument(s): \"Value was either too large or too small for an Int32.\"\nmsg: Exception calling \"ToDouble\" with \"1\" argument(s): \"The input string 'zz' was not in a correct format.\"\nmsg: Exception calling \"ToBoolean\" with \"1\" argument(s): \"String 'zz' was not recognized as a valid Boolean.\"\nok: [False]\nmsg: Exception calling \"FromBase64String\" with \"1\" argument(s): \"The input is not a valid Base-64 string as it contains a non-base 64 character, more than two padding characters, or an illegal character among the padding characters.\"\nmsg: Exception calling \"Parse\" with \"1\" argument(s): \"Unrecognized Guid format.\"\nmsg: Exception calling \"Parse\" with \"1\" argument(s): \"String 'zz' was not recognized as a valid TimeSpan.\"\nmsg: Exception calling \"Parse\" with \"1\" argument(s): \"The string 'nope' was not recognized as a valid DateTime. There is an unknown word starting at index '0'.\"\nmsg: Exception calling \"Parse\" with \"1\" argument(s): \"String '2020-13-45' was not recognized as a valid DateTime.\"\nmsg: Exception calling \"ParseExact\" with \"3\" argument(s): \"String 'zz' was not recognized as a valid DateTime.\"\nmsg: Cannot convert value \"abc\" to type \"System.Int32\". Error: \"The input string 'abc' was not in a correct format.\"\nmsg: Cannot convert value \"zz\" to type \"System.Int64\". Error: \"The input string 'zz' was not in a correct format.\"\nmsg: Cannot convert value \"zz\" to type \"System.Double\". Error: \"The input string 'zz' was not in a correct format.\"\nmsg: Cannot convert value \"zz\" to type \"System.DateTime\". Error: \"The string 'zz' was not recognized as a valid DateTime. There is an unknown word starting at index '0'.\"\nmsg: Cannot convert value \"zz\" to type \"System.Version\". Error: \"Version string portion was too short or too long. (Parameter 'input')\"\nmsg: Cannot convert value \"ab\" to type \"System.Char\". Error: \"String must be exactly one character long.\"\nmsg: Cannot convert value \"300\" to type \"System.Byte\". Error: \"Value was either too large or too small for an unsigned byte.\"\nmsg: Cannot convert value \"99999999999\" to type \"System.Int32\". Error: \"Value was either too large or too small for an Int32.\"\nmsg: Attempted to divide by zero.\nmsg: Error formatting a string: Index (zero based) must be greater than or equal to zero and less than the size of the argument list..\nmsg: Exception calling \"Format\" with \"2\" argument(s): \"Index (zero based) must be greater than or equal to zero and less than the size of the argument list.\"\nmsg: Exception calling \"Match\" with \"2\" argument(s): \"Invalid pattern '(' at offset 1. Not enough )'s.\"\nmsg: Exception calling \".ctor\" with \"1\" argument(s): \"Invalid pattern '(' at offset 1. Not enough )'s.\"\nmsg: Invalid pattern '(' at offset 1. Not enough )'s.\nmsg: The regular expression pattern ( is not valid.\nmsg: Invalid pattern '(' at offset 1. Not enough )'s.\nmsg: Exception calling \"GetProcessById\" with \"1\" argument(s): \"Process with an Id of 999999 is not running.\"\nmsg: Exception calling \"Start\" with \"1\" argument(s): \"An error occurred trying to start process 'nope-prog-x' with working directory 'PWD'. No such file or directory\"\n",
    );
}

/// A trap's $_ is the error's own reason: a .NET method's exception without PowerShell's `Exception calling` around it.
#[test]
fn a_traps_error_is_the_exceptions_own_reason() {
    ran_as_pwsh(
        "trap { Write-Host \"s: $_\"; Write-Host \"m: $($_.Exception.Message)\"; continue }\n\"abc\".Substring(10)\n[int]\"x\"\nthrow \"boom\"\n1/0",
        "s: startIndex cannot be larger than length of string. (Parameter 'startIndex')\nm: startIndex cannot be larger than length of string. (Parameter 'startIndex')\ns: Cannot convert value \"x\" to type \"System.Int32\". Error: \"The input string 'x' was not in a correct format.\"\nm: Cannot convert value \"x\" to type \"System.Int32\". Error: \"The input string 'x' was not in a correct format.\"\ns: boom\nm: boom\ns: Attempted to divide by zero.\nm: Attempted to divide by zero.\n",
    );
}

/// A method called on $null fails, as PowerShell's does, while ForEach and Where go over nothing and a property is $null.
#[test]
fn a_method_on_null_fails_wherever_its_target_can_be_null() {
    ran_as_pwsh(
        "function T($b) { try { $r = & $b; \"ok: [$($r -join \"|\")]\" } catch { \"msg: $($_.Exception.Message)\" } }\nT { $x = $null; $x.Trim() }\nT { $x = $null; $x.ToUpper() }\nT { $x = $null; $x.ToString() }\nT { $x = $null; $x.GetType() }\nT { $x = $null; $x.Split(\",\") }\nT { $x = $null; $x.Contains(\"a\") }\nT { $x = $null; $x.Equals(1) }\nT { $x = $null; $x.Substring(1) }\nT { $h = @{}; $h.Missing.ToLower() }\nT { @(1, $null) | ForEach-Object { $_.ToString() } }\nT { $x = $null; $r = $x.ForEach({ 1 }); \"fe [$r]\" }\nT { $x = $null; $r = $x.Where({ $true }); \"wh [$r]\" }\nT { $x = $null; $x.Length }\nT { $x = \" a \"; $x.Trim().ToUpper() + \"x\".ToUpper() }",
        "msg: You cannot call a method on a null-valued expression.\nmsg: You cannot call a method on a null-valued expression.\nmsg: You cannot call a method on a null-valued expression.\nmsg: You cannot call a method on a null-valued expression.\nmsg: You cannot call a method on a null-valued expression.\nmsg: You cannot call a method on a null-valued expression.\nmsg: You cannot call a method on a null-valued expression.\nmsg: You cannot call a method on a null-valued expression.\nmsg: You cannot call a method on a null-valued expression.\nmsg: You cannot call a method on a null-valued expression.\nok: [fe []]\nok: [wh []]\nok: [0]\nok: [AX]\n",
    );
}

/// BitConverter's reads past the bytes, a StringBuilder's Insert past its end, an unknown special folder, a month or year out of range, a negative sleep and a format .NET can't read fail as .NET throws.
#[test]
fn more_dotnet_methods_fail_as_dotnet_throws() {
    ran_as_pwsh(
        "function T($b) { try { $r = & $b; \"ok: [$($r -join \"|\")]\" } catch { \"msg: $($_.Exception.Message)\" } }\nT { [BitConverter]::ToInt32([byte[]](1, 2), 0) }\nT { [BitConverter]::ToInt64([byte[]](1, 2, 3, 4), 0) }\nT { [BitConverter]::ToInt32([byte[]](1, 2, 3, 4), 5) }\nT { [BitConverter]::ToInt32([byte[]](1, 0, 0, 0), 0) }\nT { $sb = [System.Text.StringBuilder]::new(\"abc\"); [void]$sb.Insert(9, \"x\"); $sb.ToString() }\nT { $sb = [System.Text.StringBuilder]::new(\"abc\"); [void]$sb.Insert(1, \"x\"); $sb.ToString() }\nT { [Environment]::GetFolderPath(\"Nope\") }\nT { [datetime]::DaysInMonth(2020, 13) }\nT { [datetime]::DaysInMonth(0, 1) }\nT { [datetime]::DaysInMonth(2024, 2) }\nT { [System.Threading.Thread]::Sleep(-5) }\nT { (5).ToString(\"Q\") }\nT { (5).ToString(\"{\") }\nT { (1.5).ToString(\"Z9\") }\nT { (5).ToString(\"D3\") }\nT { (Get-Date).ToString(\"%\") }\nT { \"{0:Q}\" -f 5 }",
        "msg: Exception calling \"ToInt32\" with \"2\" argument(s): \"The array starting from the specified index is not long enough to read a value of the specified type. (Parameter 'value')\"\nmsg: Exception calling \"ToInt64\" with \"2\" argument(s): \"The array starting from the specified index is not long enough to read a value of the specified type. (Parameter 'value')\"\nmsg: Exception calling \"ToInt32\" with \"2\" argument(s): \"Index was out of range. Must be non-negative and less than the size of the collection. (Parameter 'startIndex')\"\nok: [1]\nmsg: Exception calling \"Insert\" with \"2\" argument(s): \"Index was out of range. Must be non-negative and less than or equal to the size of the collection. (Parameter 'index')\"\nok: [axbc]\nmsg: Cannot convert argument \"folder\", with value: \"Nope\", for \"GetFolderPath\" to type \"System.Environment+SpecialFolder\": \"Cannot convert value \"Nope\" to type \"System.Environment+SpecialFolder\". Error: \"Unable to match the identifier name Nope to a valid enumerator name. Specify one of the following enumerator names and try again:\nDesktop, Programs, MyDocuments, Personal, Favorites, Startup, Recent, SendTo, StartMenu, MyMusic, MyVideos, DesktopDirectory, MyComputer, NetworkShortcuts, Fonts, Templates, CommonStartMenu, CommonPrograms, CommonStartup, CommonDesktopDirectory, ApplicationData, PrinterShortcuts, LocalApplicationData, InternetCache, Cookies, History, CommonApplicationData, Windows, System, ProgramFiles, MyPictures, UserProfile, SystemX86, ProgramFilesX86, CommonProgramFiles, CommonProgramFilesX86, CommonTemplates, CommonDocuments, CommonAdminTools, AdminTools, CommonMusic, CommonPictures, CommonVideos, Resources, LocalizedResources, CommonOemLinks, CDBurning\"\"\nmsg: Exception calling \"DaysInMonth\" with \"2\" argument(s): \"Month must be between one and twelve. (Parameter 'month')\nActual value was 13.\"\nmsg: Exception calling \"DaysInMonth\" with \"2\" argument(s): \"Year must be between 1 and 9999. (Parameter 'year')\"\nok: [29]\nmsg: Exception calling \"Sleep\" with \"1\" argument(s): \"millisecondsTimeout ('-5') must be greater than or equal to '-1'. (Parameter 'millisecondsTimeout')\nActual value was -5.\"\nmsg: Exception calling \"ToString\" with \"1\" argument(s): \"Format specifier was invalid.\"\nok: [{]\nmsg: Exception calling \"ToString\" with \"1\" argument(s): \"Format specifier was invalid.\"\nok: [005]\nmsg: Exception calling \"ToString\" with \"1\" argument(s): \"Input string was not in a correct format.\"\nmsg: Error formatting a string: Format specifier was invalid..\n",
    );
}

/// A method only text has, on an empty list, fails as PowerShell's does: member enumeration has no item to call it on.
/// A list with items calls it on each, and a list's own methods (Contains) still work on an empty one.
#[test]
fn a_text_method_on_an_empty_list_fails() {
    ran_as_pwsh(
        "$a = @()\ntry { $a.Trim() } catch { \"msg: $_\" }\ntry { @().ToUpper() } catch { \"msg: $_\" }\n$b = @(' x ')\n$b.Trim()\n$a.Contains('x')",
        "msg: Method invocation failed because [System.Object[]] does not contain a method named 'Trim'.\nmsg: Method invocation failed because [System.Object[]] does not contain a method named 'ToUpper'.\nx\nFalse\n",
    );
}

/// A method changing a collection held in a variable that's $null fails, as PowerShell's does, rather than making a
/// new list.
#[test]
fn a_changing_method_on_a_null_collection_fails() {
    ran_as_pwsh(
        "$l = [System.Collections.Generic.List[string]]::new()\n$l = $null\ntry { $l.Add('a') } catch { \"msg: $_\" }\n$null -eq $l\n$m = [System.Collections.Generic.List[string]]::new()\n$m.Add('b')\n$m.Count",
        "msg: You cannot call a method on a null-valued expression.\nTrue\n1\n",
    );
}

/// With -LiteralPath, a value after it is the next parameter's, never the path (2026-12-22: `Set-Content -LiteralPath
/// a.txt b.txt` emptied b.txt).
#[test]
fn a_value_after_a_literal_path_is_not_the_path() {
    ran_as_pwsh(
        "Set-Content a.txt 'a'\nSet-Content b.txt 'b'\nSet-Content -LiteralPath a.txt b.txt\nGet-Content a.txt\nGet-Content b.txt\nAdd-Content -LiteralPath a.txt more\nGet-Content a.txt\nNew-Item -ItemType Directory sub | Out-Null\nCopy-Item -LiteralPath a.txt sub\nTest-Path sub/a.txt\nMove-Item -LiteralPath b.txt sub\nTest-Path sub/b.txt\nTest-Path b.txt\nRename-Item -LiteralPath a.txt c.txt\nTest-Path c.txt",
        "b.txt\nb\nb.txt\nmore\nTrue\nTrue\nFalse\nTrue\n",
    );
}

/// A folder moved into itself is refused, with nothing copied, and what's in it is kept.
#[test]
fn a_folder_is_never_moved_into_itself() {
    ran_as_pwsh(
        "New-Item -ItemType Directory sub | Out-Null\nSet-Content sub/a.txt 'a'\nforeach ($to in 'sub', 'sub/x') { try { Move-Item sub $to -ErrorAction Stop; 'moved' } catch { 'refused' } }\n(Get-ChildItem sub -Recurse).Name",
        "refused\nrefused\na.txt\n",
    );
}

/// Hidden files are deleted only with -Force, in a folder too (read-only ones: `builtins::fs`'s tests).
#[cfg(unix)]
#[test]
fn remove_item_keeps_hidden_files_without_force() {
    ran_as_pwsh(
        "Set-Content .hid 'h'\nSet-Content a.txt 'a'\nNew-Item -ItemType Directory d | Out-Null\nSet-Content d/.in 'i'\nforeach ($p in '.hid', 'a.txt') { try { Remove-Item $p -ErrorAction Stop; 'deleted' } catch { 'kept' } }\ntry { Remove-Item d -Recurse -ErrorAction Stop; 'deleted' } catch { 'kept' }\nTest-Path d/.in\nRemove-Item .hid -Force\nRemove-Item d -Recurse -Force\n(Get-ChildItem -Force).Name",
        "kept\ndeleted\nkept\nTrue\nscript.ps1\n",
    );
}
