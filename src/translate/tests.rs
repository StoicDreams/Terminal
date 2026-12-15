//! The translator's tests: what PowerShell becomes, that it runs as PowerShell would, and what it refuses.

use super::*;
use crate::testing::{run, temp_dir};

pub(super) fn t(source: &str) -> String {
    match powershell(source) {
        Ok(t) => t.text,
        Err(e) => panic!("{source}\n=> {e}"),
    }
}

pub(super) fn refused(source: &str) -> String {
    match powershell(source) {
        Ok(t) => panic!("{source}\n=> translated:\n{}", t.text),
        Err(e) => e.to_string(),
    }
}

/// A translation kept as a script is marked to run with PowerShell's behaviors: the mark first, or after a `#!` line,
/// which must stay first; `marks_powershell` finds it there in any case, and nowhere else.
#[test]
fn a_translation_kept_as_a_script_is_marked_as_powershell() {
    let script = powershell("Write-Output 'hi'").unwrap().script();
    assert_eq!(script, format!("{POWERSHELL_MARK}\n{}", t("Write-Output 'hi'")));
    assert!(marks_powershell(&script));
    let shebang = Translation { text: "#!/usr/bin/env proxsh\necho hi\n".into(), scripts: vec![], sourced: vec![], lines: vec![] };
    assert_eq!(shebang.script(), format!("#!/usr/bin/env proxsh\n{POWERSHELL_MARK}\necho hi\n"));
    let only = Translation { text: "#!/usr/bin/env proxsh".into(), scripts: vec![], sourced: vec![], lines: vec![] };
    assert_eq!(only.script(), format!("#!/usr/bin/env proxsh\n{POWERSHELL_MARK}\n"));
    assert!(marks_powershell("\u{feff}# PROXSH: PowerShell  \r\necho hi"));
    assert!(marks_powershell("#!/bin/proxsh\n# proxsh: powershell"));
    assert!(!marks_powershell("echo hi\n# proxsh: powershell"));
    assert!(!marks_powershell("# proxsh: powershell please"));
    assert!(!marks_powershell(""));
}

/// Each PowerShell source translates to its Proxy Terminal.
pub(super) fn translates(cases: &[(&str, &str)]) {
    for (source, expected) in cases {
        assert_eq!(t(source), *expected, "{source}");
    }
}

/// Each PowerShell source is refused, saying why.
pub(super) fn refuses(cases: &[(&str, &str)]) {
    for (source, expected) in cases {
        assert_eq!(refused(source), *expected, "{source}");
    }
}

/// Translates PowerShell and runs it in a temporary folder, giving its output.
pub(super) fn ran(dir: &std::path::Path, source: &str) -> String {
    let (out, err, _) = run(dir, &t(source));
    assert_eq!(err, "", "{source}");
    out
}

#[test]
fn commands_and_locations() {
    assert_eq!(t("Set-Location ./MyFiCDN"), "cd ./MyFiCDN\n");
    assert_eq!(t("npm run test:local-cdn"), "npm run test:local-cdn\n");
    assert_eq!(t("Push-Location webapp; trunk build --release; Pop-Location"), "pushd webapp\ntrunk build --release\npopd\n");
    assert_eq!(t("./scripts/publish-all.ps1 \"$comment\" -SkipMyFiCDN -Push"), "./scripts/publish-all.ps1 \"$comment\" -SkipMyFiCDN -Push\n");
    assert_eq!(t("pwsh -NoProfile -File ./PowerShell/StressTests.ps1 -Days 14"), "run-own ./PowerShell/StressTests.ps1 -Days (14)\n");
    assert_eq!(t("& $tool --version; & { 'block' }; . ./vars.ps1"), "run $tool --version\nrun {\n    \"block\"\n}\nsource ./vars.ps1\n");
    assert_eq!(t("cargo build 2>$null; cargo test *>&1 | Out-Null; npm ci > log.txt"), "cargo build 2> /dev/null\ncargo test 2>&1 | ignore\nnpm ci > log.txt\n");
    assert_eq!(t("ls -la; rm -rf target; sort"), "ls -la\nrm -rf target\nsort\n");
    assert_eq!(t("which git; date +%s; env"), "^which git\n^date +%s\n^env\n");
}

#[test]
fn the_scripts_it_runs_are_named() {
    let translated = powershell("./PowerShell/RunLocal.ps1 -Port 8191\npwsh ./PowerShell/Minify.ps1").unwrap();
    assert_eq!(translated.scripts, ["./PowerShell/RunLocal.ps1", "./PowerShell/Minify.ps1"]);
}

#[test]
fn write_host_and_output() {
    assert_eq!(t("Write-Host 'Done' -ForegroundColor Green"), "print -c green \"Done\"\n");
    assert_eq!(t("Write-Host \"Failed: $($failed -join ', ')\" -ForegroundColor Red -NoNewline; exit 1"), "print -c red -n \"Failed: $(($failed | join \", \"))\"\nexit 1\n");
    assert_eq!(t("Write-Output 'one' 'two'; echo hi; Write-Warning 'careful'"), "echo ([\"one\", \"two\"])\n\"hi\"\nprint --warning \"careful\"\n");
}

#[test]
fn control_flow() {
    assert_eq!(
        t("if ($IsWindows) { 'win' } elseif ($IsMacOS) { 'mac' } else { 'other' }"),
        "if $os == \"windows\" {\n    \"win\"\n} else if $os == \"macos\" {\n    \"mac\"\n} else {\n    \"other\"\n}\n"
    );
    assert_eq!(t("for ($i = 0; $i -lt 3; $i++) { $i }"), "for i in (range --up 0 (3 - 1)) {\n    $i\n}\n");
    assert_eq!(t("for ($i = $list.Count - 1; $i -ge 0; $i--) { $list[$i] }"), "for i in (range --down ($list.count - 1) 0) {\n    $list[$i]\n}\n");
    assert_eq!(t("$n = 0; do { $n++ } while ($n -lt 3)"), "let n = 0\nloop {\n    let n += 1\n    if !($n < 3) { break }\n}\n");
    assert_eq!(
        t("$global:LASTEXITCODE = 0\ntry { npm test } finally { Pop-Location }\nif ($LASTEXITCODE) { $failed += $site.Name }"),
        "global exitcode = 0\ntry {\n    npm test\n} finally {\n    popd\n}\nif $exitcode {\n    let failed += $site.name\n}\n"
    );
    assert_eq!(t("try { throw 'oops' } catch { Write-Host \"caught $_\"; $_.Exception.Message }"), "try {\n    throw \"oops\"\n} catch {\n    print \"caught $error\"\n    $error\n}\n");
}

#[test]
fn functions_and_parameters() {
    assert_eq!(
        t("function Greet([string]$Name = 'you', [switch]$Loud) { if ($Loud) { $Name.ToUpper() } else { \"Hello, $Name\" } }\nGreet -Name Ann -Loud"),
        "fn Greet(name = \"you\", --loud) {\n    let name = (str $name)\n    if $loud {\n        ((dotnet-target --method ToUpper $name) | upper)\n    } else {\n        \"Hello, $name\"\n    }\n}\nGreet --name Ann --loud\n"
    );
    assert_eq!(t("[CmdletBinding()]\nparam([int]$Port = 8109, [switch]$Network)\n$Port"), "params(port = 8109, --network; port)\nlet port = (int --of int32 $port)\n$port\n");
}

#[test]
fn pipelines_of_files() {
    assert_eq!(
        t("Get-ChildItem -Directory | Where-Object { Test-Path (Join-Path $_.FullName '.git') } | Select-Object -ExpandProperty Name"),
        "ls --dirs | where { exists (join-path --ps $it.path \".git\") } | get name\n"
    );
    assert_eq!(
        t("Get-ChildItem webapp/wc -Filter *.js | Where-Object { $_.Name -notlike '*.min.js' } | ForEach-Object { $_.FullName -replace '\\.js$', '.min.js' }"),
        "ls --filter \"*.js\" webapp/wc | where { (like --not --of $it.name \"*.min.js\") } | each { ($it.path | replace -r -i '\\.js$' \".min.js\") }\n"
    );
    assert_eq!(t("Get-ChildItem *.md -Recurse | Sort-Object Length -Descending | Select-Object -First 2"), "ls -R *.md | sort --by length -r | first 2\n");
    assert_eq!(t("$all | Where-Object Id -eq $id"), "$all | where { $it.Id eqi $id }\n");
}

#[test]
fn operators_and_methods() {
    assert_eq!(t("'v1.25' -match 'v(\\d+)'; $Matches[1]"), "\"v1.25\" =~ '(?i)v(\\d+)'\n$matches[1]\n");
    assert_eq!(t("'a-b' -replace '-', '+'; 'a b' -split '\\s+'; @('x', 'y') -join ','"), "(\"a-b\" | replace -r -i \"-\" \"+\")\n(\"a b\" | split -r '(?i)\\s+' | list)\n([\"x\", \"y\"] | join \",\")\n");
    assert_eq!(t("'{0,-5}|{1:N1}' -f 'ab', 1234.56"), "(format \"{0,-5}|{1:N1}\" \"ab\" (1234.56))\n");
    assert_eq!(t("$items -contains 2; 5 -notin $items; -not $a -and $b -or $c"), "2 ini $items\n5 not-ini $items\n(!$a && (bool $b)) || (bool $c)\n");
    assert_eq!(t("$s.Trim().ToLower().StartsWith('mi')"), "((((dotnet-target --method Trim $s) | trim) | lower) | starts-with \"mi\")\n");
    assert_eq!(t("$v = [int]'42' + 1KB; [math]::Round(2.567, 2); [System.IO.Path]::GetTempPath()"), "let v = (int --of int32 \"42\") + 1024\n(round 2.567 2)\n(tempdir)\n");
    assert_eq!(t("$b = $a ?? 'fallback'; $c = $a ? 1 : 2"), "let b = (if null != $a { $a } else { \"fallback\" })\nlet c = (if $a { 1 } else { 2 })\n");
}

#[test]
fn text_compares_ignoring_case_as_in_powershell_unless_the_c_form_asks() {
    assert_eq!(t("$a -eq 'X'; $a -ieq 'X'; $a -ceq 'X'; $a -ne $b; $a -lt 'm'; $n -gt 3"), "$a eqi \"X\"\n$a eqi \"X\"\n$a == \"X\"\n$a nei $b\n$a lti \"m\"\n$n > 3\n");
    assert_eq!(t("$l -contains 'x'; $l -ccontains 'x'; 'x' -in $l; 'x' -cnotin $l; $h.ContainsKey('k')"), "\"x\" ini $l\n\"x\" in $l\n\"x\" ini $l\n\"x\" not-in $l\n\"k\" ini (dotnet-target $h)\n");
    assert!(t("switch ($x) { 'a' { 1 } }").contains("if (str $ps_switch1) eqi \"a\" {"));
    assert!(t("switch -CaseSensitive ($x) { 'a' { 1 } }").contains("if (str $ps_switch1) == \"a\" {"));
    assert_eq!(t("$x | Sort-Object -Unique; $x | Sort-Object -Unique -CaseSensitive"), "$x | sort -u -i\n$x | sort --case-sensitive -u\n");
    let dir = temp_dir("translated");
    let script = "$name = 'MyFiCDN'\nif ($name -eq 'myficdn') { 'eq' }\nif ($name -ceq 'myficdn') { 'ceq' }\nif (@('A', 'B') -contains 'b') { 'contains' }\nif ('b' -in @('A', 'B')) { 'in' }\nswitch ('HELLO') { 'hello' { 'switch' } }\n$h = @{ Key = 1 }\nif ($h.ContainsKey('KEY')) { 'key' }\n$h['KEY'] = 2\n$h.Key\n(@('b', 'B', 'a') | Sort-Object -Unique) -join ','\nif ('Apple.JS' -like '*.js') { 'like' }";
    assert_eq!(ran(&dir, script), "eq\ncontains\nin\nswitch\nkey\n2\na,B\nlike\n");
}

#[test]
fn values_and_environment() {
    assert_eq!(t("$h = [ordered]@{ Name = 'app'; 'Two words' = 2 }; $h['Two words']"), "let h = (ordered {Name: \"app\", \"Two words\": 2})\n$h[\"Two words\"]\n");
    assert_eq!(t("$env:RUST_LOG = 'debug'; $env:RUST_LOG; $ErrorActionPreference = 'Stop'"), "export RUST_LOG = (\"debug\")\n$env.RUST_LOG\nset stop-on-error\n");
    assert_eq!(t("$it = 1; $os = 2; $it + $os"), "let ps_it = 1\nlet ps_os = 2\n$ps_it + $ps_os\n");
    assert_eq!(t("\"C:\\new `t $HOME\""), "\"C:\\\\new \\t $HOME\"\n");
}

#[test]
fn translated_scripts_run_as_powershell_runs_them() {
    let dir = temp_dir("translated");
    for site in ["one", "two", "three"] {
        std::fs::create_dir_all(dir.join(site)).unwrap();
    }
    std::fs::write(dir.join("one/package.json"), "{\"name\": \"one\"}").unwrap();
    std::fs::write(dir.join("three/package.json"), "{\"name\": \"three\"}").unwrap();
    let script = "$found = @()\nforeach ($site in Get-ChildItem -Directory | Where-Object { Test-Path (Join-Path $_.FullName 'package.json') }) {\n    Push-Location $site.FullName\n    $name = (Get-Content package.json -Raw | ConvertFrom-Json).name\n    Pop-Location\n    $found += $name.ToUpper()\n}\nWrite-Host \"Found: $($found -join ', ')\"\n'{0} of {1}' -f $found.Count, (Get-ChildItem -Directory).Count";
    assert_eq!(ran(&dir, script), "Found: ONE, THREE\n2 of 3\n");
    let script = "function Format-Size([long]$bytes) {\n    if ($bytes -ge 1KB) { return '{0:N1} KB' -f ($bytes / 1KB) }\n    return \"$bytes B\"\n}\nFormat-Size 2048\nFormat-Size 12\n$sizes = 1..3 | ForEach-Object { $_ * 2 }\n$sizes -join ' '";
    assert_eq!(ran(&dir, script), "2.0 KB\n12 B\n2 4 6\n");
    let script = "$total = 0\nfor ($i = 1; $i -le 4; $i++) { if ($i -eq 2) { continue }; $total += $i }\n$total\ntry { throw 'stopped' } catch { \"caught: $($_.Exception.Message)\" } finally { 'cleaned' }\nswitch ('b') { 'a' { 'A' } 'b' { 'B' } }";
    assert_eq!(ran(&dir, script), "8\ncaught: stopped\ncleaned\nB\n");
}

#[test]
fn a_ps1_script_runs_translated_with_its_parameters() {
    let dir = temp_dir("translated");
    std::fs::write(dir.join("greet.ps1"), "param([string]$Name = 'world', [switch]$Loud)\n$text = \"Hello, $Name\"\nif ($Loud) { $text = $text.ToUpper() }\nWrite-Host $text\nexit 3").unwrap();
    let (out, err, code) = run(&dir, "./greet.ps1 -Name Ann -Loud; $exitcode; ./greet.ps1");
    assert_eq!((out.as_str(), err.as_str(), code), ("HELLO, ANN\n3\nHello, world\n", "", 3));
}

#[test]
fn what_isnt_translated_is_named_with_its_line() {
    assert_eq!(refused("Write-Host 'a'\nGet-AzVM"), "line 2: the cmdlet Get-AzVM isn't translated");
    assert_eq!(
        refused("$p = Get-Counter\n[System.Windows.Forms.Clipboard]::SetText('x')"),
        "line 1: the cmdlet Get-Counter isn't translated; line 2: [System.Windows.Forms.Clipboard]::SetText() isn't translated"
    );
    assert!(refused("New-Object -ComObject Excel.Application").contains("New-Object -ComObject other than WScript.Shell"));
    assert!(refused("Import-Module Az").contains("Import-Module Az, a module of PowerShell's own"));
    assert!(refused("Write-Host @params").contains("splatting (@params) to Write-Host"));
    assert!(refused("$x.Frobnicate()").contains("the .Frobnicate() method isn't translated"));
    assert!(refused("Write-Host (").contains("line 1: PowerShell it can't read"));
    assert!(refused("$ErrorActionPreference = $pref").contains("$ErrorActionPreference set to something other than Stop or Continue"));
}

#[test]
fn every_translation_is_proxy_terminal_it_can_read() {
    // (Each statement kind's translation reads back: a translation that couldn't would be refused as a bug)
    let all = "param($a)\nfunction F($x) { return $x }\nforeach ($i in 1..2) { while ($false) { } }\ndo { break } until ($true)\nswitch (1) { 1 { } }\n$m = @{ k = @(1, 2) }\n$m.k[0] = 3\n[void]$list.Add(1)\n$q = foreach ($i in 1..2) { $i }";
    let translated = powershell(all).unwrap();
    assert!(crate::parser::parse(&translated.text).is_ok(), "{}", translated.text);
}

#[test]
fn every_benchmark_translates() {
    // (The Benchmarks page times these with pwsh and proxsh: one proxsh can't translate would only fail there)
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("benchmarks");
    let mut found = 0;
    for entry in std::fs::read_dir(&folder).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|ext| ext == "ps1") {
            let source = std::fs::read_to_string(&path).unwrap();
            if let Err(refused) = powershell(&source) {
                panic!("{}: {refused}", path.display());
            }
            found += 1;
        }
    }
    assert!(found > 0, "no benchmarks in {}", folder.display());
}

/// What pwsh printed for each script (checked by running both), which the translation must print too.
pub(super) fn ran_as_pwsh(source: &str, expected: &str) {
    // (On the system pwsh's output was recorded on, Linux, whichever runs the tests: $IsLinux is True, and paths are
    // written with /)
    ran_on("linux", source, expected);
}

/// A translated script run on a played computer (`linux`, `macos` or `windows`), whichever computer runs the tests,
/// printing what it must there.
fn ran_on(os: &'static str, source: &str, expected: &str) {
    let (out, err) = run_on(os, source);
    assert_eq!((out.as_str(), err.as_str()), (expected, ""), "{os}: {source}\n=> {}", t(source));
}

/// A PowerShell script run as a `.ps1` on a played Linux, giving what it put out and its errors.
pub(super) fn ran_ps1(source: &str) -> (String, String) {
    run_on("linux", source)
}

pub(super) fn run_on(os: &'static str, source: &str) -> (String, String) {
    let dir = temp_dir("translated");
    std::fs::write(dir.join("script.ps1"), source).unwrap();
    let out_dir = dir.clone();
    std::thread::Builder::new()
        .stack_size(crate::cli::STACK_SIZE)
        .spawn(move || {
            let mut played = crate::testing::programs();
            played.os = os;
            let (mut shell, out, err) = crate::testing::shell_in(&out_dir, played);
            shell.run_source("./script.ps1");
            (out.text(), err.text())
        })
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn translated_paths_are_written_as_the_played_computer_writes_them() {
    let script = "Join-Path a b\nSplit-Path 'C:\\a\\b'\nSplit-Path 'C:\\a'\nSplit-Path 'C:\\a\\b.txt' -Leaf\n[IO.Path]::Combine('a', 'C:\\x')\n[IO.Path]::Combine('a', 'b', 'c')\n[IO.Path]::IsPathRooted('C:\\x')\n[IO.Path]::IsPathFullyQualified('\\x')\n[IO.Path]::GetPathRoot('C:\\a\\b')\n[IO.Path]::GetFullPath('C:\\a\\..\\b')\n[IO.Path]::GetFullPath('x', 'C:\\base')\n[IO.Path]::GetRelativePath('C:\\a', 'C:\\a\\b\\c')\n[IO.Path]::GetDirectoryName('C:\\a\\b.txt')\n[IO.Path]::DirectorySeparatorChar";
    ran_on("windows", script, "a\\b\nC:\\a\nC:\\\nb.txt\nC:\\x\na\\b\\c\nTrue\nFalse\nC:\\\nC:\\b\nC:\\base\\x\nb\\c\nC:\\a\n\\\n");
    // (The same script on Linux, as .NET reads those paths there: `\` is part of a name, and `C:` starts no path)
    let script = "Join-Path a b\n[IO.Path]::Combine('a', 'C:\\x')\n[IO.Path]::IsPathRooted('C:\\x')\n[IO.Path]::GetPathRoot('C:\\a')\n[IO.Path]::GetFullPath('/a/../b')\n[IO.Path]::GetFullPath('x', '/base')\n[IO.Path]::GetFullPath('/abs', '/base')\n[IO.Path]::GetRelativePath('/a', '/a/b/c')";
    ran_on("linux", script, "a/b\na/C:\\x\nFalse\n\n/b\n/base/x\n/abs\nb/c\n");
}

#[test]
fn dotnet_collections_kept_in_variables_change_as_dotnet_changes_them() {
    ran_as_pwsh(
        "$q = [System.Collections.Generic.Queue[int]]::new(); 1..3 | ForEach-Object { $q.Enqueue($_) }; $q.Dequeue(); $q.Count\n$l = [System.Collections.Generic.List[string]]::new(); $l.Add('b'); $l.Add('a'); $l.Contains('a'); $l.Count\n$set = [System.Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase); $set.Add('X'); $set.Add('x'); $set.Count\n$sb = [System.Text.StringBuilder]::new(); [void]$sb.Append('a').Append('b'); [void]$sb.AppendLine('c'); $sb.ToString().Trim()\n$urls = [System.Collections.Generic.List[string]]::new(); $urls.Add('u') | Out-Null; $urls.Count",
        "1\n2\nTrue\n2\nTrue\nFalse\n1\nabc\n1\n",
    );
}

#[test]
fn regexes_split_and_assign_as_powershell_does() {
    ran_as_pwsh(
        "$m = [regex]::Match('v1.25.3', 'v(\\d+)\\.(\\d+)'); $m.Success; $m.Groups[2].Value\n([regex]'a(\\d)').Replace('a1a2a3', 'b$1', 2)\n'a1b22c' -split '(\\d+)'\n'x,y,z' -split ',', 2\n$a, $b = 'one two three' -split ' '; $a; $b",
        "True\n25\nb1b2a3\na\n1\nb\n22\nc\nx\ny,z\none\ntwo\nthree\n",
    );
}

#[test]
fn switches_loops_and_pipeline_functions_run_as_powershell_runs_them() {
    ran_as_pwsh(
        "switch -Regex ('abc', 'xyz') { '^a' { \"starts a: $_\" } 'c$' { \"ends c\" } default { \"other $_\" } }\nswitch (3) { { $_ -gt 2 } { 'big'; break } 3 { 'three' } }\nfor ($i = 0; $i -lt 10; $i += 4) { $i }\nfunction F {\n    param([Parameter(ValueFromPipeline)]$x)\n    begin { 'start' }\n    process { \"got $x\" }\n    end { 'end' }\n}\n1, 2 | F\nF -x 9\nfunction Add([int]$a, [int]$b = 2) { $a + $b }\nAdd 1; Add 1 5; Add -b 1 -a 2",
        "starts a: abc\nends c\nother xyz\nbig\n0\n4\n8\nstart\ngot 1\ngot 2\nend\nstart\ngot 9\nend\n3\n6\n3\n",
    );
}

#[test]
fn versions_bits_types_and_dates_compare_as_powershell_compares_them() {
    ran_as_pwsh(
        "$v = [version]'1.10.0'; $v -gt [version]'1.9'; $v.Minor\n[int]$n = 5; ($n -band 4) -ne 0; 1 -shl 3\n'abc' -is [string]; @(1) -is [array]\n$d = [datetime]'2026-03-05 10:00'; $d.AddDays(1).ToString('yyyy-MM-dd'); ($d.AddMinutes(90) - $d).TotalMinutes\n[math]::Round(2.567, 1)\n\"{0}\" -f (Get-Date '2026-03-05').ToString('MMM d')",
        "True\n10\nTrue\n8\nTrue\nTrue\n2026-03-06\n90\n2.6\nMar 5\n",
    );
}

#[test]
fn a_trap_takes_the_errors_of_the_statements_after_it() {
    ran_as_pwsh("trap { \"trapped: $_\"; continue }\n'before'\nthrow 'boom'\n'after'", "before\ntrapped: boom\nafter\n");
    let (out, _, code) = run(&temp_dir("translated"), &t("trap { \"stopping: $_\"; break }\n'before'\nthrow 'boom'\n'never'"));
    assert_eq!((out.as_str(), code), ("before\nstopping: boom\n", 1));
}

#[test]
fn script_blocks_splats_and_the_parameters_given_travel_as_powershell_passes_them() {
    ran_as_pwsh(
        "function Invoke-Check([string]$Name, [scriptblock]$Command) { \"== $Name\"; & $Command }\nInvoke-Check 'first' { 'ran' }\nfunction Show($A, [switch]$B) { if ($PSBoundParameters.ContainsKey('A')) { \"A=$A B=$B\" } else { 'no A' } }\n$p = @{ A = 'x'; B = $true }\nShow @p\nShow\n$sb = [scriptblock]::Create('\"made \" + 1')\n& $sb",
        "== first\nran\nA=x B=True\nno A\nmade 1\n",
    );
}

#[test]
fn what_a_function_changes_of_what_it_is_given_is_seen_by_its_caller() {
    ran_as_pwsh(
        "function Add-Line([System.Text.StringBuilder]$sb, [string]$text) { [void]$sb.AppendLine($text) }\n$sb = [System.Text.StringBuilder]::new()\nAdd-Line $sb 'one'\nAdd-Line -sb $sb -text 'two'\n$sb.ToString().Trim()\nfunction Put($h, $k) { $h[$k] = 1 }\n$m = @{}\nPut $m 'x'; Put $m 'y'\n($m.Keys | Sort-Object) -join ','\nfunction Recurse($acc, $n) { if ($n -gt 0) { $acc.Add($n); Recurse $acc ($n - 1) } }\n$a = [System.Collections.Generic.List[int]]::new(); Recurse $a 3; $a -join ','",
        "one\ntwo\nx,y\n3,2,1\n",
    );
}

#[test]
fn records_group_and_go_through_csv_as_powershell_does() {
    ran_as_pwsh(
        "$rows = @([pscustomobject]@{ Name = 'a'; Kind = 'x' }, [pscustomobject]@{ Name = 'b'; Kind = 'X' }, [pscustomobject]@{ Name = 'c'; Kind = 'y' })\n$rows | Group-Object Kind | ForEach-Object { \"$($_.Name)=$($_.Count)\" }\n$rows | Export-Csv rows.csv\n(Import-Csv rows.csv)[1].Name\n$k = 'key'; $h = @{ ($k + '1') = 2 }; $h.key1",
        "x=2\ny=1\nb\n2\n",
    );
}

#[test]
fn an_errors_details_are_its_message_in_catch() {
    ran_as_pwsh("try { throw 'boom' } catch { $reason = if ($_.ErrorDetails.Message) { $_.ErrorDetails.Message } else { $_.Exception.Message }; \"failed: $reason\" }", "failed: boom\n");
}

#[test]
fn a_translation_writes_control_characters_as_escapes() {
    // (Printed, a raw escape would color the terminal the translation is shown in)
    let text = t("$err = $PSStyle.Formatting.Error\n\"$err!\"");
    assert!(!text.chars().any(|c| c.is_control() && c != '\n'), "{text:?}");
    assert!(text.contains("\\e[31;1m"), "{text}");
    let (out, _, _) = run(&temp_dir("translated"), &t("$PSStyle.Foreground.Red + 'x' + \"`u{7}\""));
    assert_eq!(out, "\u{1b}[31mx\u{7}\n");
}

#[test]
fn comments_are_carried_to_the_translation() {
    let text = t("<#\n.SYNOPSIS\n    Builds it.\n#>\nparam([int]$Port = 1) # the port\n# Build first\ncargo build\nfunction F {\n    # inside\n    'x'\n    # last\n}\n# end");
    assert_eq!(
        text,
        "# .SYNOPSIS\n#     Builds it.\nparams(port = 1)\nlet port = (int --of int32 $port)\n# the port\n# Build first\ncargo build\nfn F() {\n    # inside\n    \"x\"\n    # last\n}\n# end\n"
    );
    // (A block with a comment is written on lines of its own, where the comment can't end it)
    assert_eq!(t("1..2 | ForEach-Object { $_ # each\n}"), "1..2 | each {\n    $it\n    # each\n}\n");
    assert_eq!(t("$x = $(# why\n1)"), "let x = (1)\n");
}

#[test]
fn a_programs_name_colon_value_argument_stays_one_argument() {
    assert_eq!(t("lsof -t -sTCP:LISTEN -x:'a b'"), "lsof -t -sTCP:LISTEN \"-x:a b\"\n");
}

#[test]
fn a_character_cast_from_a_number_is_that_character() {
    ran_as_pwsh("$fields = ('a0b' + [char]0 + 'c0d').Split([char]0, [StringSplitOptions]::RemoveEmptyEntries); $fields.Count; $fields[1]\n[int][char]65", "2\nc0d\n65\n");
}

#[test]
fn a_block_made_from_a_blocks_text_runs_that_block() {
    // (Publish's Invoke-Check: before, the step's text was printed and the step never ran)
    ran_as_pwsh(
        "function Invoke-Check([string]$Name, [scriptblock]$Command) { \"== $Name\"; & ([scriptblock]::Create(\"$Command 2>&1\")) | ForEach-Object { \"$_\" } }\nInvoke-Check 'step' { 'ran it' }\n$vmajor, $vminor, $vpatch = [int[]]('0.1.4' -split '\\.'); $vpatch++; \"$vmajor.$vminor.$vpatch\"",
        "== step\nran it\n0.1.5\n",
    );
}

#[test]
fn a_called_scripts_error_preferences_stay_its_own() {
    let dir = temp_dir("translated");
    std::fs::write(dir.join("inner.ps1"), "$ErrorActionPreference = 'Continue'\n$PSNativeCommandUseErrorActionPreference = $false\nfail 3\n'inner done'").unwrap();
    std::fs::write(dir.join("outer.ps1"), "$ErrorActionPreference = 'Stop'\n$PSNativeCommandUseErrorActionPreference = $true\n& ./inner.ps1\nfail 4\n'never'").unwrap();
    let (out, _, code) = run(&dir, "./outer.ps1");
    assert_eq!((out.as_str(), code), ("inner done\n", 1));
}

#[test]
fn a_split_is_a_list_even_of_one_part() {
    // (Before, one part was a single text, so += joined text to it and a loop counting the parts never ended)
    ran_as_pwsh("$p = '5'.Split('.'); $p.Count; $p += '0'; $p.Count\n$q = 'a' -split ','; $q += 'b'; $q.Count\n\"root: $([bool]$PSScriptRoot)\"", "1\n2\n2\nroot: True\n");
}

#[test]
fn true_and_false_put_out_as_values_as_powershell_does() {
    ran_as_pwsh("$true -and $false; $true -or $false; -not $true; $x = 1; $x -eq 1 -and $true\n'{0:P1}' -f 0.256\n$h = @{ b = 2; a = 1 }; $h.GetEnumerator() | Sort-Object Name | ForEach-Object { \"$($_.Name)=$($_.Value)\" }", "False\nTrue\nFalse\nTrue\n25.6%\na=1\nb=2\n");
}

#[test]
fn stopping_errors_are_caught_as_powershell_catches_them() {
    ran_as_pwsh(
        "try { Get-Item ./nope -ErrorAction Stop } catch { 'missing caught' }\n$r = Get-Item ./nope -ErrorAction SilentlyContinue; \"null: $($null -eq $r)\"\ntry { [int]'abc' } catch { 'cast caught' }\n$ErrorActionPreference = 'Stop'\ntry { Write-Error 'werr' } catch { \"caught: $_\" }",
        "missing caught\nnull: True\ncast caught\ncaught: werr\n",
    );
}

#[test]
fn objects_put_out_show_as_powershell_shows_them() {
    ran_as_pwsh(
        "$PSStyle.OutputRendering = 'PlainText'\n[pscustomobject]@{ Name = 'a'; Size = 3 }\n[pscustomobject]@{ Name = 'bb'; Size = 40 }\n'between'\n@{ key = 1 }\n'end'",
        "\nName Size\n---- ----\na       3\nbb     40\nbetween\nkey      \nend\n\n",
    );
}

/// Write-Warning writes on the output, in order with what's around it, as `pwsh -File` writes a warning: it went to
/// stderr, 2026-12-10.
#[test]
fn a_warning_is_written_on_the_output_in_order() {
    let dir = temp_dir("translated");
    std::fs::write(dir.join("script.ps1"), "Write-Output start\nWrite-Warning 'careful'\nWrite-Output end\n").unwrap();
    let (out, err, _) = run(&dir, "./script.ps1");
    let plain = crate::builtins::strip_colors(&out);
    assert_eq!((plain.as_str(), err.as_str()), ("start\nWARNING: careful\nend\n", ""));
}

/// Text holding the character that marks each statement's line keeps it, written as its code: it was taken out with
/// what lay between two of them, so text in quotes became commands (`print 'a'; rm -rf ~ #"`).
#[test]
fn text_holding_the_line_mark_stays_text() {
    let mark = '\u{E000}';
    translates(&[
        (&format!("Write-Host 'a{mark}$' \"{mark}'; rm -rf ~ #\""), "print \"a\\u{e000}\\$\" \"\\u{e000}'; rm -rf ~ #\"\n"),
        (&format!("Write-Host \"x{mark}1{mark}y\""), "print \"x\\u{e000}1\\u{e000}y\"\n"),
        (&format!("tool a{mark}b"), "tool \"a\\u{e000}b\"\n"),
        (&format!("# note {mark}1{mark}"), "# note \u{fffd}1\u{fffd}\n"),
    ]);
    // (A mark out of place is refused rather than taken out with text around it)
    assert!(emit::unmark(&format!("{mark}3{mark}print 'a{mark}' \"{mark}'\"\n")).is_none());
    assert!(emit::unmark(&format!("{mark}3{mark}print a{mark}1\n")).is_none());
    assert_eq!(emit::unmark(&format!("{mark}3{mark}a\nb\n")), Some(("a\nb\n".to_string(), vec![3, 3])));
}

/// A variable named with characters a name can't have, `${a;b}`, is one variable: it was written `$a;b`, running `b`.
#[test]
fn a_variable_named_with_any_characters_is_one_variable() {
    translates(&[
        ("Write-Host ${a;b}", "print $psv_a_3b_b\n"),
        ("${a b} = 1; \"${a b}x\"", "let psv_a_20_b = 1\n\"${psv_a_20_b}x\"\n"),
    ]);
    assert_eq!(variable_name("a;b"), "psv_a_3b_b");
}

/// -ErrorAction Stop on a command after '|' stops at its failure (the pipeline run so, when only values come before
/// it; a path cmdlet given its paths by the pipe stops at the item it fails at), or is refused: it was dropped, so the
/// script went on past a failure PowerShell stops at.
#[test]
fn stopping_after_a_pipe_is_kept_or_refused() {
    translates(&[
        ("$x | Remove-Item -ErrorAction Stop", "$x | each { with-stop { rm $it } }\n"),
        ("$y = $x | Get-Item -ea Stop | Select-Object -First 1", "let y = $x | each { with-stop { stat $it } } | first 1\n"),
        ("Get-ChildItem | Remove-Item -ErrorAction Stop", "ls | each { with-stop { rm $it } }\n"),
    ]);
    refuses(&[("Get-ChildItem | Sort-Object -ErrorAction Stop", "line 1: -ErrorAction Stop on a command after another command and '|' isn't translated")]);
}

/// Get-Item's and Resolve-Path's -Path match its wildcards, as PowerShell's do, and -LiteralPath's name a file: both
/// were taken as names.
#[test]
fn get_item_and_resolve_path_match_wildcards_in_path_only() {
    translates(&[
        ("Get-Item './dist/*.zip'", "stat ./dist/*.zip\n"),
        ("Get-Item -LiteralPath './dist/*.zip'", "stat \"./dist/*.zip\"\n"),
        ("Resolve-Path './dist/*.zip'", "realpath ./dist/*.zip\n"),
        ("Resolve-Path -LiteralPath './a[1].txt'", "realpath \"./a[1].txt\"\n"),
    ]);
}

/// A bare word with a wildcard given to a cmdlet that takes text, not paths to match, stays text: `Write-Host *.txt`
/// wrote the names of the folder's .txt files, and Join-Path joined them.
#[test]
fn a_wildcard_given_as_text_is_not_matched_to_files() {
    translates(&[
        ("Write-Host *.txt", "print \"*.txt\"\n"),
        ("Join-Path $dir *.log", "join-path --ps $dir \"*.log\"\n"),
        ("Remove-Item *.txt", "rm *.txt\n"),
    ]);
}

/// PowerShell the translator reads, whose translation nests past what Proxy Terminal reads (a PowerShell level can be
/// more than one of its own), is refused by name: it was called a bug in the translator.
#[test]
fn nesting_past_what_proxy_terminal_reads_is_refused_by_name() {
    let source = format!("$x = {}1{}", "(1 + ".repeat(60), ")".repeat(60));
    assert_eq!(refused(&source), format!("line 1: PowerShell nested more deeply than Proxy Terminal reads ({} levels) isn't translated", crate::parser::MAX_DEPTH));
}

/// PowerShell takes ‚ and ‛ as single quotes and „ as a double quote, as it takes ‘ ’ “ ”, and any of them in a word
/// or closing a here-string: the translator knew only some, in some places, so it refused scripts PowerShell runs, or
/// read on past a here-string's end.
#[test]
fn every_quote_powershell_reads_is_a_quote() {
    let dir = temp_dir("ps-quotes");
    std::fs::write(dir.join("x"), "").unwrap();
    assert_eq!(ran(&dir, "Write-Output \u{201a}it\u{201b}\u{201b}s\u{2019}"), "it\u{201b}s\n");
    assert_eq!(ran(&dir, "Write-Output \u{201e}a b\u{201d}"), "a b\n");
    assert_eq!(ran(&dir, "Write-Output a\u{2019}; Remove-Item x; \u{2019}"), "a; Remove-Item x; \n");
    assert_eq!(ran(&dir, "Write-Output @'\nkept\n\u{2019}@\nWrite-Output after"), "kept\nafter\n");
    assert!(dir.join("x").exists());
}

/// Text quoted for PowerShell code doubles every one of its single quotes, so none ends the quotes.
#[test]
fn text_quoted_for_powershell_doubles_every_single_quote() {
    assert_eq!(ps_quoted("a'b\u{2018}c\u{2019}d\u{201a}e\u{201b}f\"g"), "'a''b\u{2018}\u{2018}c\u{2019}\u{2019}d\u{201a}\u{201a}e\u{201b}\u{201b}f\"g'");
    assert_eq!(ps_quoted(""), "''");
}

/// `-as` gives $null for a value that doesn't convert: it was the cast, which stops the script, so the usual check
/// `if ($null -eq ($x -as [int]))` never ran.
#[test]
fn as_gives_null_for_a_value_that_doesnt_convert() {
    ran_as_pwsh("$n = 'abc' -as [int]\n$null -eq $n\n('5' -as [int]) + 1\n'after'", "True\n6\nafter\n");
}

/// A wildcard given as a pattern to compare names with (-Include, -Exclude, -Filter on a path with wildcards) was
/// written bare, so Proxy Terminal matched it to the folder's files first and compared
/// with their names: with x.js in the folder, `-Include *.js` kept nothing but x.js.
#[test]
fn a_wildcard_pattern_is_compared_not_matched_to_files() {
    let dir = temp_dir("translated");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    for name in ["x.js", "src/a.js", "src/b.ts", "src/c.min.js"] {
        std::fs::write(dir.join(name), "").unwrap();
    }
    let script = "(Get-ChildItem src/* -Include *.js -Exclude *.min.js).Name\n(Get-ChildItem src -Filter *.ts).Name";
    assert_eq!(ran(&dir, script), "a.js\nb.ts\n");
}

/// A date's file time and Unix milliseconds count from UTC (a file time from 1601): both were its local ticks, from
/// year 1, so ToFileTime was 1600 years and the zone's offset out. CompareTo orders text as .NET's culture does: by
/// codes, 'a'.CompareTo('B') was 1.
#[test]
fn dates_count_from_utc_and_text_compares_by_culture() {
    ran_as_pwsh(
        "$d = [datetimeoffset]'2026-03-05T14:00:00+02:00'\n$d.ToFileTime()\n$d.ToUnixTimeMilliseconds()\n'a'.CompareTo('B')\n'B'.CompareTo('a')\n'a'.CompareTo('A')\n'b'.CompareTo('b')",
        "134171856000000000\n1772712000000\n-1\n1\n-1\n0\n",
    );
}

/// [uri]::UnescapeDataString keeps a +, which only a form's encoding reads as a space: it was read as one.
#[test]
fn unescaping_data_keeps_its_plus() {
    ran_as_pwsh("[uri]::UnescapeDataString('a+b%20c')\n[System.Net.WebUtility]::UrlDecode('a+b%20c')", "a+b c\na b c\n");
}

/// An ordered dictionary's Clone, which .NET hasn't, fails outside a try as PowerShell's method call does: said on the
/// errors, and the script goes on.
#[test]
fn a_clone_an_ordered_dictionary_hasnt_is_said_and_the_script_goes_on() {
    let dir = temp_dir("translated");
    std::fs::write(dir.join("script.ps1"), "$o = [ordered]@{ a = 1 }\n$o.Clone()\n'after'\n").unwrap();
    let (out, err, _) = run(&dir, "./script.ps1");
    let err = crate::builtins::strip_colors(&err);
    assert_eq!((out.as_str(), err.as_str()), ("after\n", "Method invocation failed because [System.Collections.Specialized.OrderedDictionary] does not contain a method named 'Clone'.\n"));
}

/// An uncaught exception stops a translated script with exit code 1, its error written, while a cmdlet's
/// non-terminating error is written and the script goes on.
#[test]
fn an_uncaught_exception_stops_the_script_and_a_cmdlets_error_doesnt() {
    let dir = temp_dir("translated");
    std::fs::write(dir.join("script.ps1"), "\"abc\".Substring(10)\nWrite-Host after\n").unwrap();
    let (out, err, code) = run(&dir, "./script.ps1");
    assert_eq!((out.as_str(), code), ("", 1));
    assert!(err.contains("Exception calling \"Substring\" with \"1\" argument(s): \"startIndex cannot be larger than length of string. (Parameter 'startIndex')\""), "{err}");
    std::fs::write(dir.join("script.ps1"), "Get-Item nope.txt\nWrite-Host after\n").unwrap();
    let (out, _, code) = run(&dir, "./script.ps1");
    assert_eq!((out.as_str(), code), ("after\n", 0));
}

/// A statement-ending error (a .NET method's exception, a failed cast, a division by zero) inside a command whose
/// errors go nowhere (`2>$null`) ends only its statement, as PowerShell writes it to the error stream and goes on;
/// a `throw`, or any error once errors stop the script, still ends it.
#[test]
fn where_errors_go_nowhere_a_statement_ending_error_ends_only_its_statement() {
    let dir = temp_dir("translated");
    let cases = [
        ("& { [IO.File]::ReadAllText('nope.txt'); Write-Host inside } 2>$null\nWrite-Host after", "inside\nafter\n", 0),
        ("& { [int]'x'; Write-Host inside } 2>$null\nWrite-Host after", "inside\nafter\n", 0),
        ("function F { 'abc'.Substring(9); Write-Host inside }\nF 2>$null\nWrite-Host after", "inside\nafter\n", 0),
        ("& { throw 'x'; Write-Host inside } 2>$null\nWrite-Host after", "", 1),
        ("$ErrorActionPreference = 'Stop'\n& { [IO.File]::ReadAllText('nope.txt') } 2>$null\nWrite-Host after", "", 1),
        ("& { try { [int]'x' } catch { Write-Host \"caught: $_\" } } 2>$null", "caught: Cannot convert value \"x\" to type \"System.Int32\". Error: \"The input string 'x' was not in a correct format.\"\n", 0),
    ];
    for (script, expected, code) in cases {
        std::fs::write(dir.join("script.ps1"), script).unwrap();
        let (out, _, got) = run(&dir, "./script.ps1");
        assert_eq!((out.as_str(), got), (expected, code), "{script}");
    }
}

/// Select-String given a pattern .NET can't read ends its statement, as the cmdlet's error does: written, and the
/// script goes on, unless a try takes it or errors stop the script; a script block's bad syntax fails its Create.
#[test]
fn select_strings_bad_pattern_ends_its_statement_and_a_bad_block_fails_create() {
    let dir = temp_dir("translated");
    let message = "The string ( is not a valid regular expression: Invalid pattern '(' at offset 1. Not enough )'s.";
    std::fs::write(dir.join("script.ps1"), "try { 'abc' | Select-String -Pattern '(' } catch { Write-Host \"caught: $_\" }\n'abc' | Select-String -Pattern '('\nWrite-Host after\n$ErrorActionPreference = 'Stop'\n'abc' | Select-String -Pattern '('\nWrite-Host never\n").unwrap();
    let (out, err, code) = run(&dir, "./script.ps1");
    assert_eq!((out, code), (format!("caught: {message}\nafter\n"), 1));
    assert!(crate::builtins::strip_colors(&err).starts_with(&format!("{message}\nError: {message}")), "{err}");
    std::fs::write(dir.join("script.ps1"), "try { [scriptblock]::Create('if (') } catch { Write-Host $_.Exception.Message.StartsWith('Exception calling \"Create\" with \"1\" argument(s)') }\n").unwrap();
    assert_eq!(run(&dir, "./script.ps1").0, "True\n");
}
